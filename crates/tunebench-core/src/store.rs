use std::path::{Path, PathBuf};

use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};

use crate::feed::Feed;
use crate::import::ImportedChannel;
use crate::migrations::SCHEMA;

pub type Result<T> = std::result::Result<T, String>;

pub const DB_FILE: &str = "tunebench.db";

fn err(e: rusqlite::Error) -> String {
    e.to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    pub id: String,
    pub title: String,
    pub handle: Option<String>,
    pub enabled: bool,
    pub refreshed_ms: Option<i64>,
    pub refresh_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub video_id: String,
    pub channel_id: String,
    pub title: String,
    pub author: String,
    pub published_ms: i64,
    pub thumbnail: Option<String>,
    pub duration_ms: Option<i64>,
    pub listened_ms: Option<i64>,
    pub liked_ms: Option<i64>,
    pub unavailable: Option<String>,
}

impl Track {
    pub fn is_unheard(&self) -> bool {
        self.listened_ms.is_none()
    }

    pub fn is_playable(&self) -> bool {
        self.unavailable.is_none()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    Queue,
    History,
    Liked,
}

impl Context {
    fn key(self) -> &'static str {
        match self {
            Context::Queue => "queue",
            Context::History => "history",
            Context::Liked => "liked",
        }
    }

    fn from_key(k: &str) -> Context {
        match k {
            "liked" => Context::Liked,
            "history" => Context::History,
            _ => Context::Queue,
        }
    }

    fn anchor_sql(self) -> &'static str {
        match self {
            Context::Queue => "NULL",
            Context::History => "(SELECT listened_seq FROM tracks WHERE video_id = ?1)",
            Context::Liked => "(SELECT liked_ms FROM tracks WHERE video_id = ?1)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NowPlaying {
    pub track: Track,
    pub position_ms: i64,
    pub context: Context,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImportReport {
    pub added: usize,
    pub known: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FeedCache {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub fresh_until_ms: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FeedReport {
    pub new: usize,
    pub known: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbReport {
    pub path: PathBuf,
    pub schema: usize,
    pub latest: usize,
    pub integrity: String,
    pub channels: usize,
    pub enabled: usize,
    pub tracks: usize,
    pub unheard: usize,
    pub listened: usize,
    pub liked: usize,
    pub unavailable: usize,
}

const TRACK_COLS: &str = "t.video_id, t.channel_id, t.title, t.author, t.published_ms, t.thumbnail, t.duration_ms, t.listened_ms, t.liked_ms, t.unavailable_reason";

const NEXT_UNHEARD: &str = "SELECT t.video_id FROM tracks t JOIN channels c ON c.id = t.channel_id
     WHERE t.listened_ms IS NULL AND t.unavailable_ms IS NULL AND c.enabled = 1 AND t.video_id != ?1
     ORDER BY t.published_ms, t.video_id LIMIT 1";

fn track_row(r: &rusqlite::Row) -> rusqlite::Result<Track> {
    Ok(Track {
        video_id: r.get(0)?,
        channel_id: r.get(1)?,
        title: r.get(2)?,
        author: r.get(3)?,
        published_ms: r.get(4)?,
        thumbnail: r.get(5)?,
        duration_ms: r.get(6)?,
        listened_ms: r.get(7)?,
        liked_ms: r.get(8)?,
        unavailable: r.get(9)?,
    })
}

fn version_of(conn: &Connection) -> Result<usize> {
    conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
        .map(|v| v as usize)
        .map_err(err)
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(suffix);
    PathBuf::from(p)
}

pub struct Store {
    conn: Connection,
    path: PathBuf,
}

impl Store {
    pub fn open_default() -> Result<Store> {
        Store::open(&crate::paths::config_dir().join(DB_FILE))
    }

    pub fn open(path: &Path) -> Result<Store> {
        Store::open_at(path, SCHEMA, SCHEMA.len())
    }

    pub(crate) fn open_at(path: &Path, steps: &[&str], upto: usize) -> Result<Store> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
        )
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        let _: String = conn
            .pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))
            .map_err(err)?;
        conn.pragma_update(None, "synchronous", "FULL")
            .map_err(err)?;
        let store = Store {
            conn,
            path: path.to_path_buf(),
        };
        store.migrate(steps, upto)?;
        Ok(store)
    }

    fn migrate(&self, steps: &[&str], upto: usize) -> Result<()> {
        let have = version_of(&self.conn)?;
        if have > steps.len() {
            return Err(format!(
                "{} was written by a newer tunebench (schema {have}, this build knows {})",
                self.path.display(),
                steps.len()
            ));
        }
        if have >= upto {
            return Ok(());
        }
        if have > 0 {
            let target = sibling(&self.path, ".pre-migration");
            let partial = sibling(&target, ".partial");
            let _ = std::fs::remove_file(&partial);
            self.conn
                .execute("VACUUM INTO ?1", [partial.to_string_lossy().as_ref()])
                .map_err(|e| format!("cannot back up before migrating: {e}"))?;
            std::fs::rename(&partial, &target)
                .map_err(|e| format!("cannot keep {}: {e}", target.display()))?;
        }
        let tx =
            Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate).map_err(err)?;
        for (i, sql) in steps.iter().enumerate().take(upto).skip(have) {
            tx.execute_batch(sql)
                .map_err(|e| format!("migration {} failed: {e}", i + 1))?;
        }
        tx.pragma_update(None, "user_version", upto as i64)
            .map_err(err)?;
        tx.commit().map_err(err)?;
        log::info!(
            "migrated {} from schema {have} to {upto}",
            self.path.display()
        );
        Ok(())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn schema_version(&self) -> Result<usize> {
        version_of(&self.conn)
    }

    fn write<T>(&self, f: impl FnOnce(&Transaction) -> rusqlite::Result<T>) -> Result<T> {
        self.write_then(f, || {})
    }

    fn write_then<T>(
        &self,
        f: impl FnOnce(&Transaction) -> rusqlite::Result<T>,
        before_commit: impl FnOnce(),
    ) -> Result<T> {
        let tx =
            Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate).map_err(err)?;
        let out = f(&tx).map_err(err)?;
        before_commit();
        tx.commit().map_err(err)?;
        Ok(out)
    }

