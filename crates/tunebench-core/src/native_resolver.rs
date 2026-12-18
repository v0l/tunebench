use std::sync::OnceLock;
use std::time::{Duration, Instant};

use rustypipe::client::RustyPipe;
use rustypipe::error::{Error, ExtractionError};
use rustypipe::model::{AudioCodec, AudioStream, VideoCodec, VideoPlayer, VideoStream};

use crate::mode::Mode;
use crate::timing::Deadline;
use crate::ytdlp::{ResolveError, Resolved, Run};

const BITS_PER_KILOBIT: f64 = 1000.0;
const MILLIS_PER_SECOND: i64 = 1000;
const MAX_LINK_REDRAWS: u32 = 4;

fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("the resolver runtime starts")
    })
}

fn client() -> Result<&'static RustyPipe, ResolveError> {
    static CLIENT: OnceLock<Result<RustyPipe, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            let _guard = runtime().enter();
            RustyPipe::builder()
                .no_storage()
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|e| ResolveError::Bad(format!("rustypipe: {e}")))
}

pub fn best_audio(streams: &[AudioStream]) -> Option<&AudioStream> {
    let rank = |s: &&AudioStream| (s.codec == AudioCodec::Opus, s.bitrate);
    streams.iter().filter(|s| s.url.is_some()).max_by_key(rank)
}

pub fn best_picture(streams: &[VideoStream], wanted_height: Option<u32>) -> Option<&VideoStream> {
    let playable = |s: &&VideoStream| s.codec != VideoCodec::Unknown && s.url.is_some();
    let mut with_sound: Vec<&VideoStream> = streams.iter().filter(playable).collect();
    with_sound.sort_by_key(|s| (s.height, s.bitrate));
    match wanted_height {
        Some(h) => with_sound
            .iter()
            .find(|s| s.height >= h)
            .or(with_sound.last())
            .copied(),
        None => with_sound.last().copied(),
    }
}

pub fn classify(error: &Error) -> ResolveError {
    match error {
        Error::Extraction(
            ExtractionError::Unavailable { .. } | ExtractionError::NotFound { .. },
        ) => ResolveError::Unavailable(error.to_string()),
        other => ResolveError::Bad(other.to_string()),
    }
}

pub fn into_resolved(
    video_id: &str,
    mode: Mode,
    player: &VideoPlayer,
    now_ms: i64,
) -> Result<Resolved, ResolveError> {
    let duration =
        Some(Duration::from_secs(u64::from(player.details.duration))).filter(|d| !d.is_zero());
    let expires_ms = Some(now_ms + i64::from(player.expires_in_seconds) * MILLIS_PER_SECOND);
    let base = |url: String, format_id: u32, container: &str| Resolved {
        video_id: video_id.to_string(),
        url,
        duration,
        uploader: player.details.channel_name.clone(),
        channel_id: Some(player.details.channel_id.clone()).filter(|c| !c.is_empty()),
        format_id: Some(format_id.to_string()),
        container: Some(container.to_string()),
        codec: None,
        bitrate_kbps: None,
        sample_rate: None,
        channels: None,
        headers: Vec::new(),
        expires_ms,
        picture: false,
    };
    if let Mode::Video { height } = mode
        && let Some(v) = best_picture(&player.video_streams, height)
    {
        let mut r = base(v.url.clone().unwrap_or_default(), v.itag, "mp4");
        r.picture = true;
        r.bitrate_kbps = Some(f64::from(v.bitrate) / BITS_PER_KILOBIT);
        return Ok(r);
    }
    let a = best_audio(&player.audio_streams)
        .ok_or_else(|| ResolveError::Bad("no audio stream".into()))?;
    let mut r = base(
        a.url.clone().unwrap_or_default(),
        a.itag,
        match a.format {
            rustypipe::model::AudioFormat::Webm => "webm",
            rustypipe::model::AudioFormat::M4a => "m4a",
            _ => "audio",
        },
    );
    r.codec = Some(
        match a.codec {
            AudioCodec::Opus => "opus",
            AudioCodec::Mp4a => "aac",
            _ => "unknown",
        }
        .to_string(),
    );
    r.bitrate_kbps = Some(f64::from(a.bitrate) / BITS_PER_KILOBIT);
    r.channels = a.channels.map(u32::from);
    Ok(r)
}

pub fn resolve(video_id: &str, mode: Mode, deadline: &Deadline) -> Run {
    let span = crate::span::Span::start(format!("resolve {video_id}"));
    let started = Instant::now();
    let result = resolve_inner(video_id, mode, deadline, started);
    match &result {
        Ok(r) => span.ok(&format!(
            "{} {} picture {}",
            r.container.as_deref().unwrap_or("?"),
            r.codec.as_deref().unwrap_or("?"),
            r.picture
        )),
        Err(e) => span.fail(&e.to_string()),
    }
    Run {
        result,
        took: started.elapsed(),
    }
}

