//! Whisper model catalog, download, and management (Phase 1).
//!
//! Models are ggml files hosted on Hugging Face. They are large (75 MB–3 GB)
//! so we never bundle them (spec §14.3); the user downloads on demand into
//! `app_data_dir/models/`. Download progress is streamed to the frontend via
//! the `model-download://progress` event, never the return value (spec §7.5).

use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use serde::Serialize;
use tauri::{Emitter, Manager};
use tokio::io::AsyncWriteExt;

use crate::error::{AppError, AppResult};

/// A downloadable model as advertised to the UI.
struct CatalogEntry {
    /// Stable id, also the on-disk filename stem (e.g. "ggml-base").
    name: &'static str,
    /// Human label for the UI.
    label: &'static str,
    url: &'static str,
    /// Approximate size for display + a sanity check. The authoritative size
    /// used for verification is the server's Content-Length.
    approx_bytes: u64,
    description: &'static str,
    quantized: bool,
}

// Curated subset of ggerganov/whisper.cpp ggml models. `resolve/main` returns
// the raw file. Sizes are approximate (for display); exact verification uses
// Content-Length at download time.
const CATALOG: &[CatalogEntry] = &[
    CatalogEntry {
        name: "ggml-tiny",
        label: "Tiny (multilingual)",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.bin",
        approx_bytes: 77_691_713,
        description: "最速・最小。精度は低め。動作確認や短い音声向け。",
        quantized: false,
    },
    CatalogEntry {
        name: "ggml-base",
        label: "Base (multilingual)",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin",
        approx_bytes: 147_951_465,
        description: "軽量でバランス型。日常用途の既定候補。",
        quantized: false,
    },
    CatalogEntry {
        name: "ggml-small",
        label: "Small (multilingual)",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin",
        approx_bytes: 487_601_967,
        description: "精度と速度のバランス良好。",
        quantized: false,
    },
    CatalogEntry {
        name: "ggml-medium",
        label: "Medium (multilingual)",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-medium.bin",
        approx_bytes: 1_533_763_059,
        description: "高精度。CPUではやや遅い。",
        quantized: false,
    },
    CatalogEntry {
        name: "ggml-large-v3",
        label: "Large v3 (multilingual)",
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3.bin",
        approx_bytes: 3_095_033_483,
        description: "最高精度。大容量・要マシンパワー。",
        quantized: false,
    },
    CatalogEntry {
        name: "ggml-large-v3-turbo-q5_0",
        label: "Large v3 Turbo (q5_0, quantized)",
        url:
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
        approx_bytes: 574_041_195,
        description: "量子化された高速大型モデル。高精度かつ軽量。",
        quantized: true,
    },
];

/// Model info exposed to the frontend, with an `installed` flag.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub name: String,
    pub label: String,
    pub description: String,
    pub approx_bytes: u64,
    pub quantized: bool,
    pub installed: bool,
    /// Actual on-disk size if installed.
    pub installed_bytes: Option<u64>,
}

/// Progress payload for `model-download://progress`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub name: String,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub done: bool,
    pub error: Option<String>,
}

fn catalog_entry(name: &str) -> AppResult<&'static CatalogEntry> {
    CATALOG
        .iter()
        .find(|e| e.name == name)
        .ok_or_else(|| AppError::Model(format!("unknown model: {name}")))
}

/// Directory where models are stored, created if missing.
pub fn models_dir(app: &tauri::AppHandle) -> AppResult<PathBuf> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::Path(e.to_string()))?
        .join("models");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Absolute path to a model file (whether or not it exists).
pub fn model_path(app: &tauri::AppHandle, name: &str) -> AppResult<PathBuf> {
    let entry = catalog_entry(name)?;
    Ok(models_dir(app)?.join(format!("{}.bin", entry.name)))
}

/// Path to a model only if it is installed, else `NotFound`.
/// Used by the transcription layer (Phase 2).
#[allow(dead_code)]
pub fn installed_model_path(app: &tauri::AppHandle, name: &str) -> AppResult<PathBuf> {
    let p = model_path(app, name)?;
    if p.exists() {
        Ok(p)
    } else {
        Err(AppError::NotFound(format!("model not installed: {name}")))
    }
}

pub fn list(app: &tauri::AppHandle) -> AppResult<Vec<ModelInfo>> {
    let dir = models_dir(app)?;
    let out = CATALOG
        .iter()
        .map(|e| {
            let path = dir.join(format!("{}.bin", e.name));
            let installed_bytes = std::fs::metadata(&path).ok().map(|m| m.len());
            ModelInfo {
                name: e.name.to_string(),
                label: e.label.to_string(),
                description: e.description.to_string(),
                approx_bytes: e.approx_bytes,
                quantized: e.quantized,
                installed: installed_bytes.is_some(),
                installed_bytes,
            }
        })
        .collect();
    Ok(out)
}

pub fn delete(app: &tauri::AppHandle, name: &str) -> AppResult<()> {
    let path = model_path(app, name)?;
    if path.exists() {
        std::fs::remove_file(&path)?;
    }
    // Clean up any leftover partial download.
    let partial = path.with_extension("bin.part");
    let _ = std::fs::remove_file(partial);
    Ok(())
}

