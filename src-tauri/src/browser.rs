//! Gestión de pestañas sobre WebView2.
//!
//! La interfaz vive en la WebView principal de Tauri. Cada pestaña con una página abierta es
//! un controlador WebView2 creado desde el mismo entorno, de modo que todas comparten los
//! procesos de navegador, GPU y red. Las páginas no reciben ningún script ni API de Tauri.
//!
//! Todo se ejecuta en el hilo principal: los comandos síncronos de Tauri y los eventos de
//! WebView2 llegan ahí, así que el estado cabe en un `thread_local`. Regla importante: no
//! mantener prestado `STATE` al llamar a WebView2, porque puede disparar eventos anidados.

pub mod guard;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use crate::adblock::is_blocked;
use crate::{lists, popups, privacy};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::IStream;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{w, Interface, BOOL, HSTRING, PWSTR};

type Res<T = ()> = windows_core::Result<T>;

/// Tiempo oculto tras el cual se congela una pestaña (antes de liberarla del todo).
const FREEZE_AFTER: Duration = Duration::from_secs(60);

/// Vista del panel lateral de IA. Se gestiona como una pestaña más, pero en su propio hueco.
const SIDE: u32 = 0;

/// Mensaje propio: devolver el foco a la página tras activar la ventana.
const WM_RESTORE_FOCUS: u32 = WM_APP + 0x56;

/// Tiempo tras abrirse una ventana en el que se vigila que la página original no salte a otro sitio.
const SWAP_WINDOW: Duration = Duration::from_secs(3);
static ADBLOCK: AtomicBool = AtomicBool::new(true);
/// Identificadores de pestañas abiertas por páginas; los de la interfaz empiezan en 1.
static NEXT_POPUP_ID: AtomicU32 = AtomicU32::new(1_000_000);

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

struct State {
    app: AppHandle,
    ui: ICoreWebView2Controller,
    env: ICoreWebView2Environment,
    window: HWND,
    /// Ventana hija que contiene las páginas, por encima de la interfaz.
    host: HWND,
    /// Igual que `host`, para el panel lateral.
    side_host: HWND,
    tabs: HashMap<u32, Tab>,
    active: Option<u32>,
    /// Márgenes reservados a la interfaz, en píxeles lógicos.
    top: f64,
    right: f64,
    /// Borde superior de la web del panel lateral; `None` si está cerrado.
    side_top: Option<f64>,
    fullscreen: bool,
    minimized: bool,
    /// Vista con el teclado (`None`: la interfaz) ahora / al desactivarse la ventana.
    focused: Option<u32>,
    restore_focus: Option<u32>,
    /// Sitios donde el usuario ha pausado el escudo.
    paused: Vec<String>,
    /// Avisos aceptados en esta sesión, como `http sitio.com`.
    allowed: HashSet<String>,
    asks: HashMap<u32, (u32, guard::Ask)>,
    next_ask: u32,
}

struct Tab {
    /// `None` mientras WebView2 crea el controlador.
    view: Option<View>,
    /// Última URL pedida; se carga al terminar de crear el controlador.
    url: String,
    hidden_since: Instant,
    frozen: bool,
    /// Ventana abierta en blanco: quién la abrió, su página y el enlace pulsado.
    blank: Option<(u32, String, String)>,
    /// Sin historial, cookies ni caché en disco.
    private: bool,
    /// Tapada por un aviso de la interfaz.
    covered: bool,
}

#[derive(Clone)]
struct View {
    controller: ICoreWebView2Controller,
    web: ICoreWebView2,
    downloads: Rc<RefCell<Vec<ICoreWebView2DownloadOperation>>>,
    /// Guion instalado en las páginas, y cuántas veces se ha cambiado.
    script: Rc<(Cell<u32>, RefCell<Option<HSTRING>>)>,
    clicks: Rc<Clicks>,
}

/// Lo necesario para saber si el usuario ha pedido lo que abre la página.
#[derive(Default)]
struct Clicks {
    /// Último enlace por el que pasó el puntero.
    link: RefCell<String>,
    /// Cuándo intentó la página abrir una ventana.
    popup: Cell<Option<Instant>>,
    /// La navegación que empieza la ha pedido la interfaz.
    own: Cell<bool>,
    /// Última navegación que pidió el usuario desde la interfaz.
    requested: Cell<Option<Instant>>,
    /// Dirección `http://` que se está probando con HTTPS.
    upgrade: RefCell<Option<String>>,
    /// Última dirección a la que se le quitó el seguimiento.
    cleaned: RefCell<String>,
    /// La navegación cancelada se ha cambiado por otra.
    replaced: Cell<bool>,
}

