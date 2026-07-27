// DTOs shared with the Rust backend. Keep these in sync with the `serde`
// structs in `src-tauri/src/*`. Field names use camelCase because the Rust
// side annotates structs with `#[serde(rename_all = "camelCase")]`.

/** Backend health/info returned by the `get_app_info` command (Phase 0). */
export interface AppInfo {
  appVersion: string;
  dataDir: string;
  dbPath: string;
  dbInitialized: boolean;
}

/** A typed error surfaced from the backend (`AppError`). */
export interface AppError {
  kind: string;
  message: string;
}

/** A Whisper model in the catalog (Phase 1). */
export interface ModelInfo {
  name: string;
  label: string;
  description: string;
  approxBytes: number;
  quantized: boolean;
  installed: boolean;
  installedBytes: number | null;
}

/** Progress payload for the `model-download://progress` event. */
export interface DownloadProgress {
  name: string;
  downloaded: number;
  total: number | null;
  done: boolean;
  error: string | null;
}

// ---- Recordings (the audio library) ---------------------------------------

/** A saved audio file: captured from the mic or imported. Transcribing is a
 *  separate, later step — a recording may have zero, one, or many transcripts. */
export interface Recording {
  id: string;
  name: string;
  audioPath: string;
  durationMs: number;
  /** 0 when unknown (rows backfilled from a pre-v2 database). */
  sizeBytes: number;
  source: "mic" | "import";
  createdAt: number;
  transcriptionCount: number;
  latestTranscriptionId: string | null;
}

// ---- Transcription (Phase 2) ----------------------------------------------

/** Options passed to `transcribe_recording`. */
export interface TranscribeOptions {
  modelName: string;
  language: string | null; // null or "auto" => auto-detect
  threads: number | null;
}

/** A timestamped transcript segment. */
export interface Segment {
  idx: number;
  startMs: number;
  endMs: number;
  text: string;
}

/** Row in the history list. */
export interface TranscriptionSummary {
  id: string;
  title: string;
  language: string | null;
  model: string;
  durationMs: number;
  createdAt: number;
  snippet: string;
}

/** Full transcription detail. */
export interface TranscriptionDetail {
  id: string;
  title: string;
  text: string;
  language: string | null;
  model: string;
  audioPath: string;
  durationMs: number;
  createdAt: number;
  updatedAt: number;
  /** null once the source recording has been deleted. */
  recordingId: string | null;
  segments: Segment[];
}

/** Progress payload for the `transcribe://progress` event (0-100). */
export interface TranscribeProgress {
  progress: number;
}

// ---- Recording (Phase 3) --------------------------------------------------

/** An input (microphone) device. */
export interface DeviceInfo {
  id: string;
  name: string;
  isDefault: boolean;
}

/** Payload for the `recording://level` event. */
export interface RecordingLevel {
  rms: number;
  durationMs: number;
  paused: boolean;
}

// ---- Settings (Phase 5) ---------------------------------------------------

export interface Settings {
  defaultModel: string | null;
  defaultLanguage: string;
  threads: number | null;
  autoUpdate: boolean;
}