/// Stream-download a model, emitting progress, then verify size and atomically
/// move it into place. Downloads to a `.part` file so an interrupted download
/// never looks like a valid installed model.
pub async fn download(app: tauri::AppHandle, name: String) -> AppResult<()> {
    let entry = catalog_entry(&name)?;
    let dir = models_dir(&app)?;
    let final_path = dir.join(format!("{}.bin", entry.name));
    let part_path = dir.join(format!("{}.bin.part", entry.name));

    if final_path.exists() {
        // Already installed; report done immediately (idempotent).
        emit_progress(&app, &name, 0, None, true, None);
        return Ok(());
    }

    let result = download_inner(&app, entry, &name, &part_path, &final_path).await;

    if let Err(e) = &result {
        // Surface the failure through the event channel too, and clean up.
        let _ = tokio::fs::remove_file(&part_path).await;
        emit_progress(&app, &name, 0, None, true, Some(e.to_string()));
    }
    result
}

async fn download_inner(
    app: &tauri::AppHandle,
    entry: &CatalogEntry,
    name: &str,
    part_path: &Path,
    final_path: &Path,
) -> AppResult<()> {
    let name_owned = name.to_string();
    let app2 = app.clone();
    fetch_to_file(
        entry.url,
        part_path,
        final_path,
        move |downloaded, total| {
            emit_progress(&app2, &name_owned, downloaded, total, false, None);
        },
    )
    .await?;

    let bytes = std::fs::metadata(final_path).map(|m| m.len()).unwrap_or(0);
    emit_progress(app, name, bytes, Some(bytes), true, None);
    tracing::info!(model = name, bytes, "model downloaded");
    Ok(())
}

/// Core download: streams `url` to `part_path`, verifies against the server's
/// Content-Length, then atomically renames to `final_path`. Progress is
/// reported via `on_progress(downloaded, total)`, throttled to ~1 MB. No Tauri
/// dependency so it can be exercised by an integration test.
async fn fetch_to_file(
    url: &str,
    part_path: &Path,
    final_path: &Path,
    mut on_progress: impl FnMut(u64, Option<u64>),
) -> AppResult<()> {
    let client = reqwest::Client::builder()
        .build()
        .map_err(|e| AppError::Model(e.to_string()))?;

    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| AppError::Model(format!("request failed: {e}")))?
        .error_for_status()
        .map_err(|e| AppError::Model(format!("bad status: {e}")))?;

    let total = resp.content_length();

    let mut file = tokio::fs::File::create(part_path).await?;
    let mut downloaded: u64 = 0;
    let mut last_emit: u64 = 0;
    let mut stream = resp.bytes_stream();

    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| AppError::Model(format!("stream error: {e}")))?;
        file.write_all(&chunk).await?;
        downloaded += chunk.len() as u64;

        // Throttle callbacks to ~every 1 MB to avoid flooding the UI.
        if downloaded - last_emit >= 1_048_576 {
            last_emit = downloaded;
            on_progress(downloaded, total);
        }
    }
    file.flush().await?;
    drop(file);

    // Verify against the server-declared size when available.
    if let Some(total) = total {
        if downloaded != total {
            return Err(AppError::Model(format!(
                "size mismatch: got {downloaded} bytes, expected {total}"
            )));
        }
    } else if downloaded == 0 {
        return Err(AppError::Model("downloaded 0 bytes".into()));
    }

    // Atomic move into place so a partial download never looks installed.
    tokio::fs::rename(part_path, final_path).await?;
    Ok(())
}

fn emit_progress(
    app: &tauri::AppHandle,
    name: &str,
    downloaded: u64,
    total: Option<u64>,
    done: bool,
    error: Option<String>,
) {
    let _ = app.emit(
        "model-download://progress",
        DownloadProgress {
            name: name.to_string(),
            downloaded,
            total,
            done,
            error,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_urls_are_well_formed() {
        for e in CATALOG {
            assert!(e.url.starts_with("https://"), "{} url", e.name);
            assert!(e.url.ends_with(".bin"), "{} url", e.name);
            assert!(e.approx_bytes > 0, "{} size", e.name);
        }
    }

    #[test]
    fn unknown_model_is_rejected() {
        assert!(catalog_entry("nope").is_err());
        assert!(catalog_entry("ggml-base").is_ok());
    }

    // Real network download of the smallest model. Ignored by default (slow,
    // ~75 MB, requires internet). Run explicitly to verify the streaming +
    // size-verification + atomic-rename path end-to-end:
    //   cargo test -- --ignored fetch_to_file_downloads_and_verifies --nocapture
    #[tokio::test]
    #[ignore]
    async fn fetch_to_file_downloads_and_verifies() {
        let entry = catalog_entry("ggml-tiny").unwrap();
        let mut dir = std::env::temp_dir();
        dir.push(format!("wn_dl_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let part = dir.join("ggml-tiny.bin.part");
        let final_path = dir.join("ggml-tiny.bin");
        let _ = std::fs::remove_file(&final_path);

        let mut ticks = 0u32;
        let mut last = 0u64;
        fetch_to_file(entry.url, &part, &final_path, |downloaded, total| {
            ticks += 1;
            assert!(downloaded >= last);
            last = downloaded;
            assert_eq!(total, Some(entry.approx_bytes));
        })
        .await
        .expect("download");

        let meta = std::fs::metadata(&final_path).expect("final exists");
        assert_eq!(meta.len(), entry.approx_bytes, "verified size");
        assert!(!part.exists(), "part file removed after rename");
        assert!(ticks > 0, "progress reported");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