    pub fn import_channels(
        &self,
        channels: &[ImportedChannel],
        now_ms: i64,
    ) -> Result<ImportReport> {
        self.write(|tx| {
            let mut rep = ImportReport::default();
            for c in channels {
                let known: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM channels WHERE id = ?1)",
                    [&c.id],
                    |r| r.get(0),
                )?;
                tx.execute(
                    "INSERT INTO channels (id, title, handle, enabled, added_ms) VALUES (?1, ?2, ?3, 1, ?4)
                     ON CONFLICT(id) DO UPDATE SET title = excluded.title, handle = COALESCE(excluded.handle, channels.handle)",
                    params![c.id, c.title, c.handle, now_ms],
                )?;
                if known {
                    rep.known += 1;
                } else {
                    rep.added += 1;
                }
            }
            Ok(rep)
        })
    }

    pub fn channels(&self) -> Result<Vec<Channel>> {
        let mut s = self
            .conn
            .prepare(
                "SELECT id, title, handle, enabled, refreshed_ms, refresh_error FROM channels ORDER BY title COLLATE NOCASE, id",
            )
            .map_err(err)?;
        let rows = s
            .query_map([], |r| {
                Ok(Channel {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    handle: r.get(2)?,
                    enabled: r.get(3)?,
                    refreshed_ms: r.get(4)?,
                    refresh_error: r.get(5)?,
                })
            })
            .map_err(err)?;
        rows.collect::<rusqlite::Result<_>>().map_err(err)
    }

    pub fn enabled_channel_count(&self) -> Result<usize> {
        let n: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM channels WHERE enabled = 1",
                [],
                |r| r.get(0),
            )
            .map_err(err)?;
        Ok(n as usize)
    }

    pub fn enabled_channels(&self) -> Result<Vec<String>> {
        Ok(self
            .channels()?
            .into_iter()
            .filter(|c| c.enabled)
            .map(|c| c.id)
            .collect())
    }

    pub fn set_channel_enabled(&self, id: &str, enabled: bool) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "UPDATE channels SET enabled = ?2 WHERE id = ?1",
                params![id, enabled],
            )
            .map(|_| ())
        })
    }

    pub fn apply_feed(&self, channel_id: &str, feed: &Feed, now_ms: i64) -> Result<FeedReport> {
        self.write(|tx| {
            let mut rep = FeedReport::default();
            for e in &feed.entries {
                let inserted = tx.execute(
                    "INSERT INTO tracks (video_id, channel_id, title, author, published_ms, thumbnail, first_seen_ms)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT(video_id) DO NOTHING",
                    params![e.video_id, channel_id, e.title, e.author, e.published_ms, e.thumbnail, now_ms],
                )?;
                if inserted == 1 {
                    rep.new += 1;
                } else {
                    rep.known += 1;
                    tx.execute(
                        "UPDATE tracks SET title = ?2, thumbnail = COALESCE(?3, thumbnail) WHERE video_id = ?1",
                        params![e.video_id, e.title, e.thumbnail],
                    )?;
                }
            }
            tx.execute(
                "UPDATE channels SET refreshed_ms = ?2, refresh_error = NULL, feed_window = ?3 WHERE id = ?1",
                params![channel_id, now_ms, feed.entries.len() as i64],
            )?;
            Ok(rep)
        })
    }

    pub fn feed_cache(&self, channel_id: &str) -> Result<FeedCache> {
        self.conn
            .query_row(
                "SELECT feed_etag, feed_last_modified, feed_fresh_until_ms FROM channels WHERE id = ?1",
                [channel_id],
                |r| {
                    Ok(FeedCache {
                        etag: r.get(0)?,
                        last_modified: r.get(1)?,
                        fresh_until_ms: r.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(err)
            .map(Option::unwrap_or_default)
    }

    pub fn set_feed_cache(&self, channel_id: &str, cache: &FeedCache) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "UPDATE channels SET feed_etag = ?2, feed_last_modified = ?3, feed_fresh_until_ms = ?4 WHERE id = ?1",
                params![channel_id, cache.etag, cache.last_modified, cache.fresh_until_ms],
            )
            .map(|_| ())
        })
    }

    pub fn note_feed_checked(
        &self,
        channel_id: &str,
        now_ms: i64,
        fresh_until_ms: Option<i64>,
    ) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "UPDATE channels SET refreshed_ms = ?2, refresh_error = NULL, feed_fresh_until_ms = ?3 WHERE id = ?1",
                params![channel_id, now_ms, fresh_until_ms],
            )
            .map(|_| ())
        })
    }

    pub fn note_refresh_error(&self, channel_id: &str, error: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "UPDATE channels SET refresh_error = ?2 WHERE id = ?1",
                params![channel_id, error],
            )
            .map(|_| ())
        })
    }

    pub fn record_refresh(&self, started_ms: i64, took_ms: i64, channels: usize) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "INSERT INTO refresh_runs (started_ms, took_ms, channels) VALUES (?1, ?2, ?3)",
                params![started_ms, took_ms, channels as i64],
            )
            .map(|_| ())
        })
    }

    pub fn last_refresh(&self) -> Result<Option<(i64, i64)>> {
        self.conn
            .query_row(
                "SELECT started_ms, took_ms FROM refresh_runs ORDER BY started_ms DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)
    }

    pub fn enabled_feed_windows(&self) -> Result<Vec<Vec<i64>>> {
        let mut out = Vec::new();
        for c in self.channels()?.into_iter().filter(|c| c.enabled) {
            let mut s = self
                .conn
                .prepare(
                    "SELECT published_ms FROM tracks WHERE channel_id = ?1 ORDER BY published_ms DESC
                     LIMIT (SELECT COALESCE(feed_window, -1) FROM channels WHERE id = ?1)",
                )
                .map_err(err)?;
            let times = s
                .query_map([&c.id], |r| r.get::<_, i64>(0))
                .map_err(err)?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(err)?;
            out.push(times);
        }
        Ok(out)
    }

    fn tracks_where(&self, tail: &str, p: impl rusqlite::Params) -> Result<Vec<Track>> {
        let sql = format!(
            "SELECT {TRACK_COLS} FROM tracks t JOIN channels c ON c.id = t.channel_id {tail}"
        );
        let mut s = self.conn.prepare(&sql).map_err(err)?;
        let rows = s.query_map(p, track_row).map_err(err)?;
        rows.collect::<rusqlite::Result<_>>().map_err(err)
    }

    pub fn queue(&self) -> Result<Vec<Track>> {
        self.tracks_where(
            "WHERE t.listened_ms IS NULL AND c.enabled = 1 ORDER BY t.published_ms, t.video_id",
            [],
        )
    }

    pub fn liked(&self) -> Result<Vec<Track>> {
        self.tracks_where(
            "WHERE t.liked_ms IS NOT NULL ORDER BY t.liked_ms DESC, t.video_id",
            [],
        )
    }

    pub fn history(&self) -> Result<Vec<Track>> {
        self.tracks_where(
            "WHERE t.listened_seq IS NOT NULL ORDER BY t.listened_seq DESC",
            [],
        )
    }

    pub fn track(&self, video_id: &str) -> Result<Option<Track>> {
        Ok(self
            .tracks_where("WHERE t.video_id = ?1", [video_id])?
            .into_iter()
            .next())
    }

    pub fn now_playing(&self) -> Result<Option<NowPlaying>> {
        let (id, position_ms, context) = self
            .conn
            .query_row(
                "SELECT video_id, position_ms, context FROM player WHERE id = 1",
                [],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                },
            )
            .map_err(err)?;
        let Some(id) = id else {
            return Ok(None);
        };
        Ok(self.track(&id)?.map(|track| NowPlaying {
            track,
            position_ms,
            context: Context::from_key(&context),
        }))
    }

    pub fn next_after_current(&self) -> Result<Option<String>> {
        let Some(id) = self
            .conn
            .query_row("SELECT video_id FROM player WHERE id = 1", [], |r| {
                r.get::<_, Option<String>>(0)
            })
            .map_err(err)?
        else {
            return Ok(None);
        };
        next_target(&self.conn, &id).map(|(n, _)| n).map_err(err)
    }

    pub fn resume_or_head(&self) -> Result<Option<NowPlaying>> {
        if let Some(np) = self.now_playing()? {
            return Ok(Some(np));
        }
        self.write(|tx| {
            let head: Option<String> = tx.query_row(NEXT_UNHEARD, [""], |r| r.get(0)).optional()?;
            set_current(tx, head.as_deref(), Context::Queue)
        })?;
        self.now_playing()
    }

    pub fn play(&self, video_id: &str, context: Context) -> Result<()> {
        self.write(|tx| set_current(tx, Some(video_id), context))
    }

    pub fn set_position(&self, video_id: &str, position_ms: i64) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "UPDATE player SET position_ms = ?2 WHERE id = 1 AND video_id = ?1",
                params![video_id, position_ms.max(0)],
            )
            .map(|_| ())
        })
    }

    pub fn set_duration(&self, video_id: &str, duration_ms: i64) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "UPDATE tracks SET duration_ms = ?2 WHERE video_id = ?1",
                params![video_id, duration_ms],
            )
            .map(|_| ())
        })
    }

    pub fn move_past(&self, video_id: &str, now_ms: i64) -> Result<Option<NowPlaying>> {
        self.move_past_then(video_id, now_ms, || {})
    }

    pub(crate) fn move_past_then(
        &self,
        video_id: &str,
        now_ms: i64,
        before_commit: impl FnOnce(),
    ) -> Result<Option<NowPlaying>> {
        self.write_then(
            |tx| {
                tx.execute(
                    "UPDATE tracks SET listened_ms = ?2,
                        listened_seq = (SELECT COALESCE(MAX(listened_seq), 0) + 1 FROM tracks)
                     WHERE video_id = ?1 AND listened_ms IS NULL AND unavailable_ms IS NULL",
                    params![video_id, now_ms],
                )?;
                advance_from(tx, video_id)
            },
            before_commit,
        )?;
        self.now_playing()
    }

    pub fn mark_unavailable(
        &self,
        video_id: &str,
        reason: &str,
        now_ms: i64,
    ) -> Result<Option<NowPlaying>> {
        self.write(|tx| {
            tx.execute(
                "UPDATE tracks SET unavailable_ms = ?2, unavailable_reason = ?3 WHERE video_id = ?1",
                params![video_id, now_ms, reason],
            )?;
            advance_from(tx, video_id)
        })?;
        self.now_playing()
    }

    pub fn clear_unavailable(&self) -> Result<usize> {
        self.write(|tx| {
            tx.execute(
                "UPDATE tracks SET unavailable_ms = NULL, unavailable_reason = NULL WHERE unavailable_ms IS NOT NULL",
                [],
            )
        })
    }

    pub fn previous(&self) -> Result<Option<NowPlaying>> {
        self.write(|tx| {
            let (_, context, anchor) = player_row(tx)?;
            let prev: Option<String> = match context {
                Context::Liked => tx
                    .query_row(
                        "SELECT video_id FROM tracks WHERE liked_ms > ?1 ORDER BY liked_ms ASC LIMIT 1",
                        [anchor.unwrap_or(i64::MAX)],
                        |r| r.get(0),
                    )
                    .optional()?,
                Context::History | Context::Queue => tx
                    .query_row(
                        "SELECT video_id FROM tracks WHERE listened_seq < ?1 ORDER BY listened_seq DESC LIMIT 1",
                        [anchor.unwrap_or(i64::MAX)],
                        |r| r.get(0),
                    )
                    .optional()?,
            };
            match prev {
                Some(p) => {
                    let ctx = if context == Context::Liked {
                        Context::Liked
                    } else {
                        Context::History
                    };
                    set_current(tx, Some(&p), ctx)
                }
                None => tx
                    .execute("UPDATE player SET position_ms = 0 WHERE id = 1", [])
                    .map(|_| ()),
            }
        })?;
        self.now_playing()
    }

    pub fn toggle_like(&self, video_id: &str, now_ms: i64) -> Result<bool> {
        self.write(|tx| {
            tx.execute(
                "UPDATE tracks SET liked_ms = CASE WHEN liked_ms IS NULL THEN ?2 ELSE NULL END WHERE video_id = ?1",
                params![video_id, now_ms],
            )?;
            tx.query_row(
                "SELECT liked_ms IS NOT NULL FROM tracks WHERE video_id = ?1",
                [video_id],
                |r| r.get(0),
            )
        })
    }

    pub fn unheard_by_channel(&self) -> Result<std::collections::HashMap<String, usize>> {
        let mut s = self
            .conn
            .prepare("SELECT channel_id, COUNT(*) FROM tracks WHERE listened_ms IS NULL GROUP BY channel_id")
            .map_err(err)?;
        let rows = s
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize))
            })
            .map_err(err)?;
        rows.collect::<rusqlite::Result<_>>().map_err(err)
    }

    pub fn unheard_before(&self, before_ms: i64) -> Result<usize> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM tracks t JOIN channels c ON c.id = t.channel_id
                 WHERE t.listened_ms IS NULL AND c.enabled = 1 AND t.published_ms < ?1
                   AND t.video_id IS NOT (SELECT video_id FROM player WHERE id = 1)",
                [before_ms],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n as usize)
            .map_err(err)
    }

    pub fn oldest_unheard_ms(&self) -> Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT MIN(t.published_ms) FROM tracks t JOIN channels c ON c.id = t.channel_id
                 WHERE t.listened_ms IS NULL AND c.enabled = 1",
                [],
                |r| r.get(0),
            )
            .map_err(err)
    }

    pub fn mark_heard_before(&self, before_ms: i64, now_ms: i64) -> Result<usize> {
        self.write(|tx| {
            tx.execute(
                "UPDATE tracks SET listened_ms = ?2 WHERE listened_ms IS NULL AND published_ms < ?1
                   AND channel_id IN (SELECT id FROM channels WHERE enabled = 1)
                   AND video_id IS NOT (SELECT video_id FROM player WHERE id = 1)",
                params![before_ms, now_ms],
            )
        })
    }

    pub fn liked_export(&self) -> Result<String> {
        Ok(self
            .liked()?
            .iter()
            .map(|t| format!("{}\n", crate::feed::watch_url(&t.video_id)))
            .collect())
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        self.conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()
            .map_err(err)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map(|_| ())
        })
    }

    pub fn record_timing(
        &self,
        kind: crate::timing::Kind,
        at_ms: i64,
        took: std::time::Duration,
        ok: bool,
    ) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "INSERT INTO timings (kind, at_ms, took_ms, ok) VALUES (?1, ?2, ?3, ?4)",
                params![kind.key(), at_ms, took.as_millis() as i64, ok],
            )
            .map(|_| ())
        })
    }

    pub fn deadline(&self, kind: crate::timing::Kind) -> Result<crate::timing::Deadline> {
        let (slowest, samples): (Option<i64>, i64) = self
            .conn
            .query_row(
                "SELECT MAX(took_ms), COUNT(*) FROM timings WHERE kind = ?1 AND ok = 1",
                [kind.key()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(err)?;
        let slowest = slowest.map(|s| std::time::Duration::from_millis(s.max(0) as u64));
        Ok(crate::timing::Deadline::from_slowest(
            slowest,
            samples as usize,
        ))
    }

    pub fn report(&self) -> Result<DbReport> {
        let count = |sql: &str| -> Result<usize> {
            self.conn
                .query_row(sql, [], |r| r.get::<_, i64>(0))
                .map(|n| n as usize)
                .map_err(err)
        };
        Ok(DbReport {
            path: self.path.clone(),
            schema: version_of(&self.conn)?,
            latest: SCHEMA.len(),
            integrity: self
                .conn
                .query_row("PRAGMA integrity_check", [], |r| r.get(0))
                .map_err(err)?,
            channels: count("SELECT COUNT(*) FROM channels")?,
            enabled: count("SELECT COUNT(*) FROM channels WHERE enabled = 1")?,
            tracks: count("SELECT COUNT(*) FROM tracks")?,
            unheard: count(
                "SELECT COUNT(*) FROM tracks t JOIN channels c ON c.id = t.channel_id WHERE t.listened_ms IS NULL AND c.enabled = 1",
            )?,
            listened: count("SELECT COUNT(*) FROM tracks WHERE listened_ms IS NOT NULL")?,
            liked: count("SELECT COUNT(*) FROM tracks WHERE liked_ms IS NOT NULL")?,
            unavailable: count("SELECT COUNT(*) FROM tracks WHERE unavailable_ms IS NOT NULL")?,
        })
    }
}

fn player_row(
    tx: &rusqlite::Connection,
) -> rusqlite::Result<(Option<String>, Context, Option<i64>)> {
    tx.query_row(
        "SELECT video_id, context, anchor FROM player WHERE id = 1",
        [],
        |r| {
            Ok((
                r.get(0)?,
                Context::from_key(&r.get::<_, String>(1)?),
                r.get(2)?,
            ))
        },
    )
}

fn set_current(tx: &Transaction, video_id: Option<&str>, context: Context) -> rusqlite::Result<()> {
    let sql = format!(
        "UPDATE player SET
            position_ms = CASE WHEN video_id IS ?1 THEN position_ms ELSE 0 END,
            video_id = ?1,
            context = ?2,
            anchor = {}
         WHERE id = 1",
        context.anchor_sql()
    );
    tx.execute(&sql, params![video_id, context.key()])
        .map(|_| ())
}

fn advance_from(tx: &Transaction, video_id: &str) -> rusqlite::Result<()> {
    let (current, _, _) = player_row(tx)?;
    if current.as_deref() != Some(video_id) {
        return Ok(());
    }
    let (next, context) = next_target(tx, video_id)?;
    set_current(tx, next.as_deref(), context)
}

fn next_target(
    conn: &rusqlite::Connection,
    video_id: &str,
) -> rusqlite::Result<(Option<String>, Context)> {
    let (_, context, anchor) = player_row(conn)?;
    let within: Option<String> = match (context, anchor) {
        (Context::Liked, Some(a)) => conn
            .query_row(
                "SELECT video_id FROM tracks WHERE liked_ms < ?1 AND unavailable_ms IS NULL ORDER BY liked_ms DESC LIMIT 1",
                [a],
                |r| r.get(0),
            )
            .optional()?,
        (Context::History, Some(a)) => conn
            .query_row(
                "SELECT video_id FROM tracks WHERE listened_seq > ?1 AND unavailable_ms IS NULL ORDER BY listened_seq ASC LIMIT 1",
                [a],
                |r| r.get(0),
            )
            .optional()?,
        _ => None,
    };
    if let Some(n) = within {
        return Ok((Some(n), context));
    }
    let head: Option<String> = conn
        .query_row(NEXT_UNHEARD, [video_id], |r| r.get(0))
        .optional()?;
    Ok((head, Context::Queue))
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
