use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::mode::Mode;
use crate::timing::Deadline;

pub const PROGRAM: &str = "yt-dlp";
pub const PROGRAM_VAR: &str = "TUNEBENCH_YTDLP";

#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub video_id: String,
    pub url: String,
    pub duration: Option<Duration>,
    pub uploader: Option<String>,
    pub channel_id: Option<String>,
    pub format_id: Option<String>,
    pub container: Option<String>,
    pub codec: Option<String>,
    pub bitrate_kbps: Option<f64>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
    pub headers: Vec<(String, String)>,
    pub expires_ms: Option<i64>,
    pub picture: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
    Missing(String),
    Unavailable(String),
    Hung { after: Duration, deadline: String },
    Bad(String),
    Off(String),
}

pub const REOPENS_AFTER_REFUSAL: u32 = 3;

pub fn direct(url: &str, picture: bool) -> Resolved {
    Resolved {
        video_id: url.to_string(),
        url: url.to_string(),
        duration: None,
        uploader: None,
        channel_id: None,
        format_id: None,
        container: None,
        codec: None,
        bitrate_kbps: None,
        sample_rate: None,
        channels: None,
        headers: Vec::new(),
        expires_ms: None,
        picture,
    }
}

pub fn open_was_refused(player_error: &str) -> bool {
    player_error.contains("403")
}

pub fn stream_read_failed(player_error: &str) -> bool {
    player_error.contains("Stream read failed")
}

pub fn link_gave_out(player_error: &str) -> bool {
    open_was_refused(player_error) || stream_read_failed(player_error)
}

pub fn url_host(url: &str) -> &str {
    url.split("://")
        .nth(1)
        .and_then(|r| r.split(['/', '?']).next())
        .unwrap_or("?")
}

pub fn refusal_status(player_error: &str) -> Option<u16> {
    let rest = player_error.split("HTTP status ").nth(1)?;
    rest.split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

pub fn reopen_line(
    track: &str,
    attempt: u32,
    pos_ms: i64,
    cause: &str,
    host: Option<&str>,
) -> String {
    let status = refusal_status(cause).map_or("none".to_string(), |s| s.to_string());
    let track = if track.contains("://") {
        url_host(track)
    } else {
        track
    };
    format!(
        "reopening track={track} attempt={attempt} pos_ms={pos_ms} status={status} host={}",
        host.unwrap_or("?")
    )
}

pub fn reopen_attempt(attempt: u32, from_ms: i64, at_ms: i64) -> Option<u32> {
    let attempt = if at_ms > from_ms { 1 } else { attempt };
    (attempt <= REOPENS_AFTER_REFUSAL).then_some(attempt + 1)
}

impl ResolveError {
    pub fn marks_unavailable(&self) -> bool {
        matches!(self, ResolveError::Unavailable(_))
    }
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolveError::Missing(e) => write!(f, "cannot run {PROGRAM}: {e}"),
            ResolveError::Unavailable(e) => write!(f, "{e}"),
            ResolveError::Hung { after, deadline } => write!(
                f,
                "{PROGRAM} gave no answer in {} ms (deadline {deadline})",
                after.as_millis()
            ),
            ResolveError::Bad(e) => write!(f, "{PROGRAM} output: {e}"),
            ResolveError::Off(e) => write!(f, "{e}"),
        }
    }
}

pub fn program() -> String {
    std::env::var(PROGRAM_VAR)
        .ok()
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| PROGRAM.into())
}

pub const FORMAT: &str = "bestaudio[acodec=opus]/bestaudio";
pub const VIDEO_FORMAT: &str = "b*[protocol*=m3u8]/b*[vcodec!=none][acodec!=none]";

pub fn format_for(mode: Mode) -> &'static str {
    if mode.is_video() {
        VIDEO_FORMAT
    } else {
        FORMAT
    }
}

pub fn args(video_id: &str, mode: Mode) -> Vec<String> {
    [
        "--no-warnings",
        "--no-playlist",
        "--ignore-config",
        "-f",
        format_for(mode),
        "--print",
        "%(.{id,url,manifest_url,vcodec,height,duration,uploader,channel_id,format_id,ext,acodec,abr,asr,audio_channels,http_headers})j",
        "--",
    ]
    .iter()
    .map(|s| s.to_string())
    .chain(std::iter::once(crate::feed::watch_url(video_id)))
    .collect()
}

