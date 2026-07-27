# Whisper Notes

Record audio, transcribe it **locally** with Whisper (via `whisper.cpp`), and
search, edit, and export your transcript history. Cross-platform desktop app
(Windows / macOS) built with **Tauri v2 + React + TypeScript** and a **Rust**
backend. Audio never leaves your machine — no cloud, no per-minute billing,
works offline.

> Status: **Phase 0 complete** (project scaffold, typed error layer, tracing,
> SQLite schema + migrations). See [Implementation phases](#implementation-phases).

---

## Build prerequisites

Because transcription runs locally, the Rust backend compiles native code. Some
of this is needed now; some only once later phases pull in `whisper-rs`.

### Needed from Phase 0

| Tool | Windows | macOS |
|---|---|---|
| **Rust** (stable) | `winget install Rustlang.Rustup` | `curl https://sh.rustup.rs -sSf \| sh` |
| **Node.js** (LTS) | `winget install OpenJS.NodeJS.LTS` | `brew install node` |
| **C toolchain** (for bundled SQLite) | Visual Studio 2022 **Build Tools** with the *Desktop development with C++* workload | Xcode Command Line Tools (`xcode-select --install`) |

### Needed from Phase 2 (whisper-rs / whisper.cpp)

`whisper-rs` builds `whisper.cpp` from C/C++ **and** generates bindings with
`bindgen`, so it needs both CMake and libclang:

| Tool | Windows | macOS |
|---|---|---|
| **CMake** | `winget install Kitware.CMake` | `brew install cmake` |
| **LLVM / libclang** (for bindgen) | `winget install LLVM.LLVM` | included with Xcode CLT |

Then set `LIBCLANG_PATH` to the directory containing `libclang.dll`/`.dylib` if
bindgen can't find it automatically.

> **Note on `WHISPER_DONT_GENERATE_BINDINGS`:** the pre-generated bindings that
> ship with `whisper-rs` are **glibc/Linux-specific** and fail to compile on
> Windows MSVC (a `_IO_FILE` size assertion). On Windows you must let bindgen
> run (i.e. libclang is required); this flag is only a viable shortcut on Linux.

> **No-admin install (used on this dev machine):** if you can't elevate to
> install to `Program Files`, both tools are available as user-scoped Python
> wheels — `pip install --user cmake libclang` — then point the build at them:
> ```bash
> export PATH="$(python -c 'import cmake,os;print(os.path.join(os.path.dirname(cmake.__file__),"data","bin"))'):$PATH"
> export LIBCLANG_PATH="$(python -c 'import os,clang;print(os.path.join(os.path.dirname(clang.__file__),"native"))')"
> ```

GPU acceleration (Metal on macOS, CUDA/Vulkan on Windows) is deferred — the MVP
targets CPU first.

---

## Getting started (development)

```bash
npm install          # frontend deps
npm run tauri dev    # builds Rust backend + starts Vite, opens the app window
```

On first launch the app creates its database at the per-user app data dir:

- **Windows:** `%APPDATA%\app.whisper-notes.desktop\whisper-notes.sqlite`
- **macOS:** `~/Library/Application Support/app.whisper-notes.desktop/whisper-notes.sqlite`

The Phase 0 window shows the resolved data dir, DB path, and an "initialized"
badge to confirm the React ↔ Rust bridge and database are wired up.

### Useful commands

```bash
npm run typecheck                     # tsc --noEmit (frontend)
cd src-tauri && cargo test            # Rust unit tests (storage, migrations, FTS)
cd src-tauri && cargo clippy          # lints
cd src-tauri && cargo fmt --check     # formatting
```

---

## Project layout

```
whisper-notes/
├─ src/                 # Frontend (React + TS)
│  ├─ api/              # typed invoke() wrappers — UI calls only go through here
│  ├─ components/       # screens (added per phase)
│  ├─ types.ts          # DTOs shared with the Rust backend
│  ├─ App.tsx / main.tsx
│  └─ styles.css        # design tokens (light/dark)
├─ src-tauri/           # Backend (Rust)
│  └─ src/
│     ├─ main.rs        # binary entrypoint
│     ├─ lib.rs         # setup: tracing, plugins, DB init, command registration
│     ├─ commands.rs    # #[tauri::command] layer (thin orchestration)
│     ├─ storage.rs     # rusqlite: connection, migrations, CRUD, FTS
│     └─ error.rs       # AppError (thiserror + serde) surfaced to the frontend
├─ scripts/             # gen-icon.mjs, (bump-version.mjs added Phase 7)
└─ src-tauri/tauri.conf.json
```

---

## Implementation phases

- [x] **Phase 0** — Scaffold, error/logging foundation, SQLite schema + migrations.
- [x] **Phase 1** — Model catalog + download (progress) + list + delete.
- [x] **Phase 2** — File-input transcription (whisper-rs), segments, history.
- [x] **Phase 3** — Recording (cpal → 16 kHz mono WAV), meter/timer.
- [x] **Phase 3.5** — Recordings library: audio is saved first, then transcribed
      on demand from the list (a recording can be transcribed more than once).
- [x] **Phase 4** — History: FTS search, title edit, copy, export (txt/srt/md), playback, delete.
- [x] **Phase 5** — Settings (default model/language/threads, update toggle).
- [x] **Phase 6** — Auto-update (updater plugin, startup check, update dialog).
- [x] **Phase 7** — CI/CD (unsigned): tag-triggered release, version bump script.
- [ ] **Phase 8** — Code signing (macOS Developer ID, Windows via SignPath).

---

## Releasing

The release pipeline (`.github/workflows/release.yml`) builds Windows + macOS
(Intel & Apple Silicon) on a version tag, signs the update artifacts, creates a
GitHub Release, and publishes `latest.json` so existing installs auto-update.

**One-time setup:**

1. In `src-tauri/tauri.conf.json`, set the updater endpoint to your repo —
   replace `OWNER/REPO` in
   `https://github.com/OWNER/REPO/releases/latest/download/latest.json`.
2. Add these GitHub repo secrets (Settings → Secrets → Actions):
   - `TAURI_SIGNING_PRIVATE_KEY` — contents of `.tauri/whisper-notes.key`
     (generated with `npx tauri signer generate`; **never commit it**).
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` — its password (empty string if none).

   > Losing this key means you can no longer ship updates to existing users
   > (spec §14.6) — store it in a password manager.

**Cutting a release:**

```bash
node scripts/bump-version.mjs patch   # or minor | major | x.y.z
git commit -am "release vX.Y.Z"
git tag vX.Y.Z && git push --follow-tags
```

The tag triggers the build; existing users get the update on next launch (or via
Settings → 更新を確認).

> **Unsigned phase:** until OS code signing (Phase 8) is added, first-run shows
> an OS warning. Bypass it: **Windows** — "More info → Run anyway"; **macOS** —
> right-click the app → Open. Auto-update still works (it uses minisign, which is
> independent of OS code signing). Signing order matters later — see spec §11.3.

---

## License

TBD (must be an OSI-approved OSS license before applying for SignPath
Foundation code signing — see the implementation guide §11.2).
