//! SQLite persistence layer: connection management + schema migrations.
//!
//! The full schema (transcriptions, segments, FTS5) from the spec (§6) is
//! created up front in migration v1 so later phases only add data, not tables.
//! Migrations are versioned via the `user_version` PRAGMA and applied in order,
//! so an existing user's DB is upgraded incrementally.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::error::{AppError, AppResult};

/// Managed Tauri state wrapping the single app database connection.
pub struct Db {
    conn: Mutex<Connection>,
    path: PathBuf,
}

impl Db {
    /// Open (creating if needed) the database at `path`, apply migrations, and
    /// return the managed handle.
    pub fn open(path: &Path) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;

        // Pragmas: WAL for concurrent read during long writes, enforce FKs so
        // segment rows cascade-delete with their transcription.
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;

        let db = Db {
            conn: Mutex::new(conn),
            path: path.to_path_buf(),
        };
        db.migrate()?;
        Ok(db)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Run a closure with the locked connection. Panics only if a previous
    /// holder panicked while holding the lock (poisoned); acceptable for a
    /// single-process desktop app.
    pub fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> AppResult<T>) -> AppResult<T> {
        let guard = self.conn.lock().expect("db mutex poisoned");
        f(&guard)
    }

    /// Current schema version stored in `PRAGMA user_version`.
    fn schema_version(conn: &Connection) -> AppResult<i64> {
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        Ok(v)
    }

    /// Apply all migrations newer than the DB's current `user_version`.
    fn migrate(&self) -> AppResult<()> {
        self.with_conn(|conn| {
            let current = Self::schema_version(conn)?;
            let migrations = MIGRATIONS;
            for (idx, sql) in migrations.iter().enumerate() {
                let target = (idx as i64) + 1;
                if current < target {
                    tracing::info!("applying DB migration v{target}");
                    conn.execute_batch(sql)?;
                    // user_version doesn't accept bound params; format is safe
                    // because `target` is a controlled integer.
                    conn.pragma_update(None, "user_version", target)?;
                }
            }
            Ok(())
        })
    }
}

// ---- Domain records + CRUD (Phase 2+) -------------------------------------

/// One timestamped transcript segment.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub idx: i64,
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

/// A full transcription ready to persist (with its segments).
pub struct NewTranscription {
    pub id: String,
    pub title: String,
    pub text: String,
    pub language: Option<String>,
    pub model: String,
    pub audio_path: String,
    pub duration_ms: i64,
    pub created_at: i64,
    pub updated_at: i64,
    pub recording_id: Option<String>,
    pub segments: Vec<Segment>,
}

/// Row shown in the history list.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionSummary {
    pub id: String,
    pub title: String,
    pub language: Option<String>,
    pub model: String,
    pub duration_ms: i64,
    pub created_at: i64,
    /// Short preview of the body for the list.
    pub snippet: String,
}

/// Full detail for the history detail view.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptionDetail {
    pub id: String,
    pub title: String,
    pub text: String,
    pub language: Option<String>,
    pub model: String,
    pub audio_path: String,
    pub duration_ms: i64,
    pub created_at: i64,
    pub updated_at: i64,
    pub recording_id: Option<String>,
    pub segments: Vec<Segment>,
}

// ---- Recordings ------------------------------------------------------------
//
// A recording is the audio artifact itself: captured from the mic or imported
// from a file, always stored as a canonical 16 kHz mono WAV under
// `app_data_dir/recordings`. It exists independently of any transcription — the
// user picks one from the list and transcribes it (zero, one, or many times).

/// A recording ready to persist.
pub struct NewRecording {
    pub id: String,
    pub name: String,
    pub audio_path: String,
    pub duration_ms: i64,
    pub size_bytes: i64,
    /// "mic" (captured here) or "import" (brought in from a file).
    pub source: String,
    pub created_at: i64,
}

/// A recording as shown in the recordings list.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    pub id: String,
    pub name: String,
    pub audio_path: String,
    pub duration_ms: i64,
    pub size_bytes: i64,
    pub source: String,
    pub created_at: i64,
    /// How many transcriptions have been produced from this recording.
    pub transcription_count: i64,
    /// The newest of those, so the list can jump straight to it.
    pub latest_transcription_id: Option<String>,
}