pub fn version() -> Result<String, ResolveError> {
    static VERSION: std::sync::OnceLock<Result<String, ResolveError>> = std::sync::OnceLock::new();
    VERSION.get_or_init(probe_version).clone()
}

fn probe_version() -> Result<String, ResolveError> {
    let span = crate::span::Span::start(format!("{PROGRAM} version probe"));
    let out = Command::new(program())
        .arg("--version")
        .output()
        .map_err(|e| ResolveError::Missing(e.to_string()));
    let version = out.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    match &version {
        Ok(v) => span.ok(&format!("{} {v}", program())),
        Err(e) => span.fail(&e.to_string()),
    }
    version
}

pub struct Run {
    pub result: Result<Resolved, ResolveError>,
    pub took: Duration,
}

pub fn resolve(video_id: &str, mode: Mode, deadline: &Deadline) -> Run {
    let _ = version();
    resolve_with(&program(), video_id, mode, deadline)
}

pub fn resolve_with(program: &str, video_id: &str, mode: Mode, deadline: &Deadline) -> Run {
    let span = crate::span::Span::start(format!("resolve {video_id}"));
    let started = Instant::now();
    let result = run(program, video_id, mode, deadline, started);
    match &result {
        Ok(r) => span.ok(&format!(
            "{} {} {} Hz {} ch",
            r.container.as_deref().unwrap_or("?"),
            r.codec.as_deref().unwrap_or("?"),
            r.sample_rate.map(|v| v.to_string()).unwrap_or("?".into()),
            r.channels.map(|v| v.to_string()).unwrap_or("?".into())
        )),
        Err(e) => span.fail(&e.to_string()),
    }
    Run {
        result,
        took: started.elapsed(),
    }
}

fn run(
    program: &str,
    video_id: &str,
    mode: Mode,
    deadline: &Deadline,
    started: Instant,
) -> Result<Resolved, ResolveError> {
    let mut child = Command::new(program)
        .args(args(video_id, mode))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| ResolveError::Missing(e.to_string()))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or(ResolveError::Bad("no stdout".into()))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or(ResolveError::Bad("no stderr".into()))?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = String::new();
        let mut errs = String::new();
        let _ = stdout.read_to_string(&mut out);
        let _ = stderr.read_to_string(&mut errs);
        let _ = tx.send((out, errs));
    });
    let got = match deadline.limit {
        Some(limit) => rx.recv_timeout(limit).ok(),
        None => rx.recv().ok(),
    };
    let Some((out, errs)) = got else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(ResolveError::Hung {
            after: started.elapsed(),
            deadline: deadline.describe(),
        });
    };
    let status = child.wait().map_err(|e| ResolveError::Bad(e.to_string()))?;
    if !status.success() {
        return Err(classify(&errs, status.code()));
    }
    parse(video_id, mode, &out)
}

pub fn classify(stderr: &str, code: Option<i32>) -> ResolveError {
    let line = stderr
        .lines()
        .rev()
        .find(|l| l.starts_with("ERROR:"))
        .or_else(|| stderr.lines().rev().find(|l| !l.trim().is_empty()))
        .unwrap_or("")
        .trim()
        .to_string();
    if line.starts_with("ERROR:") {
        ResolveError::Unavailable(line.trim_start_matches("ERROR:").trim().to_string())
    } else {
        ResolveError::Bad(format!("exit {code:?}: {line}"))
    }
}

fn query_param(url: &str, key: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()?
        .query_pairs()
        .find_map(|(k, v)| (k == key).then(|| v.into_owned()))
}

