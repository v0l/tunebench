#![cfg(not(target_os = "android"))]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tunebench::player::{Player, PlayerEvent};

#[test]
fn a_player_opened_part_way_never_reports_a_position_before_its_clock_has_one() {
    Player::set_null_output(true);
    let tone = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone.webm");
    let start = Duration::from_secs(5);
    let mut player = Player::open(tone.to_str().unwrap(), start, 100).unwrap();
    let opened = Instant::now();
    let mut positions = Vec::new();
    while positions.len() < 20 {
        for event in player.poll() {
            match event {
                PlayerEvent::Position(p) => positions.push(p),
                PlayerEvent::Failed(e) => panic!("{e}"),
                _ => {}
            }
        }
        assert!(opened.elapsed() < Duration::from_secs(20), "{positions:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(positions.iter().all(|p| *p >= start), "{positions:?}");
}
