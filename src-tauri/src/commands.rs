//! Tauri command layer — thin orchestration exposed to the frontend.
//!
//! Every command returns `Result<T, AppError>` and delegates real work to the
//! module layers (storage, audio, transcribe, models). Progress for long
//! operations is emitted via events, not return values (see spec §7.5).

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{Emitter, Manager, State};

use crate::audio;
use crate::error::{AppError, AppResult};
use crate::models::{self, ModelInfo};
use crate::storage::{Db, NewTranscription, TranscriptionDetail, TranscriptionSummary};
use crate::transcribe::{self, TranscribeOptions};

/// Payload for the `transcribe://progress` event (0-100).
#[derive(Clone, Serialize)]
struct TranscribeProgress {
    progress: i32,
}

/// Current unix time in milliseconds.
fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// `app_data_dir/recordings`, created if missing.
fn recordings_dir(app: &tauri::AppHandle) -> AppResult<PathBuf> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::Path(e.to_string()))?
        .join("recordings");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Derive a default title from the transcript text (first line, trimmed).
fn default_title(text: &str) -> String {
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let t: String = first.trim().chars().take(48).collect();
    if t.is_empty() {
        "無題の文字起こし".to_string()
    } else {
        t
    }
}

/// Backend health + resolved paths. Used by the Phase 0 shell to confirm the
/// React <-> Rust bridge and that the database initialized on startup.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    app_version: String,
    data_dir: String,
    db_path: String,
    db_initialized: bool,
}

#[tauri::command]
pub fn get_app_info(app: tauri::AppHandle, db: State<'_, Db>) -> AppResult<AppInfo> {
    let data_dir = app
        .path()
        .app_data_dir()
        .map(|p| p.display().to_string())
        .unwrap_or_default();

    Ok(AppInfo {
        app_version: app.package_info().version.to_string(),
        data_dir,
        db_path: db.path().display().to_string(),
        db_initialized: true,
    })
}

// ---- Model management (Phase 1) -------------------------------------------

#[tauri::command]
pub fn list_models(app: tauri::AppHandle) -> AppResult<Vec<ModelInfo>> {
    models::list(&app)
}

/// Kicks off a streaming download. Progress arrives via the
/// `model-download://progress` event; this resolves when the download
/// completes (or errors).
#[tauri::command]
pub async fn download_model(app: tauri::AppHandle, name: String) -> AppResult<()> {
    models::download(app, name).await
}

#[tauri::command]
pub fn delete_model(app: tauri::AppHandle, name: String) -> AppResult<()> {
    models::delete(&app, &name)
}

// ---- Transcription + history (Phase 2) ------------------------------------

/// Transcribe a WAV file: load + resample to 16 kHz mono, store a canonical
/// copy, run whisper (on a blocking thread), persist, and return the detail.
/// Progress arrives via the `transcribe://progress` event.
#[tauri::command]
pub async fn transcribe_file(
    app: tauri::AppHandle,
    audio_path: String,
    opts: TranscribeOptions,
) -> AppResult<TranscriptionDetail> {
    let app_bg = app.clone();
    let rec_dir = recordings_dir(&app)?;
    let id = uuid::Uuid::new_v4().to_string();
    let model_name = opts.model_name.clone();

    // If the source already lives in our recordings dir (i.e. it came from the
    // recorder, already 16 kHz mono), transcribe it in place — don't duplicate.
    let already_ours = std::path::Path::new(&audio_path).parent() == Some(rec_dir.as_path());
    let dest = rec_dir.join(format!("{id}.wav"));
    let dest_str = if already_ours {
        audio_path.clone()
    } else {
        dest.display().to_string()
    };

    // Resolve (and require) the installed model before doing any work.
    let model_path = models::installed_model_path(&app, &opts.model_name)?;

    // Heavy work (decode, resample, inference, encode) off the UI thread (§14.8).
    let dest_for_bg = dest.clone();
    let (result, _duration) = tauri::async_runtime::spawn_blocking(move || -> AppResult<_> {
        let src = std::path::Path::new(&audio_path);
        let (samples, duration_ms) = transcribe::load_wav_16k_mono(src)?;
        // Store a canonical 16 kHz mono copy unless we're already using one.
        if !already_ours {
            transcribe::write_wav_16k_mono(&dest_for_bg, &samples)?;
        }
        let result = transcribe::transcribe_samples(&model_path, &samples, &opts, move |p| {
            let _ = app_bg.emit("transcribe://progress", TranscribeProgress { progress: p });
        })?;
        Ok((result, duration_ms))
    })
    .await
    .map_err(|e| AppError::Other(format!("task join: {e}")))??;

    let ts = now_ms();
    let record = NewTranscription {
        id: id.clone(),
        title: default_title(&result.text),
        text: result.text,
        language: result.language,
        model: model_name,
        audio_path: dest_str,
        duration_ms: result.duration_ms,
        created_at: ts,
        updated_at: ts,
        segments: result.segments,
    };

    let db = app.state::<Db>();
    db.insert_transcription(&record)?;
    db.get_transcription(&id)
}

