pub const SCHEMA: &[&str] = &[
    "
CREATE TABLE channels (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    handle TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    added_ms INTEGER NOT NULL,
    refreshed_ms INTEGER,
    refresh_error TEXT,
    feed_window INTEGER
);
CREATE TABLE tracks (
    video_id TEXT PRIMARY KEY,
    channel_id TEXT NOT NULL,
    title TEXT NOT NULL,
    author TEXT NOT NULL,
    published_ms INTEGER NOT NULL,
    thumbnail TEXT,
    duration_ms INTEGER,
    first_seen_ms INTEGER NOT NULL,
    listened_ms INTEGER,
    listened_seq INTEGER,
    liked_ms INTEGER,
    unavailable_ms INTEGER,
    unavailable_reason TEXT
);
CREATE INDEX tracks_queue ON tracks (published_ms, video_id) WHERE listened_ms IS NULL;
CREATE INDEX tracks_history ON tracks (listened_seq) WHERE listened_seq IS NOT NULL;
CREATE INDEX tracks_liked ON tracks (liked_ms) WHERE liked_ms IS NOT NULL;
CREATE TABLE player (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    video_id TEXT,
    position_ms INTEGER NOT NULL DEFAULT 0,
    context TEXT NOT NULL DEFAULT 'queue',
    anchor INTEGER
);
INSERT INTO player (id, video_id, position_ms) VALUES (1, NULL, 0);
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE timings (
    kind TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    took_ms INTEGER NOT NULL,
    ok INTEGER NOT NULL
);
CREATE INDEX timings_kind ON timings (kind, at_ms);
CREATE TABLE refresh_runs (
    started_ms INTEGER NOT NULL,
    took_ms INTEGER NOT NULL,
    channels INTEGER NOT NULL
);
",
    "
ALTER TABLE channels ADD COLUMN feed_etag TEXT;
ALTER TABLE channels ADD COLUMN feed_last_modified TEXT;
ALTER TABLE channels ADD COLUMN feed_fresh_until_ms INTEGER;
",
    "UPDATE settings SET key = 'player.volume' WHERE key = 'volume';",
];
