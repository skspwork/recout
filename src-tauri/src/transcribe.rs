//! Local transcription with whisper-rs + audio loading/resampling.
//!
//! Whisper requires **16 kHz, mono, f32** samples in [-1, 1] (spec §14.1), so
//! any input audio is downmixed to mono and resampled to 16 kHz before
//! inference. WAV is decoded with hound; compressed formats (mp3/m4a/flac/ogg)
//! go through symphonia. Both converge on the same downmix + resample path.
//! Inference is CPU-bound and blocking; callers must run `transcribe_samples`
//! on a blocking thread (`spawn_blocking`) so the UI stays responsive (§4, §14.8).
//! Progress is reported via the `transcribe://progress` event (§7.5).

use std::path::Path;

use serde::Deserialize;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

use crate::error::{AppError, AppResult};
use crate::storage::Segment;

const TARGET_SR: u32 = 16_000;

/// Options for a transcription run (mirrors the TS `TranscribeOptions`).
/// The backend resolves the model file path from `model_name`, so the frontend
/// never deals in absolute paths.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscribeOptions {
    /// Catalog model name (e.g. "ggml-base"); must be installed.
    pub model_name: String,
    /// BCP-47-ish language code, or None / "auto" to auto-detect.
    pub language: Option<String>,
    /// Worker threads; None lets whisper.cpp pick a default.
    pub threads: Option<i32>,
}

pub struct TranscriptResult {
    pub text: String,
    pub language: Option<String>,
    pub segments: Vec<Segment>,
    pub duration_ms: i64,
}

/// Load any supported audio file → 16 kHz mono f32 samples + duration in ms.
/// WAV is handled by hound; other formats (mp3/m4a/flac/ogg) by symphonia.
pub fn load_audio_16k_mono(path: &Path) -> AppResult<(Vec<f32>, i64)> {
    let is_wav = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    if is_wav {
        load_wav_16k_mono(path)
    } else {
        load_compressed_16k_mono(path)
    }
}

/// Decode a compressed audio file (mp3/m4a/flac/ogg/…) with symphonia and
/// return 16 kHz mono f32 samples plus its duration in ms.
fn load_compressed_16k_mono(path: &Path) -> AppResult<(Vec<f32>, i64)> {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::DecoderOptions;
    use symphonia::core::errors::Error as SymphoniaError;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let file =
        std::fs::File::open(path).map_err(|e| AppError::Audio(format!("open audio: {e}")))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    // The extension helps the probe pick a demuxer without sniffing bytes.
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| AppError::Audio(format!("probe audio: {e}")))?;
    let mut format = probed.format;

    let track = format
        .default_track()
        .ok_or_else(|| AppError::Audio("no audio track in file".into()))?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| AppError::Audio(format!("unsupported codec: {e}")))?;

    // Filled in from the first decoded frame (params can be absent up front).
    let mut sample_rate = track.codec_params.sample_rate.unwrap_or(TARGET_SR);
    let mut channels = track
        .codec_params
        .channels
        .map(|c| c.count())
        .unwrap_or(1)
        .max(1);

    let mut interleaved: Vec<f32> = Vec::new();
    let mut sample_buf: Option<SampleBuffer<f32>> = None;

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            // Clean end of stream (symphonia signals EOF as an IoError).
            Err(SymphoniaError::IoError(e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break
            }
            Err(SymphoniaError::ResetRequired) => break,
            Err(e) => return Err(AppError::Audio(format!("read packet: {e}"))),
        };
        if packet.track_id() != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                sample_rate = spec.rate;
                channels = spec.channels.count().max(1);
                // (Re)allocate the interleave buffer to fit this frame.
                if sample_buf.is_none() {
                    sample_buf = Some(SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
                }
                if let Some(buf) = sample_buf.as_mut() {
                    buf.copy_interleaved_ref(decoded);
                    interleaved.extend_from_slice(buf.samples());
                }
            }
            // A recoverable decode hiccup — skip this packet, keep going.
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(e) => return Err(AppError::Audio(format!("decode: {e}"))),
        }
    }

    if interleaved.is_empty() {
        return Err(AppError::Audio("no audio decoded from file".into()));
    }

    let mono = downmix(&interleaved, channels);
    let samples = resample_mono(&mono, sample_rate, TARGET_SR)?;
    let duration_ms = (samples.len() as f64 / TARGET_SR as f64 * 1000.0).round() as i64;
    Ok((samples, duration_ms))
}