#[tauri::command]
pub fn list_transcriptions(
    db: State<'_, Db>,
    query: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> AppResult<Vec<TranscriptionSummary>> {
    db.list_transcriptions(query.as_deref(), limit.unwrap_or(100), offset.unwrap_or(0))
}

#[tauri::command]
pub fn get_transcription(db: State<'_, Db>, id: String) -> AppResult<TranscriptionDetail> {
    db.get_transcription(&id)
}

#[tauri::command]
pub fn update_title(db: State<'_, Db>, id: String, title: String) -> AppResult<()> {
    db.update_title(&id, &title, now_ms())
}

#[tauri::command]
pub fn delete_transcription(db: State<'_, Db>, id: String) -> AppResult<()> {
    let audio_path = db.delete_transcription(&id)?;
    // Best-effort removal of the audio file (spec §6: physical delete).
    let _ = std::fs::remove_file(&audio_path);
    Ok(())
}

/// Export a transcription to `dest_path` in the given format ("txt"|"srt"|"md")
/// and return the written path. The frontend picks `dest_path` via a save
/// dialog (and gets a suggested name from `suggested_export_name`).
#[tauri::command]
pub fn export_transcription(
    db: State<'_, Db>,
    id: String,
    format: String,
    dest_path: String,
) -> AppResult<String> {
    let detail = db.get_transcription(&id)?;
    let content = crate::export::format(&detail, &format).map_err(AppError::InvalidArgument)?;
    std::fs::write(&dest_path, content)?;
    Ok(dest_path)
}

/// Suggested file name for an export (e.g. "My note.srt"), used as the save
/// dialog's default.
#[tauri::command]
pub fn suggested_export_name(db: State<'_, Db>, id: String, format: String) -> AppResult<String> {
    let detail = db.get_transcription(&id)?;
    Ok(crate::export::suggested_filename(&detail, &format))
}

/// Read a transcription's audio file as raw bytes (returned as an efficient
/// ArrayBuffer, not JSON) so the frontend can play it via a Blob URL.
#[tauri::command]
pub fn read_recording(db: State<'_, Db>, id: String) -> AppResult<tauri::ipc::Response> {
    let detail = db.get_transcription(&id)?;
    let bytes = std::fs::read(&detail.audio_path)
        .map_err(|e| AppError::NotFound(format!("audio file: {e}")))?;
    Ok(tauri::ipc::Response::new(bytes))
}

// ---- Recording (Phase 3) --------------------------------------------------

#[tauri::command]
pub fn list_input_devices() -> AppResult<Vec<audio::DeviceInfo>> {
    audio::list_input_devices()
}

#[tauri::command]
pub fn start_recording(
    app: tauri::AppHandle,
    state: State<'_, audio::RecorderState>,
    device_id: Option<String>,
) -> AppResult<()> {
    audio::start(&app, &state, device_id)
}

#[tauri::command]
pub fn pause_recording(state: State<'_, audio::RecorderState>) -> AppResult<()> {
    audio::pause(&state)
}

#[tauri::command]
pub fn resume_recording(state: State<'_, audio::RecorderState>) -> AppResult<()> {
    audio::resume(&state)
}

/// Stop recording and return the finalized 16 kHz mono WAV path + duration.
/// The frontend then calls `transcribe_file` on it (record → transcribe → save).
#[tauri::command]
pub fn stop_recording(state: State<'_, audio::RecorderState>) -> AppResult<audio::RecordingResult> {
    audio::stop(&state)
}

// ---- Settings (Phase 5) ---------------------------------------------------

#[tauri::command]
pub fn get_settings(db: State<'_, Db>) -> AppResult<crate::settings::Settings> {
    crate::settings::get(&db)
}

#[tauri::command]
pub fn update_settings(
    db: State<'_, Db>,
    settings: crate::settings::Settings,
) -> AppResult<crate::settings::Settings> {
    crate::settings::set(&db, &settings)
}
