//! Protecciones que necesitan preguntar o avisar: HTTPS primero, sitios peligrosos, descargas,
//! permisos y limpieza de datos. La decisión siempre se toma en la interfaz, nunca en la página.

use std::path::PathBuf;

use super::*;
use crate::{lists, privacy};

/// Extensiones que ejecutan código al abrirse.
const DANGEROUS: &[&str] = &[
    "exe", "msi", "msix", "msixbundle", "appx", "appxbundle", "appinstaller", "bat", "cmd", "com", "pif", "scr", "cpl",
    "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "reg", "lnk", "url", "jar", "dll", "sys", "inf",
    "msc", "chm", "iso", "img", "vhd", "vhdx",
];
/// Una descarga cuenta como pedida si el usuario navegó hacia ella hace poco.
const REQUESTED: Duration = Duration::from_secs(10);

/// Decisión pendiente del usuario. Mientras tanto WebView2 espera.
pub enum Ask {
    Permission(ICoreWebView2PermissionRequestedEventArgs, ICoreWebView2Deferral),
    Download(ICoreWebView2DownloadStartingEventArgs, ICoreWebView2Deferral),
}

impl Ask {
    fn finish(self, allow: bool) {
        unsafe {
            let deferral = match self {
                Ask::Permission(args, deferral) => {
                    let _ = args.SetState(if allow {
                        COREWEBVIEW2_PERMISSION_STATE_ALLOW
                    } else {
                        COREWEBVIEW2_PERMISSION_STATE_DENY
                    });
                    deferral
                }
                Ask::Download(args, deferral) => {
                    let _ = args.SetCancel(!allow);
                    deferral
                }
            };
            let _ = deferral.Complete();
        }
    }
}

fn ask(app: &AppHandle, id: u32, ask: Ask, mut payload: Value) {
    let key = with(|s| {
        s.next_ask += 1;
        s.asks.insert(s.next_ask, (id, ask));
        s.next_ask
    });
    payload["ask"] = json!(key);
    payload["id"] = json!(id);
    emit(app, "ask", payload);
}

/// Al cerrar una pestaña, lo que tuviera pendiente se deniega.
pub(super) fn deny_pending(id: u32) {
    let pending = with(|s| {
        let keys: Vec<u32> = s.asks.iter().filter(|(_, (tab, _))| *tab == id).map(|(k, _)| *k).collect();
        keys.into_iter().filter_map(|k| s.asks.remove(&k)).collect::<Vec<_>>()
    });
    for (_, ask) in pending.unwrap_or_default() {
        ask.finish(false);
    }
}

pub(super) fn is_asking(id: u32) -> bool {
    with(|s| s.asks.values().any(|(tab, _)| *tab == id)) == Some(true)
}

#[tauri::command]
pub fn answer(ask: u32, allow: bool) {
    if let Some((_, ask)) = with(|s| s.asks.remove(&ask)).flatten() {
        ask.finish(allow);
    }
}

// ---------------------------------------------------------------- navegación

fn host(url: &str) -> String {
    crate::adblock::split(url).map(|(h, _)| h).unwrap_or_default()
}

fn is_allowed(kind: &str, url: &str) -> bool {
    with(|s| s.allowed.contains(&format!("{kind} {}", host(url)))) == Some(true)
}

pub(super) fn is_dangerous(url: &str) -> bool {
    lists::is_dangerous(url) && !is_allowed("danger", url)
}

/// Tapa la página con el aviso de la interfaz.
fn warn(app: &AppHandle, id: u32, kind: &str, url: &str) {
    with(|s| s.tabs.get_mut(&id).map(|t| t.covered = true));
    refresh();
    emit(app, "warning", json!({ "id": id, "kind": kind, "url": url }));
}

/// Revisa la navegación principal que va a empezar. `true`: se cancela, porque se ha avisado o
/// porque se ha cambiado por otra mejor.
pub(super) fn check_navigation(
    app: &AppHandle,
    id: u32,
    web: &ICoreWebView2,
    args: &ICoreWebView2NavigationStartingEventArgs,
    url: &str,
    own: bool,
    clicks: &Clicks,
) -> bool {
    if is_dangerous(url) {
        warn(app, id, "danger", url);
        return true;
    }
    // Cambiar un formulario enviado perdería sus datos.
    let form = unsafe { args.RequestHeaders() }
        .is_ok_and(|h| flag(|b| unsafe { h.Contains(w!("Content-Type"), b) }));
    if form {
        return false;
    }
    let mut better = None;
    if !own && shield_on(url) {
        // Si el sitio insiste en añadirlos otra vez, se le deja.
        better = privacy::clean(url).filter(|u| *u != *clicks.cleaned.borrow());
        if let Some(u) = &better {
            clicks.cleaned.replace(u.clone());
        }
    }
    let target = better.clone().unwrap_or_else(|| url.to_string());
    if let Some(secure) = privacy::https(&target).filter(|_| !is_allowed("http", url)) {
        let pending = clicks.upgrade.take();
        if pending.is_some_and(|p| host(&p) == host(url)) {
            // La versión segura devuelve a la que no lo es.
            warn(app, id, "http", &target);
            return true;
        }
        clicks.upgrade.replace(Some(target.clone()));
        emit(app, "upgrading", json!({ "id": id, "url": target }));
        better = Some(secure);
    }
    let Some(better) = better else { return false };
    clicks.own.set(true);
    clicks.replaced.set(true);
    unsafe { web.Navigate(&HSTRING::from(better)) }.is_ok()
}