/// Load a WAV file and return 16 kHz mono f32 samples plus its duration in ms.
pub fn load_wav_16k_mono(path: &Path) -> AppResult<(Vec<f32>, i64)> {
    let mut reader =
        hound::WavReader::open(path).map_err(|e| AppError::Audio(format!("open wav: {e}")))?;
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;

    // Decode all samples to f32 in [-1, 1], regardless of bit depth / format.
    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .collect::<Result<_, _>>()
            .map_err(|e| AppError::Audio(format!("read float wav: {e}")))?,
        hound::SampleFormat::Int => {
            let max = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 / max))
                .collect::<Result<_, _>>()
                .map_err(|e| AppError::Audio(format!("read int wav: {e}")))?
        }
    };

    let mono = downmix(&interleaved, channels);
    let samples = resample_mono(&mono, spec.sample_rate, TARGET_SR)?;
    let duration_ms = (samples.len() as f64 / TARGET_SR as f64 * 1000.0).round() as i64;
    Ok((samples, duration_ms))
}

/// Write mono f32 samples as a canonical 16 kHz / mono / 16-bit PCM WAV. Used
/// to store a normalized copy of imported audio (Phase 2) and recordings
/// (Phase 3) that doubles as the whisper input.
pub fn write_wav_16k_mono(path: &Path, samples: &[f32]) -> AppResult<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: TARGET_SR,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer =
        hound::WavWriter::create(path, spec).map_err(|e| AppError::Audio(format!("wav: {e}")))?;
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        writer
            .write_sample(v)
            .map_err(|e| AppError::Audio(format!("wav write: {e}")))?;
    }
    writer
        .finalize()
        .map_err(|e| AppError::Audio(format!("wav finalize: {e}")))?;
    Ok(())
}

/// Average interleaved channels down to mono.
fn downmix(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    interleaved
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect()
}

/// Resample mono f32 audio to `sr_out` using a band-limited sinc resampler
/// (rubato). No-op when already at the target rate.
pub fn resample_mono(input: &[f32], sr_in: u32, sr_out: u32) -> AppResult<Vec<f32>> {
    use rubato::{
        Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
    };

    if sr_in == sr_out || input.is_empty() {
        return Ok(input.to_vec());
    }

    let params = SincInterpolationParameters {
        sinc_len: 256,
        f_cutoff: 0.95,
        interpolation: SincInterpolationType::Linear,
        oversampling_factor: 256,
        window: WindowFunction::BlackmanHarris2,
    };
    let ratio = sr_out as f64 / sr_in as f64;
    let chunk = 1024usize;
    let mut resampler = SincFixedIn::<f32>::new(ratio, 2.0, params, chunk, 1)
        .map_err(|e| AppError::Audio(format!("resampler init: {e}")))?;

    let mut out: Vec<f32> = Vec::with_capacity((input.len() as f64 * ratio) as usize + chunk);
    let mut pos = 0usize;
    while pos + chunk <= input.len() {
        let wave_in = vec![input[pos..pos + chunk].to_vec()];
        let res = resampler
            .process(&wave_in, None)
            .map_err(|e| AppError::Audio(format!("resample: {e}")))?;
        out.extend_from_slice(&res[0]);
        pos += chunk;
    }
    // Final partial chunk, zero-padded to the fixed input size.
    if pos < input.len() {
        let mut last = input[pos..].to_vec();
        last.resize(chunk, 0.0);
        let res = resampler
            .process(&[last], None)
            .map_err(|e| AppError::Audio(format!("resample tail: {e}")))?;
        out.extend_from_slice(&res[0]);
    }
    Ok(out)
}