/// Ventana solicitada por una página (`target=_blank`, `window.open`...).
struct Popup {
    args: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

fn text(read: impl FnOnce(*mut PWSTR) -> Res) -> String {
    let mut p = PWSTR::null();
    match read(&mut p) {
        Ok(()) => take_pwstr(p),
        Err(_) => String::new(),
    }
}

fn flag(read: impl FnOnce(*mut BOOL) -> Res) -> bool {
    let mut b = BOOL::default();
    read(&mut b).is_ok() && b.as_bool()
}

/// El escudo está activo en la página `url`.
fn shield_on(url: &str) -> bool {
    if !ADBLOCK.load(Ordering::Relaxed) {
        return false;
    }
    let host = crate::adblock::split(url).map(|(h, _)| h).unwrap_or_default();
    with(|s| s.paused.iter().any(|p| host.strip_suffix(p.as_str()).is_some_and(|r| r.is_empty() || r.ends_with('.'))))
        != Some(true)
}

fn emit(app: &AppHandle, event: &str, payload: Value) {
    let _ = app.emit_to("main", event, payload);
}

// ---------------------------------------------------------------- ventana

pub fn init(window: &WebviewWindow) -> tauri::Result<()> {
    let app = window.app_handle().clone();
    // Un puntero no puede cruzar el cierre `Send`; se reconstruye dentro.
    let hwnd = window.hwnd()?.0 as isize;
    window.with_webview(move |wv| {
        let hwnd = HWND(hwnd as *mut _);
        let create_host = || unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!(""),
                WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                0,
                0,
                0,
                0,
                Some(hwnd),
                None,
                None,
                None,
            )
        };
        let (Ok(host), Ok(side_host)) = (create_host(), create_host()) else { return };
        let ui = wv.controller();
        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                app,
                ui: ui.clone(),
                env: wv.environment(),
                window: hwnd,
                host,
                side_host,
                tabs: HashMap::new(),
                active: None,
                top: 98.0,
                right: 0.0,
                side_top: None,
                fullscreen: false,
                minimized: false,
                focused: None,
                restore_focus: None,
                paused: Vec::new(),
                allowed: HashSet::new(),
                asks: HashMap::new(),
                next_ask: 0,
            })
        });
        unsafe {
            let _ = track_focus(&ui, None);
            let _ = SetWindowSubclass(hwnd, Some(window_proc), 1, 0);
        }
    })
}

/// Anota qué vista tiene el teclado.
unsafe fn track_focus(controller: &ICoreWebView2Controller, id: Option<u32>) -> Res {
    let handler = FocusChangedEventHandler::create(Box::new(move |_, _| {
        with(|s| s.focused = id);
        Ok(())
    }));
    controller.add_GotFocus(&handler, &mut 0)
}

