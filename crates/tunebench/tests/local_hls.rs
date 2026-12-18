#![cfg(not(target_os = "android"))]

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use tunebench::player::{Player, PlayerEvent};

fn serve_fixture(dir: PathBuf) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let dir = dir.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                if reader.read_line(&mut request).is_err() {
                    return;
                }
                let mut line = String::new();
                while reader.read_line(&mut line).map(|n| n > 2).unwrap_or(false) {
                    line.clear();
                }
                let path = request.split_whitespace().nth(1).unwrap_or("/");
                let path = path.split('?').next().unwrap().trim_start_matches('/');
                let body = std::fs::read(dir.join(path));
                let response = match body {
                    Ok(body) => {
                        let mime = if path.ends_with(".m3u8") {
                            "application/vnd.apple.mpegurl"
                        } else {
                            "video/mp4"
                        };
                        let mut r = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .into_bytes();
                        r.extend(body);
                        r
                    }
                    Err(_) => {
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_vec()
                    }
                };
                let _ = stream.write_all(&response);
            });
        }
    });
    port
}

#[test]
fn a_split_audio_and_video_hls_stream_plays_to_its_end_without_network() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/split_av_hls");
    let port = serve_fixture(dir);
    let url = format!("http://127.0.0.1:{port}/live.m3u8");
    Player::set_null_output(true);
    let mut player = Player::open_video(&url, Duration::ZERO, 100, Some(720)).expect("open");
    let mut sound = false;
    let mut picture = false;
    let mut ended = false;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(30) && !ended {
        for ev in player.poll() {
            match ev {
                PlayerEvent::FirstSound { .. } => sound = true,
                PlayerEvent::FirstPicture { .. } => picture = true,
                PlayerEvent::Ended => ended = true,
                PlayerEvent::Failed(e) => panic!("failed: {e}"),
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(sound, "no sound played");
    assert!(picture, "no picture was shown");
    assert!(ended, "the stream did not reach its end");
}
