use super::*;
use crate::feed::{Feed, FeedEntry};
use crate::import::ImportedChannel;

const A: &str = "UCaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "UCbbbbbbbbbbbbbbbbbbbbbb";
const DAY: i64 = 86_400_000;

fn chan(id: &str, title: &str) -> ImportedChannel {
    ImportedChannel {
        id: id.into(),
        title: title.into(),
        handle: None,
    }
}

fn entry(channel: &str, id: &str, day: i64) -> FeedEntry {
    FeedEntry {
        video_id: id.into(),
        channel_id: channel.into(),
        title: format!("track {id}"),
        author: channel.into(),
        published_ms: day * DAY,
        thumbnail: None,
        views: None,
    }
}

fn feed(channel: &str, entries: &[(&str, i64)]) -> Feed {
    Feed {
        channel_id: Some(channel.into()),
        title: None,
        max_age: None,
        entries: entries
            .iter()
            .map(|(id, d)| entry(channel, id, *d))
            .collect(),
    }
}

fn seeded(dir: &std::path::Path) -> Store {
    let s = Store::open(&dir.join(DB_FILE)).unwrap();
    s.import_channels(&[chan(A, "Alpha"), chan(B, "Beta")], 1)
        .unwrap();
    s.apply_feed(A, &feed(A, &[("a3", 30), ("a1", 10), ("a2", 20)]), 2)
        .unwrap();
    s.apply_feed(B, &feed(B, &[("b2", 25), ("b1", 15)]), 2)
        .unwrap();
    s
}

fn ids(tracks: &[Track]) -> Vec<&str> {
    tracks.iter().map(|t| t.video_id.as_str()).collect()
}

fn current(s: &Store) -> Option<String> {
    s.now_playing().unwrap().map(|n| n.track.video_id)
}

#[test]
fn counting_enabled_channels_matches_listing_them() {
    let d = tempfile::tempdir().unwrap();
    let s = seeded(d.path());
    assert_eq!(
        s.enabled_channel_count().unwrap(),
        s.enabled_channels().unwrap().len()
    );
    s.set_channel_enabled(B, false).unwrap();
    assert_eq!(s.enabled_channel_count().unwrap(), 1);
    s.set_channel_enabled(A, false).unwrap();
    assert_eq!(s.enabled_channel_count().unwrap(), 0);
}

#[test]
fn the_queue_merges_enabled_channels_oldest_first() {
    let d = tempfile::tempdir().unwrap();
    let s = seeded(d.path());
    assert_eq!(ids(&s.queue().unwrap()), ["a1", "b1", "a2", "b2", "a3"]);
    s.set_channel_enabled(B, false).unwrap();
    assert_eq!(ids(&s.queue().unwrap()), ["a1", "a2", "a3"]);
}

#[test]
fn moving_past_a_track_marks_it_listened_once_and_plays_the_next_oldest() {
    let d = tempfile::tempdir().unwrap();
    let s = seeded(d.path());
    assert_eq!(current(&s), None);
    assert_eq!(s.resume_or_head().unwrap().unwrap().track.video_id, "a1");
    let np = s.move_past("a1", 100).unwrap().unwrap();
    assert_eq!(np.track.video_id, "b1");
    assert_eq!(np.context, Context::Queue);
    let a1 = s.track("a1").unwrap().unwrap();
    assert_eq!(a1.listened_ms, Some(100));
    s.move_past("a1", 200).unwrap();
    assert_eq!(s.track("a1").unwrap().unwrap().listened_ms, Some(100));
    assert_eq!(ids(&s.queue().unwrap()), ["b1", "a2", "b2", "a3"]);
}

#[test]
fn a_listened_track_never_returns_after_refresh_reimport_or_restart() {
    let d = tempfile::tempdir().unwrap();
    {
        let s = seeded(d.path());
        s.resume_or_head().unwrap();
        s.move_past("a1", 100).unwrap();
        s.apply_feed(A, &feed(A, &[("a1", 10), ("a2", 20)]), 300)
            .unwrap();
        s.import_channels(&[chan(A, "Alpha again")], 400).unwrap();
        s.set_channel_enabled(A, false).unwrap();
        s.set_channel_enabled(A, true).unwrap();
        assert!(!ids(&s.queue().unwrap()).contains(&"a1"));
    }
    let s = Store::open(&d.path().join(DB_FILE)).unwrap();
    assert!(!ids(&s.queue().unwrap()).contains(&"a1"));
    assert_eq!(s.track("a1").unwrap().unwrap().listened_ms, Some(100));
}

