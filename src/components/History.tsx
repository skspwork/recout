import { useCallback, useEffect, useState } from "react";
import {
  deleteTranscription,
  getTranscription,
  listTranscriptions,
} from "../api";
import type { TranscriptionDetail, TranscriptionSummary } from "../types";
import { formatDuration } from "../lib/format";
import TranscribePanel from "./TranscribePanel";
import HistoryDetail from "./HistoryDetail";

export default function History() {
  const [items, setItems] = useState<TranscriptionSummary[] | null>(null);
  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [detail, setDetail] = useState<TranscriptionDetail | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [showImport, setShowImport] = useState(false);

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

  const onTranscribed = async (d: TranscriptionDetail) => {
    setShowImport(false);
    await refresh(query);
    setSelectedId(d.id);
  };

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
          <button className="btn" onClick={() => setShowImport((v) => !v)}>
            {showImport ? "閉じる" : "＋ 文字起こし"}
          </button>
        </div>

        {showImport && <TranscribePanel onDone={onTranscribed} />}

        {error && <div className="error-box">{error}</div>}

        <div className="history-list">
          {!items && <p className="muted pad">読み込み中…</p>}
          {items && items.length === 0 && (
            <div className="empty-state small">
              <p className="muted">
                {query
                  ? "一致する履歴がありません。"
                  : "まだ履歴がありません。「＋ 文字起こし」から始めましょう。"}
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
