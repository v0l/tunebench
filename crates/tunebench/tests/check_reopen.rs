#![cfg(not(target_os = "android"))]

mod common;

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

const OPENS_TO_ZERO: u64 = 2;

fn tone() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone.webm")
}

fn check(refusals: u64) -> (String, bool, Vec<String>) {
    let total = std::fs::metadata(tone()).unwrap().len();
    let opens = Arc::new(AtomicU64::new(0));
    let counter = opens.clone();
    let server = common::serve_refusing(&tone(), move |_, start, end| {
        if start == 0 {
            counter.fetch_add(1, Ordering::SeqCst);
        }
        end >= total / 3 && counter.load(Ordering::SeqCst) <= refusals * OPENS_TO_ZERO
    });
    let dir = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_tunebench"))
        .env("TUNEBENCH_CONFIG_DIR", dir.path())
        .env("RUST_BACKTRACE", "0")
        .args([
            "play",
            "check",
            "--url",
            &format!("http://127.0.0.1:{}/tone.webm?sig=SECRET", server.port),
            "--from",
            "1",
            "--seconds",
            "19",
        ])
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    let lines = text
        .lines()
        .filter(|l| l.starts_with("reopening "))
        .map(str::to_string)
        .collect();
    (text, out.status.success(), lines)
}

#[test]
fn a_check_whose_link_is_refused_twice_reopens_at_the_position_and_reaches_the_end() {
    let (text, ok, lines) = check(2);
    assert!(ok, "{text}");
    assert!(text.contains("ended:"), "{text}");
    assert!(lines.len() >= 2, "{lines:?}");
    assert!(lines[0].contains("attempt=2"), "{lines:?}");
    assert!(
        lines.iter().all(|l| l.contains("host=127.0.0.1")),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .all(|l| !l.contains('?') && !l.contains("SECRET"))
    );
    assert!(!lines[0].contains("pos_ms=0 "), "{lines:?}");
}

#[test]
fn a_check_whose_link_is_always_refused_gives_up_after_the_reopen_limit() {
    let (text, ok, lines) = check(u64::MAX);
    assert!(!ok, "{text}");
    assert_eq!(
        lines.len() as u32,
        tunebench_core::ytdlp::REOPENS_AFTER_REFUSAL,
        "{lines:?}"
    );
    assert!(lines.last().unwrap().contains("attempt=4"), "{lines:?}");
}
