#![cfg(not(target_os = "android"))]

mod common;

use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

fn tone() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tone.webm")
}

fn check(refused: fn(reopens: u64, past_a_third: bool) -> bool) -> (String, bool, Vec<String>) {
    let total = std::fs::metadata(tone()).unwrap().len();
    let reopens = Arc::new(AtomicU64::new(0));
    let seen = reopens.clone();
    let server = common::serve_refusing(&tone(), move |_, _, end| {
        refused(seen.load(Ordering::SeqCst), end >= total / 3)
    });
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_tunebench"))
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
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr.read_to_end(&mut bytes).unwrap();
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let mut text = String::new();
    let mut lines = Vec::new();
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        let line = line.unwrap();
        if line.starts_with("reopening ") {
            reopens.fetch_add(1, Ordering::SeqCst);
            lines.push(line.clone());
        }
        text.push_str(&line);
        text.push('\n');
    }
    let ok = child.wait().unwrap().success();
    text.push_str(&errors.join().unwrap());
    (text, ok, lines)
}

#[test]
fn a_check_whose_link_is_refused_twice_reopens_at_the_position_and_reaches_the_end() {
    let (text, ok, lines) = check(|reopens, past_a_third| reopens < 2 && past_a_third);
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
    let (text, ok, lines) = check(|reopens, past_a_third| reopens > 0 || past_a_third);
    assert!(!ok, "{text}");
    assert_eq!(
        lines.len() as u32,
        tunebench_core::ytdlp::REOPENS_AFTER_REFUSAL,
        "{lines:?}"
    );
    assert!(lines.last().unwrap().contains("attempt=4"), "{lines:?}");
}