fn resolve_inner(
    video_id: &str,
    mode: Mode,
    deadline: &Deadline,
    started: Instant,
) -> Result<Resolved, ResolveError> {
    let client = client()?;
    let mut attempt = 0;
    loop {
        attempt += 1;
        let drawn_under = runtime()
            .block_on(client.query().get_visitor_data(false))
            .ok();
        let player = fetch_player(client, video_id, drawn_under.as_deref(), deadline, started)?;
        let resolved = into_resolved(video_id, mode, &player, crate::now_ms())?;
        let verdict = check_link(
            &resolved.url,
            last_byte_of(&player, mode, &resolved.url),
            &|url, last| link_serves_byte(url, last, deadline),
        );
        match verdict {
            LinkCheck::Serves | LinkCheck::Unknown => return Ok(resolved),
            LinkCheck::Refused if attempt > MAX_LINK_REDRAWS => {
                return Err(ResolveError::Bad(format!(
                    "{attempt} links in a row refused the end of the stream"
                )));
            }
            LinkCheck::Refused => {
                log::warn!(
                    "{video_id}: link refused its last byte, dropping visitor data and resolving again (try {attempt})"
                );
                if let Some(vd) = drawn_under.as_deref() {
                    client.query().remove_visitor_data(vd);
                }
            }
        }
    }
}

fn fetch_player(
    client: &RustyPipe,
    video_id: &str,
    visitor_data: Option<&str>,
    deadline: &Deadline,
    started: Instant,
) -> Result<VideoPlayer, ResolveError> {
    let query = client.query().visitor_data_opt(visitor_data);
    let fetch = query.player(video_id);
    runtime().block_on(async {
        match deadline.limit {
            Some(limit) => {
                tokio::time::timeout(limit, fetch)
                    .await
                    .map_err(|_| ResolveError::Hung {
                        after: started.elapsed(),
                        deadline: deadline.describe(),
                    })?
            }
            None => fetch.await,
        }
        .map_err(|e| classify(&e))
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkCheck {
    Serves,
    Refused,
    Unknown,
}

fn last_byte_of(player: &VideoPlayer, mode: Mode, url: &str) -> Option<u64> {
    match mode {
        Mode::Video { .. } => player
            .video_streams
            .iter()
            .find(|s| s.url.as_deref() == Some(url))
            .and_then(|s| s.size),
        _ => player
            .audio_streams
            .iter()
            .find(|s| s.url.as_deref() == Some(url))
            .map(|s| s.size),
    }
    .filter(|n| *n > 0)
    .map(|n| n - 1)
}

pub fn check_link(
    url: &str,
    last_byte: Option<u64>,
    serves: &dyn Fn(&str, u64) -> Option<bool>,
) -> LinkCheck {
    let Some(last) = last_byte else {
        return LinkCheck::Unknown;
    };
    match serves(url, last) {
        Some(true) => LinkCheck::Serves,
        Some(false) => LinkCheck::Refused,
        None => LinkCheck::Unknown,
    }
}

fn link_serves_byte(url: &str, last: u64, deadline: &Deadline) -> Option<bool> {
    let agent = crate::net::agent(deadline);
    let resp = agent
        .get(url)
        .header("Range", format!("bytes={last}-{last}"))
        .call()
        .ok()?;
    let status = resp.status().as_u16();
    match status {
        200 | 206 => Some(true),
        s if crate::probe::is_refusal(s) => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    fn serve_status(status: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                while reader.read_line(&mut line).map(|n| n > 2).unwrap_or(false) {
                    line.clear();
                }
                let _ = stream.write_all(
                    format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .as_bytes(),
                );
            }
        });
        format!("http://127.0.0.1:{port}/x")
    }

    #[test]
    fn a_link_is_judged_by_whether_it_serves_the_last_byte() {
        let d = Deadline::from_history(&[]);
        for (status, want) in [
            ("206 Partial Content", LinkCheck::Serves),
            ("403 Forbidden", LinkCheck::Refused),
            ("410 Gone", LinkCheck::Refused),
            ("503 Service Unavailable", LinkCheck::Unknown),
        ] {
            let url = serve_status(status);
            let got = check_link(&url, Some(1000), &|u, last| link_serves_byte(u, last, &d));
            assert_eq!(got, want, "{status}");
        }
    }

    #[test]
    fn a_link_with_no_known_size_is_not_judged() {
        assert_eq!(
            check_link("http://127.0.0.1:1/x", None, &|_, _| Some(false)),
            LinkCheck::Unknown
        );
    }

    #[test]
    fn an_unreachable_server_does_not_condemn_the_link() {
        let d = Deadline::from_history(&[]);
        let got = check_link("http://127.0.0.1:1/x", Some(10), &|u, last| {
            link_serves_byte(u, last, &d)
        });
        assert_eq!(got, LinkCheck::Unknown);
    }
}
