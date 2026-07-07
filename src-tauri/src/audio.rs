//! Microphone recording with cpal (Phase 3).
//!
//! Design (spec §7.2, §4): a dedicated "audio owner" thread creates and holds
//! the cpal input stream (the `Stream` is `!Send` on Windows/WASAPI, so it must
//! live on one thread). Its realtime callback downmixes to mono and forwards
//! samples over a channel; the owner thread streams them to a temp WAV at the
//! device's native rate (so hours-long recordings don't sit in RAM), computes
//! RMS, and emits `recording://level` events. On stop it resamples the temp WAV
//! to the required 16 kHz mono and writes the final recording.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::Serialize;
use tauri::{Emitter, Manager};

use crate::error::{AppError, AppResult};
use crate::transcribe::{resample_mono, write_wav_16k_mono};

const TARGET_SR: u32 = 16_000;

/// An input device as shown in the UI.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Result of a completed recording.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingResult {
    pub audio_path: String,
    pub duration_ms: i64,
}

/// Level meter event payload (`recording://level`).
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LevelEvent {
    rms: f32,
    duration_ms: i64,
    paused: bool,
}

/// Handle to the running recorder, kept in managed state.
struct RecorderHandle {
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    result_rx: Receiver<AppResult<RecordingResult>>,
    join: Option<JoinHandle<()>>,
}

/// Managed Tauri state: at most one active recording at a time.
#[derive(Default)]
pub struct RecorderState(Mutex<Option<RecorderHandle>>);

pub fn list_input_devices() -> AppResult<Vec<DeviceInfo>> {
    let host = cpal::default_host();
    let default_name = host.default_input_device().and_then(|d| d.name().ok());

    let mut out = Vec::new();
    let devices = host
        .input_devices()
        .map_err(|e| AppError::Audio(format!("enumerate devices: {e}")))?;
    for d in devices {
        if let Ok(name) = d.name() {
            out.push(DeviceInfo {
                is_default: Some(&name) == default_name.as_ref(),
                id: name.clone(),
                name,
            });
        }
    }
    Ok(out)
}

/// Directory for finished recordings.
fn recordings_dir(app: &tauri::AppHandle) -> AppResult<PathBuf> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::Path(e.to_string()))?
        .join("recordings");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn start(
    app: &tauri::AppHandle,
    state: &RecorderState,
    device_id: Option<String>,
) -> AppResult<()> {
    let mut guard = state.0.lock().expect("recorder mutex");
    if guard.is_some() {
        return Err(AppError::Audio("already recording".into()));
    }

    let host = cpal::default_host();
    let device = match device_id {
        Some(id) => host
            .input_devices()
            .map_err(|e| AppError::Audio(e.to_string()))?
            .find(|d| d.name().map(|n| n == id).unwrap_or(false))
            .ok_or_else(|| AppError::NotFound(format!("input device {id}")))?,
        None => host
            .default_input_device()
            .ok_or_else(|| AppError::Audio("no default input device".into()))?,
    };

    let supported = device
        .default_input_config()
        .map_err(|e| AppError::Audio(format!("default config: {e}")))?;
    let sample_rate = supported.sample_rate().0;
    let channels = supported.config().channels as usize;
    let sample_format = supported.sample_format();
    let stream_config: cpal::StreamConfig = supported.config();

    let final_path = recordings_dir(app)?.join(format!("{}.wav", uuid::Uuid::new_v4()));

    let stop = Arc::new(AtomicBool::new(false));
    let paused = Arc::new(AtomicBool::new(false));
    let (result_tx, result_rx) = mpsc::channel();

    let app_thread = app.clone();
    let stop_thread = stop.clone();
    let paused_thread = paused.clone();

    // The audio owner thread. Everything cpal happens here.
    let join = std::thread::spawn(move || {
        let res = run_capture(
            app_thread,
            device,
            stream_config,
            sample_format,
            sample_rate,
            channels,
            final_path,
            stop_thread,
            paused_thread,
        );
        let _ = result_tx.send(res);
    });

    *guard = Some(RecorderHandle {
        stop,
        paused,
        result_rx,
        join: Some(join),
    });
    Ok(())
}

pub fn pause(state: &RecorderState) -> AppResult<()> {
    let guard = state.0.lock().expect("recorder mutex");
    match guard.as_ref() {
        Some(h) => {
            h.paused.store(true, Ordering::SeqCst);
            Ok(())
        }
        None => Err(AppError::Audio("not recording".into())),
    }
}

