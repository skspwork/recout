import { useEffect, useState } from "react";
import {
  exportTranscription,
  readTranscriptionAudio,
  updateTitle,
} from "../api";
import type { TranscriptionDetail } from "../types";
import { formatDuration } from "../lib/format";

export default function HistoryDetail({
  detail,
  onDelete,
  onTitleChanged,
}: {
  detail: TranscriptionDetail;
  onDelete: () => void;
  onTitleChanged: () => void;
}) {
  const [title, setTitle] = useState(detail.title);
  const [editing, setEditing] = useState(false);
  const [copied, setCopied] = useState(false);
  const [audioUrl, setAudioUrl] = useState<string | null>(null);
  const [audioMissing, setAudioMissing] = useState(false);
  const [exportMsg, setExportMsg] = useState<string | null>(null);

  // Load the source recording as a Blob URL for playback; revoke on
  // change/unmount. It may be gone (deleted from the recordings list) — then we
  // simply show no player.
  useEffect(() => {
    let url: string | null = null;
    let cancelled = false;
    setAudioUrl(null);
    setAudioMissing(false);
    readTranscriptionAudio(detail.id)
      .then((buf) => {
        if (cancelled) return;
        url = URL.createObjectURL(new Blob([buf], { type: "audio/wav" }));
        setAudioUrl(url);
      })
      .catch(() => {
        if (!cancelled) setAudioMissing(true);
      });
    return () => {
      cancelled = true;
      if (url) URL.revokeObjectURL(url);
    };
  }, [detail.id]);

  const doExport = async (format: "txt" | "srt" | "md") => {
    try {
      const path = await exportTranscription(detail.id, format);
      if (path) {
        setExportMsg(`保存しました: ${path}`);
        window.setTimeout(() => setExportMsg(null), 3000);
      }
    } catch (e) {
      setExportMsg(`エクスポート失敗: ${String(e)}`);
    }
  };

  const saveTitle = async () => {
    setEditing(false);
    if (title.trim() && title !== detail.title) {
      await updateTitle(detail.id, title.trim());
      onTitleChanged();
    } else {
      setTitle(detail.title);
    }
  };

  const copyText = async () => {
    await navigator.clipboard.writeText(detail.text);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1500);
  };

  return (
    <div className="detail">
      <div className="detail-head">
        {editing ? (
          <input
            className="title-input"
            value={title}
            autoFocus
            onChange={(e) => setTitle(e.target.value)}
            onBlur={saveTitle}
            onKeyDown={(e) => {
              if (e.key === "Enter") saveTitle();
              if (e.key === "Escape") {
                setTitle(detail.title);
                setEditing(false);
              }
            }}
          />
        ) : (
          <h2 className="detail-title" onClick={() => setEditing(true)} title="クリックで編集">
            {detail.title}
          </h2>
        )}

        <div className="detail-actions">
          <button className="btn ghost" onClick={copyText}>
            {copied ? "コピーしました" : "コピー"}
          </button>
          <button className="btn ghost danger" onClick={onDelete}>
            削除
          </button>
        </div>
      </div>

      <div className="detail-meta muted">
        <span>{formatDuration(detail.durationMs)}</span>
        <span>·</span>
        <span className="mono">{detail.model}</span>
        {detail.language && <span className="chip">{detail.language}</span>}
      </div>

      {audioUrl && (
        <audio className="audio-player" controls src={audioUrl} preload="none" />
      )}
      {audioMissing && (
        <p className="muted small-note">元の録音は削除されています。</p>
      )}

      <div className="export-row">
        <span className="muted export-label">エクスポート:</span>
        <button className="btn ghost sm" onClick={() => doExport("txt")}>.txt</button>
        <button className="btn ghost sm" onClick={() => doExport("srt")}>.srt</button>
        <button className="btn ghost sm" onClick={() => doExport("md")}>.md</button>
        {exportMsg && <span className="muted export-msg">{exportMsg}</span>}
      </div>

      <div className="detail-body">
        <p className="detail-text">{detail.text || "（無音・空の結果）"}</p>

        {detail.segments.length > 0 && (
          <div className="segments">
            <h3 className="segments-title muted">セグメント</h3>
            {detail.segments.map((s) => (
              <div className="segment" key={s.idx}>
                <span className="segment-time mono">{ts(s.startMs)}</span>
                <span className="segment-text">{s.text}</span>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

/** milliseconds -> "m:ss.cc" for segment timestamps. */
function ts(ms: number): string {
  const total = ms / 1000;
  const m = Math.floor(total / 60);
  const s = Math.floor(total % 60);
  const cs = Math.floor((ms % 1000) / 10);
  return `${m}:${String(s).padStart(2, "0")}.${String(cs).padStart(2, "0")}`;
}
