fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_TAURI_GUI");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_TAURI_GUI_DEV");
    println!("cargo:rerun-if-changed=tauri.conf.json");
    println!("cargo:rerun-if-changed=capabilities/default.json");
    if std::env::var_os("CARGO_FEATURE_TAURI_GUI_DEV").is_some()
        || std::env::var_os("CARGO_FEATURE_TAURI_GUI").is_some()
    {
        tauri_build::build();
    }
}