#[test]
fn quitting_mid_track_keeps_it_current_at_its_position_and_unheard() {
    let d = tempfile::tempdir().unwrap();
    {
        let s = seeded(d.path());
        s.resume_or_head().unwrap();
        s.set_position("a1", 61_500).unwrap();
    }
    let s = Store::open(&d.path().join(DB_FILE)).unwrap();
    let np = s.resume_or_head().unwrap().unwrap();
    assert_eq!(np.track.video_id, "a1");
    assert_eq!(np.position_ms, 61_500);
    assert!(np.track.is_unheard());
    assert_eq!(s.queue().unwrap()[0].video_id, "a1");
}

#[test]
fn a_track_that_fails_to_load_is_skipped_and_not_listened() {
    let d = tempfile::tempdir().unwrap();
    let s = seeded(d.path());
    s.resume_or_head().unwrap();
    let np = s
        .mark_unavailable("a1", "yt-dlp: private video", 100)
        .unwrap()
        .unwrap();
    assert_eq!(np.track.video_id, "b1");
    let a1 = s.track("a1").unwrap().unwrap();
    assert!(a1.is_unheard());
    assert_eq!(a1.unavailable.as_deref(), Some("yt-dlp: private video"));
    s.move_past("a1", 200).unwrap();
    assert!(s.track("a1").unwrap().unwrap().is_unheard());
    s.move_past("b1", 300).unwrap();
    assert_eq!(current(&s).as_deref(), Some("a2"));
    s.clear_unavailable().unwrap();
    assert!(s.track("a1").unwrap().unwrap().is_playable());
}

#[test]
fn like_toggles_without_changing_listened_or_order_and_lists_newest_first() {
    let d = tempfile::tempdir().unwrap();
    let s = seeded(d.path());
    s.resume_or_head().unwrap();
    let before = ids(&s.queue().unwrap()).join(",");
    assert!(s.toggle_like("a1", 100).unwrap());
    assert!(s.toggle_like("a2", 200).unwrap());
    assert_eq!(ids(&s.queue().unwrap()).join(","), before);
    assert!(s.track("a1").unwrap().unwrap().is_unheard());
    assert_eq!(current(&s).as_deref(), Some("a1"));
    assert_eq!(ids(&s.liked().unwrap()), ["a2", "a1"]);
    assert!(!s.toggle_like("a2", 300).unwrap());
    assert_eq!(ids(&s.liked().unwrap()), ["a1"]);
    assert_eq!(
        s.liked_export().unwrap(),
        "https://www.youtube.com/watch?v=a1\n"
    );
}

#[test]
fn previous_replays_a_heard_track_without_making_it_unheard() {
    let d = tempfile::tempdir().unwrap();
    let s = seeded(d.path());
    s.resume_or_head().unwrap();
    s.move_past("a1", 100).unwrap();
    s.move_past("b1", 200).unwrap();
    assert_eq!(current(&s).as_deref(), Some("a2"));
    let np = s.previous().unwrap().unwrap();
    assert_eq!(np.track.video_id, "b1");
    assert_eq!(np.context, Context::History);
    assert_eq!(s.previous().unwrap().unwrap().track.video_id, "a1");
    assert_eq!(s.previous().unwrap().unwrap().track.video_id, "a1");
    assert_eq!(s.track("a1").unwrap().unwrap().listened_ms, Some(100));
    assert!(!ids(&s.queue().unwrap()).contains(&"a1"));
    let np = s.move_past("a1", 300).unwrap().unwrap();
    assert_eq!(np.track.video_id, "b1");
    assert_eq!(s.track("a1").unwrap().unwrap().listened_ms, Some(100));
    let np = s.move_past("b1", 400).unwrap().unwrap();
    assert_eq!(np.track.video_id, "a2");
    assert_eq!(np.context, Context::Queue);
}

