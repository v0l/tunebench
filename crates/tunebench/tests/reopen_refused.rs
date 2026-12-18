#![cfg(not(target_os = "android"))]

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use tunebench::playback::LuminaPlayback;
use tunebench::playback::Timings;
use tunebench::player::Player;
use tunebench_core::mode::Mode;
use tunebench_core::preload::Resolver;
use tunebench_core::store::Track;
use tunebench_core::timing::Deadline;
use tunebench_core::ytdlp::{Resolved, Run};
use tunebench_ui::app::{Playback, PlaybackEvent};

fn tone() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone.webm")
}

struct Numbered {
    port: u16,
    links: Arc<AtomicU32>,
}

impl Resolver for Numbered {
    fn resolve(&self, id: &str, _: Mode, _: &Deadline) -> Run {
        let n = self.links.fetch_add(1, Ordering::SeqCst) + 1;
        Run {
            result: Ok(Resolved {
                video_id: id.into(),
                url: format!("http://127.0.0.1:{}/tone.webm?link={n}", self.port),
                duration: Some(Duration::from_secs(20)),
                uploader: None,
                channel_id: None,
                format_id: None,
                container: None,
                codec: None,
                bitrate_kbps: None,
                sample_rate: None,
                channels: None,
                headers: vec![],
                expires_ms: None,
                picture: false,
            }),
            took: Duration::ZERO,
        }
    }
}

fn track() -> Track {
    Track {
        video_id: "v1".into(),
        channel_id: "c".into(),
        title: "t".into(),
        author: "a".into(),
        published_ms: 0,
        thumbnail: None,
        duration_ms: None,
        listened_ms: None,
        liked_ms: None,
        unavailable: None,
    }
}

fn timings() -> Timings {
    Timings {
        resolve: Deadline::from_history(&[]),
        first_sound: Deadline::from_history(&[]),
        first_sound_video: Deadline::from_history(&[]),
    }
}

fn play_through(bad_links: u64) -> (Vec<PlaybackEvent>, u32) {
    let total = std::fs::metadata(tone()).unwrap().len();
    let server = common::serve(&tone(), move |link| {
        (link <= bad_links).then_some(total / 3)
    });
    let links = Arc::new(AtomicU32::new(0));
    Player::set_null_output(true);
    let mut p = LuminaPlayback::with_resolver(
        timings(),
        Numbered {
            port: server.port,
            links: links.clone(),
        },
    );
    p.set_video(false);
    p.set_paused(false);
    p.load(&track(), 0).unwrap();
    let started = Instant::now();
    let mut events = Vec::new();
    while started.elapsed() < Duration::from_secs(90) {
        events.extend(p.poll());
        if events
            .iter()
            .any(|e| matches!(e, PlaybackEvent::Ended | PlaybackEvent::Failed { .. }))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    (events, links.load(Ordering::SeqCst))
}

#[test]
fn a_track_whose_first_links_are_refused_mid_track_plays_to_its_end_on_a_fresh_link() {
    let (events, links) = play_through(2);
    assert!(
        events.contains(&PlaybackEvent::Ended),
        "no end: {events:?} after {links} links"
    );
    assert_eq!(links, 3, "two refused links then one good one");
}

#[test]
fn a_track_whose_every_link_is_refused_fails_after_the_reopen_limit() {
    let (events, links) = play_through(u64::MAX);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, PlaybackEvent::Failed { .. })),
        "{events:?}"
    );
    assert_eq!(links, tunebench_core::ytdlp::REOPENS_AFTER_REFUSAL + 1);
}
