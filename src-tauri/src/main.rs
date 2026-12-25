// Evita que se abra una consola junto a la aplicación en la versión final.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("VicBrow usa WebView2 directamente y por ahora solo compila en Windows.");

mod adblock;
mod ai;
mod browser;

use tauri::{Manager, WindowEvent};

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let window = app
                .get_webview_window("main")
                .ok_or("falta la ventana principal")?;
            browser::init(&window)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } = event {
                browser::window_changed(window.is_minimized().unwrap_or(false));
            }
        })
        .invoke_handler(tauri::generate_handler![
            browser::ui_ready,
            browser::navigate,
            browser::activate,
            browser::release,
            browser::tab_action,
            browser::set_layout,
            browser::set_adblock,
            browser::sweep,
            browser::focus_ui,
            browser::dictate,
            browser::read_page,
            ai::ai_keys,
            ai::ai_set_key,
            ai::ai_request,
            ai::ai_cancel,
        ])
        .run(tauri::generate_context!())
        .expect("no se pudo iniciar VicBrow");
}