#[test]
fn playing_from_the_liked_list_walks_it_then_returns_to_the_queue() {
    let d = tempfile::tempdir().unwrap();
    let s = seeded(d.path());
    s.toggle_like("a3", 100).unwrap();
    s.toggle_like("b1", 200).unwrap();
    s.play("b1", Context::Liked).unwrap();
    let np = s.move_past("b1", 300).unwrap().unwrap();
    assert_eq!(np.track.video_id, "a3");
    assert_eq!(np.context, Context::Liked);
    assert!(!s.track("b1").unwrap().unwrap().is_unheard());
    assert_eq!(s.previous().unwrap().unwrap().track.video_id, "b1");
    s.play("a3", Context::Liked).unwrap();
    let np = s.move_past("a3", 400).unwrap().unwrap();
    assert_eq!(np.context, Context::Queue);
    assert_eq!(np.track.video_id, "a1");
}

#[test]
fn marking_everything_older_than_a_date_heard_spares_the_current_track() {
    let d = tempfile::tempdir().unwrap();
    let s = seeded(d.path());
    s.resume_or_head().unwrap();
    assert_eq!(s.oldest_unheard_ms().unwrap(), Some(10 * DAY));
    assert_eq!(s.unheard_before(21 * DAY).unwrap(), 2);
    assert_eq!(s.mark_heard_before(21 * DAY, 500).unwrap(), 2);
    assert_eq!(s.unheard_before(21 * DAY).unwrap(), 0);
    assert_eq!(s.unheard_by_channel().unwrap().get(B), Some(&1));
    assert_eq!(ids(&s.queue().unwrap()), ["a1", "b2", "a3"]);
    let np = s.move_past("a1", 600).unwrap().unwrap();
    assert_eq!(np.track.video_id, "b2");
}

#[test]
fn the_queue_runs_dry_and_a_later_refresh_fills_it() {
    let d = tempfile::tempdir().unwrap();
    let s = seeded(d.path());
    s.resume_or_head().unwrap();
    for id in ["a1", "b1", "a2", "b2", "a3"] {
        s.move_past(id, 100).unwrap();
    }
    assert_eq!(current(&s), None);
    s.apply_feed(A, &feed(A, &[("a4", 40), ("a3", 30)]), 200)
        .unwrap();
    assert_eq!(s.resume_or_head().unwrap().unwrap().track.video_id, "a4");
}

#[test]
fn the_db_report_counts_what_is_stored() {
    let d = tempfile::tempdir().unwrap();
    let s = seeded(d.path());
    s.resume_or_head().unwrap();
    s.move_past("a1", 1).unwrap();
    s.toggle_like("a2", 1).unwrap();
    let r = s.report().unwrap();
    assert_eq!(r.integrity, "ok");
    assert_eq!((r.schema, r.latest), (SCHEMA.len(), SCHEMA.len()));
    assert_eq!((r.channels, r.enabled, r.tracks), (2, 2, 5));
    assert_eq!((r.unheard, r.listened, r.liked), (4, 1, 1));
}

const STEPS: &[&str] = &[
    "CREATE TABLE a (x INTEGER);",
    "ALTER TABLE a ADD COLUMN y INTEGER NOT NULL DEFAULT 7;",
];

#[test]
fn every_recorded_schema_version_migrates_to_the_latest_with_its_rows() {
    for start in 0..=SCHEMA.len() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join(DB_FILE);
        Store::open_at(&path, SCHEMA, start).unwrap();
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), SCHEMA.len());
        assert_eq!(s.report().unwrap().integrity, "ok");
    }
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("t.db");
    let old = Store::open_at(&path, STEPS, 1).unwrap();
    old.conn
        .execute("INSERT INTO a (x) VALUES (41)", [])
        .unwrap();
    drop(old);
    let now = Store::open_at(&path, STEPS, 2).unwrap();
    let y: i64 = now
        .conn
        .query_row("SELECT y FROM a WHERE x = 41", [], |r| r.get(0))
        .unwrap();
    assert_eq!(y, 7);
    assert!(d.path().join("t.db.pre-migration").exists());
}