/// Al volver a la ventana (Alt+Tab, restaurar), Tauri enfoca la interfaz. Si el usuario
/// estaba en la página, se le devuelve el foco justo después.
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        WM_ACTIVATE if wparam.0 as u32 & 0xFFFF == WA_INACTIVE => {
            // Al minimizar, `window_changed` ya lo ha anotado antes de ocultar la página.
            with(|s| {
                if !s.minimized {
                    s.restore_focus = s.focused;
                }
            });
        }
        WM_ACTIVATE => {
            let _ = PostMessageW(Some(hwnd), WM_RESTORE_FOCUS, WPARAM(0), LPARAM(0));
        }
        WM_RESTORE_FOCUS => {
            // Si aún está minimizada se reintenta desde `window_changed`.
            let view = with(|s| {
                if s.minimized {
                    return None;
                }
                let id = s.restore_focus.take()?;
                let shown = Some(id) == s.active || (id == SIDE && s.side_top.is_some());
                s.tabs.get(&id).filter(|_| shown)?.view.clone()
            });
            if let Some(view) = view.flatten() {
                focus(&view);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

/// Coloca las páginas en el hueco libre y muestra únicamente la pestaña activa.
fn refresh() {
    let Some((app, window, hosts, layout, active, side, others, minimized)) = with(|s| {
        let shown = s.active.filter(|id| s.tabs.get(id).is_some_and(|t| !t.covered));
        let active = shown.and_then(|id| s.tabs.get(&id)?.view.clone());
        let others: Vec<View> = s
            .tabs
            .iter()
            .filter(|(id, _)| Some(**id) != shown && **id != SIDE)
            .filter_map(|(_, t)| t.view.clone())
            .collect();
        let side = s.tabs.get(&SIDE).and_then(|t| t.view.clone());
        let layout = if s.fullscreen { (0.0, 0.0, None) } else { (s.top, s.right, s.side_top) };
        (s.app.clone(), s.window, (s.host, s.side_host), layout, active, side, others, s.minimized)
    }) else {
        return;
    };
    let scale = app
        .get_webview_window("main")
        .and_then(|w| w.scale_factor().ok())
        .unwrap_or(1.0);

    let (top, right, side_top) = layout;
    let px = |v: f64| (v * scale).round() as i32;
    let mut area = RECT::default();
    unsafe {
        let _ = GetClientRect(window, &mut area);
    }
    let edge = area.right - px(right);
    let page = RECT { left: 0, top: px(top), right: edge, bottom: area.bottom };
    place(window, hosts.0, active.as_ref(), Some(page), minimized);
    // Un píxel libre a la izquierda para la línea del panel.
    let panel = side_top.map(|y| RECT { left: edge + 1, top: px(y), right: area.right, bottom: area.bottom });
    place(window, hosts.1, side.as_ref(), panel, minimized);
    for view in &others {
        set_shown(view, false);
    }
}

/// Ajusta una vista y su contenedor a `area`, o los oculta si no hay vista o hueco.
fn place(window: HWND, host: HWND, view: Option<&View>, area: Option<RECT>, minimized: bool) {
    unsafe {
        match (view, area) {
            (Some(view), Some(_)) if minimized => set_shown(view, false),
            (Some(view), Some(r)) => {
                let (w, h) = ((r.right - r.left).max(0), (r.bottom - r.top).max(0));
                // Justo debajo de los bordes invisibles con los que Tauri redimensiona la ventana.
                let borders = FindWindowExW(Some(window), None, w!("TAURI_DRAG_RESIZE_BORDERS"), None)
                    .unwrap_or(HWND_TOP);
                let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
                let _ = SetWindowPos(host, Some(borders), r.left, r.top, w, h, flags);
                let _ = view.controller.SetBounds(RECT { left: 0, top: 0, right: w, bottom: h });
                set_shown(view, true);
            }
            _ => {
                if let Some(view) = view {
                    set_shown(view, false);
                }
                let _ = ShowWindow(host, SW_HIDE);
            }
        }
    }
}

/// Muestra u oculta una vista. Oculta no se dibuja y WebView2 reduce su memoria.
fn set_shown(view: &View, shown: bool) {
    unsafe {
        if flag(|b| view.controller.IsVisible(b)) == shown {
            return;
        }
        if let Ok(web) = view.web.cast::<ICoreWebView2_19>() {
            let _ = web.SetMemoryUsageTargetLevel(if shown {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            });
        }
        let _ = view.controller.SetIsVisible(shown);
    }
}

pub fn window_changed(minimized: bool) {
    let restored = with(|s| {
        let was = std::mem::replace(&mut s.minimized, minimized);
        if minimized && !was {
            s.restore_focus = s.focused;
        }
        (was && !minimized).then_some(s.window)
    });
    refresh();
    if let Some(Some(window)) = restored {
        unsafe {
            let _ = PostMessageW(Some(window), WM_RESTORE_FOCUS, WPARAM(0), LPARAM(0));
        }
    }
}

fn set_fullscreen(on: bool) {
    let Some((app, changed)) = with(|s| {
        let changed = s.fullscreen != on;
        s.fullscreen = on;
        (s.app.clone(), changed)
    }) else {
        return;
    };
    if changed {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.set_fullscreen(on);
        }
        refresh();
    }
}

// ---------------------------------------------------------------- pestañas

/// Crea la vista WebView2 de una pestaña y carga su URL (o la entrega a la página que la pidió).
fn create_view(id: u32, popup: Option<Popup>) {
    let Some((env, host, private)) = with(|s| {
        let private = s.tabs.get(&id).is_some_and(|t| t.private);
        (s.env.clone(), if id == SIDE { s.side_host } else { s.host }, private)
    }) else {
        return;
    };
    let done = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, controller| {
        let view = result.and_then(|()| {
            let controller = controller.ok_or_else(windows_core::Error::empty)?;
            setup_view(id, controller)
        });
        if let Err(e) = &view {
            eprintln!("VicBrow: no se pudo crear la pestaña {id}: {e}");
        }
        let view = view.ok();

        // La pestaña pudo cerrarse (o cerrarse y reabrirse) mientras se creaba.
        let url = view.as_ref().and_then(|v| {
            with(|s| {
                let tab = s.tabs.get_mut(&id).filter(|t| t.view.is_none())?;
                tab.view = Some(v.clone());
                tab.hidden_since = Instant::now();
                Some(tab.url.clone())
            })?
        });
        match (&view, url) {
            (Some(v), Some(url)) => {
                match &popup {
                    Some(p) => unsafe {
                        let _ = p.args.SetNewWindow(&v.web);
                    },
                    None => unsafe {
                        v.clicks.own.set(true);
                        let _ = v.web.Navigate(&HSTRING::from(url));
                    },
                }
                refresh();
                if with(|s| s.active == Some(id) || (id == SIDE && s.side_top.is_some())) == Some(true) {
                    focus(v);
                }
            }
            (Some(v), None) => unsafe {
                let _ = v.controller.Close();
            },
            (None, _) => {
                // Sin vista: se olvida la pestaña para que recargar vuelva a intentarlo.
                if let Some(app) = with(|s| {
                    s.tabs.remove(&id);
                    s.app.clone()
                }) {
                    emit(&app, "tab", json!({ "id": id, "loading": false }));
                }
            }
        }
        if let Some(p) = popup {
            unsafe {
                let _ = p.deferral.Complete();
            }
        }
        Ok(())
    }));
    unsafe {
        if !private {
            let _ = env.CreateCoreWebView2Controller(host, &done);
            return;
        }
        let created = env.cast::<ICoreWebView2Environment10>().and_then(|env| {
            let options = env.CreateCoreWebView2ControllerOptions()?;
            options.SetIsInPrivateModeEnabled(true)?;
            env.CreateCoreWebView2ControllerWithOptions(host, &options, &done)
        });
        if let Err(e) = created {
            // Nunca se abre como pestaña normal algo que se pidió privado.
            eprintln!("VicBrow: no se pudo crear la pestaña privada: {e}");
            drop_view(id);
        }
    }
}

