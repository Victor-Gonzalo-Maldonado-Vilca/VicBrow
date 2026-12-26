// Evita que se abra una consola junto a la aplicación en la versión final.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("VicBrow usa WebView2 directamente y por ahora solo compila en Windows.");

mod adblock;
mod browser;
mod lists;
mod popups;
mod privacy;

use tauri::{Manager, WindowEvent};

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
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
            browser::set_shield,
            browser::guard::answer,
            browser::guard::allow_site,
            browser::guard::uncover,
            browser::guard::https_timeout,
            browser::guard::clear_data,
            browser::guard::update_lists,
            browser::sweep,
            browser::focus_ui,
            browser::dictate,
        ])
        .run(tauri::generate_context!())
        .expect("no se pudo iniciar VicBrow");
}
