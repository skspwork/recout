import { useEffect, useState } from "react";
import { readRecordingAudio, renameRecording } from "../api";
import type { Recording } from "../types";
import { formatBytes, formatDuration } from "../lib/format";
import { useSession } from "../lib/session";
import { errMsg, formatDate } from "./History";
import TranscribePanel from "./TranscribePanel";

export default function RecordingDetail({
  rec,
  onDelete,
  onRenamed,
}: {
  rec: Recording;
  onDelete: () => void;
  onRenamed: () => void;
}) {
  const { openTranscription } = useSession();
  const [name, setName] = useState(rec.name);
  const [editing, setEditing] = useState(false);
  const [audioUrl, setAudioUrl] = useState<string | null>(null);
  const [audioError, setAudioError] = useState<string | null>(null);

  // Load the audio as a Blob URL for playback; revoke on change/unmount.
  useEffect(() => {
    let url: string | null = null;
    let cancelled = false;
    setAudioUrl(null);
    setAudioError(null);
    readRecordingAudio(rec.id)
      .then((buf) => {
        if (cancelled) return;
        url = URL.createObjectURL(new Blob([buf], { type: "audio/wav" }));
        setAudioUrl(url);
      })
      .catch((e) => {
        if (!cancelled) setAudioError(errMsg(e));
      });
    return () => {
      cancelled = true;
      if (url) URL.revokeObjectURL(url);
    };
  }, [rec.id]);

  const saveName = async () => {
    setEditing(false);
    if (name.trim() && name !== rec.name) {
      await renameRecording(rec.id, name.trim());
      onRenamed();
    } else {
      setName(rec.name);
    }
  };

  return (
    <div className="detail">
      <div className="detail-head">
        {editing ? (
          <input
            className="title-input"
            value={name}
            autoFocus
            onChange={(e) => setName(e.target.value)}
            onBlur={saveName}
            onKeyDown={(e) => {
              if (e.key === "Enter") saveName();
              if (e.key === "Escape") {
                setName(rec.name);
                setEditing(false);
              }
            }}
          />
        ) : (
          <h2
            className="detail-title"
            onClick={() => setEditing(true)}
            title="クリックで編集"
          >
            {rec.name}
          </h2>
        )}

        <div className="detail-actions">
          <button className="btn ghost danger" onClick={onDelete}>
            削除
          </button>
        </div>
      </div>

      <div className="detail-meta muted">
        <span>{formatDate(rec.createdAt)}</span>
        <span>·</span>
        <span>{formatDuration(rec.durationMs)}</span>
        {rec.sizeBytes > 0 && (
          <>
            <span>·</span>
            <span>{formatBytes(rec.sizeBytes)}</span>
          </>
        )}
        <span className="chip">
          {rec.source === "import" ? "インポート" : "録音"}
        </span>
      </div>

      {audioUrl && (
        <audio className="audio-player" controls src={audioUrl} preload="none" />
      )}
      {audioError && (
        <div className="error-box small">
          音声ファイルを読み込めませんでした: {audioError}
        </div>
      )}

      <div className="recording-transcribe">
        <h3 className="segments-title muted">文字起こし</h3>
        <TranscribePanel recordingId={rec.id} />

        {rec.transcriptionCount > 0 && rec.latestTranscriptionId && (
          <p className="muted small-note">
            この録音から {rec.transcriptionCount} 件の文字起こしがあります。
            <button
              className="btn link"
              onClick={() => openTranscription(rec.latestTranscriptionId!)}
            >
              最新を履歴で開く
            </button>
          </p>
        )}
      </div>
    </div>
  );
}
