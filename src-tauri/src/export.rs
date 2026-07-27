//! Transcript export formatters (Phase 4): plain text, SRT subtitles, Markdown.
//! Pure functions so they're easy to unit-test (spec §13).

use crate::storage::TranscriptionDetail;

/// Format a transcription for the given format ("txt" | "srt" | "md").
pub fn format(detail: &TranscriptionDetail, fmt: &str) -> Result<String, String> {
    match fmt {
        "txt" => Ok(to_txt(detail)),
        "srt" => Ok(to_srt(detail)),
        "md" => Ok(to_md(detail)),
        other => Err(format!("unsupported export format: {other}")),
    }
}

/// Default file name (without directory) for a given transcription + format.
pub fn suggested_filename(detail: &TranscriptionDetail, fmt: &str) -> String {
    let safe: String = detail
        .title
        .chars()
        .map(|c| if is_path_unsafe(c) { '_' } else { c })
        .collect();
    let stem = safe.trim().trim_matches('.');
    let stem = if stem.is_empty() { "transcript" } else { stem };
    format!("{stem}.{fmt}")
}

fn is_path_unsafe(c: char) -> bool {
    matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control()
}

fn to_txt(d: &TranscriptionDetail) -> String {
    format!("{}\n\n{}\n", d.title, d.text)
}

fn to_md(d: &TranscriptionDetail) -> String {
    let mut s = String::new();
    s.push_str(&format!("# {}\n\n", d.title));
    let lang = d.language.as_deref().unwrap_or("auto");
    s.push_str(&format!(
        "> model: `{}` · language: `{}` · duration: {}\n\n",
        d.model,
        lang,
        format_hms(d.duration_ms, false)
    ));
    s.push_str(&d.text);
    s.push('\n');
    if !d.segments.is_empty() {
        s.push_str("\n## Segments\n\n");
        for seg in &d.segments {
            s.push_str(&format!(
                "- **{} → {}** {}\n",
                format_hms(seg.start_ms, false),
                format_hms(seg.end_ms, false),
                seg.text
            ));
        }
    }
    s
}

fn to_srt(d: &TranscriptionDetail) -> String {
    let mut s = String::new();
    for (i, seg) in d.segments.iter().enumerate() {
        s.push_str(&format!("{}\n", i + 1));
        s.push_str(&format!(
            "{} --> {}\n",
            srt_ts(seg.start_ms),
            srt_ts(seg.end_ms)
        ));
        s.push_str(seg.text.trim());
        s.push_str("\n\n");
    }
    s
}

/// milliseconds -> "HH:MM:SS,mmm" (SRT timecode).
fn srt_ts(ms: i64) -> String {
    let ms = ms.max(0);
    let h = ms / 3_600_000;
    let m = (ms % 3_600_000) / 60_000;
    let s = (ms % 60_000) / 1000;
    let millis = ms % 1000;
    format!("{h:02}:{m:02}:{s:02},{millis:03}")
}

/// milliseconds -> "H:MM:SS" or "M:SS" for human display.
fn format_hms(ms: i64, _pad_hours: bool) -> String {
    let total = ms.max(0) / 1000;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Segment;

    fn sample() -> TranscriptionDetail {
        TranscriptionDetail {
            id: "id1".into(),
            title: "Team sync: Q3 / plan?".into(),
            text: "Hello world. This is a test.".into(),
            language: Some("en".into()),
            model: "ggml-base".into(),
            audio_path: "a.wav".into(),
            duration_ms: 65_000,
            created_at: 0,
            updated_at: 0,
            recording_id: Some("rec1".into()),
            segments: vec![
                Segment {
                    idx: 0,
                    start_ms: 0,
                    end_ms: 2500,
                    text: "Hello world.".into(),
                },
                Segment {
                    idx: 1,
                    start_ms: 2500,
                    end_ms: 5000,
                    text: "This is a test.".into(),
                },
            ],
        }
    }

    #[test]
    fn srt_has_numbered_cues_and_timecodes() {
        let srt = to_srt(&sample());
        assert!(srt.contains("1\n00:00:00,000 --> 00:00:02,500\nHello world."));
        assert!(srt.contains("2\n00:00:02,500 --> 00:00:05,000\nThis is a test."));
    }

    #[test]
    fn srt_timecode_handles_hours() {
        assert_eq!(srt_ts(3_661_123), "01:01:01,123");
        assert_eq!(srt_ts(-5), "00:00:00,000");
    }

    #[test]
    fn txt_contains_title_and_body() {
        let txt = to_txt(&sample());
        assert!(txt.starts_with("Team sync: Q3 / plan?\n\n"));
        assert!(txt.contains("Hello world."));
    }

    #[test]
    fn md_has_heading_and_segments() {
        let md = to_md(&sample());
        assert!(md.starts_with("# Team sync"));
        assert!(md.contains("model: `ggml-base`"));
        assert!(md.contains("## Segments"));
    }

    #[test]
    fn filename_sanitizes_unsafe_chars() {
        let name = suggested_filename(&sample(), "srt");
        assert!(!name.contains('/') && !name.contains(':') && !name.contains('?'));
        assert!(name.ends_with(".srt"));
    }

    #[test]
    fn unknown_format_errors() {
        assert!(format(&sample(), "pdf").is_err());
    }
}