impl Db {
    /// Insert a transcription and its segments atomically.
    pub fn insert_transcription(&self, t: &NewTranscription) -> AppResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO transcriptions
                 (id,title,text,language,model,audio_path,duration_ms,created_at,updated_at,recording_id)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                params![
                    t.id,
                    t.title,
                    t.text,
                    t.language,
                    t.model,
                    t.audio_path,
                    t.duration_ms,
                    t.created_at,
                    t.updated_at,
                    t.recording_id
                ],
            )?;
            {
                let mut stmt = conn.prepare(
                    "INSERT INTO segments
                     (id,transcription_id,idx,start_ms,end_ms,text)
                     VALUES (?1,?2,?3,?4,?5,?6)",
                )?;
                for s in &t.segments {
                    // Segment ids are deterministic within a transcription.
                    let sid = format!("{}:{}", t.id, s.idx);
                    stmt.execute(params![sid, t.id, s.idx, s.start_ms, s.end_ms, s.text])?;
                }
            }
            Ok(())
        })
    }

    /// List summaries, newest first. When `query` is set, full-text search over
    /// title + body via FTS5; otherwise a plain recent list.
    pub fn list_transcriptions(
        &self,
        query: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> AppResult<Vec<TranscriptionSummary>> {
        self.with_conn(|conn| {
            let mut rows = Vec::new();
            let map = |r: &rusqlite::Row| -> rusqlite::Result<TranscriptionSummary> {
                let text: String = r.get("text")?;
                Ok(TranscriptionSummary {
                    id: r.get("id")?,
                    title: r.get("title")?,
                    language: r.get("language")?,
                    model: r.get("model")?,
                    duration_ms: r.get("duration_ms")?,
                    created_at: r.get("created_at")?,
                    snippet: snippet_of(&text),
                })
            };

            match query.map(str::trim).filter(|q| !q.is_empty()) {
                Some(q) => {
                    let fts = fts_query(q);
                    let mut stmt = conn.prepare(
                        "SELECT t.* FROM transcriptions t
                         JOIN transcriptions_fts f ON f.rowid = t.rowid
                         WHERE transcriptions_fts MATCH ?1
                         ORDER BY t.created_at DESC
                         LIMIT ?2 OFFSET ?3",
                    )?;
                    let it = stmt.query_map(params![fts, limit, offset], map)?;
                    for r in it {
                        rows.push(r?);
                    }
                }
                None => {
                    let mut stmt = conn.prepare(
                        "SELECT * FROM transcriptions
                         ORDER BY created_at DESC LIMIT ?1 OFFSET ?2",
                    )?;
                    let it = stmt.query_map(params![limit, offset], map)?;
                    for r in it {
                        rows.push(r?);
                    }
                }
            }
            Ok(rows)
        })
    }

    pub fn get_transcription(&self, id: &str) -> AppResult<TranscriptionDetail> {
        self.with_conn(|conn| {
            let detail = conn
                .query_row(
                    "SELECT * FROM transcriptions WHERE id = ?1",
                    params![id],
                    |r| {
                        Ok(TranscriptionDetail {
                            id: r.get("id")?,
                            title: r.get("title")?,
                            text: r.get("text")?,
                            language: r.get("language")?,
                            model: r.get("model")?,
                            audio_path: r.get("audio_path")?,
                            duration_ms: r.get("duration_ms")?,
                            created_at: r.get("created_at")?,
                            updated_at: r.get("updated_at")?,
                            recording_id: r.get("recording_id")?,
                            segments: Vec::new(),
                        })
                    },
                )
                .optional()?
                .ok_or_else(|| AppError::NotFound(format!("transcription {id}")))?;

            let mut stmt = conn.prepare(
                "SELECT idx,start_ms,end_ms,text FROM segments
                 WHERE transcription_id = ?1 ORDER BY idx",
            )?;
            let segments = stmt
                .query_map(params![id], |r| {
                    Ok(Segment {
                        idx: r.get(0)?,
                        start_ms: r.get(1)?,
                        end_ms: r.get(2)?,
                        text: r.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            Ok(TranscriptionDetail { segments, ..detail })
        })
    }

    pub fn update_title(&self, id: &str, title: &str, updated_at: i64) -> AppResult<()> {
        let n = self.with_conn(|conn| {
            Ok(conn.execute(
                "UPDATE transcriptions SET title = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, title, updated_at],
            )?)
        })?;
        if n == 0 {
            return Err(AppError::NotFound(format!("transcription {id}")));
        }
        Ok(())
    }

    /// Delete a transcription (segments cascade). The audio file is *not*
    /// removed: it belongs to the recording, which may have other transcriptions
    /// and outlives them all until the user deletes it from the recordings list.
    pub fn delete_transcription(&self, id: &str) -> AppResult<()> {
        let n = self.with_conn(|conn| {
            Ok(conn.execute("DELETE FROM transcriptions WHERE id = ?1", params![id])?)
        })?;
        if n == 0 {
            return Err(AppError::NotFound(format!("transcription {id}")));
        }
        Ok(())
    }

    // ---- Recordings --------------------------------------------------------

    pub fn insert_recording(&self, r: &NewRecording) -> AppResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO recordings
                 (id,name,audio_path,duration_ms,size_bytes,source,created_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![
                    r.id,
                    r.name,
                    r.audio_path,
                    r.duration_ms,
                    r.size_bytes,
                    r.source,
                    r.created_at
                ],
            )?;
            Ok(())
        })
    }

    /// Recordings newest first, each carrying its transcription count and the
    /// newest transcription's id. `query` filters by name (case-insensitive
    /// substring) — the list is small, so LIKE is enough; FTS stays for the
    /// transcript bodies.
    pub fn list_recordings(&self, query: Option<&str>) -> AppResult<Vec<Recording>> {
        self.with_conn(|conn| {
            let like = match query.map(str::trim).filter(|q| !q.is_empty()) {
                Some(q) => format!("%{}%", like_escape(q)),
                None => "%".to_string(),
            };
            let mut stmt = conn.prepare(RECORDING_SELECT)?;
            let rows = stmt
                .query_map(params![like], map_recording)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
    }

    pub fn get_recording(&self, id: &str) -> AppResult<Recording> {
        self.with_conn(|conn| {
            conn.query_row(RECORDING_SELECT_ONE, params![id], map_recording)
                .optional()?
                .ok_or_else(|| AppError::NotFound(format!("recording {id}")))
        })
    }

    pub fn rename_recording(&self, id: &str, name: &str) -> AppResult<()> {
        let n = self.with_conn(|conn| {
            Ok(conn.execute(
                "UPDATE recordings SET name = ?2 WHERE id = ?1",
                params![id, name],
            )?)
        })?;
        if n == 0 {
            return Err(AppError::NotFound(format!("recording {id}")));
        }
        Ok(())
    }

    /// Delete a recording row and return its audio path so the caller can remove
    /// the file. Transcriptions made from it survive (their `recording_id` is
    /// nulled by the FK) — the transcript is the artifact worth keeping, and the
    /// user may well be deleting the recording to reclaim the disk space.
    pub fn delete_recording(&self, id: &str) -> AppResult<String> {
        self.with_conn(|conn| {
            let audio_path: String = conn
                .query_row(
                    "SELECT audio_path FROM recordings WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| AppError::NotFound(format!("recording {id}")))?;
            conn.execute("DELETE FROM recordings WHERE id = ?1", params![id])?;
            Ok(audio_path)
        })
    }

    /// Read/write a JSON settings value (Phase 5).
    #[allow(dead_code)]
    pub fn get_setting(&self, key: &str) -> AppResult<Option<String>> {
        self.with_conn(|conn| {
            Ok(conn
                .query_row(
                    "SELECT value FROM settings WHERE key = ?1",
                    params![key],
                    |r| r.get(0),
                )
                .optional()?)
        })
    }

    #[allow(dead_code)]
    pub fn set_setting(&self, key: &str, value: &str) -> AppResult<()> {
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO settings(key,value) VALUES(?1,?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
            Ok(())
        })
    }
}

/// A recording plus its transcription rollup, filtered by name (`?1` is a LIKE
/// pattern; pass `%` to match everything). The correlated subqueries keep this
/// to one round-trip; the recordings list is small (hundreds, not millions).
const RECORDING_SELECT: &str = "
    SELECT r.*,
           (SELECT count(*) FROM transcriptions t WHERE t.recording_id = r.id)
               AS transcription_count,
           (SELECT t.id FROM transcriptions t WHERE t.recording_id = r.id
            ORDER BY t.created_at DESC LIMIT 1)
               AS latest_transcription_id
    FROM recordings r
    WHERE r.name LIKE ?1 ESCAPE '\\'
    ORDER BY r.created_at DESC";

const RECORDING_SELECT_ONE: &str = "
    SELECT r.*,
           (SELECT count(*) FROM transcriptions t WHERE t.recording_id = r.id)
               AS transcription_count,
           (SELECT t.id FROM transcriptions t WHERE t.recording_id = r.id
            ORDER BY t.created_at DESC LIMIT 1)
               AS latest_transcription_id
    FROM recordings r
    WHERE r.id = ?1";

fn map_recording(r: &rusqlite::Row) -> rusqlite::Result<Recording> {
    Ok(Recording {
        id: r.get("id")?,
        name: r.get("name")?,
        audio_path: r.get("audio_path")?,
        duration_ms: r.get("duration_ms")?,
        size_bytes: r.get("size_bytes")?,
        source: r.get("source")?,
        created_at: r.get("created_at")?,
        transcription_count: r.get("transcription_count")?,
        latest_transcription_id: r.get("latest_transcription_id")?,
    })
}

/// Escape LIKE wildcards so a name search for "50%" doesn't match everything.
/// Pairs with `ESCAPE '\'` in the query.
fn like_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Build a safe FTS5 MATCH expression from user input: split into tokens and
/// quote each as a phrase with a prefix wildcard, so arbitrary punctuation in
/// the query can't break the FTS grammar.
fn fts_query(input: &str) -> String {
    let tokens: Vec<String> = input
        .split_whitespace()
        .map(|t| t.replace('"', ""))
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{t}\"*"))
        .collect();
    if tokens.is_empty() {
        "\"\"".to_string()
    } else {
        tokens.join(" ")
    }
}

/// First ~120 chars of the body on a single line, for list previews.
fn snippet_of(text: &str) -> String {
    let one_line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut s: String = one_line.chars().take(120).collect();
    if one_line.chars().count() > 120 {
        s.push('…');
    }
    s
}

/// Ordered list of migrations. Index 0 => schema v1. Append new migrations to
/// the end; never edit an already-shipped entry.
const MIGRATIONS: &[&str] = &[
    // ---- v1: initial schema -------------------------------------------------
    r#"
    CREATE TABLE transcriptions (
        id            TEXT PRIMARY KEY,
        title         TEXT NOT NULL,
        text          TEXT NOT NULL,
        language      TEXT,
        model         TEXT NOT NULL,
        audio_path    TEXT NOT NULL,
        duration_ms   INTEGER NOT NULL,
        created_at    INTEGER NOT NULL,
        updated_at    INTEGER NOT NULL
    );

    CREATE TABLE segments (
        id                TEXT PRIMARY KEY,
        transcription_id  TEXT NOT NULL REFERENCES transcriptions(id) ON DELETE CASCADE,
        idx               INTEGER NOT NULL,
        start_ms          INTEGER NOT NULL,
        end_ms            INTEGER NOT NULL,
        text              TEXT NOT NULL
    );
    CREATE INDEX idx_segments_transcription
        ON segments(transcription_id, idx);

    CREATE INDEX idx_transcriptions_created
        ON transcriptions(created_at DESC);

    -- Full-text search over title + body, kept in sync via triggers below.
    -- content='transcriptions' makes this an external-content FTS table that
    -- stores no duplicate text; content_rowid maps to transcriptions.rowid.
    CREATE VIRTUAL TABLE transcriptions_fts USING fts5(
        title,
        text,
        content='transcriptions',
        content_rowid='rowid'
    );

    CREATE TRIGGER transcriptions_ai AFTER INSERT ON transcriptions BEGIN
        INSERT INTO transcriptions_fts(rowid, title, text)
        VALUES (new.rowid, new.title, new.text);
    END;

    CREATE TRIGGER transcriptions_ad AFTER DELETE ON transcriptions BEGIN
        INSERT INTO transcriptions_fts(transcriptions_fts, rowid, title, text)
        VALUES ('delete', old.rowid, old.title, old.text);
    END;

    CREATE TRIGGER transcriptions_au AFTER UPDATE ON transcriptions BEGIN
        INSERT INTO transcriptions_fts(transcriptions_fts, rowid, title, text)
        VALUES ('delete', old.rowid, old.title, old.text);
        INSERT INTO transcriptions_fts(rowid, title, text)
        VALUES (new.rowid, new.title, new.text);
    END;

    -- App settings as key/value JSON (Phase 5 reads/writes this).
    CREATE TABLE settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    "#,
    // ---- v2: recordings become first-class ----------------------------------
    // Audio is no longer a by-product of transcribing: it's captured (or
    // imported), saved, listed, and *then* transcribed on demand — possibly more
    // than once. A transcription now points back at the recording it came from
    // (ON DELETE SET NULL: deleting the audio keeps the transcript).
    //
    // Existing rows are backfilled so a user upgrading from v1 finds their past
    // audio already in the new list. size_bytes is 0 for those — unknown, and
    // the UI omits it rather than stat'ing every file on every list.
    r#"
    CREATE TABLE recordings (
        id           TEXT PRIMARY KEY,
        name         TEXT NOT NULL,
        audio_path   TEXT NOT NULL,
        duration_ms  INTEGER NOT NULL,
        size_bytes   INTEGER NOT NULL,
        source       TEXT NOT NULL,
        created_at   INTEGER NOT NULL
    );
    CREATE INDEX idx_recordings_created ON recordings(created_at DESC);

    ALTER TABLE transcriptions
        ADD COLUMN recording_id TEXT REFERENCES recordings(id) ON DELETE SET NULL;
    CREATE INDEX idx_transcriptions_recording ON transcriptions(recording_id);

    INSERT INTO recordings (id,name,audio_path,duration_ms,size_bytes,source,created_at)
        SELECT id, title, audio_path, duration_ms, 0, 'mic', created_at
        FROM transcriptions;
    UPDATE transcriptions SET recording_id = id;
    "#,
];

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::atomic::{AtomicU64, Ordering};

    /// Unique temp DB path per call so parallel tests don't share a file.
    fn temp_db_path() -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut p = std::env::temp_dir();
        p.push(format!(
            "whisper_notes_test_{}_{}.sqlite",
            std::process::id(),
            n
        ));
        // Remove the db and its WAL/SHM sidecars from any prior run.
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{}", p.display(), suffix));
        }
        p
    }

    fn temp_db() -> Db {
        Db::open(&temp_db_path()).expect("open db")
    }

    #[test]
    fn migrations_bring_schema_to_latest() {
        let db = temp_db();
        db.with_conn(|c| {
            let v = Db::schema_version(c)?;
            assert_eq!(v, MIGRATIONS.len() as i64);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn fts_syncs_on_insert_and_search_matches() {
        let db = temp_db();
        db.with_conn(|c| {
            c.execute(
                "INSERT INTO transcriptions
                 (id,title,text,language,model,audio_path,duration_ms,created_at,updated_at)
                 VALUES ('t1','Hello world','the quick brown fox',NULL,'base','a.wav',1000,0,0)",
                [],
            )?;
            let n: i64 = c.query_row(
                "SELECT count(*) FROM transcriptions_fts WHERE transcriptions_fts MATCH 'brown'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(n, 1);
            Ok(())
        })
        .unwrap();
    }

    fn mk(id: &str, title: &str, text: &str) -> NewTranscription {
        NewTranscription {
            id: id.into(),
            title: title.into(),
            text: text.into(),
            language: Some("en".into()),
            model: "ggml-base".into(),
            audio_path: format!("{id}.wav"),
            duration_ms: 1000,
            created_at: 0,
            updated_at: 0,
            recording_id: None,
            segments: vec![Segment {
                idx: 0,
                start_ms: 0,
                end_ms: 1000,
                text: text.into(),
            }],
        }
    }

    #[test]
    fn insert_list_search_and_delete_roundtrip() {
        let db = temp_db();
        db.insert_transcription(&mk("a", "Sprint planning", "we discussed the roadmap"))
            .unwrap();
        db.insert_transcription(&mk("b", "Grocery list", "buy milk and eggs"))
            .unwrap();

        // Plain list: newest first, both present.
        let all = db.list_transcriptions(None, 100, 0).unwrap();
        assert_eq!(all.len(), 2);

        // FTS search by body term.
        let hits = db.list_transcriptions(Some("roadmap"), 100, 0).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "a");

        // FTS search by title term, prefix match.
        let hits2 = db.list_transcriptions(Some("groc"), 100, 0).unwrap();
        assert_eq!(hits2.len(), 1);
        assert_eq!(hits2[0].id, "b");

        // Detail includes segments.
        let detail = db.get_transcription("a").unwrap();
        assert_eq!(detail.segments.len(), 1);

        // Title update reflected in search.
        db.update_title("a", "Quarterly review", 5).unwrap();
        assert_eq!(db.get_transcription("a").unwrap().title, "Quarterly review");
        assert_eq!(
            db.list_transcriptions(Some("quarterly"), 100, 0)
                .unwrap()
                .len(),
            1
        );

        // Delete removes the row + FTS entry.
        db.delete_transcription("a").unwrap();
        assert_eq!(db.list_transcriptions(None, 100, 0).unwrap().len(), 1);
        assert!(db.get_transcription("a").is_err());
    }

    fn mk_rec(id: &str, name: &str) -> NewRecording {
        NewRecording {
            id: id.into(),
            name: name.into(),
            audio_path: format!("{id}.wav"),
            duration_ms: 5000,
            size_bytes: 160_044,
            source: "mic".into(),
            created_at: 0,
        }
    }

    #[test]
    fn recordings_roundtrip_with_transcription_rollup() {
        let db = temp_db();
        db.insert_recording(&mk_rec("r1", "朝会 2026-07-13")).unwrap();
        db.insert_recording(&mk_rec("r2", "インタビュー")).unwrap();

        let all = db.list_recordings(None).unwrap();
        assert_eq!(all.len(), 2);
        assert!(all.iter().all(|r| r.transcription_count == 0));
        assert!(all.iter().all(|r| r.latest_transcription_id.is_none()));

        // Name filter.
        let hits = db.list_recordings(Some("朝会")).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "r1");

        // Transcribing the same recording twice rolls up on the row.
        let mut t1 = mk("a", "First pass", "hello");
        t1.recording_id = Some("r1".into());
        t1.created_at = 10;
        db.insert_transcription(&t1).unwrap();
        let mut t2 = mk("b", "Second pass", "hello again");
        t2.recording_id = Some("r1".into());
        t2.created_at = 20;
        db.insert_transcription(&t2).unwrap();

        let r1 = db.get_recording("r1").unwrap();
        assert_eq!(r1.transcription_count, 2);
        assert_eq!(r1.latest_transcription_id.as_deref(), Some("b"));

        db.rename_recording("r1", "定例朝会").unwrap();
        assert_eq!(db.get_recording("r1").unwrap().name, "定例朝会");

        // Deleting the recording frees the audio but keeps the transcripts,
        // with their link nulled out.
        let path = db.delete_recording("r1").unwrap();
        assert_eq!(path, "r1.wav");
        assert!(db.get_recording("r1").is_err());
        assert_eq!(db.list_transcriptions(None, 100, 0).unwrap().len(), 2);
        assert!(db.get_transcription("a").unwrap().recording_id.is_none());
    }

    #[test]
    fn recording_name_search_escapes_like_wildcards() {
        let db = temp_db();
        db.insert_recording(&mk_rec("r1", "plain")).unwrap();
        db.insert_recording(&mk_rec("r2", "100% done")).unwrap();
        // "%" must be a literal, not a wildcard that matches every row.
        let hits = db.list_recordings(Some("100%")).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "r2");
    }

    #[test]
    fn search_with_punctuation_does_not_break() {
        let db = temp_db();
        db.insert_transcription(&mk("a", "Notes", "hello world"))
            .unwrap();
        // Punctuation-only / messy query must not error the FTS grammar.
        assert!(db.list_transcriptions(Some("\"()*:"), 100, 0).is_ok());
        assert!(db.list_transcriptions(Some("hello"), 100, 0).unwrap().len() == 1);
    }

    #[test]
    fn reopening_is_idempotent() {
        let db = temp_db();
        let path = db.path().to_path_buf();
        drop(db);
        // Second open must not error re-running migrations.
        let db2 = Db::open(&path).expect("reopen");
        db2.with_conn(|c| {
            assert_eq!(Db::schema_version(c)?, MIGRATIONS.len() as i64);
            Ok(())
        })
        .unwrap();
    }
}
