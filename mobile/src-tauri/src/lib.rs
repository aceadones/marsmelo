//! Marsmelo Remote: a thin Tauri shell around the shared phone web UI
//! (crates/mm-relay/web). All logic and end-to-end encryption live in that UI.

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    builder
        .run(tauri::generate_context!())
        .expect("error while running Marsmelo Remote");
}