/// Termina una navegación. `true` si no hay que contárselo a la interfaz.
pub(super) fn navigation_completed(
    app: &AppHandle,
    id: u32,
    args: &ICoreWebView2NavigationCompletedEventArgs,
    clicks: &Clicks,
) -> bool {
    let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
    let _ = unsafe { args.WebErrorStatus(&mut status) };
    if status == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
        return clicks.replaced.take();
    }
    let mut code = 0;
    if let Ok(args) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
        let _ = unsafe { args.HttpStatusCode(&mut code) };
    }
    if let Some(url) = clicks.upgrade.take() {
        if code == 0 && !flag(|b| unsafe { args.IsSuccess(b) }) {
            warn(app, id, "http", &url);
        }
    }
    false
}

/// El servidor no contesta por HTTPS: no se espera al límite del motor, que pasa de 20 segundos.
#[tauri::command]
pub fn https_timeout(id: u32, url: String) {
    let Some((app, view)) = with(|s| Some((s.app.clone(), s.tabs.get(&id)?.view.clone()?))).flatten() else {
        return;
    };
    if view.clicks.upgrade.borrow().as_ref() != Some(&url) {
        return;
    }
    view.clicks.upgrade.take();
    let _ = unsafe { view.web.Stop() };
    warn(&app, id, "http", &url);
}

/// El usuario acepta el riesgo, hasta que se cierre VicBrow.
#[tauri::command]
pub fn allow_site(kind: String, url: String) {
    with(|s| s.allowed.insert(format!("{kind} {}", host(&url))));
}

/// Vuelve a mostrar la página que había. `false` si no había ninguna.
#[tauri::command]
pub fn uncover(id: u32) -> bool {
    let view = with(|s| {
        let tab = s.tabs.get_mut(&id)?;
        tab.covered = false;
        tab.view.clone()
    });
    refresh();
    view.flatten().is_some_and(|v| {
        let page = text(|p| unsafe { v.web.Source(p) });
        !page.is_empty() && page != "about:blank"
    })
}

// ---------------------------------------------------------------- descargas

pub(super) fn on_download(
    app: &AppHandle,
    id: u32,
    web: &ICoreWebView2,
    args: ICoreWebView2DownloadStartingEventArgs,
    clicks: &Clicks,
) -> Res {
    let path = text(|p| unsafe { args.ResultFilePath(p) });
    let name = path.rsplit(['\\', '/']).next().unwrap_or_default().to_string();
    let extension = name.rsplit_once('.').map_or("", |(_, e)| e).trim_end_matches([' ', '.']).to_ascii_lowercase();
    let page = text(|p| unsafe { web.Source(p) });
    let info = json!({ "kind": "download", "name": name, "url": page });
    if DANGEROUS.contains(&extension.as_str()) {
        let deferral = unsafe { args.GetDeferral()? };
        let mut info = info;
        info["dangerous"] = json!(true);
        ask(app, id, Ask::Download(args, deferral), info);
        return Ok(());
    }
    let requested = clicks.requested.get().is_some_and(|t| t.elapsed() < REQUESTED);
    if requested || page.is_empty() || page == "about:blank" {
        return Ok(());
    }
    // ¿Ha tocado el usuario esta página alguna vez? Si no, la descarga ha empezado sola.
    let deferral = unsafe { args.GetDeferral()? };
    let pending = Cell::new(Some((args, deferral)));
    let app = app.clone();
    let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |_, result| {
        if let Some((args, deferral)) = pending.take() {
            let touched = serde_json::from_str::<Value>(&result).is_ok_and(|v| v["result"]["value"] == true);
            if touched {
                unsafe { deferral.Complete()? };
            } else {
                ask(&app, id, Ask::Download(args, deferral), info.clone());
            }
        }
        Ok(())
    }));
    // Con `ExecuteScript` la respuesta sería siempre que sí: el motor lo cuenta como un clic.
    let query = w!(r#"{"expression":"navigator.userActivation.hasBeenActive","returnByValue":true}"#);
    unsafe { web.CallDevToolsProtocolMethod(w!("Runtime.evaluate"), query, &done) }
}

// ---------------------------------------------------------------- permisos

