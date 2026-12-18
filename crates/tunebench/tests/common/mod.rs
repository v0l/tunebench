use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub struct CappedServer {
    pub port: u16,
    #[allow(dead_code)]
    pub refused: Arc<AtomicU64>,
}

#[allow(dead_code)]
pub fn serve(
    file: &Path,
    cap: impl Fn(u64) -> Option<u64> + Send + Sync + 'static,
) -> CappedServer {
    serve_refusing(file, move |link, _, end| {
        cap(link).is_some_and(|c| end >= c)
    })
}

pub fn serve_refusing(
    file: &Path,
    refuse: impl Fn(u64, u64, u64) -> bool + Send + Sync + 'static,
) -> CappedServer {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let refused = Arc::new(AtomicU64::new(0));
    let counter = refused.clone();
    let body = Arc::new(std::fs::read(file).unwrap());
    let cap = Arc::new(refuse);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let body = body.clone();
            let refused = counter.clone();
            let cap = cap.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                if reader.read_line(&mut request).is_err() {
                    return;
                }
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
                let mut range = None;
                let mut line = String::new();
                while reader.read_line(&mut line).map(|n| n > 2).unwrap_or(false) {
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        range = Some(v.trim().to_string());
                    }
                    line.clear();
                }
                let total = body.len() as u64;
                let (start, end) = match range.as_deref().and_then(|r| r.split_once('-')) {
                    Some((s, e)) => (
                        s.parse().unwrap_or(0),
                        e.parse().unwrap_or(total - 1).min(total - 1),
                    ),
                    None => (0, total - 1),
                };
                let link: u64 = path
                    .split("link=")
                    .nth(1)
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                if cap(link, start, end) {
                    refused.fetch_add(1, Ordering::SeqCst);
                    let _ = stream.write_all(
                        b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    return;
                }
                let slice = &body[start as usize..=end as usize];
                let head = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/webm\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    slice.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(slice);
            });
        }
    });
    CappedServer { port, refused }
}
