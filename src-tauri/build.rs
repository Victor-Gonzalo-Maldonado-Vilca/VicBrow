fn main() {
    // Declarar los comandos hace que solo la interfaz (capabilities/default.json) pueda usarlos.
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "ui_ready",
            "navigate",
            "activate",
            "release",
            "tab_action",
            "set_layout",
            "set_shield",
            "answer",
            "allow_site",
            "uncover",
            "https_timeout",
            "clear_data",
            "update_lists",
            "sweep",
            "focus_ui",
            "dictate",
        ]),
    ))
    .expect("no se pudo preparar la compilación de Tauri");
}