fn focus(view: &View) {
    unsafe {
        let _ = view.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
    }
}

/// Configura una vista recién creada y conecta sus eventos con la interfaz.
fn setup_view(id: u32, controller: ICoreWebView2Controller) -> Res<View> {
    let (app, env) =
        with(|s| (s.app.clone(), s.env.clone())).ok_or_else(windows_core::Error::empty)?;
    let web = unsafe { controller.CoreWebView2()? };
    let downloads: Rc<RefCell<Vec<ICoreWebView2DownloadOperation>>> = Rc::default();
    let clicks: Rc<Clicks> = Rc::default();
    let mut token = 0i64;

    unsafe {
        controller.SetIsVisible(false)?;
        track_focus(&controller, Some(id))?;

        // Las páginas no necesitan canales de comunicación con la aplicación.
        let settings = web.Settings()?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        // Deslizar dos dedos de lado no debe cambiar de página.
        settings.cast::<ICoreWebView2Settings6>()?.SetIsSwipeNavigationEnabled(false)?;
        if let Err(e) = guard::protect_profile(&web) {
            eprintln!("VicBrow: prevención de seguimiento no disponible: {e}");
        }

        // Destino de la navegación principal en curso y anuncios bloqueados en la página.
        let destination = Rc::new(RefCell::new(String::new()));
        let blocked = Rc::new(Cell::new(0u32));

        let c = clicks.clone();
        web.cast::<ICoreWebView2_12>()?.add_StatusBarTextChanged(
            &StatusBarTextChangedEventHandler::create(Box::new(move |web, _| {
                if let Some(web) = web {
                    let link = text(|p| web.cast::<ICoreWebView2_12>()?.StatusBarText(p));
                    // El motor omite `http://` al mostrar el enlace.
                    if link.contains("://") {
                        c.link.replace(link);
                    } else if !link.is_empty() {
                        c.link.replace(format!("http://{link}"));
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;

        let (a, dest, count) = (app.clone(), destination.clone(), blocked.clone());
        let c = clicks.clone();
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |web, args| {
                if let (Some(web), Some(args)) = (web, args) {
                    let url = text(|p| args.Uri(p));
                    let own = c.own.take();
                    if id != SIDE {
                        let redirected = flag(|b| args.IsRedirected(b));
                        if own {
                            c.requested.set(Some(Instant::now()));
                        }
                        if (!own && !redirected && unwanted_navigation(&a, id, &web, &url, &c))
                            || guard::check_navigation(&a, id, &web, &args, &url, own, &c)
                        {
                            return args.SetCancel(true);
                        }
                    }
                    let direct = Some(&url).filter(|_| id != SIDE).and_then(|u| privacy::shortcut(u));
                    dest.replace(url);
                    count.set(0);
                    emit(&a, "tab", json!({ "id": id, "loading": true, "blocked": 0 }));
                    if let Some(direct) = direct {
                        emit(&a, "shortcut", json!({ "id": id, "url": direct }));
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;

        let (a, c) = (app.clone(), clicks.clone());
        web.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |web, args| {
                if let (Some(web), Some(args)) = (web, args) {
                    if guard::navigation_completed(&a, id, &args, &c) {
                        return Ok(());
                    }
                    emit(
                        &a,
                        "tab",
                        json!({
                            "id": id,
                            "loading": false,
                            "url": text(|p| web.Source(p)),
                            "title": text(|p| web.DocumentTitle(p)),
                            "visited": flag(|b| args.IsSuccess(b)),
                        }),
                    );
                }
                Ok(())
            })),
            &mut token,
        )?;

        let c = clicks.clone();
        web.add_ContentLoading(
            &ContentLoadingEventHandler::create(Box::new(move |_, args| {
                // Lo que se pidió en la página anterior no autoriza nada en esta.
                c.link.take();
                c.requested.set(None);
                if !args.is_some_and(|a| flag(|b| a.IsErrorPage(b))) {
                    // Ha contestado: HTTPS funciona.
                    c.upgrade.take();
                }
                Ok(())
            })),
            &mut token,
        )?;

        let a = app.clone();
        web.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |web, _| {
                if let Some(web) = web {
                    emit(&a, "tab", json!({ "id": id, "url": text(|p| web.Source(p)) }));
                }
                Ok(())
            })),
            &mut token,
        )?;

        let a = app.clone();
        web.add_HistoryChanged(
            &HistoryChangedEventHandler::create(Box::new(move |web, _| {
                if let Some(web) = web {
                    emit(
                        &a,
                        "tab",
                        json!({
                            "id": id,
                            "canBack": flag(|b| web.CanGoBack(b)),
                            "canForward": flag(|b| web.CanGoForward(b)),
                        }),
                    );
                }
                Ok(())
            })),
            &mut token,
        )?;

        let a = app.clone();
        web.add_DocumentTitleChanged(
            &DocumentTitleChangedEventHandler::create(Box::new(move |web, _| {
                if let Some(web) = web {
                    emit(&a, "tab", json!({ "id": id, "title": text(|p| web.DocumentTitle(p)) }));
                }
                Ok(())
            })),
            &mut token,
        )?;

        let a = app.clone();
        web.add_WindowCloseRequested(
            &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
                emit(&a, "tab-closed", json!({ "id": id }));
                Ok(())
            })),
            &mut token,
        )?;

        web.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |web, _| {
                if let (Some(web), true) = (web, id != SIDE) {
                    set_fullscreen(flag(|b| web.ContainsFullScreenElement(b)));
                }
                Ok(())
            })),
            &mut token,
        )?;

        let (a, c) = (app.clone(), clicks.clone());
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |web, args| {
                if let (Some(web), Some(args)) = (web, args) {
                    on_new_window(&a, id, &web, &c, args)?;
                }
                Ok(())
            })),
            &mut token,
        )?;

        let a = app.clone();
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    on_key(&a, &args)?;
                }
                Ok(())
            })),
            &mut token,
        )?;

        if let Ok(web) = web.cast::<ICoreWebView2_15>() {
            let a = app.clone();
            web.add_FaviconChanged(
                &FaviconChangedEventHandler::create(Box::new(move |web, _| {
                    if let Some(web) = web {
                        send_favicon(&a, id, &web.cast()?)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }

        if let Ok(web) = web.cast::<ICoreWebView2_4>() {
            let (a, list, c) = (app.clone(), downloads.clone(), clicks.clone());
            web.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(move |web, args| {
                    if let (Some(web), Some(args)) = (web, args) {
                        list.borrow_mut().push(args.DownloadOperation()?);
                        guard::on_download(&a, id, &web, args, &c)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }

        let a = app.clone();
        web.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    guard::on_permission(&a, id, args)?;
                }
                Ok(())
            })),
            &mut token,
        )?;

        // Bloqueo de anuncios, rastreadores y sitios peligrosos. La lista incluida vale para todo;
        // las grandes solo miran marcos y scripts, que es por donde entra casi toda la publicidad.
        let any = HSTRING::from("*");
        let every = [COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_SCRIPT];
        let filters = adblock_patterns()
            .iter()
            .map(|p| (p, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL))
            .chain(every.map(|c| (&any, c)));
        for (pattern, context) in filters {
            match web.cast::<ICoreWebView2_22>() {
                Ok(web) => web.AddWebResourceRequestedFilterWithRequestSourceKinds(
                    pattern,
                    context,
                    COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
                )?,
                #[allow(deprecated)]
                Err(_) => web.AddWebResourceRequestedFilter(pattern, context)?,
            }
        }
        let a = app;
        web.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |web, args| {
                let (Some(web), Some(args)) = (web, args) else {
                    return Ok(());
                };
                let request = args.Request()?;
                let url = text(|p| request.Uri(p));
                // Lo que el usuario abre directamente nunca se bloquea.
                if url == *destination.borrow() {
                    return Ok(());
                }
                let page = text(|p| web.Source(p));
                let ad = || shield_on(&page) && (is_blocked(&url, &page) || lists::is_ad(&url, &page));
                if guard::is_dangerous(&url) || ad() {
                    let response =
                        env.CreateWebResourceResponse(None, 403, w!("Bloqueado"), w!(""))?;
                    args.SetResponse(&response)?;
                    blocked.set(blocked.get() + 1);
                    emit(&a, "tab", json!({ "id": id, "blocked": blocked.get() }));
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    let view = View { controller, web, downloads, script: Default::default(), clicks };
    view.install_script();
    // Este no depende del escudo.
    let done = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(())));
    unsafe { view.web.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(include_str!("pages/scroll.js")), &done)? };
    Ok(view)
}

fn adblock_patterns() -> &'static [HSTRING] {
    static PATTERNS: std::sync::OnceLock<Vec<HSTRING>> = std::sync::OnceLock::new();
    PATTERNS.get_or_init(|| crate::adblock::patterns().map(HSTRING::from).collect())
}

