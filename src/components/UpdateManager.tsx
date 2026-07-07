import { useCallback, useEffect, useState } from "react";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { getSettings } from "../api";

type Status =
  | { kind: "idle" }
  | { kind: "checking" }
  | { kind: "available"; update: Update }
  | { kind: "downloading"; update: Update; pct: number | null }
  | { kind: "uptodate" }
  | { kind: "error"; message: string };

/**
 * Handles auto-update: checks GitHub Releases on startup (if the setting is on)
 * and on a manual `check-updates` window event (dispatched from Settings). Shows
 * a dialog when a new version is available.
 */
export default function UpdateManager() {
  const [status, setStatus] = useState<Status>({ kind: "idle" });
  // Whether the current check was user-initiated (show "up to date"/errors) or
  // a silent startup check (stay quiet unless an update exists).
  const [manual, setManual] = useState(false);

  const runCheck = useCallback(async (isManual: boolean) => {
    setManual(isManual);
    setStatus({ kind: "checking" });
    try {
      const update = await check();
      if (update) {
        setStatus({ kind: "available", update });
      } else {
        setStatus(isManual ? { kind: "uptodate" } : { kind: "idle" });
      }
    } catch (e) {
      // Silent on startup (e.g. offline); visible on manual checks.
      setStatus(
        isManual
          ? { kind: "error", message: e instanceof Error ? e.message : String(e) }
          : { kind: "idle" },
      );
    }
  }, []);

  useEffect(() => {
    getSettings()
      .then((s) => {
        if (s.autoUpdate) runCheck(false);
      })
      .catch(() => undefined);

    const onManual = () => runCheck(true);
    window.addEventListener("check-updates", onManual);
    return () => window.removeEventListener("check-updates", onManual);
  }, [runCheck]);

  const install = async (update: Update) => {
    setStatus({ kind: "downloading", update, pct: null });
    let total = 0;
    let got = 0;
    try {
      await update.downloadAndInstall((ev) => {
        if (ev.event === "Started") {
          total = ev.data.contentLength ?? 0;
        } else if (ev.event === "Progress") {
          got += ev.data.chunkLength;
          setStatus({
            kind: "downloading",
            update,
            pct: total > 0 ? Math.round((got / total) * 100) : null,
          });
        }
      });
      // On Windows the installer exits the app; relaunch covers the other OSes.
      await relaunch();
    } catch (e) {
      setStatus({
        kind: "error",
        message: e instanceof Error ? e.message : String(e),
      });
    }
  };

  const dismiss = () => setStatus({ kind: "idle" });

  const show =
    status.kind === "available" ||
    status.kind === "downloading" ||
    (manual && (status.kind === "uptodate" || status.kind === "error"));

  if (!show) return null;

  return (
    <div className="modal-overlay" onClick={status.kind === "downloading" ? undefined : dismiss}>
      <div className="modal" onClick={(e) => e.stopPropagation()}>
        {status.kind === "available" && (
          <>
            <h3>新しいバージョン v{status.update.version}</h3>
            {status.update.body && (
              <pre className="release-notes">{status.update.body}</pre>
            )}
            <p className="muted small-note">
              Windows では更新のインストール時にアプリが自動的に終了します。
            </p>
            <div className="modal-actions">
              <button className="btn ghost" onClick={dismiss}>
                後で
              </button>
              <button className="btn" onClick={() => install(status.update)}>
                更新してインストール
              </button>
            </div>
          </>
        )}

        {status.kind === "downloading" && (
          <>
            <h3>更新をダウンロード中…</h3>
            <div className="progress">
              <div className="progress-track">
                <div
                  className="progress-fill"
                  style={{ width: `${status.pct ?? 10}%` }}
                />
              </div>
              <span className="progress-text mono">
                {status.pct != null ? `${status.pct}%` : "…"}
              </span>
            </div>
            <p className="muted small-note">
              完了後、アプリは自動的に再起動します。
            </p>
          </>
        )}

        {status.kind === "uptodate" && (
          <>
            <h3>最新です</h3>
            <p className="muted">お使いのバージョンは最新です。</p>
            <div className="modal-actions">
              <button className="btn" onClick={dismiss}>
                閉じる
              </button>
            </div>
          </>
        )}

        {status.kind === "error" && (
          <>
            <h3>更新の確認に失敗しました</h3>
            <div className="error-box small">{status.message}</div>
            <div className="modal-actions">
              <button className="btn" onClick={dismiss}>
                閉じる
              </button>
            </div>
          </>
        )}
      </div>
    </div>
  );
}
