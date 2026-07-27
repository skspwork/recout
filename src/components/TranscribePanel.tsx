import { useEffect, useState } from "react";
import { getSettings, listModels } from "../api";
import type { ModelInfo } from "../types";
import { useSession } from "../lib/session";

const LANGUAGES: { code: string; label: string }[] = [
  { code: "auto", label: "自動判定" },
  { code: "ja", label: "日本語" },
  { code: "en", label: "英語" },
  { code: "zh", label: "中国語" },
  { code: "ko", label: "韓国語" },
  { code: "es", label: "スペイン語" },
  { code: "fr", label: "フランス語" },
  { code: "de", label: "ドイツ語" },
];

/** Kick off a transcription of one recording from the library. Model and
 *  language are chosen per run, so the same audio can be transcribed again with
 *  a bigger model or a fixed language. */
export default function TranscribePanel({
  recordingId,
}: {
  recordingId: string;
}) {
  const {
    transcribingId,
    transcribeProgress: progress,
    transcribeError,
    runTranscribe,
  } = useSession();

  const [models, setModels] = useState<ModelInfo[]>([]);
  const [model, setModel] = useState<string>("");
  const [language, setLanguage] = useState("auto");
  const [threads, setThreads] = useState<number | null>(null);
  const [configError, setConfigError] = useState<string | null>(null);

  useEffect(() => {
    Promise.all([listModels(), getSettings().catch(() => null)])
      .then(([all, settings]) => {
        const installed = all.filter((m) => m.installed);
        setModels(installed);
        const preferred =
          settings?.defaultModel &&
          installed.some((m) => m.name === settings.defaultModel)
            ? settings.defaultModel
            : installed[0]?.name;
        if (preferred) setModel(preferred);
        if (settings) {
          setLanguage(settings.defaultLanguage);
          setThreads(settings.threads);
        }
      })
      .catch((e) => setConfigError(String(e)));
  }, []);

  // Whisper runs one job at a time in the backend, so a job on *any* recording
  // blocks this one.
  const busy = transcribingId !== null;
  const mine = transcribingId === recordingId;

  const run = () =>
    runTranscribe(recordingId, {
      modelName: model,
      language: language === "auto" ? null : language,
      threads,
    });

  if (models.length === 0) {
    return (
      <div className="transcribe-panel">
        <p className="muted">
          文字起こしにはモデルが必要です。「モデル」タブからダウンロードしてください。
        </p>
        {configError && <div className="error-box small">{configError}</div>}
      </div>
    );
  }

  return (
    <div className="transcribe-panel">
      <div className="field-row">
        <label className="field">
          <span className="field-label">モデル</span>
          <select
            value={model}
            onChange={(e) => setModel(e.target.value)}
            disabled={busy}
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
            disabled={busy}
          >
            {LANGUAGES.map((l) => (
              <option key={l.code} value={l.code}>
                {l.label}
              </option>
            ))}
          </select>
        </label>
      </div>

      <div className="transcribe-actions">
        <button className="btn" onClick={run} disabled={busy || !model}>
          {mine ? "文字起こし中…" : "文字起こしを開始"}
        </button>
        {busy && !mine && (
          <span className="muted">別の録音を文字起こし中です。</span>
        )}
        {mine && (
          <div className="progress inline">
            <div className="progress-track">
              <div
                className="progress-fill"
                style={{ width: progress != null ? `${progress}%` : "10%" }}
              />
            </div>
            <span className="progress-text mono">
              {progress != null ? `${progress}%` : "準備中…"}
            </span>
          </div>
        )}
      </div>

      {(transcribeError ?? configError) && (
        <div className="error-box small">{transcribeError ?? configError}</div>
      )}
    </div>
  );
}
