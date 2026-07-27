import { useEffect, useState } from "react";
import { listInputDevices } from "../api";
import type { DeviceInfo } from "../types";
import { formatDuration } from "../lib/format";
import { useSession } from "../lib/session";

/** Default name for a new recording: "録音 2026-07-13 15:04". */
function defaultName(d: Date): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  return `録音 ${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(
    d.getDate(),
  )} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export default function Recorder() {
  const {
    phase,
    rms,
    elapsed,
    recError,
    beginRecording,
    togglePauseRecording,
    finishRecording,
  } = useSession();

  const [devices, setDevices] = useState<DeviceInfo[]>([]);
  const [device, setDevice] = useState<string>("");
  const [name, setName] = useState("");
  const [configError, setConfigError] = useState<string | null>(null);

  useEffect(() => {
    listInputDevices()
      .then((ds) => {
        setDevices(ds);
        const def = ds.find((d) => d.isDefault) ?? ds[0];
        if (def) setDevice(def.id);
      })
      .catch((e) => setConfigError(String(e)));
  }, []);

  const begin = () => {
    // Stamp the name at the moment recording starts, not when it ends.
    if (!name.trim()) setName(defaultName(new Date()));
    beginRecording(device || null);
  };

  const finish = async () => {
    await finishRecording(name.trim() || defaultName(new Date()));
    setName("");
  };

  const recording = phase === "recording" || phase === "paused";

  return (
    <div className="screen recorder-screen">
      <div className="screen-head">
        <div>
          <h2>録音</h2>
          <p className="muted">
            録音は音声ファイルとして保存されます。文字起こしは「録音一覧」から
            録音を選んで実行します。
          </p>
        </div>
      </div>

      <div className="recorder-card">
        <div className="recorder-controls">
          <label className="field">
            <span className="field-label">マイク</span>
            <select
              value={device}
              onChange={(e) => setDevice(e.target.value)}
              disabled={recording || phase === "saving"}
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

          <label className="field grow">
            <span className="field-label">名前</span>
            <input
              type="text"
              value={name}
              placeholder={defaultName(new Date())}
              onChange={(e) => setName(e.target.value)}
              disabled={phase === "saving"}
            />
          </label>
        </div>

        <div className="recorder-stage">
          <div className={`timer ${phase === "paused" ? "paused" : ""}`}>
            {formatDuration(elapsed)}
          </div>

          <div className="meter">
            <div
              className="meter-fill"
              style={{ width: `${Math.min(100, Math.round(rms * 300))}%` }}
            />
          </div>

          <div className="recorder-buttons">
            {phase === "saving" ? (
              <span className="muted">保存中…</span>
            ) : recording ? (
              <>
                <button className="btn ghost" onClick={togglePauseRecording}>
                  {phase === "paused" ? "▶ 再開" : "❚❚ 一時停止"}
                </button>
                <button className="btn record-btn stop" onClick={finish}>
                  ■ 停止して保存
                </button>
              </>
            ) : (
              <button className="btn record-btn" onClick={begin}>
                ● 録音開始
              </button>
            )}
          </div>

          {phase === "paused" && <p className="muted small-note">一時停止中</p>}
        </div>
      </div>

      {(recError ?? configError) && (
        <div className="error-box">{recError ?? configError}</div>
      )}
    </div>
  );
}
