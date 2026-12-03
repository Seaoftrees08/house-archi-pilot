#![cfg_attr(
    all(feature = "tauri-gui-dev", not(debug_assertions)),
    windows_subsystem = "windows"
)]

#[cfg(feature = "tauri-gui-dev")]
fn main() {
    hap_tauri::gui::run();
}

#[cfg(not(feature = "tauri-gui-dev"))]
fn main() {
    use hap_app_api::AppController;
    use hap_tauri::TauriShell;

    let grid = serde_json::from_str(r#"{"kind":"shaku910"}"#)
        .expect("default shaku910 module grid json must be valid");
    let controller = AppController::new_empty("Untitled Project", grid, None);
    let shell = TauriShell::new(controller);
    let vm = shell.command_get_view_model();

    println!(
        "house-archi-pilot core shell v{} ready (project='{}', revision={})",
        env!("CARGO_PKG_VERSION"),
        vm.properties.project_name,
        vm.properties.revision
    );
}
