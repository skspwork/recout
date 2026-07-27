import { useCallback, useEffect, useState } from "react";
import { deleteRecording, listRecordings, pickAudioFile } from "../api";
import type { Recording } from "../types";
import { formatDuration } from "../lib/format";
import { useSession } from "../lib/session";
import { errMsg, formatDate } from "./History";
import RecordingDetail from "./RecordingDetail";

/** The audio library: every captured or imported recording. Transcribing starts
 *  here — pick a recording, then run it through a model. */
export default function Recordings() {
  const {
    recordingsChangedToken,
    autoSelectRecordingId,
    consumeAutoSelectRecording,
    transcribingId,
    importBusy,
    importError,
    runImport,
  } = useSession();

  const [items, setItems] = useState<Recording[] | null>(null);
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async (q: string) => {
    try {
      setItems(await listRecordings(q || undefined));
    } catch (e) {
      setError(errMsg(e));
    }
  }, []);

  // Debounced search; also re-runs whenever the library changes (a recording was
  // saved or imported, or a transcription finished and bumped the count).
  useEffect(() => {
    const h = window.setTimeout(() => refresh(query), 200);
    return () => window.clearTimeout(h);
  }, [query, refresh, recordingsChangedToken]);

  // A recording was just saved (possibly while the user was on another tab):
  // open it so the next step — transcribing — is one click away.
  useEffect(() => {
    if (!autoSelectRecordingId) return;
    setSelectedId(autoSelectRecordingId);
    consumeAutoSelectRecording();
  }, [autoSelectRecordingId, consumeAutoSelectRecording]);

  const selected = items?.find((r) => r.id === selectedId) ?? null;

  const onImport = async () => {
    const path = await pickAudioFile();
    if (path) await runImport(path);
  };

  const onDelete = async (rec: Recording) => {
    const extra =
      rec.transcriptionCount > 0
        ? "\n（文字起こし結果は履歴に残ります）"
        : "";
    if (!window.confirm(`「${rec.name}」を削除しますか？${extra}`)) return;
    try {
      await deleteRecording(rec.id);
      if (selectedId === rec.id) setSelectedId(null);
      await refresh(query);
    } catch (e) {
      setError(errMsg(e));
    }
  };

  return (
    <div className="history">
      <div className="history-list-pane">
        <div className="history-toolbar">
          <input
            className="search"
            type="search"
            placeholder="録音を検索…"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <button className="btn" onClick={onImport} disabled={importBusy}>
            {importBusy ? "取り込み中…" : "＋ 音声を取り込む"}
          </button>
        </div>

        {(error ?? importError) && (
          <div className="error-box">{error ?? importError}</div>
        )}

        <div className="history-list">
          {!items && <p className="muted pad">読み込み中…</p>}
          {items && items.length === 0 && (
            <div className="empty-state small">
              <p className="muted">
                {query
                  ? "一致する録音がありません。"
                  : "まだ録音がありません。「録音」タブで録音するか、音声ファイルを取り込んでください。"}
              </p>
            </div>
          )}
          {items?.map((it) => (
            <button
              key={it.id}
              className={`history-item ${selectedId === it.id ? "active" : ""}`}
              onClick={() => setSelectedId(it.id)}
            >
              <div className="history-item-title">{it.name}</div>
              <div className="history-item-meta muted">
                <span>{formatDate(it.createdAt)}</span>
                <span>·</span>
                <span>{formatDuration(it.durationMs)}</span>
                {it.source === "import" && <span className="chip">取込</span>}
                {transcribingId === it.id ? (
                  <span className="chip">文字起こし中…</span>
                ) : it.transcriptionCount > 0 ? (
                  <span className="chip">
                    文字起こし {it.transcriptionCount}
                  </span>
                ) : (
                  <span className="chip muted-chip">未文字起こし</span>
                )}
              </div>
            </button>
          ))}
        </div>
      </div>

      <div className="history-detail-pane">
        {selected ? (
          <RecordingDetail
            key={selected.id}
            rec={selected}
            onDelete={() => onDelete(selected)}
            onRenamed={() => refresh(query)}
          />
        ) : (
          <div className="empty-state">
            <p className="muted">
              録音を選択すると再生・文字起こしができます。
            </p>
          </div>
        )}
      </div>
    </div>
  );
}
