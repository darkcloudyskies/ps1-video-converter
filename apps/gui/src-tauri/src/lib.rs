pub mod commands;
pub mod sector_map;
pub mod state;

use state::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::new())
        .invoke_handler(tauri::generate_handler![
            commands::check_environment,
            commands::open_disc,
            commands::get_frame_metrics,
            commands::render_frame_rgba,
            commands::render_audio_preview_wav,
            commands::start_export,
            commands::start_audio_extract,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