#[test]
fn a_database_from_a_newer_build_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("t.db");
    Store::open_at(&path, STEPS, 2).unwrap();
    let e = Store::open_at(&path, &STEPS[..1], 1).err().unwrap();
    assert!(e.contains("newer tunebench"), "{e}");
}

const CRASH_DIR: &str = "TUNEBENCH_CRASH_DIR";
const CRASH_AT: &str = "TUNEBENCH_CRASH_AT";

#[test]
fn crash_child() {
    let (Ok(dir), Ok(at)) = (std::env::var(CRASH_DIR), std::env::var(CRASH_AT)) else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let s = Store::open(&dir.join(DB_FILE)).unwrap();
    match at.as_str() {
        "after_play" => {
            s.resume_or_head().unwrap();
            s.set_position("a1", 42_000).unwrap();
            std::process::abort();
        }
        "before_write" => {
            s.move_past_then("a1", 100, || std::process::abort())
                .unwrap();
        }
        "after_write" => {
            s.move_past("a1", 100).unwrap();
            std::process::abort();
        }
        other => panic!("unknown crash point {other}"),
    }
}

fn crash_at(dir: &std::path::Path, at: &str) {
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "store::tests::crash_child", "--nocapture"])
        .env(CRASH_DIR, dir)
        .env(CRASH_AT, at)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(!status.success(), "the child at {at} should have died");
}

#[test]
fn a_crash_during_a_track_resumes_it_unheard_at_its_position() {
    let d = tempfile::tempdir().unwrap();
    seeded(d.path()).play("a1", Context::Queue).unwrap();
    crash_at(d.path(), "after_play");
    let s = Store::open(&d.path().join(DB_FILE)).unwrap();
    let np = s.resume_or_head().unwrap().unwrap();
    assert_eq!(np.track.video_id, "a1");
    assert_eq!(np.position_ms, 42_000);
    assert!(np.track.is_unheard());
}

#[test]
fn a_crash_after_the_end_but_before_the_write_leaves_it_current_and_unheard() {
    let d = tempfile::tempdir().unwrap();
    seeded(d.path()).resume_or_head().unwrap();
    crash_at(d.path(), "before_write");
    let s = Store::open(&d.path().join(DB_FILE)).unwrap();
    assert_eq!(current(&s).as_deref(), Some("a1"));
    assert!(s.track("a1").unwrap().unwrap().is_unheard());
    assert_eq!(s.report().unwrap().listened, 0);
    s.move_past("a1", 200).unwrap();
    assert_eq!(s.track("a1").unwrap().unwrap().listened_ms, Some(200));
}

#[test]
fn a_crash_after_the_write_keeps_it_listened_once_and_moves_on() {
    let d = tempfile::tempdir().unwrap();
    seeded(d.path()).resume_or_head().unwrap();
    crash_at(d.path(), "after_write");
    let s = Store::open(&d.path().join(DB_FILE)).unwrap();
    assert_eq!(current(&s).as_deref(), Some("b1"));
    assert_eq!(s.track("a1").unwrap().unwrap().listened_ms, Some(100));
    s.apply_feed(A, &feed(A, &[("a1", 10)]), 300).unwrap();
    assert!(!ids(&s.queue().unwrap()).contains(&"a1"));
    assert_eq!(s.report().unwrap().listened, 1);
}

const CHANNELS: i64 = 70;
const PER_FEED: i64 = 15;

fn channel_id(c: i64) -> String {
    format!("UC{c:022}")
}

fn feed_of(c: i64) -> Feed {
    let id = channel_id(c);
    let entries: Vec<(String, i64)> = (0..PER_FEED)
        .map(|t| (format!("v{c:03}x{t:02}"), 100 + (c * PER_FEED + t) * 3))
        .collect();
    let borrowed: Vec<(&str, i64)> = entries.iter().map(|(i, d)| (i.as_str(), *d)).collect();
    feed(&id, &borrowed)
}