pub fn parse(video_id: &str, mode: Mode, stdout: &str) -> Result<Resolved, ResolveError> {
    let line = stdout
        .lines()
        .find(|l| l.trim_start().starts_with('{'))
        .ok_or_else(|| ResolveError::Bad("no JSON line".into()))?;
    let v: serde_json::Value =
        serde_json::from_str(line).map_err(|e| ResolveError::Bad(e.to_string()))?;
    let s = |k: &str| {
        v.get(k)
            .and_then(|x| x.as_str())
            .filter(|x| !x.is_empty() && *x != "none")
            .map(str::to_string)
    };
    let n = |k: &str| v.get(k).and_then(|x| x.as_f64());
    let picture = mode.is_video() && s("vcodec").is_some();
    let url = match (picture, s("manifest_url")) {
        (true, Some(manifest)) => manifest,
        _ => s("url").ok_or_else(|| ResolveError::Bad("no stream url".into()))?,
    };
    if url.contains(".m3u8") && s("ext").as_deref() == Some("mp4") {
        log::info!("{video_id}: stream is a manifest, handing it to the player as is");
    }
    let headers = v
        .get("http_headers")
        .and_then(|h| h.as_object())
        .map(|h| {
            h.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    Ok(Resolved {
        video_id: s("id").unwrap_or_else(|| video_id.to_string()),
        expires_ms: query_param(&url, "expire")
            .and_then(|e| e.parse::<i64>().ok())
            .map(|e| e * 1000),
        url,
        duration: n("duration")
            .filter(|d| d.is_finite() && *d > 0.0)
            .map(Duration::from_secs_f64),
        uploader: s("uploader"),
        channel_id: s("channel_id"),
        format_id: s("format_id"),
        container: s("ext"),
        codec: s("acodec"),
        bitrate_kbps: n("abr"),
        sample_rate: n("asr").map(|r| r as u32),
        channels: n("audio_channels").map(|c| c as u32),
        headers,
        picture,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_reopen_line_names_host_and_status_but_never_the_query() {
        let cause = "range request at 1105106 of 3000000 bytes refused with HTTP status 403, the url will not serve more";
        let host = super::url_host("https://rr3.googlevideo.com/videoplayback?sig=SECRET&expire=1");
        let line = super::reopen_line("tN88mubQKBs", 2, 55_000, cause, Some(host));
        assert_eq!(
            line,
            "reopening track=tN88mubQKBs attempt=2 pos_ms=55000 status=403 host=rr3.googlevideo.com"
        );
        assert!(!line.contains('?') && !line.contains("SECRET"));
    }

    use super::*;

    const OUT: &str = r#"{"id": "vid00000001", "url": "https://example.invalid/videoplayback?expire=1797439163&itag=251&source=youtube", "duration": 296, "uploader": "Made Up Beats", "channel_id": "UCaaaaaaaaaaaaaaaaaaaaaa", "format_id": "251", "ext": "webm", "acodec": "opus", "abr": 129.4, "asr": 48000, "audio_channels": 2, "http_headers": {"User-Agent": "UA", "Accept": "*/*"}}"#;

    #[test]
    fn a_direct_url_becomes_a_resolved_record_without_a_resolver() {
        let r = direct("https://stream.mux.com/abc.m3u8", true);
        assert_eq!(r.url, "https://stream.mux.com/abc.m3u8");
        assert!(r.picture);
        assert_eq!(r.duration, None);
        assert!(!direct("https://stream.mux.com/abc.m3u8", false).picture);
    }

    #[test]
    fn opus_is_asked_for_first_and_any_best_audio_is_the_fallback() {
        let a = args("x", Mode::Audio);
        let f = a.iter().position(|x| x == "-f").unwrap();
        let (first, fallback) = a[f + 1].split_once('/').unwrap();
        assert_eq!(first, "bestaudio[acodec=opus]");
        assert_eq!(fallback, "bestaudio");
    }

    #[test]
    fn the_expiry_is_read_from_the_query_whatever_its_position() {
        let r = parse(
            "x",
            Mode::Audio,
            r#"{"id":"x","url":"https://e.invalid/v?a=1&expire=1797439163&b=2"}"#,
        )
        .unwrap();
        assert_eq!(r.expires_ms, Some(1_797_439_163_000));
        let r = parse(
            "x",
            Mode::Audio,
            r#"{"id":"x","url":"https://e.invalid/v?noexpire=5"}"#,
        )
        .unwrap();
        assert_eq!(r.expires_ms, None);
    }

    #[test]
    fn a_refused_open_is_told_apart_from_other_player_errors() {
        assert!(open_was_refused(
            "Open failed: Server returned 403 Forbidden (access denied)"
        ));
        assert!(!open_was_refused(
            "Open failed: Invalid data found when processing input"
        ));
    }

    #[test]
    fn a_link_that_gave_out_mid_track_is_told_from_an_open_that_was_refused() {
        assert!(link_gave_out(
            "Stream read failed: decode failed: read: Input/output error"
        ));
        assert!(link_gave_out(
            "audio decode failed before the first sample: Stream read failed: decode failed: read: Input/output error"
        ));
        assert!(link_gave_out("range request answered HTTP status 403"));
        assert!(!link_gave_out(
            "Open failed: Invalid data found when processing input"
        ));
        assert!(!open_was_refused(
            "Stream read failed: decode failed: read: Input/output error"
        ));
    }

    #[test]
    fn the_print_line_gives_the_stream_and_its_format() {
        let r = parse("vid00000001", Mode::Audio, OUT).unwrap();
        assert_eq!(r.video_id, "vid00000001");
        assert_eq!(r.duration, Some(Duration::from_secs(296)));
        assert_eq!(r.codec.as_deref(), Some("opus"));
        assert_eq!(r.container.as_deref(), Some("webm"));
        assert_eq!(r.sample_rate, Some(48000));
        assert_eq!(r.channels, Some(2));
        assert_eq!(r.expires_ms, Some(1_797_439_163_000));
        assert!(r.headers.contains(&("User-Agent".into(), "UA".into())));
    }

    #[test]
    fn a_yt_dlp_error_line_means_the_video_is_unavailable() {
        let e = classify(
            "[youtube] x: Downloading webpage\nERROR: [youtube] x: This video is unavailable\n",
            Some(1),
        );
        assert!(e.marks_unavailable(), "{e:?}");
        assert!(e.to_string().contains("This video is unavailable"));
        assert!(!classify("Traceback: boom", Some(2)).marks_unavailable());
    }

    #[test]
    fn video_mode_asks_for_a_muxed_manifest_and_uses_its_link() {
        let a = args("x", Mode::Video { height: Some(450) });
        let f = a.iter().position(|x| x == "-f").unwrap();
        assert_eq!(a[f + 1], VIDEO_FORMAT);
        assert!(!VIDEO_FORMAT.contains("height"));
        let line = r#"{"id":"x","url":"https://e.invalid/v.m3u8","manifest_url":"https://e.invalid/master.m3u8","vcodec":"avc1","height":720}"#;
        let r = parse("x", Mode::Video { height: None }, line).unwrap();
        assert!(r.picture);
        assert_eq!(r.url, "https://e.invalid/master.m3u8");
        let r = parse("x", Mode::Audio, line).unwrap();
        assert!(!r.picture);
        assert_eq!(r.url, "https://e.invalid/v.m3u8");
    }

    #[test]
    fn a_video_answer_with_no_video_codec_is_not_a_picture() {
        let line = r#"{"id":"x","url":"https://e.invalid/a","vcodec":"none"}"#;
        assert!(
            !parse("x", Mode::Video { height: None }, line)
                .unwrap()
                .picture
        );
    }

    #[test]
    fn output_without_json_or_url_is_not_a_stream() {
        assert!(parse("x", Mode::Audio, "").is_err());
        assert!(parse("x", Mode::Audio, r#"{"id":"x"}"#).is_err());
    }

    #[test]
    fn the_video_id_is_passed_after_a_double_dash() {
        let a = args("-abcdefghij", Mode::Audio);
        let dd = a.iter().position(|x| x == "--").unwrap();
        assert_eq!(a[dd + 1], "https://www.youtube.com/watch?v=-abcdefghij");
    }

    #[cfg(unix)]
    #[test]
    fn a_child_that_hangs_past_its_measured_deadline_is_killed() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("fake-yt-dlp");
        std::fs::write(&fake, "#!/bin/sh\nexec sleep 30\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let deadline = Deadline::from_history(&[Duration::from_millis(50)]);
        let started = Instant::now();
        let r = resolve_with(&fake.to_string_lossy(), "x", Mode::Audio, &deadline);
        assert!(
            matches!(r.result, Err(ResolveError::Hung { .. })),
            "{:?}",
            r.result
        );
        assert!(started.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn a_missing_program_is_not_an_unavailable_video() {
        let r = resolve_with(
            "/nonexistent/yt-dlp",
            "x",
            Mode::Audio,
            &Deadline::from_history(&[]),
        );
        let e = r.result.unwrap_err();
        assert!(matches!(e, ResolveError::Missing(_)), "{e:?}");
        assert!(!e.marks_unavailable());
    }
}
