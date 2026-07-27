// Typed wrappers around Tauri `invoke` + event subscriptions. UI code must go
// through this module rather than calling `invoke`/`listen` directly, so
// command names, event names, and DTO types live in one place.
// (One function per backend command — see src-tauri/commands.rs.)

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import type {
  AppInfo,
  DeviceInfo,
  DownloadProgress,
  ModelInfo,
  Recording,
  RecordingLevel,
  Settings,
  TranscribeOptions,
  TranscribeProgress,
  TranscriptionDetail,
  TranscriptionSummary,
} from "../types";

/** Backend health check + paths. Phase 0. */
export function getAppInfo(): Promise<AppInfo> {
  return invoke<AppInfo>("get_app_info");
}

// ---- Models (Phase 1) ------------------------------------------------------

export function listModels(): Promise<ModelInfo[]> {
  return invoke<ModelInfo[]>("list_models");
}

/** Starts a streaming download; resolves when it finishes. Subscribe to
 *  {@link onModelDownloadProgress} for progress. */
export function downloadModel(name: string): Promise<void> {
  return invoke<void>("download_model", { name });
}

export function deleteModel(name: string): Promise<void> {
  return invoke<void>("delete_model", { name });
}

/** Subscribe to model download progress. Returns an unlisten function. */
export function onModelDownloadProgress(
  handler: (p: DownloadProgress) => void,
): Promise<UnlistenFn> {
  return listen<DownloadProgress>("model-download://progress", (e) =>
    handler(e.payload),
  );
}

// ---- Recordings (the audio library) ----------------------------------------

/** Open a native file picker for an audio file. Returns the path or null. */
export async function pickAudioFile(): Promise<string | null> {
  const selected = await open({
    multiple: false,
    directory: false,
    filters: [
      { name: "音声ファイル", extensions: ["wav", "mp3", "m4a", "flac", "ogg"] },
    ],
  });
  return typeof selected === "string" ? selected : null;
}

export function listRecordings(query?: string): Promise<Recording[]> {
  return invoke<Recording[]>("list_recordings", { query: query ?? null });
}

export function getRecording(id: string): Promise<Recording> {
  return invoke<Recording>("get_recording", { id });
}

export function renameRecording(id: string, name: string): Promise<void> {
  return invoke<void>("rename_recording", { id, name });
}

/** Delete a recording and its audio file. Transcripts made from it are kept. */
export function deleteRecording(id: string): Promise<void> {
  return invoke<void>("delete_recording", { id });
}

/** Copy an external audio file into the library (decoded to 16 kHz mono WAV). */
export function importRecording(
  srcPath: string,
  name?: string,
): Promise<Recording> {
  return invoke<Recording>("import_recording", { srcPath, name: name ?? null });
}

/** Read a recording's audio bytes as an ArrayBuffer (for a Blob URL player). */
export function readRecordingAudio(id: string): Promise<ArrayBuffer> {
  return invoke<ArrayBuffer>("read_recording_audio", { id });
}

// ---- Transcription + history (Phase 2) -------------------------------------

/** Transcribe a recording from the library. Subscribe to
 *  {@link onTranscribeProgress} for progress. */
export function transcribeRecording(
  recordingId: string,
  opts: TranscribeOptions,
): Promise<TranscriptionDetail> {
  return invoke<TranscriptionDetail>("transcribe_recording", {
    recordingId,
    opts,
  });
}

export function listTranscriptions(
  query?: string,
  limit?: number,
  offset?: number,
): Promise<TranscriptionSummary[]> {
  return invoke<TranscriptionSummary[]>("list_transcriptions", {
    query: query ?? null,
    limit: limit ?? null,
    offset: offset ?? null,
  });
}

export function getTranscription(id: string): Promise<TranscriptionDetail> {
  return invoke<TranscriptionDetail>("get_transcription", { id });
}

export function updateTitle(id: string, title: string): Promise<void> {
  return invoke<void>("update_title", { id, title });
}

export function deleteTranscription(id: string): Promise<void> {
  return invoke<void>("delete_transcription", { id });
}

const EXPORT_FILTERS: Record<string, { name: string; extensions: string[] }> = {
  txt: { name: "テキスト", extensions: ["txt"] },
  srt: { name: "字幕", extensions: ["srt"] },
  md: { name: "Markdown", extensions: ["md"] },
};

/** Prompt for a destination and export the transcription. Returns the written
 *  path, or null if the user cancelled. */
export async function exportTranscription(
  id: string,
  format: "txt" | "srt" | "md",
): Promise<string | null> {
  const defaultPath = await invoke<string>("suggested_export_name", {
    id,
    format,
  });
  const dest = await save({
    defaultPath,
    filters: [EXPORT_FILTERS[format]],
  });
  if (!dest) return null;
  return invoke<string>("export_transcription", { id, format, destPath: dest });
}

/** Read the audio a transcription was made from, as an ArrayBuffer. Rejects
 *  with NotFound if the recording has since been deleted. */
export function readTranscriptionAudio(id: string): Promise<ArrayBuffer> {
  return invoke<ArrayBuffer>("read_transcription_audio", { id });
}

/** Subscribe to transcription progress (0-100). Returns an unlisten function. */
export function onTranscribeProgress(
  handler: (p: TranscribeProgress) => void,
): Promise<UnlistenFn> {
  return listen<TranscribeProgress>("transcribe://progress", (e) =>
    handler(e.payload),
  );
}

// ---- Recording (Phase 3) ---------------------------------------------------

export function listInputDevices(): Promise<DeviceInfo[]> {
  return invoke<DeviceInfo[]>("list_input_devices");
}

export function startRecording(deviceId: string | null): Promise<void> {
  return invoke<void>("start_recording", { deviceId });
}

export function pauseRecording(): Promise<void> {
  return invoke<void>("pause_recording");
}

export function resumeRecording(): Promise<void> {
  return invoke<void>("resume_recording");
}

/** Stop capturing and save the WAV to the library. Returns the new recording. */
export function stopRecording(name: string | null): Promise<Recording> {
  return invoke<Recording>("stop_recording", { name });
}

/** Subscribe to recording level/timer updates. Returns an unlisten function. */
export function onRecordingLevel(
  handler: (l: RecordingLevel) => void,
): Promise<UnlistenFn> {
  return listen<RecordingLevel>("recording://level", (e) => handler(e.payload));
}

// ---- Settings (Phase 5) ----------------------------------------------------

export function getSettings(): Promise<Settings> {
  return invoke<Settings>("get_settings");
}

export function updateSettings(settings: Settings): Promise<Settings> {
  return invoke<Settings>("update_settings", { settings });
}
