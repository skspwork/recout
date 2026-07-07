import { useEffect, useState } from "react";
import { getAppInfo, getSettings, listModels, updateSettings } from "../api";
import type { AppInfo, ModelInfo, Settings as SettingsType } from "../types";

const LANGUAGES = [
  { code: "auto", label: "自動判定" },
  { code: "ja", label: "日本語" },
  { code: "en", label: "英語" },
  { code: "zh", label: "中国語" },
  { code: "ko", label: "韓国語" },
];

export default function Settings() {
  const [settings, setSettings] = useState<SettingsType | null>(null);
  const [models, setModels] = useState<ModelInfo[]>([]);
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    getSettings().then(setSettings).catch((e) => setError(String(e)));
    listModels()
      .then((all) => setModels(all.filter((m) => m.installed)))
      .catch(() => undefined);
    getAppInfo().then(setInfo).catch(() => undefined);
  }, []);

  const save = async (next: SettingsType) => {
    setSettings(next);
    try {
      await updateSettings(next);
      setSaved(true);
      window.setTimeout(() => setSaved(false), 1500);
    } catch (e) {
      setError(String(e));
    }
  };

  if (!settings) {
    return (
      <div className="screen">
        <div className="screen-head">
          <h2>設定</h2>
        </div>
        <p className="muted">{error ?? "読み込み中…"}</p>
      </div>
    );
  }

  return (
    <div className="screen settings-screen">
      <div className="screen-head">
        <h2>設定</h2>
        {saved && <span className="badge ok">● 保存しました</span>}
      </div>

      {error && <div className="error-box">{error}</div>}

      <div className="settings-group">
        <div className="setting-row">
          <div className="setting-label">
            <div className="setting-name">既定のモデル</div>
            <div className="setting-desc muted">
              録音・取り込み時に最初から選ばれるモデル。
            </div>
          </div>
          <select
            value={settings.defaultModel ?? ""}
            onChange={(e) =>
              save({ ...settings, defaultModel: e.target.value || null })
            }
          >
            <option value="">（最初にインストール済みのもの）</option>
            {models.map((m) => (
              <option key={m.name} value={m.name}>
                {m.label}
              </option>
            ))}
          </select>
        </div>

        <div className="setting-row">
          <div className="setting-label">
            <div className="setting-name">既定の言語</div>
            <div className="setting-desc muted">未指定なら自動判定します。</div>
          </div>
          <select
            value={settings.defaultLanguage}
            onChange={(e) =>
              save({ ...settings, defaultLanguage: e.target.value })
            }
          >
            {LANGUAGES.map((l) => (
              <option key={l.code} value={l.code}>
                {l.label}
              </option>
            ))}
          </select>
        </div>

        <div className="setting-row">
          <div className="setting-label">
            <div className="setting-name">スレッド数</div>
            <div className="setting-desc muted">
              空欄で whisper.cpp の既定値を使用します。
            </div>
          </div>
          <input
            type="number"
            min={1}
            max={64}
            className="num-input"
            value={settings.threads ?? ""}
            placeholder="自動"
            onChange={(e) => {
              const v = e.target.value ? parseInt(e.target.value, 10) : null;
              save({ ...settings, threads: Number.isNaN(v as number) ? null : v });
            }}
          />
        </div>

        <div className="setting-row">
          <div className="setting-label">
            <div className="setting-name">起動時に更新を確認</div>
            <div className="setting-desc muted">
              新しいバージョンがあれば起動時に通知します。
            </div>
          </div>
          <label className="switch">
            <input
              type="checkbox"
              checked={settings.autoUpdate}
              onChange={(e) =>
                save({ ...settings, autoUpdate: e.target.checked })
              }
            />
            <span className="switch-track" />
          </label>
        </div>

        <div className="setting-row">
          <div className="setting-label">
            <div className="setting-name">更新を確認</div>
            <div className="setting-desc muted">
              今すぐ最新バージョンを確認します。
            </div>
          </div>
          <button
            className="btn ghost"
            onClick={() => window.dispatchEvent(new Event("check-updates"))}
          >
            確認する
          </button>
        </div>
      </div>

      {info && (
        <div className="settings-group">
          <div className="setting-row">
            <div className="setting-label">
              <div className="setting-name">保存先</div>
              <div className="setting-desc muted mono">{info.dataDir}</div>
            </div>
          </div>
          <div className="setting-row">
            <div className="setting-label">
              <div className="setting-name">バージョン</div>
              <div className="setting-desc muted">v{info.appVersion}</div>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
