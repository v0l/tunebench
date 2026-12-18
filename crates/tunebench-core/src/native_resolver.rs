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
    let query = client.query();
    let fetch = query.player(video_id);
    let player = runtime().block_on(async {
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
    })?;
    into_resolved(video_id, mode, &player, crate::now_ms())
}
