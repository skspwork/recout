import { useCallback, useEffect, useRef, useState } from "react";
import {
  deleteModel,
  downloadModel,
  listModels,
  onModelDownloadProgress,
} from "../api";
import type { DownloadProgress, ModelInfo } from "../types";
import { formatBytes } from "../lib/format";

type DownloadState = Record<string, DownloadProgress | undefined>;

export default function ModelManager() {
  const [models, setModels] = useState<ModelInfo[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [downloads, setDownloads] = useState<DownloadState>({});
  const downloadsRef = useRef(downloads);
  downloadsRef.current = downloads;

  const refresh = useCallback(async () => {
    try {
      setModels(await listModels());
    } catch (e) {
      setError(errMsg(e));
    }
  }, []);

  useEffect(() => {
    refresh();
    const unlisten = onModelDownloadProgress((p) => {
      setDownloads((prev) => ({ ...prev, [p.name]: p }));
      if (p.done) {
        // Re-list to flip the installed flag / clear the row after a moment.
        refresh();
        window.setTimeout(() => {
          setDownloads((prev) => {
            const next = { ...prev };
            delete next[p.name];
            return next;
          });
        }, 1200);
      }
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [refresh]);

  const startDownload = async (name: string) => {
    setDownloads((prev) => ({
      ...prev,
      [name]: { name, downloaded: 0, total: null, done: false, error: null },
    }));
    try {
      await downloadModel(name);
    } catch (e) {
      setDownloads((prev) => ({
        ...prev,
        [name]: {
          name,
          downloaded: 0,
          total: null,
          done: true,
          error: errMsg(e),
        },
      }));
    }
  };

  const removeModel = async (name: string) => {
    try {
      await deleteModel(name);
      await refresh();
    } catch (e) {
      setError(errMsg(e));
    }
  };

  return (
    <div className="screen">
      <div className="screen-head">
        <div>
          <h2>モデル管理</h2>
          <p className="muted">
            Whisper モデルを Hugging Face からダウンロードします。モデルは
            アプリのデータフォルダに保存され、リポジトリには含まれません。
          </p>
        </div>
      </div>

      {error && <div className="error-box">{error}</div>}

      <div className="model-list">
        {!models && <p className="muted">読み込み中…</p>}

        {models?.map((m) => {
          const dl = downloads[m.name];
          const downloading = dl && !dl.done && !dl.error;
          const pct =
            dl && dl.total ? Math.round((dl.downloaded / dl.total) * 100) : null;

          return (
            <div className="model-row" key={m.name}>
              <div className="model-main">
                <div className="model-title-row">
                  <span className="model-label">{m.label}</span>
                  {m.quantized && <span className="chip">quantized</span>}
                  {m.installed && (
                    <span className="badge ok">● installed</span>
                  )}
                </div>
                <p className="model-desc muted">{m.description}</p>
                <div className="model-meta muted">
                  <span className="mono">{m.name}</span>
                  <span>·</span>
                  <span>
                    {m.installed && m.installedBytes != null
                      ? formatBytes(m.installedBytes)
                      : `約 ${formatBytes(m.approxBytes)}`}
                  </span>
                </div>

                {downloading && (
                  <div className="progress">
                    <div className="progress-track">
                      <div
                        className="progress-fill"
                        style={{ width: pct != null ? `${pct}%` : "40%" }}
                      />
                    </div>
                    <span className="progress-text mono">
                      {pct != null
                        ? `${pct}% · ${formatBytes(dl!.downloaded)} / ${formatBytes(
                            dl!.total!,
                          )}`
                        : `${formatBytes(dl!.downloaded)} …`}
                    </span>
                  </div>
                )}
                {dl?.error && (
                  <div className="error-box small">失敗: {dl.error}</div>
                )}
              </div>

              <div className="model-actions">
                {m.installed ? (
                  <button
                    className="btn ghost danger"
                    onClick={() => removeModel(m.name)}
                    disabled={downloading}
                  >
                    削除
                  </button>
                ) : (
                  <button
                    className="btn"
                    onClick={() => startDownload(m.name)}
                    disabled={downloading}
                  >
                    {downloading ? "取得中…" : "ダウンロード"}
                  </button>
                )}
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}

function errMsg(e: unknown): string {
  if (typeof e === "string") return e;
  if (e && typeof e === "object" && "message" in e)
    return String((e as { message: unknown }).message);
  return JSON.stringify(e);
}
