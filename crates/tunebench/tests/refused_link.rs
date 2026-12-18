#![cfg(not(target_os = "android"))]

mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tunebench::player::{Player, PlayerEvent};

fn tone() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone.webm")
}

#[test]
fn a_signed_link_that_refuses_past_its_first_bytes_fails_the_player_with_the_403() {
    let total = std::fs::metadata(tone()).unwrap().len();
    let server = common::serve(&tone(), move |_| Some(total / 3));
    let url = format!("http://127.0.0.1:{}/tone.webm?link=1", server.port);
    Player::set_null_output(true);
    let mut player = Player::open(&url, Duration::ZERO, 100).expect("open");
    let started = Instant::now();
    let mut failure = None;
    while started.elapsed() < Duration::from_secs(60) && failure.is_none() {
        for ev in player.poll() {
            match ev {
                PlayerEvent::Failed(e) => failure = Some(e),
                PlayerEvent::Ended => panic!("the track ended though the link refused its tail"),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let e = failure.expect("no failure was reported for a refused link");
    assert!(tunebench_core::ytdlp::link_gave_out(&e), "{e}");
    assert!(server.refused.load(std::sync::atomic::Ordering::SeqCst) > 0);
}