fn emit_blocked(app: &AppHandle, id: u32, url: &str) {
    emit(app, "popup-blocked", json!({ "id": id, "url": url }));
}

/// La página salta a un sitio que el usuario no ha pedido. También avisa a la interfaz.
fn unwanted_navigation(app: &AppHandle, id: u32, web: &ICoreWebView2, url: &str, clicks: &Clicks) -> bool {
    if !url.starts_with("http") {
        return false;
    }
    // Ventana que se abrió en blanco para no decir adónde iba.
    if let Some((opener, page, link)) = with(|s| s.tabs.get_mut(&id)?.blank.take()).flatten() {
        let bad = !popups::is_wanted(url, &page, &link, false);
        if bad {
            emit(app, "tab-closed", json!({ "id": id }));
            emit_blocked(app, opener, url);
        }
        return bad;
    }
    let page = text(|p| unsafe { web.Source(p) });
    if !(page.starts_with("http") || page.starts_with("file:")) || !shield_on(&page) {
        return false;
    }
    let link = clicks.link.borrow();
    let swapped = clicks.popup.get().is_some_and(|t| t.elapsed() < SWAP_WINDOW);
    let ad = popups::is_ad(url) && !popups::same_site(url, &page) && !popups::same_site(url, &link);
    let bad = ad || (swapped && !popups::is_wanted(url, &page, &link, false));
    if bad {
        emit_blocked(app, id, url);
    }
    bad
}

