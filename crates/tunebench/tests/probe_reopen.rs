#![cfg(not(target_os = "android"))]

mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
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
        let mut resolved = tunebench_core::ytdlp::direct(
            &format!("http://127.0.0.1:{}/tone.webm?link={n}", self.port),
            false,
        );
        resolved.video_id = id.into();
        resolved.duration = Some(Duration::from_secs(20));
        Run {
            result: Ok(Resolved { ..resolved }),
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

type Request = (u64, u64, u64);

fn play_from(
    refusing_links: u64,
    from_ms: i64,
) -> (Vec<PlaybackEvent>, u32, u64, Vec<Request>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let server = common::serve_refusing(&tone(), move |link, start, end| {
        log.lock().unwrap().push((link, start, end));
        link <= refusing_links && start > 0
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
    p.load(&track(), from_ms).unwrap();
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
    let requests = seen.lock().unwrap().clone();
    (
        events,
        links.load(Ordering::SeqCst),
        server.refused.load(Ordering::SeqCst),
        requests,
    )
}

#[test]
fn two_urls_that_refuse_the_position_are_probed_and_dropped_before_the_player_opens_the_third() {
    let (events, links, refused, requests) = play_from(2, 10_000);
    assert!(events.contains(&PlaybackEvent::Ended), "{events:?}");
    assert_eq!(links, 3, "two probed urls then the url that serves");
    assert_eq!(
        refused, 2,
        "only the probes were refused, the player never was"
    );
    let probes_at_position: Vec<u64> = requests
        .iter()
        .filter(|(_, s, e)| s == e && *s > 0)
        .map(|(l, _, _)| *l)
        .collect();
    assert_eq!(probes_at_position, vec![1, 2, 3], "{requests:?}");
    let player_links: std::collections::BTreeSet<u64> = requests
        .iter()
        .filter(|(_, s, e)| e > s)
        .map(|(l, _, _)| *l)
        .collect();
    assert_eq!(
        player_links.into_iter().collect::<Vec<_>>(),
        vec![3],
        "{requests:?}"
    );
}

#[test]
fn a_track_whose_urls_all_refuse_the_position_fails_after_the_reopen_limit_of_probes() {
    let (events, links, _, _) = play_from(u64::MAX, 10_000);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, PlaybackEvent::Failed { .. })),
        "{events:?}"
    );
    assert_eq!(links, tunebench_core::ytdlp::REOPENS_AFTER_REFUSAL + 1);
}