fn refresh_all(s: &Store, now: i64) -> (usize, usize) {
    (0..CHANNELS).fold((0, 0), |(n, k), c| {
        let r = s.apply_feed(&channel_id(c), &feed_of(c), now).unwrap();
        (n + r.new, k + r.known)
    })
}

fn big_store(dir: &std::path::Path) -> Store {
    let s = Store::open(&dir.join(DB_FILE)).unwrap();
    let channels: Vec<ImportedChannel> = (0..CHANNELS)
        .map(|c| chan(&channel_id(c), &format!("Channel {c}")))
        .collect();
    s.import_channels(&channels, 1).unwrap();
    assert_eq!(refresh_all(&s, 2), ((CHANNELS * PER_FEED) as usize, 0));
    s
}

#[test]
fn a_seventy_channel_first_run_marks_older_heard_once_and_survives_restart_and_refresh() {
    let d = tempfile::tempdir().unwrap();
    let total = (CHANNELS * PER_FEED) as usize;
    let cutoff = (100 + 600 * 3) * DAY;
    {
        let s = big_store(d.path());
        assert_eq!(s.report().unwrap().unheard, total);
        s.resume_or_head().unwrap();
        let before = s.unheard_before(cutoff).unwrap();
        assert_eq!(before, 599);
        assert_eq!(s.mark_heard_before(cutoff, 500).unwrap(), before);
        assert_eq!(s.report().unwrap().unheard, total - before);
        assert_eq!(s.unheard_before(cutoff).unwrap(), 0);
        assert_eq!(s.queue().unwrap().len(), total - before);
    }
    let s = Store::open(&d.path().join(DB_FILE)).unwrap();
    assert_eq!(s.report().unwrap().unheard, total - 599);
    assert_eq!(s.report().unwrap().listened, 599);
    assert_eq!(refresh_all(&s, 900), (0, total));
    assert_eq!(s.report().unwrap().unheard, total - 599);
    assert_eq!(s.report().unwrap().listened, 599);
}

#[test]
fn the_count_shown_for_mark_heard_is_the_number_marked_with_a_channel_switched_off() {
    let d = tempfile::tempdir().unwrap();
    let s = big_store(d.path());
    s.resume_or_head().unwrap();
    s.set_channel_enabled(&channel_id(3), false).unwrap();
    let cutoff = (100 + 600 * 3) * DAY;
    let shown = s.unheard_before(cutoff).unwrap();
    let marked = s.mark_heard_before(cutoff, 500).unwrap();
    assert_eq!(marked, shown);
}

#[test]
fn an_unavailable_track_among_a_thousand_is_skipped_and_stays_unheard_after_mark_heard() {
    let d = tempfile::tempdir().unwrap();
    let s = big_store(d.path());
    let head = s.resume_or_head().unwrap().unwrap().track.video_id;
    let np = s
        .mark_unavailable(&head, "ERROR: Video unavailable", 100)
        .unwrap()
        .unwrap();
    assert_ne!(np.track.video_id, head);
    s.mark_heard_before(i64::MAX, 600).unwrap();
    s.move_past(&head, 700).unwrap();
    let t = s.track(&head).unwrap().unwrap();
    assert!(t.unavailable.is_some());
    assert_eq!(s.report().unwrap().unavailable, 1);
}

#[test]
fn an_old_volume_row_becomes_player_volume_and_a_store_without_one_gets_no_row() {
    let last = SCHEMA.len() - 1;
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join(DB_FILE);
    let old = Store::open_at(&path, SCHEMA, last).unwrap();
    old.set_setting("volume", "35").unwrap();
    drop(old);
    let s = Store::open(&path).unwrap();
    assert_eq!(s.setting("player.volume").unwrap().as_deref(), Some("35"));
    assert_eq!(s.setting("volume").unwrap(), None);

    let e = tempfile::tempdir().unwrap();
    let path = e.path().join(DB_FILE);
    drop(Store::open_at(&path, SCHEMA, last).unwrap());
    let s = Store::open(&path).unwrap();
    assert_eq!(s.setting("player.volume").unwrap(), None);
    assert_eq!(s.setting("volume").unwrap(), None);
}
