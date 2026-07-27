//! App setup: logging, plugins, database initialization, command registration.

mod audio;
mod commands;
mod error;
mod export;
mod models;
mod settings;
mod storage;
mod transcribe;

use tauri::Manager;

use audio::RecorderState;
use storage::Db;

/// Shared entrypoint used by both the desktop binary (main.rs) and, later,
/// the mobile entrypoint. `#[tauri::mobile_entry_point]` is required for mobile
/// but is a harmless no-op on desktop.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    init_tracing();

    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init());

    // The updater/process plugins are desktop-only.
    #[cfg(desktop)]
    {
        builder = builder
            .plugin(tauri_plugin_updater::Builder::new().build())
            .plugin(tauri_plugin_process::init());
    }

    builder
        .setup(|app| {
            // Resolve the per-user app data directory and open/migrate the DB
            // there. Failing this is fatal — the app can't function without it.
            let data_dir = app
                .path()
                .app_data_dir()
                .map_err(|e| format!("could not resolve app_data_dir: {e}"))?;
            std::fs::create_dir_all(&data_dir)?;

            let db_path = data_dir.join("whisper-notes.sqlite");
            let db = Db::open(&db_path)
                .map_err(|e| format!("failed to open database at {db_path:?}: {e}"))?;
            tracing::info!(?db_path, "database ready");
            app.manage(db);
            app.manage(RecorderState::default());

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_info,
            commands::list_models,
            commands::download_model,
            commands::delete_model,
            commands::list_recordings,
            commands::get_recording,
            commands::rename_recording,
            commands::delete_recording,
            commands::import_recording,
            commands::read_recording_audio,
            commands::transcribe_recording,
            commands::list_transcriptions,
            commands::get_transcription,
            commands::update_title,
            commands::delete_transcription,
            commands::export_transcription,
            commands::suggested_export_name,
            commands::read_transcription_audio,
            commands::list_input_devices,
            commands::start_recording,
            commands::pause_recording,
            commands::resume_recording,
            commands::stop_recording,
            commands::get_settings,
            commands::update_settings,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

fn init_tracing() {
    use tracing_subscriber::{fmt, EnvFilter};

    // Respect RUST_LOG if set, else a sensible default. `try_init` avoids a
    // panic if something already installed a global subscriber (e.g. tests).
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,whisper_notes_lib=debug"));
    let _ = fmt().with_env_filter(filter).try_init();
}
