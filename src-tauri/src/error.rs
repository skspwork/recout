//! Typed application error surfaced to the frontend.
//!
//! Every `#[tauri::command]` returns `Result<T, AppError>`. `AppError`
//! serializes to `{ "kind": "...", "message": "..." }` so the UI can branch on
//! `kind` while still showing a human-readable `message`. We never panic across
//! the command boundary and never silently swallow errors (see requirements §4).

use serde::Serialize;

#[derive(Debug, thiserror::Error)]
// Several variants (Audio, Transcribe, Model, ...) are constructed starting in
// Phases 1–3; allow until then so early builds stay warning-free.
#[allow(dead_code)]
pub enum AppError {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    #[error("path resolution error: {0}")]
    Path(String),

    #[error("audio error: {0}")]
    Audio(String),

    #[error("transcription error: {0}")]
    Transcribe(String),

    #[error("model error: {0}")]
    Model(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    #[error("{0}")]
    Other(String),
}

impl AppError {
    /// Stable, machine-readable discriminant for the frontend to switch on.
    pub fn kind(&self) -> &'static str {
        match self {
            AppError::Database(_) => "database",
            AppError::Io(_) => "io",
            AppError::Path(_) => "path",
            AppError::Audio(_) => "audio",
            AppError::Transcribe(_) => "transcribe",
            AppError::Model(_) => "model",
            AppError::NotFound(_) => "notFound",
            AppError::InvalidArgument(_) => "invalidArgument",
            AppError::Other(_) => "other",
        }
    }
}

impl From<anyhow::Error> for AppError {
    fn from(e: anyhow::Error) -> Self {
        AppError::Other(e.to_string())
    }
}

impl From<tauri::Error> for AppError {
    fn from(e: tauri::Error) -> Self {
        AppError::Other(e.to_string())
    }
}

// Serialize as a tagged object so the TS `AppError` type matches.
impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeStruct;
        let mut s = serializer.serialize_struct("AppError", 2)?;
        s.serialize_field("kind", self.kind())?;
        s.serialize_field("message", &self.to_string())?;
        s.end()
    }
}

pub type AppResult<T> = Result<T, AppError>;