pub(super) fn on_permission(app: &AppHandle, id: u32, args: ICoreWebView2PermissionRequestedEventArgs) -> Res {
    let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
    unsafe { args.PermissionKind(&mut kind)? };
    // El motor no guarda nada: lo que se recuerda lo decide la interfaz, y solo en HTTPS.
    if let Ok(args) = args.cast::<ICoreWebView2PermissionRequestedEventArgs3>() {
        unsafe { args.SetSavesInProfile(false)? };
    }
    let name = match kind {
        COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY => return Ok(()),
        COREWEBVIEW2_PERMISSION_KIND_CAMERA => "camera",
        COREWEBVIEW2_PERMISSION_KIND_MICROPHONE => "microphone",
        COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION => "geolocation",
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS => "notifications",
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ => "clipboard",
        COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS => "sensors",
        COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS => "downloads",
        COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE => "files",
        COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS => "fonts",
        COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT => "windows",
        COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES => "midi",
        _ => return unsafe { args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY) },
    };
    // Las webs que piden enviar notificaciones nada más entrar no merecen ni la pregunta.
    if name == "notifications" && !flag(|b| unsafe { args.IsUserInitiated(b) }) {
        return unsafe { args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY) };
    }
    let url = text(|p| unsafe { args.Uri(p) });
    let deferral = unsafe { args.GetDeferral()? };
    ask(app, id, Ask::Permission(args, deferral), json!({ "kind": name, "url": url }));
    Ok(())
}

/// Olvida los permisos que el motor guardó por su cuenta en versiones anteriores.
fn forget_permissions(profile: &ICoreWebView2Profile) -> Res {
    let profile: ICoreWebView2Profile4 = profile.cast()?;
    let p = profile.clone();
    let done = GetNonDefaultPermissionSettingsCompletedHandler::create(Box::new(move |_, list| {
        let Some(list) = list else { return Ok(()) };
        let mut count = 0;
        unsafe { list.Count(&mut count)? };
        for i in 0..count {
            unsafe {
                let item = list.GetValueAtIndex(i)?;
                let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                item.PermissionKind(&mut kind)?;
                let origin = text(|t| item.PermissionOrigin(t));
                let done = SetPermissionStateCompletedHandler::create(Box::new(|_| Ok(())));
                p.SetPermissionState(kind, &HSTRING::from(origin), COREWEBVIEW2_PERMISSION_STATE_DEFAULT, &done)?;
            }
        }
        Ok(())
    }));
    unsafe { profile.GetNonDefaultPermissionSettings(&done) }
}

// ---------------------------------------------------------------- perfil y datos

/// Prevención de seguimiento del motor: la estricta bloquea las cookies de rastreadores de terceros.
pub(super) fn protect_profile(web: &ICoreWebView2) -> Res {
    unsafe {
        let profile = web.cast::<ICoreWebView2_13>()?.Profile()?;
        profile.cast::<ICoreWebView2Profile3>()?.SetPreferredTrackingPreventionLevel(
            if ADBLOCK.load(Ordering::Relaxed) {
                COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_STRICT
            } else {
                COREWEBVIEW2_TRACKING_PREVENTION_LEVEL_BALANCED
            },
        )?;
        static ONCE: AtomicBool = AtomicBool::new(false);
        if !ONCE.swap(true, Ordering::Relaxed) {
            forget_permissions(&profile)?;
        }
    }
    Ok(())
}

/// Borra datos de navegación. No toca contraseñas ni autorrelleno.
#[tauri::command]
pub fn clear_data(cache: bool, history: bool, cookies: bool) -> std::result::Result<(), String> {
    let (app, ui) = with(|s| (s.app.clone(), s.ui.clone())).ok_or("El navegador aún está arrancando")?;
    let mut kinds = 0;
    if cache {
        kinds |= COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE.0 | COREWEBVIEW2_BROWSING_DATA_KINDS_CACHE_STORAGE.0;
    }
    if history {
        kinds |= COREWEBVIEW2_BROWSING_DATA_KINDS_BROWSING_HISTORY.0 | COREWEBVIEW2_BROWSING_DATA_KINDS_DOWNLOAD_HISTORY.0;
    }
    if cookies {
        // Incluye el almacenamiento de la propia interfaz, que vuelve a guardar sus ajustes al terminar.
        kinds |= COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_SITE.0;
    }
    let done = ClearBrowsingDataCompletedHandler::create(Box::new(move |result| {
        emit(&app, "data-cleared", json!({ "ok": result.is_ok() }));
        Ok(())
    }));
    unsafe {
        ui.CoreWebView2()
            .and_then(|w| w.cast::<ICoreWebView2_13>()?.Profile()?.cast::<ICoreWebView2Profile2>())
            .and_then(|p| p.ClearBrowsingData(COREWEBVIEW2_BROWSING_DATA_KINDS(kinds), &done))
    }
    .map_err(|e| e.message())
}

// ---------------------------------------------------------------- listas

fn lists_dir(app: &AppHandle) -> Option<PathBuf> {
    Some(app.path().app_local_data_dir().ok()?.join("listas"))
}

/// Lee las listas guardadas en otro hilo, para no retrasar el arranque.
pub(super) fn load_lists(app: AppHandle) {
    std::thread::spawn(move || {
        if let Some(dir) = lists_dir(&app) {
            emit(&app, "lists", lists::load(&dir));
        }
    });
}

#[tauri::command]
pub async fn update_lists(app: AppHandle) -> std::result::Result<Value, String> {
    lists::update(lists_dir(&app).ok_or("No se encuentra la carpeta de datos")?).await
}