fn on_new_window(
    app: &AppHandle,
    opener: u32,
    web: &ICoreWebView2,
    clicks: &Clicks,
    args: ICoreWebView2NewWindowRequestedEventArgs,
) -> Res {
    unsafe {
        // Ventanas emergentes que nadie ha pedido.
        if !flag(|b| args.IsUserInitiated(b)) {
            return args.SetHandled(true);
        }
        let url = text(|p| args.Uri(p));
        let sized = flag(|b| args.WindowFeatures()?.HasSize(b));
        let page = text(|p| web.Source(p));
        let link = clicks.link.borrow().clone();
        let filter = opener != SIDE && shield_on(&page);
        clicks.popup.set(Some(Instant::now()));
        if filter && !popups::is_wanted(&url, &page, &link, sized) {
            emit_blocked(app, opener, &url);
            return args.SetHandled(true);
        }
        let blank = filter && (url.is_empty() || url.starts_with("about:"));
        // Con tamaño propio (inicio de sesión, pagos...): WebView2 abre su ventana pequeña.
        // Si está en blanco va a una pestaña, donde se puede vigilar adónde salta.
        if sized && !blank {
            return Ok(());
        }
        let background = GetKeyState(VK_CONTROL.0 as i32) < 0 && GetKeyState(VK_SHIFT.0 as i32) >= 0;
        let id = NEXT_POPUP_ID.fetch_add(1, Ordering::Relaxed);
        let deferral = args.GetDeferral()?;
        args.SetHandled(true)?;
        let mut tab = Tab::new(url.clone());
        tab.blank = blank.then_some((opener, page, link));
        let private = with(|s| s.tabs.get(&opener).is_some_and(|t| t.private)) == Some(true);
        tab.private = private;
        with(|s| s.tabs.insert(id, tab));
        emit(
            app,
            "tab-opened",
            json!({ "id": id, "opener": opener, "url": url, "background": background, "private": private }),
        );
        create_view(id, Some(Popup { args, deferral }));
    }
    Ok(())
}

/// Atajos del navegador cuando el foco está dentro de una página.
fn on_key(app: &AppHandle, args: &ICoreWebView2AcceleratorKeyPressedEventArgs) -> Res {
    unsafe {
        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
        let mut key = 0u32;
        args.KeyEventKind(&mut kind)?;
        args.VirtualKey(&mut key)?;
        if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
            || GetKeyState(VK_CONTROL.0 as i32) >= 0
            || GetKeyState(VK_MENU.0 as i32) < 0
        {
            return Ok(());
        }
        let name = match VIRTUAL_KEY(key as u16) {
            VK_T => "t",
            VK_W => "w",
            VK_L => "l",
            VK_H => "h",
            VK_N if GetKeyState(VK_SHIFT.0 as i32) < 0 => "n",
            VK_TAB => "tab",
            _ => return Ok(()),
        };
        args.SetHandled(true)?;
        emit(app, "key", json!({ "key": name, "shift": GetKeyState(VK_SHIFT.0 as i32) < 0 }));
    }
    Ok(())
}

/// Envía el icono del sitio como `data:` para que la interfaz no tenga que descargar nada.
fn send_favicon(app: &AppHandle, id: u32, web: &ICoreWebView2_15) -> Res {
    unsafe {
        if text(|p| web.FaviconUri(p)).is_empty() {
            emit(app, "tab", json!({ "id": id, "icon": "" }));
            return Ok(());
        }
        let app = app.clone();
        web.GetFavicon(
            COREWEBVIEW2_FAVICON_IMAGE_FORMAT_PNG,
            &GetFaviconCompletedHandler::create(Box::new(move |result, stream| {
                if let (Ok(()), Some(stream)) = (result, stream) {
                    let bytes = read_all(&stream);
                    if !bytes.is_empty() {
                        let icon = format!("data:image/png;base64,{}", STANDARD.encode(bytes));
                        emit(&app, "tab", json!({ "id": id, "icon": icon }));
                    }
                }
                Ok(())
            })),
        )
    }
}

fn read_all(stream: &IStream) -> Vec<u8> {
    const MAX: usize = 256 * 1024;
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    while out.len() < MAX {
        let mut read = 0u32;
        let hr = unsafe { stream.Read(buf.as_mut_ptr().cast(), buf.len() as u32, Some(&mut read)) };
        if hr.is_err() || read == 0 {
            break;
        }
        out.extend_from_slice(&buf[..read as usize]);
    }
    out
}

impl Tab {
    fn new(url: String) -> Self {
        Tab { view: None, url, hidden_since: Instant::now(), frozen: false, blank: None, private: false, covered: false }
    }
}

