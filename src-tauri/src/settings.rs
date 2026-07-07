//! App settings (Phase 5), persisted as a JSON blob in the `settings` table.
//! Never stored in browser/localStorage — persistence goes through the backend
//! (spec §8). Unknown/missing fields fall back to defaults so older DBs upgrade
//! cleanly.

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::storage::Db;

const KEY: &str = "app";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Preferred model name for new transcriptions (None = pick first installed).
    pub default_model: Option<String>,
    /// Default language code, or "auto".
    pub default_language: String,
    /// Default worker threads (None = whisper.cpp default).
    pub threads: Option<i32>,
    /// Whether to check for updates on startup.
    pub auto_update: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_model: None,
            default_language: "auto".to_string(),
            threads: None,
            auto_update: true,
        }
    }
}

pub fn get(db: &Db) -> AppResult<Settings> {
    match db.get_setting(KEY)? {
        // Tolerate malformed JSON by falling back to defaults rather than erroring.
        Some(json) => Ok(serde_json::from_str(&json).unwrap_or_default()),
        None => Ok(Settings::default()),
    }
}

pub fn set(db: &Db, s: &Settings) -> AppResult<Settings> {
    let json = serde_json::to_string(s).map_err(|e| AppError::Other(e.to_string()))?;
    db.set_setting(KEY, &json)?;
    Ok(s.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_sensible() {
        let d = Settings::default();
        assert_eq!(d.default_language, "auto");
        assert!(d.auto_update);
        assert!(d.default_model.is_none());
    }

    #[test]
    fn missing_fields_deserialize_to_defaults() {
        // Simulates an older/partial settings blob.
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s.default_language, "auto");
        assert!(s.auto_update);
    }
}
