use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const CHANNEL: &str = "UCaaaaaaaaaaaaaaaaaaaaaa";

fn feed_xml(ids: &[&str]) -> String {
    let entries: String = ids
        .iter()
        .enumerate()
        .map(|(n, id)| {
            format!(
                "<entry><yt:videoId>{id}</yt:videoId><yt:channelId>{CHANNEL}</yt:channelId><title>t {id}</title><author><name>A</name></author><published>2026-12-1{}T10:00:00+00:00</published></entry>",
                n + 1
            )
        })
        .collect();
    format!(
        "<?xml version=\"1.0\"?><feed xmlns:yt=\"http://www.youtube.com/xml/schemas/2015\" xmlns=\"http://www.w3.org/2005/Atom\"><yt:channelId>aaaaaaaaaaaaaaaaaaaaaa</yt:channelId><title>A</title>{entries}</feed>"
    )
}

struct Server {
    url: String,
    requests: Arc<AtomicUsize>,
    seen: Arc<Mutex<Vec<Vec<String>>>>,
    etag: Arc<Mutex<String>>,
    ids: Arc<Mutex<Vec<&'static str>>>,
    max_age: Arc<Mutex<u64>>,
    stop: Arc<AtomicBool>,
}

fn serve() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let s = Server {
        url: format!("http://127.0.0.1:{port}/feed?channel_id="),
        requests: Arc::new(AtomicUsize::new(0)),
        seen: Arc::new(Mutex::new(Vec::new())),
        etag: Arc::new(Mutex::new("\"v1\"".into())),
        ids: Arc::new(Mutex::new(vec!["vid00000001"])),
        max_age: Arc::new(Mutex::new(0)),
        stop: Arc::new(AtomicBool::new(false)),
    };
    let (requests, seen, etag, ids, max_age, stop) = (
        s.requests.clone(),
        s.seen.clone(),
        s.etag.clone(),
        s.ids.clone(),
        s.max_age.clone(),
        s.stop.clone(),
    );
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut headers = Vec::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                headers.push(line.trim().to_string());
            }
            requests.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(200));
            let current = etag.lock().unwrap().clone();
            let matches = headers.iter().any(|h| {
                h.to_ascii_lowercase() == format!("if-none-match: {}", current.to_ascii_lowercase())
            });
            seen.lock().unwrap().push(headers);
            let age = *max_age.lock().unwrap();
            let reply = if matches {
                format!(
                    "HTTP/1.1 304 Not Modified\r\nETag: {current}\r\nCache-Control: max-age={age}\r\nConnection: close\r\n\r\n"
                )
            } else {
                let body = feed_xml(&ids.lock().unwrap());
                format!(
                    "HTTP/1.1 200 OK\r\nETag: {current}\r\nCache-Control: max-age={age}\r\nContent-Type: application/atom+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            };
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    s
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let port = self
            .url
            .split(':')
            .nth(2)
            .and_then(|r| r.split('/').next())
            .unwrap()
            .to_string();
        let _ = std::net::TcpStream::connect(format!("127.0.0.1:{port}"));
    }
}

fn bin(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_tunebench"));
    c.env("TUNEBENCH_CONFIG_DIR", dir)
        .env("RUST_BACKTRACE", "0");
    c
}

fn run(c: &mut Command) -> String {
    let out = c.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr)
}

fn import(dir: &Path) {
    let subs = dir.join("subs.json");
    std::fs::write(&subs, format!(r#"[{{"id":"{CHANNEL}","title":"A"}}]"#)).unwrap();
    run(bin(dir).args(["import", subs.to_str().unwrap()]));
}

fn refresh(dir: &Path, server: &Server) -> String {
    run(bin(dir)
        .env("TUNEBENCH_FEED_URL", &server.url)
        .arg("refresh"))
}

#[test]
fn a_refresh_inside_the_max_age_horizon_makes_no_request() {
    let d = tempfile::tempdir().unwrap();
    let s = serve();
    *s.max_age.lock().unwrap() = 900;
    import(d.path());
    let first = refresh(d.path(), &s);
    assert!(first.contains("1 new tracks"), "{first}");
    assert_eq!(s.requests.load(Ordering::SeqCst), 1);
    let second = refresh(d.path(), &s);
    assert_eq!(s.requests.load(Ordering::SeqCst), 1, "{second}");
    assert!(second.contains("0 new tracks"), "{second}");
}

#[test]
fn a_304_keeps_the_tracks_and_adds_none() {
    let d = tempfile::tempdir().unwrap();
    let s = serve();
    import(d.path());
    refresh(d.path(), &s);
    let second = refresh(d.path(), &s);
    assert_eq!(s.requests.load(Ordering::SeqCst), 2, "{second}");
    let sent = s.seen.lock().unwrap()[1].join("\n").to_ascii_lowercase();
    assert!(sent.contains("if-none-match: \"v1\""), "{sent}");
    assert!(
        second.contains("0 new tracks, 0 failed, 1 unheard"),
        "{second}"
    );
}

#[test]
fn a_changed_etag_fetches_and_adds_new_tracks_only() {
    let d = tempfile::tempdir().unwrap();
    let s = serve();
    import(d.path());
    refresh(d.path(), &s);
    *s.etag.lock().unwrap() = "\"v2\"".into();
    *s.ids.lock().unwrap() = vec!["vid00000001", "vid00000002"];
    let second = refresh(d.path(), &s);
    assert_eq!(s.requests.load(Ordering::SeqCst), 2);
    assert!(
        second.contains("1 new tracks, 0 failed, 2 unheard"),
        "{second}"
    );
}

#[test]
fn import_starts_no_yt_dlp_process() {
    let d = tempfile::tempdir().unwrap();
    let bin_dir = d.path().join("fakebin");
    std::fs::create_dir(&bin_dir).unwrap();
    let calls = d.path().join("calls.txt");
    let fake = bin_dir.join("yt-dlp");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\necho \"$@\" >> {}\necho 2026.01.01\n",
            calls.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin_dir.display(), std::env::var("PATH").unwrap());
    let subs = d.path().join("subs.json");
    std::fs::write(&subs, format!(r#"[{{"id":"{CHANNEL}","title":"A"}}]"#)).unwrap();
    run(bin(d.path())
        .env("PATH", &path)
        .args(["import", subs.to_str().unwrap()]));
    assert!(
        !calls.exists(),
        "{}",
        std::fs::read_to_string(&calls).unwrap_or_default()
    );
}