impl View {
    /// Instala en las páginas los guiones de `pages/`, o los quita. No sirve `ExecuteScript`: el
    /// motor lo cuenta como un clic, y la página podría abrir ventanas o descargar sin permiso.
    /// Se aplica desde la siguiente página que se cargue.
    fn install_script(&self) {
        let (version, slot) = &*self.script;
        version.set(version.get() + 1);
        unsafe {
            if let Some(old) = slot.take() {
                let _ = self.web.RemoveScriptToExecuteOnDocumentCreated(&old);
            }
            if !ADBLOCK.load(Ordering::Relaxed) {
                return;
            }
            let (web, script, mine) = (self.web.clone(), self.script.clone(), version.get());
            let done = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |_, id| {
                let id = HSTRING::from(id);
                // Pudo cambiar mientras se registraba.
                if script.0.get() == mine {
                    script.1.replace(Some(id));
                } else {
                    let _ = web.RemoveScriptToExecuteOnDocumentCreated(&id);
                }
                Ok(())
            }));
            let paused = with(|s| json!(s.paused)).unwrap_or_default();
            let code = format!(
                "(() => {{ const {{ ancestorOrigins: up, hostname }} = location;\n\
                 const site = up.length ? up[up.length - 1].replace(/^.*:\\/\\/|:\\d+$/g, '') : hostname;\n\
                 if ({paused}.some((p) => site === p || site.endsWith('.' + p))) return;\n{}\n{}\n{} }})();",
                include_str!("pages/youtube.js"),
                include_str!("pages/guard.js"),
                include_str!("pages/hide_ads.js"),
            );
            let _ = self.web.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(code), &done);
        }
    }

    /// Reproduciendo audio o descargando: ni se congela ni se libera.
    fn busy(&self) -> bool {
        let playing = self
            .web
            .cast::<ICoreWebView2_8>()
            .is_ok_and(|w| flag(|b| unsafe { w.IsDocumentPlayingAudio(b) }));
        let mut downloads = self.downloads.borrow_mut();
        downloads.retain(|d| {
            let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
            unsafe { d.State(&mut state) }.is_ok() && state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS
        });
        playing || !downloads.is_empty()
    }
}

fn drop_view(id: u32) {
    guard::deny_pending(id);
    let Some(Some(tab)) = with(|s| s.tabs.remove(&id)) else {
        return;
    };
    if let Some(view) = tab.view {
        unsafe {
            let _ = view.controller.Close();
        }
    }
}

// ---------------------------------------------------------------- comandos de la interfaz

/// La interfaz acaba de cargar: se parte de cero, también si se ha recargado.
#[tauri::command]
pub fn ui_ready(app: AppHandle, adblock: bool, paused: Vec<String>) {
    ADBLOCK.store(adblock, Ordering::Relaxed);
    guard::load_lists(app);
    let ids = with(|s| {
        s.paused = paused;
        s.active = None;
        s.tabs.keys().copied().collect::<Vec<_>>()
    });
    ids.unwrap_or_default().into_iter().for_each(drop_view);
    refresh();
}

/// Carga una URL en la pestaña, creando su vista si no existe o si estaba liberada.
#[tauri::command]
pub fn navigate(id: u32, url: String, private: bool) -> std::result::Result<(), String> {
    let allowed = ["http://", "https://", "file:///"];
    let lower = url.to_ascii_lowercase();
    if !allowed.iter().any(|p| lower.starts_with(p)) {
        return Err("Dirección no permitida".into());
    }
    let url = if id != SIDE && shield_on(&url) { privacy::clean(&url).unwrap_or(url) } else { url };
    with(|_| ()).ok_or("El navegador aún está arrancando")?;
    let existing = with(|s| match s.tabs.get_mut(&id) {
        Some(tab) => {
            tab.url = url.clone();
            tab.covered = false;
            Some(tab.view.clone())
        }
        None => {
            let mut tab = Tab::new(url.clone());
            tab.private = private;
            s.tabs.insert(id, tab);
            None
        }
    })
    .flatten();
    match existing {
        Some(Some(view)) => {
            refresh();
            view.clicks.upgrade.take();
            view.clicks.own.set(true);
            unsafe { view.web.Navigate(&HSTRING::from(url)) }.map_err(|e| e.message())?;
            focus(&view);
        }
        Some(None) => {} // Creándose: usará la nueva URL al terminar.
        None => create_view(id, None),
    }
    Ok(())
}

/// Muestra una pestaña. Si no tiene vista (inicio o liberada) se ve la interfaz.
#[tauri::command]
pub fn activate(id: u32) {
    set_fullscreen(false);
    let view = with(|s| {
        if s.active != Some(id) {
            if let Some(tab) = s.active.and_then(|old| s.tabs.get_mut(&old)) {
                tab.hidden_since = Instant::now();
            }
        }
        s.active = Some(id);
        let tab = s.tabs.get_mut(&id)?;
        tab.frozen = false;
        tab.view.clone()
    })
    .flatten();
    refresh();
    if let Some(view) = view {
        focus(&view);
    }
}

/// Libera la vista de una pestaña (al cerrarla o al volver a la página de inicio).
#[tauri::command]
pub fn release(id: u32) {
    if with(|s| s.active == Some(id)) == Some(true) {
        set_fullscreen(false);
    }
    drop_view(id);
    refresh();
}

