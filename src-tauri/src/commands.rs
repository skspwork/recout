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
use crate::storage::{
    Db, NewRecording, NewTranscription, Recording, TranscriptionDetail, TranscriptionSummary,
};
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

/// Derive a default title from the transcript text (first line, trimmed),
/// falling back to the recording's name when the transcript is empty (silence).
fn default_title(text: &str, fallback: &str) -> String {
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let t: String = first.trim().chars().take(48).collect();
    if !t.is_empty() {
        t
    } else if !fallback.trim().is_empty() {
        fallback.trim().to_string()
    } else {
        "無題の文字起こし".to_string()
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

// ---- Recordings (the audio library) ---------------------------------------
//
// Recording and transcribing are separate steps: audio is captured or imported
// into the library first, and the user later picks a recording from the list to
// transcribe (zero, one, or several times, with different models).

#[tauri::command]
pub fn list_recordings(db: State<'_, Db>, query: Option<String>) -> AppResult<Vec<Recording>> {
    db.list_recordings(query.as_deref())
}

#[tauri::command]
pub fn get_recording(db: State<'_, Db>, id: String) -> AppResult<Recording> {
    db.get_recording(&id)
}

#[tauri::command]
pub fn rename_recording(db: State<'_, Db>, id: String, name: String) -> AppResult<()> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::InvalidArgument("名前を入力してください".into()));
    }
    db.rename_recording(&id, name)
}

/// Delete a recording and its audio file. Transcriptions made from it are kept
/// (see `Db::delete_recording`).
#[tauri::command]
pub fn delete_recording(db: State<'_, Db>, id: String) -> AppResult<()> {
    let audio_path = db.delete_recording(&id)?;
    let _ = std::fs::remove_file(&audio_path);
    Ok(())
}

/// Import an external audio file (wav/mp3/m4a/flac/ogg) into the library:
/// decode, downmix + resample to canonical 16 kHz mono, and store a copy so the
/// original can move or disappear without breaking us.
#[tauri::command]
pub async fn import_recording(
    app: tauri::AppHandle,
    src_path: String,
    name: Option<String>,
) -> AppResult<Recording> {
    let id = uuid::Uuid::new_v4().to_string();
    let dest = recordings_dir(&app)?.join(format!("{id}.wav"));

    let name = name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .or_else(|| {
            std::path::Path::new(&src_path)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "インポート音声".to_string());

    let dest_bg = dest.clone();
    let duration_ms = tauri::async_runtime::spawn_blocking(move || -> AppResult<i64> {
        let (samples, duration_ms) =
            transcribe::load_audio_16k_mono(std::path::Path::new(&src_path))?;
        transcribe::write_wav_16k_mono(&dest_bg, &samples)?;
        Ok(duration_ms)
    })
    .await
    .map_err(|e| AppError::Other(format!("task join: {e}")))??;

    save_recording(&app, id, name, dest, duration_ms, "import")
}

/// Read a recording's audio bytes (returned as an ArrayBuffer, not JSON) so the
/// frontend can play it via a Blob URL.
#[tauri::command]
pub fn read_recording_audio(db: State<'_, Db>, id: String) -> AppResult<tauri::ipc::Response> {
    let rec = db.get_recording(&id)?;
    let bytes = std::fs::read(&rec.audio_path)
        .map_err(|e| AppError::NotFound(format!("audio file: {e}")))?;
    Ok(tauri::ipc::Response::new(bytes))
}

/// Insert a finished audio file into the library and return the new row.
fn save_recording(
    app: &tauri::AppHandle,
    id: String,
    name: String,
    path: PathBuf,
    duration_ms: i64,
    source: &str,
) -> AppResult<Recording> {
    let size_bytes = std::fs::metadata(&path).map(|m| m.len() as i64).unwrap_or(0);
    let db = app.state::<Db>();
    db.insert_recording(&NewRecording {
        id: id.clone(),
        name,
        audio_path: path.display().to_string(),
        duration_ms,
        size_bytes,
        source: source.to_string(),
        created_at: now_ms(),
    })?;
    db.get_recording(&id)
}

// ---- Transcription + history (Phase 2) ------------------------------------

/// Transcribe a recording from the library: run whisper on a blocking thread,
/// persist the transcript linked back to the recording, and return the detail.
/// Progress arrives via the `transcribe://progress` event. The recording itself
/// is untouched, so it can be transcribed again with another model.
#[tauri::command]
pub async fn transcribe_recording(
    app: tauri::AppHandle,
    recording_id: String,
    opts: TranscribeOptions,
) -> AppResult<TranscriptionDetail> {
    let rec = app.state::<Db>().get_recording(&recording_id)?;

    let app_bg = app.clone();
    let id = uuid::Uuid::new_v4().to_string();
    let model_name = opts.model_name.clone();
    let audio_path = rec.audio_path.clone();

    // Resolve (and require) the installed model before doing any work.
    let model_path = models::installed_model_path(&app, &opts.model_name)?;

    // Heavy work (decode, inference) off the UI thread (§14.8).
    let result = tauri::async_runtime::spawn_blocking(move || -> AppResult<_> {
        let (samples, _) = transcribe::load_audio_16k_mono(std::path::Path::new(&audio_path))?;
        transcribe::transcribe_samples(&model_path, &samples, &opts, move |p| {
            let _ = app_bg.emit("transcribe://progress", TranscribeProgress { progress: p });
        })
    })
    .await
    .map_err(|e| AppError::Other(format!("task join: {e}")))??;

    let ts = now_ms();
    let record = NewTranscription {
        id: id.clone(),
        title: default_title(&result.text, &rec.name),
        text: result.text,
        language: result.language,
        model: model_name,
        audio_path: rec.audio_path,
        duration_ms: result.duration_ms,
        created_at: ts,
        updated_at: ts,
        recording_id: Some(recording_id),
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

/// Delete a transcript. The recording it came from is left alone — it lives in
/// the recordings list and is deleted from there.
#[tauri::command]
pub fn delete_transcription(db: State<'_, Db>, id: String) -> AppResult<()> {
    db.delete_transcription(&id)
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

/// Read the audio a transcription was made from, as raw bytes (an efficient
/// ArrayBuffer, not JSON) for playback via a Blob URL. Errors with `NotFound` if
/// the recording has since been deleted — the caller hides the player.
#[tauri::command]
pub fn read_transcription_audio(db: State<'_, Db>, id: String) -> AppResult<tauri::ipc::Response> {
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

/// Stop recording, finalize the 16 kHz mono WAV, and save it to the recordings
/// library. Nothing is transcribed here: the user picks the recording from the
/// list when (and if) they want a transcript. `name` is supplied by the
/// frontend, which knows the user's locale for the default timestamp label.
#[tauri::command]
pub fn stop_recording(
    app: tauri::AppHandle,
    state: State<'_, audio::RecorderState>,
    name: Option<String>,
) -> AppResult<Recording> {
    let result = audio::stop(&state)?;
    let name = name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "録音".to_string());
    let id = uuid::Uuid::new_v4().to_string();
    let path = PathBuf::from(&result.audio_path);
    save_recording(&app, id, name, path, result.duration_ms, "mic")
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
