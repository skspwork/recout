import { useEffect, useState } from "react";
import { getAppInfo } from "./api";
import type { AppInfo } from "./types";
import ModelManager from "./components/ModelManager";
import History from "./components/History";
import Recorder from "./components/Recorder";
import Settings from "./components/Settings";
import UpdateManager from "./components/UpdateManager";

type Tab = "record" | "history" | "models" | "settings";

const NAV: { id: Tab; label: string; icon: string }[] = [
  { id: "record", label: "録音", icon: "●" },
  { id: "history", label: "履歴", icon: "☰" },
  { id: "models", label: "モデル", icon: "▤" },
  { id: "settings", label: "設定", icon: "⚙" },
];

export default function App() {
  const [tab, setTab] = useState<Tab>("history");
  const [info, setInfo] = useState<AppInfo | null>(null);

  useEffect(() => {
    getAppInfo().then(setInfo).catch(() => undefined);
  }, []);

  return (
    <div className="app-shell">
      <aside className="sidebar">
        <div className="brand">
          <div className="app-logo">W</div>
          <div className="brand-text">
            <span className="app-title">Whisper Notes</span>
            {info && <span className="app-version">v{info.appVersion}</span>}
          </div>
        </div>
        <nav className="nav">
          {NAV.map((n) => (
            <button
              key={n.id}
              className={`nav-item ${tab === n.id ? "active" : ""}`}
              onClick={() => setTab(n.id)}
            >
              <span className="nav-icon">{n.icon}</span>
              {n.label}
            </button>
          ))}
        </nav>
        <div className="sidebar-foot muted mono">
          {info ? `DB ● 初期化済み` : ""}
        </div>
      </aside>

      <main className="content">
        {tab === "models" && <ModelManager />}
        {tab === "record" && <Recorder onSaved={() => setTab("history")} />}
        {tab === "history" && <History />}
        {tab === "settings" && <Settings />}
      </main>

      <UpdateManager />
    </div>
  );
}

