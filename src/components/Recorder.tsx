import { useEffect, useRef, useState } from "react";
import {
  getSettings,
  listInputDevices,
  listModels,
  onRecordingLevel,
  onTranscribeProgress,
  pauseRecording,
  resumeRecording,
  startRecording,
  stopRecording,
  transcribeFile,
} from "../api";
import type { DeviceInfo, ModelInfo, TranscriptionDetail } from "../types";
import { formatDuration } from "../lib/format";

const LANGUAGES = [
  { code: "auto", label: "自動判定" },
  { code: "ja", label: "日本語" },
  { code: "en", label: "英語" },
  { code: "zh", label: "中国語" },
  { code: "ko", label: "韓国語" },
];

type Phase = "idle" | "recording" | "paused" | "transcribing" | "error";

export default function Recorder({
  onSaved,
}: {
  onSaved: (d: TranscriptionDetail) => void;
}) {
  const [devices, setDevices] = useState<DeviceInfo[]>([]);
  const [device, setDevice] = useState<string>("");
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [model, setModel] = useState<string>("");
  const [language, setLanguage] = useState("auto");
  const [translate, setTranslate] = useState(false);
  const [threads, setThreads] = useState<number | null>(null);

  const [phase, setPhase] = useState<Phase>("idle");
  const [rms, setRms] = useState(0);
  const [elapsed, setElapsed] = useState(0);
  const [progress, setProgress] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  const phaseRef = useRef(phase);
  phaseRef.current = phase;

  useEffect(() => {
    listInputDevices()
      .then((ds) => {
        setDevices(ds);
        const def = ds.find((d) => d.isDefault) ?? ds[0];
        if (def) setDevice(def.id);
      })
      .catch((e) => setError(String(e)));
    Promise.all([listModels(), getSettings().catch(() => null)])
      .then(([all, settings]) => {
        const inst = all.filter((m) => m.installed);
        setModels(inst);
        const preferred =
          settings?.defaultModel &&
          inst.some((m) => m.name === settings.defaultModel)
            ? settings.defaultModel
            : inst[0]?.name;
        if (preferred) setModel(preferred);
        if (settings) {
          setLanguage(settings.defaultLanguage);
          setThreads(settings.threads);
        }
      })
      .catch((e) => setError(String(e)));
  }, []);

  useEffect(() => {
    const unLevel = onRecordingLevel((l) => {
      setRms(l.rms);
      setElapsed(l.durationMs);
    });
    const unProg = onTranscribeProgress((p) => setProgress(p.progress));
    return () => {
      unLevel.then((f) => f());
      unProg.then((f) => f());
    };
  }, []);

  const begin = async () => {
    setError(null);
    setElapsed(0);
    setRms(0);
    try {
      await startRecording(device || null);
      setPhase("recording");
    } catch (e) {
      setError(msg(e));
      setPhase("error");
    }
  };

  const togglePause = async () => {
    try {
      if (phase === "recording") {
        await pauseRecording();
        setPhase("paused");
      } else if (phase === "paused") {
        await resumeRecording();
        setPhase("recording");
      }
    } catch (e) {
      setError(msg(e));
    }
  };

  const finish = async () => {
    try {
      const result = await stopRecording();
      setPhase("transcribing");
      setProgress(0);
      const detail = await transcribeFile(result.audioPath, {
        modelName: model,
        language: language === "auto" ? null : language,
        translate,
        threads,
      });
      setPhase("idle");
      setProgress(null);
      onSaved(detail);
    } catch (e) {
      setError(msg(e));
      setPhase("error");
      setProgress(null);
    }
  };

  const recording = phase === "recording" || phase === "paused";
  const meterWidth = Math.min(100, Math.round(rms * 300));
  const noModels = models.length === 0;

  return (
    <div className="screen recorder-screen">
      <div className="screen-head">
        <h2>録音</h2>
      </div>

      {noModels && (
        <div className="error-box">
          録音を文字起こしするにはモデルが必要です。「モデル」タブからダウンロードしてください。
        </div>
      )}

      <div className="recorder-card">
        <div className="recorder-controls">
          <label className="field">
            <span className="field-label">マイク</span>
            <select
              value={device}
              onChange={(e) => setDevice(e.target.value)}
              disabled={recording || phase === "transcribing"}
            >
              {devices.length === 0 && <option value="">（既定）</option>}
              {devices.map((d) => (
                <option key={d.id} value={d.id}>
                  {d.name}
                  {d.isDefault ? "（既定）" : ""}
                </option>
              ))}
            </select>
          </label>

          <label className="field">
            <span className="field-label">モデル</span>
            <select
              value={model}
              onChange={(e) => setModel(e.target.value)}
              disabled={recording || phase === "transcribing" || noModels}
            >
              {models.map((m) => (
                <option key={m.name} value={m.name}>
                  {m.label}
                </option>
              ))}
            </select>
          </label>

          <label className="field">
            <span className="field-label">言語</span>
            <select
              value={language}
              onChange={(e) => setLanguage(e.target.value)}
              disabled={recording || phase === "transcribing"}
            >
              {LANGUAGES.map((l) => (
                <option key={l.code} value={l.code}>
                  {l.label}
                </option>
              ))}
            </select>
          </label>

          <label className="field checkbox">
            <input
              type="checkbox"
              checked={translate}
              onChange={(e) => setTranslate(e.target.checked)}
              disabled={recording || phase === "transcribing"}
            />
            <span>英語へ翻訳</span>
          </label>
        </div>

        <div className="recorder-stage">
          <div className={`timer ${phase === "paused" ? "paused" : ""}`}>
            {formatDuration(elapsed)}
          </div>

          <div className="meter">
            <div className="meter-fill" style={{ width: `${meterWidth}%` }} />
          </div>

          <div className="recorder-buttons">
            {phase === "idle" || phase === "error" ? (
              <button
                className="btn record-btn"
                onClick={begin}
                disabled={noModels}
              >
                ● 録音開始
              </button>
            ) : phase === "transcribing" ? (
              <div className="transcribing-status">
                <span>文字起こし中… {progress != null ? `${progress}%` : ""}</span>
                <div className="progress inline">
                  <div className="progress-track">
                    <div
                      className="progress-fill"
                      style={{ width: `${progress ?? 5}%` }}
                    />
                  </div>
                </div>
              </div>
            ) : (
              <>
                <button className="btn ghost" onClick={togglePause}>
                  {phase === "paused" ? "▶ 再開" : "❚❚ 一時停止"}
                </button>
                <button className="btn record-btn stop" onClick={finish}>
                  ■ 停止して文字起こし
                </button>
              </>
            )}
          </div>

          {phase === "paused" && (
            <p className="muted small-note">一時停止中</p>
          )}
        </div>
      </div>

      {error && <div className="error-box">{error}</div>}
    </div>
  );
}

function msg(e: unknown): string {
  if (typeof e === "string") return e;
  if (e && typeof e === "object" && "message" in e)
    return String((e as { message: unknown }).message);
  return JSON.stringify(e);
}