/// Run whisper on 16 kHz mono f32 samples. Blocking — call via spawn_blocking.
/// `on_progress` receives 0-100 progress; the caller wires it to an event.
pub fn transcribe_samples(
    model_path: &Path,
    samples: &[f32],
    opts: &TranscribeOptions,
    mut on_progress: impl FnMut(i32) + 'static,
) -> AppResult<TranscriptResult> {
    let ctx = WhisperContext::new_with_params(model_path, WhisperContextParameters::default())
        .map_err(|e| AppError::Transcribe(format!("load model {}: {e}", model_path.display())))?;

    let mut state = ctx
        .create_state()
        .map_err(|e| AppError::Transcribe(format!("create state: {e}")))?;

    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    if let Some(t) = opts.threads {
        params.set_n_threads(t);
    }

    let explicit_lang = opts
        .language
        .as_deref()
        .filter(|l| !l.is_empty() && *l != "auto");
    params.set_language(Some(explicit_lang.unwrap_or("auto")));

    // Silence whisper.cpp's own stdout logging; we surface progress via events.
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);

    params.set_progress_callback_safe(move |p: i32| on_progress(p));

    state
        .full(params, samples)
        .map_err(|e| AppError::Transcribe(format!("inference: {e}")))?;

    // whisper-rs 0.16 exposes segments as objects via get_segment(i).
    let n = state.full_n_segments();
    let mut full = String::new();
    let mut segments = Vec::with_capacity(n.max(0) as usize);
    for i in 0..n {
        let seg = state
            .get_segment(i)
            .ok_or_else(|| AppError::Transcribe(format!("missing segment {i}")))?;
        // to_str_lossy tolerates the partial UTF-8 whisper can emit mid-token.
        let raw = seg
            .to_str_lossy()
            .map_err(|e| AppError::Transcribe(e.to_string()))?;

        full.push_str(&raw);
        segments.push(Segment {
            idx: i as i64,
            // whisper timestamps are in centiseconds (1/100 s).
            start_ms: seg.start_timestamp() * 10,
            end_ms: seg.end_timestamp() * 10,
            text: raw.trim().to_string(),
        });
    }

    let language = match explicit_lang {
        Some(l) => Some(l.to_string()),
        None => {
            let id = state.full_lang_id_from_state();
            whisper_rs::get_lang_str(id).map(|s| s.to_string())
        }
    };

    let duration_ms = (samples.len() as f64 / TARGET_SR as f64 * 1000.0).round() as i64;

    Ok(TranscriptResult {
        text: full.trim().to_string(),
        language,
        segments,
        duration_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downmix_averages_stereo() {
        let stereo = [1.0, 0.0, 0.5, 0.5];
        assert_eq!(downmix(&stereo, 2), vec![0.5, 0.5]);
    }

    // Decode a real compressed file (path via WN_DECODE_FILE) through the
    // symphonia path and sanity-check duration + sample validity. Ignored by
    // default. Run: WN_DECODE_FILE=/path/to/tone.mp3 cargo test -- --ignored decodes_compressed --nocapture
    #[test]
    #[ignore]
    fn decodes_compressed() {
        let path = std::env::var("WN_DECODE_FILE").expect("set WN_DECODE_FILE");
        let (samples, duration_ms) = load_audio_16k_mono(std::path::Path::new(&path)).unwrap();
        eprintln!("{path}: {} samples, {duration_ms} ms", samples.len());
        assert!(!samples.is_empty(), "decoded some samples");
        assert!(samples.iter().all(|v| v.is_finite()), "all finite");
        // ~3 s tone; allow generous margin for codec priming/edges.
        assert!(
            (2_500..=3_500).contains(&duration_ms),
            "expected ~3000 ms, got {duration_ms}"
        );
    }

    #[test]
    fn resample_noop_when_same_rate() {
        let s = vec![0.1, 0.2, 0.3];
        assert_eq!(resample_mono(&s, 16000, 16000).unwrap(), s);
    }

    // Full transcription of a known English speech sample with the tiny model.
    // Ignored by default (downloads ~75 MB + runs inference). Run explicitly:
    //   set WHISPER_DONT_GENERATE_BINDINGS=1
    //   cargo test -- --ignored transcribes_known_sample --nocapture
    #[tokio::test]
    #[ignore]
    async fn transcribes_known_sample() {
        let dir = std::env::temp_dir().join(format!("wn_tx_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let model = dir.join("ggml-tiny.bin");
        let wav = dir.join("jfk.wav");

        async fn get(url: &str) -> Vec<u8> {
            reqwest::get(url)
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .bytes()
                .await
                .unwrap()
                .to_vec()
        }
        if !model.exists() {
            std::fs::write(
                &model,
                get("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.bin")
                    .await,
            )
            .unwrap();
        }
        std::fs::write(
            &wav,
            get("https://github.com/ggerganov/whisper.cpp/raw/master/samples/jfk.wav").await,
        )
        .unwrap();

        let (samples, duration_ms) = load_wav_16k_mono(&wav).unwrap();
        assert!(duration_ms > 5_000, "jfk.wav is ~11s");

        let opts = TranscribeOptions {
            model_name: "ggml-tiny".into(),
            language: Some("en".into()),
            threads: Some(4),
        };
        let result = transcribe_samples(&model, &samples, &opts, |_| {}).unwrap();

        let lower = result.text.to_lowercase();
        eprintln!("transcript: {}", result.text);
        assert!(!result.text.is_empty(), "non-empty transcript");
        assert!(
            lower.contains("country") || lower.contains("ask"),
            "expected JFK phrase, got: {}",
            result.text
        );
        assert!(!result.segments.is_empty(), "has segments");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resample_48k_to_16k_shrinks_by_a_third() {
        // 48000 samples of a 1 kHz sine -> ~16000 samples at 16 kHz.
        let sr_in = 48_000u32;
        let mut sig = Vec::with_capacity(sr_in as usize);
        for n in 0..sr_in {
            let t = n as f32 / sr_in as f32;
            sig.push((2.0 * std::f32::consts::PI * 1000.0 * t).sin());
        }
        let out = resample_mono(&sig, sr_in, 16_000).unwrap();
        let expected = 16_000f32;
        // Allow a small margin for the resampler's edge handling.
        assert!(
            (out.len() as f32 - expected).abs() < expected * 0.05,
            "got {} samples, expected ~{}",
            out.len(),
            expected
        );
        assert!(out.iter().all(|v| v.is_finite()));
    }
}