pub fn resume(state: &RecorderState) -> AppResult<()> {
    let guard = state.0.lock().expect("recorder mutex");
    match guard.as_ref() {
        Some(h) => {
            h.paused.store(false, Ordering::SeqCst);
            Ok(())
        }
        None => Err(AppError::Audio("not recording".into())),
    }
}

pub fn stop(state: &RecorderState) -> AppResult<RecordingResult> {
    let mut handle = {
        let mut guard = state.0.lock().expect("recorder mutex");
        guard
            .take()
            .ok_or_else(|| AppError::Audio("not recording".into()))?
    };
    handle.stop.store(true, Ordering::SeqCst);
    // Wait for the owner thread to finalize + resample.
    let result = handle
        .result_rx
        .recv()
        .map_err(|_| AppError::Audio("recorder thread died".into()))?;
    if let Some(j) = handle.join.take() {
        let _ = j.join();
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn run_capture(
    app: tauri::AppHandle,
    device: cpal::Device,
    config: cpal::StreamConfig,
    sample_format: cpal::SampleFormat,
    sample_rate: u32,
    channels: usize,
    final_path: PathBuf,
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
) -> AppResult<RecordingResult> {
    // Temp WAV at native rate, mono f32-as-i16, streamed to disk.
    let temp_path = final_path.with_extension("native.wav");
    let temp_spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let writer = hound::WavWriter::create(&temp_path, temp_spec)
        .map_err(|e| AppError::Audio(format!("temp wav: {e}")))?;
    let writer = Arc::new(Mutex::new(Some(writer)));

    let (tx, rx): (Sender<Vec<f32>>, Receiver<Vec<f32>>) = mpsc::channel();

    let paused_cb = paused.clone();
    let err_fn = |e| tracing::error!("audio stream error: {e}");

    // Build a stream whose callback downmixes to mono f32 and forwards samples.
    let stream = build_stream(
        &device,
        &config,
        sample_format,
        channels,
        paused_cb,
        tx,
        err_fn,
    )?;
    stream
        .play()
        .map_err(|e| AppError::Audio(format!("stream play: {e}")))?;

    // Drain loop: write samples, compute RMS, emit level ~every 100 ms.
    let mut frames_written: u64 = 0;
    let emit_every = (sample_rate / 10).max(1) as u64; // ~100 ms of samples
    let mut since_emit: u64 = 0;
    let mut sq_sum: f64 = 0.0;
    let mut sq_n: u64 = 0;

    loop {
        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(chunk) => {
                {
                    let mut w = writer.lock().unwrap();
                    if let Some(w) = w.as_mut() {
                        for &s in &chunk {
                            let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                            let _ = w.write_sample(v);
                        }
                    }
                }
                frames_written += chunk.len() as u64;
                for &s in &chunk {
                    sq_sum += (s as f64) * (s as f64);
                }
                sq_n += chunk.len() as u64;
                since_emit += chunk.len() as u64;

                if since_emit >= emit_every {
                    let rms = if sq_n > 0 {
                        (sq_sum / sq_n as f64).sqrt() as f32
                    } else {
                        0.0
                    };
                    let duration_ms = (frames_written as f64 / sample_rate as f64 * 1000.0) as i64;
                    let _ = app.emit(
                        "recording://level",
                        LevelEvent {
                            rms,
                            duration_ms,
                            paused: paused.load(Ordering::SeqCst),
                        },
                    );
                    since_emit = 0;
                    sq_sum = 0.0;
                    sq_n = 0;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if stop.load(Ordering::SeqCst) {
            // Drain anything already queued, then finish. (Duration is derived
            // from the resampled output below, so no need to keep counting.)
            while let Ok(chunk) = rx.try_recv() {
                let mut w = writer.lock().unwrap();
                if let Some(w) = w.as_mut() {
                    for &s in &chunk {
                        let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                        let _ = w.write_sample(v);
                    }
                }
            }
            break;
        }
    }

    drop(stream); // stop capture
                  // Finalize the temp WAV.
    {
        let mut w = writer.lock().unwrap();
        if let Some(w) = w.take() {
            w.finalize()
                .map_err(|e| AppError::Audio(format!("finalize temp: {e}")))?;
        }
    }

    // Read temp WAV back as mono f32, resample to 16 kHz, write final.
    let native = read_mono_f32(&temp_path)?;
    let samples16 = resample_mono(&native, sample_rate, TARGET_SR)?;
    write_wav_16k_mono(&final_path, &samples16)?;
    let _ = std::fs::remove_file(&temp_path);

    let duration_ms = (samples16.len() as f64 / TARGET_SR as f64 * 1000.0) as i64;
    Ok(RecordingResult {
        audio_path: final_path.display().to_string(),
        duration_ms,
    })
}

/// Build the cpal input stream for the device's sample format.
fn build_stream(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    sample_format: cpal::SampleFormat,
    channels: usize,
    paused: Arc<AtomicBool>,
    tx: Sender<Vec<f32>>,
    err_fn: impl FnMut(cpal::StreamError) + Send + 'static,
) -> AppResult<cpal::Stream> {
    macro_rules! make {
        ($t:ty, $to_f32:expr) => {{
            let paused = paused.clone();
            let tx = tx.clone();
            device.build_input_stream(
                config,
                move |data: &[$t], _: &cpal::InputCallbackInfo| {
                    if paused.load(Ordering::SeqCst) {
                        return;
                    }
                    let mono: Vec<f32> = data
                        .chunks(channels.max(1))
                        .map(|frame| {
                            let sum: f32 = frame.iter().map(|&s| $to_f32(s)).sum();
                            sum / channels.max(1) as f32
                        })
                        .collect();
                    let _ = tx.send(mono);
                },
                err_fn,
                None,
            )
        }};
    }

    let stream = match sample_format {
        cpal::SampleFormat::F32 => make!(f32, |s: f32| s),
        cpal::SampleFormat::I16 => make!(i16, |s: i16| s as f32 / i16::MAX as f32),
        cpal::SampleFormat::U16 => make!(u16, |s: u16| (s as f32 / u16::MAX as f32) * 2.0 - 1.0),
        other => {
            return Err(AppError::Audio(format!(
                "unsupported sample format: {other:?}"
            )))
        }
    };
    stream.map_err(|e| AppError::Audio(format!("build stream: {e}")))
}

/// Read a mono 16-bit WAV back into f32 samples.
fn read_mono_f32(path: &std::path::Path) -> AppResult<Vec<f32>> {
    let mut reader =
        hound::WavReader::open(path).map_err(|e| AppError::Audio(format!("reopen temp: {e}")))?;
    let samples = reader
        .samples::<i16>()
        .map(|s| s.map(|v| v as f32 / i16::MAX as f32))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| AppError::Audio(format!("read temp: {e}")))?;
    Ok(samples)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumerate_devices_does_not_error() {
        // May be empty on a headless CI box, but must not error, and any
        // returned device must have a non-empty name. At most one default.
        let devices = list_input_devices().expect("enumerate");
        assert!(devices.iter().all(|d| !d.name.is_empty()));
        assert!(devices.iter().filter(|d| d.is_default).count() <= 1);
    }

    // Real capture from the default mic (~600 ms of ambient audio) through the
    // actual build_stream -> resample -> write_wav_16k_mono path. Ignored by
    // default (needs an input device). Run explicitly:
    //   cargo test -- --ignored captures_from_default_device --nocapture
    #[test]
    #[ignore]
    fn captures_from_default_device() {
        use std::time::Duration;

        let host = cpal::default_host();
        let device = host.default_input_device().expect("a default input device");
        let supported = device.default_input_config().unwrap();
        let sr = supported.sample_rate().0;
        let ch = supported.config().channels as usize;
        let fmt = supported.sample_format();
        let cfg = supported.config();

        let (tx, rx) = mpsc::channel::<Vec<f32>>();
        let paused = Arc::new(AtomicBool::new(false));
        let stream = build_stream(&device, &cfg, fmt, ch, paused, tx, |e| {
            eprintln!("stream err {e}")
        })
        .unwrap();
        stream.play().unwrap();
        std::thread::sleep(Duration::from_millis(600));
        drop(stream);

        let mut native = Vec::new();
        while let Ok(chunk) = rx.try_recv() {
            native.extend(chunk);
        }
        eprintln!(
            "captured {} native samples @ {sr} Hz, {ch} ch",
            native.len()
        );
        assert!(!native.is_empty(), "captured some samples from the mic");

        let out = resample_mono(&native, sr, TARGET_SR).unwrap();
        assert!(!out.is_empty());
        let tmp = std::env::temp_dir().join(format!("wn_rec_test_{}.wav", std::process::id()));
        write_wav_16k_mono(&tmp, &out).unwrap();
        let meta = std::fs::metadata(&tmp).unwrap();
        assert!(
            meta.len() > 44,
            "wav has audio data beyond the 44-byte header"
        );
        eprintln!("wrote {} bytes of 16 kHz mono wav", meta.len());
        let _ = std::fs::remove_file(&tmp);
    }
}
