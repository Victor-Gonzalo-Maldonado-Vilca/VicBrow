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
            "set_adblock",
            "sweep",
            "focus_ui",
            "dictate",
            "read_page",
            "ai_keys",
            "ai_set_key",
            "ai_request",
            "ai_cancel",
        ]),
    ))
    .expect("no se pudo preparar la compilación de Tauri");
}
