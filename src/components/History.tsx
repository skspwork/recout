import { useCallback, useEffect, useState } from "react";
import {
  deleteTranscription,
  getTranscription,
  listTranscriptions,
} from "../api";
import type { TranscriptionDetail, TranscriptionSummary } from "../types";
import { formatDuration } from "../lib/format";
import { useSession } from "../lib/session";
import HistoryDetail from "./HistoryDetail";

export default function History() {
  const { autoSelectId, consumeAutoSelect } = useSession();
  const [items, setItems] = useState<TranscriptionSummary[] | null>(null);
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [detail, setDetail] = useState<TranscriptionDetail | null>(null);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(
    async (q: string) => {
      try {
        setItems(await listTranscriptions(q || undefined));
      } catch (e) {
        setError(errMsg(e));
      }
    },
    [],
  );

  // Debounced search.
  useEffect(() => {
    const h = window.setTimeout(() => refresh(query), 200);
    return () => window.clearTimeout(h);
  }, [query, refresh]);

  useEffect(() => {
    if (!selectedId) {
      setDetail(null);
      return;
    }
    getTranscription(selectedId).then(setDetail).catch((e) => setError(errMsg(e)));
  }, [selectedId]);

  // A transcription finished (or the recordings view asked us to open one) —
  // possibly started before the user navigated here. Refresh and open it.
  useEffect(() => {
    if (!autoSelectId) return;
    const id = autoSelectId;
    refresh(query).then(() => setSelectedId(id));
    consumeAutoSelect();
  }, [autoSelectId, consumeAutoSelect, refresh, query]);

  const onDelete = async (id: string) => {
    try {
      await deleteTranscription(id);
      if (selectedId === id) setSelectedId(null);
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
            placeholder="履歴を検索…"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        </div>

        {error && <div className="error-box">{error}</div>}

        <div className="history-list">
          {!items && <p className="muted pad">読み込み中…</p>}
          {items && items.length === 0 && (
            <div className="empty-state small">
              <p className="muted">
                {query
                  ? "一致する履歴がありません。"
                  : "まだ履歴がありません。「録音一覧」から録音を選んで文字起こししてください。"}
              </p>
            </div>
          )}
          {items?.map((it) => (
            <button
              key={it.id}
              className={`history-item ${selectedId === it.id ? "active" : ""}`}
              onClick={() => setSelectedId(it.id)}
            >
              <div className="history-item-title">{it.title}</div>
              <div className="history-item-snippet muted">{it.snippet}</div>
              <div className="history-item-meta muted">
                <span>{formatDate(it.createdAt)}</span>
                <span>·</span>
                <span>{formatDuration(it.durationMs)}</span>
                <span>·</span>
                <span className="mono">{it.model}</span>
                {it.language && <span className="chip">{it.language}</span>}
              </div>
            </button>
          ))}
        </div>
      </div>

      <div className="history-detail-pane">
        {detail ? (
          <HistoryDetail
            key={detail.id}
            detail={detail}
            onDelete={() => onDelete(detail.id)}
            onTitleChanged={() => refresh(query)}
          />
        ) : (
          <div className="empty-state">
            <p className="muted">履歴を選択すると詳細が表示されます。</p>
          </div>
        )}
      </div>
    </div>
  );
}

function formatDate(ms: number): string {
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}/${pad(d.getMonth() + 1)}/${pad(d.getDate())} ${pad(
    d.getHours(),
  )}:${pad(d.getMinutes())}`;
}

function errMsg(e: unknown): string {
  if (typeof e === "string") return e;
  if (e && typeof e === "object" && "message" in e)
    return String((e as { message: unknown }).message);
  return JSON.stringify(e);
}

export { formatDate, errMsg };
