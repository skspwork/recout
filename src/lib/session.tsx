import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  importRecording,
  onRecordingLevel,
  onTranscribeProgress,
  pauseRecording,
  resumeRecording,
  startRecording,
  stopRecording,
  transcribeRecording,
} from "../api";
import type { Recording, TranscribeOptions, TranscriptionDetail } from "../types";

// A recording or transcription job runs in the Rust backend and outlives any
// single React component. If the ephemeral UI state (phase, timer, in-flight
// transcribe promise) lived inside the `Recorder` / `Recordings` components,
// switching tabs would unmount them and destroy that state — the backend keeps
// working, but the UI loses track and the session appears interrupted.
//
// This provider lifts that state above the tab switch so it survives navigation.
// It is mounted once, at the app root, and never unmounts.
//
// The two jobs are independent now that recording and transcribing are separate
// steps: you can start transcribing yesterday's meeting and record a new memo
// while it runs. Only their progress reporting is shared with the backend, which
// runs one transcription at a time.

export type RecPhase = "idle" | "recording" | "paused" | "saving" | "error";

interface SessionValue {
  // ---- Capture (record → save to the library) ------------------------------
  phase: RecPhase;
  rms: number;
  elapsed: number;
  recError: string | null;
  beginRecording: (deviceId: string | null) => Promise<void>;
  togglePauseRecording: () => Promise<void>;
  /** Stop and save. `name` labels the new recording (the caller formats it). */
  finishRecording: (name: string) => Promise<void>;

  // ---- Import (external file → the library) --------------------------------
  importBusy: boolean;
  importError: string | null;
  runImport: (path: string) => Promise<void>;

  // ---- Transcription (a recording from the library → a transcript) ---------
  /** id of the recording currently being transcribed; null when idle. */
  transcribingId: string | null;
  /** Progress (0-100) of that job; null when idle. */
  transcribeProgress: number | null;
  transcribeError: string | null;
  runTranscribe: (recordingId: string, opts: TranscribeOptions) => Promise<void>;

  // ---- Cross-view signalling ----------------------------------------------
  /** Bumped whenever the recordings list changes (new capture, import, …). */
  recordingsChangedToken: number;
  /** id of a just-saved recording the recordings view should select. */
  autoSelectRecordingId: string | null;
  consumeAutoSelectRecording: () => void;
  /** Bumped when a recording is saved; the shell switches to the 録音 tab. */
  navToRecordingsToken: number;

  /** id of a just-completed transcription the history view should select. */
  autoSelectId: string | null;
  consumeAutoSelect: () => void;
  /** Bumped when a transcription completes; the shell switches to 履歴. */
  navToHistoryToken: number;
  /** Jump to the 履歴 tab with this transcription open. */
  openTranscription: (id: string) => void;
}

const SessionContext = createContext<SessionValue | null>(null);

