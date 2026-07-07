import { useEffect, useState } from "react";
import {
  getSettings,
  listModels,
  onTranscribeProgress,
  pickAudioFile,
  transcribeFile,
} from "../api";
import type { ModelInfo, TranscriptionDetail } from "../types";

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

export default function TranscribePanel({
  onDone,
}: {
  onDone: (d: TranscriptionDetail) => void;
}) {
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [model, setModel] = useState<string>("");
  const [language, setLanguage] = useState("auto");
  const [translate, setTranslate] = useState(false);
  const [threads, setThreads] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const [progress, setProgress] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);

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
      .catch((e) => setError(String(e)));
  }, []);

  useEffect(() => {
    const un = onTranscribeProgress((p) => setProgress(p.progress));
    return () => {
      un.then((f) => f());
    };
  }, []);

  const run = async () => {
    setError(null);
    const path = await pickAudioFile();
    if (!path) return;
    setBusy(true);
    setProgress(0);
    try {
      const detail = await transcribeFile(path, {
        modelName: model,
        language: language === "auto" ? null : language,
        translate,
        threads,
      });
      onDone(detail);
    } catch (e) {
      setError(
        e && typeof e === "object" && "message" in e
          ? String((e as { message: unknown }).message)
          : String(e),
      );
    } finally {
      setBusy(false);
      setProgress(null);
    }
  };

  return (
    <div className="transcribe-panel">
      {models.length === 0 ? (
        <p className="muted">
          文字起こしにはモデルが必要です。「モデル」タブからダウンロードしてください。
        </p>
      ) : (
        <>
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

            <label className="field checkbox">
              <input
                type="checkbox"
                checked={translate}
                onChange={(e) => setTranslate(e.target.checked)}
                disabled={busy}
              />
              <span>英語へ翻訳</span>
            </label>
          </div>

          <div className="transcribe-actions">
            <button className="btn" onClick={run} disabled={busy || !model}>
              {busy ? "文字起こし中…" : "音声ファイルを選択"}
            </button>
            {busy && (
              <div className="progress inline">
                <div className="progress-track">
                  <div
                    className="progress-fill"
                    style={{
                      width: progress != null ? `${progress}%` : "10%",
                    }}
                  />
                </div>
                <span className="progress-text mono">
                  {progress != null ? `${progress}%` : "準備中…"}
                </span>
              </div>
            )}
          </div>
        </>
      )}

      {error && <div className="error-box small">{error}</div>}
    </div>
  );
}