#[tauri::command]
pub fn tab_action(id: u32, action: String) {
    let Some(view) = with(|s| s.tabs.get(&id)?.view.clone()).flatten() else {
        return;
    };
    view.clicks.own.set(action != "stop");
    unsafe {
        let _ = match action.as_str() {
            "back" => view.web.GoBack(),
            "forward" => view.web.GoForward(),
            "reload" => view.web.Reload(),
            "stop" => view.web.Stop(),
            _ => Ok(()),
        };
    }
}

/// `side_top`: dónde empieza la web del panel lateral, o nada si está cerrado.
#[tauri::command]
pub fn set_layout(top: f64, right: f64, side_top: Option<f64>) {
    with(|s| {
        if s.side_top.is_some() && side_top.is_none() {
            if let Some(tab) = s.tabs.get_mut(&SIDE) {
                tab.hidden_since = Instant::now();
            }
        }
        if side_top.is_some() {
            if let Some(tab) = s.tabs.get_mut(&SIDE) {
                tab.frozen = false;
            }
        }
        s.top = top;
        s.right = right;
        s.side_top = side_top;
    });
    refresh();
}

#[tauri::command]
pub fn set_shield(on: bool, paused: Vec<String>) {
    ADBLOCK.store(on, Ordering::Relaxed);
    let views = with(|s| {
        s.paused = paused;
        s.tabs.values().filter_map(|t| t.view.clone()).collect::<Vec<_>>()
    });
    for view in views.unwrap_or_default() {
        view.install_script();
        let _ = guard::protect_profile(&view.web);
    }
}

/// Memoria física libre, de 0 a 1.
fn free_memory() -> f64 {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    match unsafe { GlobalMemoryStatusEx(&mut m) } {
        Ok(()) if m.ullTotalPhys > 0 => m.ullAvailPhys as f64 / m.ullTotalPhys as f64,
        _ => 0.2,
    }
}

/// Modo automático: segundos que aguanta una pestaña oculta y cuántas liberar como máximo por
/// pasada. Con poca memoria van de dos en dos, para parar en cuanto se recupere.
fn automatic(free: f64) -> (f64, usize) {
    match free {
        f if f < 0.15 => (60.0, 2),
        f if f < 0.30 => (5.0 * 60.0, usize::MAX),
        _ => (30.0 * 60.0, usize::MAX),
    }
}

/// Congela las pestañas ocultas y libera las inactivas, empezando por la más antigua.
/// `minutes`: 0 no libera ninguna; negativo, según la memoria libre. Devuelve las liberadas.
#[tauri::command]
pub fn sweep(minutes: f64) -> Vec<u32> {
    let (limit, max) = if minutes < 0.0 { automatic(free_memory()) } else { (minutes * 60.0, usize::MAX) };
    let mut hidden = with(|s| {
        s.tabs
            .iter()
            .filter(|(id, _)| Some(**id) != s.active && !(**id == SIDE && s.side_top.is_some()))
            .filter_map(|(id, t)| Some((*id, t.view.clone()?, t.hidden_since.elapsed(), t.frozen, t.private)))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    hidden.sort_by_key(|(_, _, idle, ..)| std::cmp::Reverse(*idle));

    let mut released = Vec::new();
    for (id, view, idle, frozen, private) in hidden {
        // Liberar una pestaña privada borraría su sesión, que no está en ningún otro sitio.
        let expired = !private && limit > 0.0 && idle.as_secs_f64() >= limit;
        if !expired && idle < FREEZE_AFTER {
            continue;
        }
        if view.busy() || guard::is_asking(id) {
            // La cuenta empieza cuando deja de sonar o termina la descarga.
            with(|s| s.tabs.get_mut(&id).map(|t| t.hidden_since = Instant::now()));
        } else if expired && released.len() < max {
            drop_view(id);
            released.push(id);
        } else if !frozen {
            if let Ok(web) = view.web.cast::<ICoreWebView2_3>() {
                let done = TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(())));
                let _ = unsafe { web.TrySuspend(&done) };
            }
            with(|s| s.tabs.get_mut(&id).map(|t| t.frozen = true));
        }
    }
    released
}

/// Devuelve el foco del teclado a la interfaz (barra de direcciones).
#[tauri::command]
pub fn focus_ui() {
    if let Some(ui) = with(|s| s.ui.clone()) {
        unsafe {
            let _ = ui.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }
}

/// Abre el dictado por voz de Windows (Win+H) sobre el campo que tenga el foco.
#[tauri::command]
pub fn dictate() {
    let key = |vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: vk, dwFlags: flags, ..Default::default() },
        },
    };
    let down = KEYBD_EVENT_FLAGS(0);
    let keys = [
        key(VK_LWIN, down),
        key(VK_H, down),
        key(VK_H, KEYEVENTF_KEYUP),
        key(VK_LWIN, KEYEVENTF_KEYUP),
    ];
    unsafe {
        SendInput(&keys, std::mem::size_of::<INPUT>() as i32);
    }
}

#[cfg(test)]
mod tests {
    use super::automatic;

    #[test]
    fn con_menos_memoria_se_libera_antes() {
        assert_eq!(automatic(0.50).0, 1800.0);
        assert_eq!(automatic(0.20).0, 300.0);
        assert_eq!(automatic(0.05), (60.0, 2));
    }
}