export function SessionProvider({ children }: { children: ReactNode }) {
  const [phase, setPhase] = useState<RecPhase>("idle");
  const phaseRef = useRef(phase);
  phaseRef.current = phase;
  const [rms, setRms] = useState(0);
  const [elapsed, setElapsed] = useState(0);
  const [recError, setRecError] = useState<string | null>(null);

  const [importBusy, setImportBusy] = useState(false);
  const [importError, setImportError] = useState<string | null>(null);

  const [transcribingId, setTranscribingId] = useState<string | null>(null);
  const [transcribeProgress, setTranscribeProgress] = useState<number | null>(
    null,
  );
  const [transcribeError, setTranscribeError] = useState<string | null>(null);

  const [recordingsChangedToken, setRecordingsChangedToken] = useState(0);
  const [autoSelectRecordingId, setAutoSelectRecordingId] = useState<
    string | null
  >(null);
  const [navToRecordingsToken, setNavToRecordingsToken] = useState(0);

  const [autoSelectId, setAutoSelectId] = useState<string | null>(null);
  const [navToHistoryToken, setNavToHistoryToken] = useState(0);

  // Backend event subscriptions live here so they persist for the whole session
  // rather than being torn down and rebuilt on every tab switch.
  useEffect(() => {
    const unLevel = onRecordingLevel((l) => {
      setRms(l.rms);
      setElapsed(l.durationMs);
    });
    const unProg = onTranscribeProgress((p) => setTranscribeProgress(p.progress));
    return () => {
      unLevel.then((f) => f());
      unProg.then((f) => f());
    };
  }, []);

  /** A new recording landed in the library: refresh lists and show it. */
  const recordingSaved = useCallback((rec: Recording) => {
    setAutoSelectRecordingId(rec.id);
    setRecordingsChangedToken((t) => t + 1);
    setNavToRecordingsToken((t) => t + 1);
  }, []);

  const consumeAutoSelectRecording = useCallback(
    () => setAutoSelectRecordingId(null),
    [],
  );
  const consumeAutoSelect = useCallback(() => setAutoSelectId(null), []);

  const openTranscription = useCallback((id: string) => {
    setAutoSelectId(id);
    setNavToHistoryToken((t) => t + 1);
  }, []);

  const beginRecording = useCallback(async (deviceId: string | null) => {
    setRecError(null);
    setElapsed(0);
    setRms(0);
    try {
      await startRecording(deviceId);
      setPhase("recording");
    } catch (e) {
      setRecError(msg(e));
      setPhase("error");
    }
  }, []);

  const togglePauseRecording = useCallback(async () => {
    try {
      if (phaseRef.current === "recording") {
        await pauseRecording();
        setPhase("paused");
      } else if (phaseRef.current === "paused") {
        await resumeRecording();
        setPhase("recording");
      }
    } catch (e) {
      setRecError(msg(e));
    }
  }, []);

  const finishRecording = useCallback(
    async (name: string) => {
      setPhase("saving");
      try {
        const rec = await stopRecording(name || null);
        setPhase("idle");
        recordingSaved(rec);
      } catch (e) {
        setRecError(msg(e));
        setPhase("error");
      }
    },
    [recordingSaved],
  );

  const runImport = useCallback(
    async (path: string) => {
      setImportError(null);
      setImportBusy(true);
      try {
        recordingSaved(await importRecording(path));
      } catch (e) {
        setImportError(msg(e));
      } finally {
        setImportBusy(false);
      }
    },
    [recordingSaved],
  );

  const runTranscribe = useCallback(
    async (recordingId: string, opts: TranscribeOptions) => {
      setTranscribeError(null);
      setTranscribingId(recordingId);
      setTranscribeProgress(0);
      try {
        const detail: TranscriptionDetail = await transcribeRecording(
          recordingId,
          opts,
        );
        // The recording's transcript count changed; the list shows it.
        setRecordingsChangedToken((t) => t + 1);
        openTranscription(detail.id);
      } catch (e) {
        setTranscribeError(msg(e));
      } finally {
        setTranscribingId(null);
        setTranscribeProgress(null);
      }
    },
    [openTranscription],
  );

  const value: SessionValue = {
    phase,
    rms,
    elapsed,
    recError,
    beginRecording,
    togglePauseRecording,
    finishRecording,
    importBusy,
    importError,
    runImport,
    transcribingId,
    transcribeProgress,
    transcribeError,
    runTranscribe,
    recordingsChangedToken,
    autoSelectRecordingId,
    consumeAutoSelectRecording,
    navToRecordingsToken,
    autoSelectId,
    consumeAutoSelect,
    navToHistoryToken,
    openTranscription,
  };

  return (
    <SessionContext.Provider value={value}>{children}</SessionContext.Provider>
  );
}

export function useSession(): SessionValue {
  const ctx = useContext(SessionContext);
  if (!ctx) throw new Error("useSession must be used within a SessionProvider");
  return ctx;
}

function msg(e: unknown): string {
  if (typeof e === "string") return e;
  if (e && typeof e === "object" && "message" in e)
    return String((e as { message: unknown }).message);
  return JSON.stringify(e);
}
