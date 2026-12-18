use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use crate::mode::Mode;
use crate::timing::Deadline;
use crate::ytdlp::{self, Resolved, Run};

pub trait Resolver: Send + Sync + 'static {
    fn resolve(&self, video_id: &str, mode: Mode, deadline: &Deadline) -> Run;
}

#[derive(Default)]
pub struct YtDlp;

#[derive(Default)]
pub struct PlaybackOff;

pub const PLAYBACK_OFF: &str = "Playback is off in this Android build";

impl Resolver for PlaybackOff {
    fn resolve(&self, _: &str, _: Mode, _: &Deadline) -> Run {
        Run {
            result: Err(ytdlp::ResolveError::Off(PLAYBACK_OFF.into())),
            took: Duration::ZERO,
        }
    }
}

#[cfg(not(target_os = "android"))]
pub type PlatformResolver = NativeThenYtDlp;
#[cfg(target_os = "android")]
pub type PlatformResolver = PlaybackOff;

#[cfg(not(target_os = "android"))]
#[derive(Default)]
pub struct Native;

#[cfg(not(target_os = "android"))]
impl Resolver for Native {
    fn resolve(&self, video_id: &str, mode: Mode, deadline: &Deadline) -> Run {
        crate::native_resolver::resolve(video_id, mode, deadline)
    }
}

#[cfg(not(target_os = "android"))]
#[derive(Default)]
pub struct NativeThenYtDlp;

#[cfg(not(target_os = "android"))]
impl Resolver for NativeThenYtDlp {
    fn resolve(&self, video_id: &str, mode: Mode, deadline: &Deadline) -> Run {
        let native = crate::native_resolver::resolve(video_id, mode, deadline);
        let needs_manifest = mode.is_video() && native.result.as_ref().is_ok_and(|r| !r.picture);
        let failed = native
            .result
            .as_ref()
            .is_err_and(|e| !e.marks_unavailable());
        if !(needs_manifest || failed) {
            return native;
        }
        log::info!("{video_id}: native resolve gave no usable stream, trying yt-dlp");
        let fallback = ytdlp::resolve(video_id, mode, deadline);
        match (&fallback.result, &native.result) {
            (Err(_), Ok(_)) => native,
            _ => fallback,
        }
    }
}

impl Resolver for YtDlp {
    fn resolve(&self, video_id: &str, mode: Mode, deadline: &Deadline) -> Run {
        ytdlp::resolve(video_id, mode, deadline)
    }
}

enum Slot {
    Empty,
    Flying {
        video_id: String,
        rx: Receiver<Run>,
    },
    Ready {
        video_id: String,
        resolved: Box<Resolved>,
        took: Duration,
    },
    Failed {
        video_id: String,
    },
}

impl Slot {
    fn video_id(&self) -> Option<&str> {
        match self {
            Slot::Empty => None,
            Slot::Flying { video_id, .. }
            | Slot::Ready { video_id, .. }
            | Slot::Failed { video_id } => Some(video_id),
        }
    }
}

pub fn time_left_covers_a_resolve(expires_ms: Option<i64>, now_ms: i64, took: Duration) -> bool {
    expires_ms.is_none_or(|e| e - now_ms >= took.as_millis() as i64)
}

pub struct Preloader<R: Resolver> {
    resolver: Arc<R>,
    wanted: Option<String>,
    slot: Slot,
    mode: Mode,
    in_flight: Arc<AtomicBool>,
}

impl<R: Resolver> Preloader<R> {
    pub fn new(resolver: R) -> Preloader<R> {
        Preloader {
            resolver: Arc::new(resolver),
            wanted: None,
            slot: Slot::Empty,
            mode: Mode::Audio,
            in_flight: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: Mode) {
        if !self.mode.same_kind(mode) {
            self.slot = Slot::Empty;
        }
        self.mode = mode;
    }

    pub fn want(&mut self, video_id: Option<&str>) {
        if self.slot.video_id() != video_id {
            self.slot = Slot::Empty;
        }
        self.wanted = video_id.map(str::to_string);
    }

    pub fn invalidate(&mut self) {
        self.wanted = None;
        self.slot = Slot::Empty;
    }

    pub fn ready_id(&self) -> Option<&str> {
        match &self.slot {
            Slot::Ready { video_id, .. } => Some(video_id),
            _ => None,
        }
    }

    pub fn poll(&mut self, deadline: &Deadline) {
        if let Slot::Flying { video_id, rx } = &self.slot
            && let Ok(run) = rx.try_recv()
        {
            let video_id = video_id.clone();
            self.slot = match run.result {
                Ok(resolved) => Slot::Ready {
                    video_id,
                    resolved: Box::new(resolved),
                    took: run.took,
                },
                Err(e) => {
                    log::debug!("preload of {video_id} failed, the normal path will run: {e}");
                    Slot::Failed { video_id }
                }
            };
        }
        let Some(id) = self.wanted.clone() else {
            return;
        };
        if !matches!(self.slot, Slot::Empty) || self.in_flight.swap(true, Ordering::AcqRel) {
            return;
        }
        log::debug!("preloading {id}");
        let (tx, rx) = channel();
        let resolver = Arc::clone(&self.resolver);
        let flag = Arc::clone(&self.in_flight);
        let deadline = deadline.clone();
        let target = id.clone();
        let mode = self.mode;
        std::thread::spawn(move || {
            let run = resolver.resolve(&target, mode, &deadline);
            flag.store(false, Ordering::Release);
            let _ = tx.send(run);
        });
        self.slot = Slot::Flying { video_id: id, rx };
    }

    pub fn take(&mut self, video_id: &str, now_ms: i64) -> Option<Run> {
        if self.ready_id() != Some(video_id) {
            return None;
        }
        let Slot::Ready { resolved, took, .. } = std::mem::replace(&mut self.slot, Slot::Empty)
        else {
            return None;
        };
        if time_left_covers_a_resolve(resolved.expires_ms, now_ms, took) {
            log::debug!("{video_id}: using the preloaded link");
            Some(Run {
                result: Ok(*resolved),
                took,
            })
        } else {
            log::debug!(
                "{video_id}: preloaded link expires in {} ms, less than the {} ms a resolve took; resolving again",
                resolved.expires_ms.unwrap_or(0) - now_ms,
                took.as_millis()
            );
            None
        }
    }

    pub fn acquire_as(
        &mut self,
        video_id: &str,
        mode: Mode,
        deadline: &Deadline,
    ) -> (Receiver<Run>, bool) {
        let (tx, rx) = channel();
        let resolver = Arc::clone(&self.resolver);
        let deadline = deadline.clone();
        let id = video_id.to_string();
        std::thread::spawn(move || {
            let _ = tx.send(resolver.resolve(&id, mode, &deadline));
        });
        (rx, false)
    }

    pub fn acquire(
        &mut self,
        video_id: &str,
        deadline: &Deadline,
        now_ms: i64,
    ) -> (Receiver<Run>, bool) {
        let (tx, rx) = channel();
        if let Some(run) = self.take(video_id, now_ms) {
            let _ = tx.send(run);
            return (rx, true);
        }
        let resolver = Arc::clone(&self.resolver);
        let deadline = deadline.clone();
        let id = video_id.to_string();
        let mode = self.mode;
        std::thread::spawn(move || {
            let _ = tx.send(resolver.resolve(&id, mode, &deadline));
        });
        (rx, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Instant;

    #[derive(Clone, Default)]
    struct Fake {
        calls: Arc<Mutex<Vec<String>>>,
        expires_ms: Arc<Mutex<Option<i64>>>,
        took: Duration,
    }

    impl Resolver for Fake {
        fn resolve(&self, video_id: &str, _: Mode, _: &Deadline) -> Run {
            self.calls.lock().unwrap().push(video_id.to_string());
            Run {
                result: Ok(Resolved {
                    video_id: video_id.into(),
                    url: format!("https://example.invalid/{video_id}"),
                    duration: None,
                    uploader: None,
                    channel_id: None,
                    format_id: None,
                    container: None,
                    codec: None,
                    bitrate_kbps: None,
                    sample_rate: None,
                    channels: None,
                    headers: vec![],
                    expires_ms: *self.expires_ms.lock().unwrap(),
                    picture: false,
                }),
                took: self.took,
            }
        }
    }

    fn settle<R: Resolver>(p: &mut Preloader<R>, d: &Deadline) {
        let started = Instant::now();
        while p.ready_id().is_none() && started.elapsed() < Duration::from_secs(10) {
            p.poll(d);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn calls(f: &Fake) -> Vec<String> {
        f.calls.lock().unwrap().clone()
    }

    #[test]
    fn a_build_without_playback_says_so_and_does_not_mark_the_track_unavailable() {
        let d = Deadline::from_history(&[]);
        let run = PlaybackOff.resolve("v1", Mode::Audio, &d);
        let err = run.result.unwrap_err();
        assert_eq!(err.to_string(), PLAYBACK_OFF);
        assert!(!err.marks_unavailable());
    }

    #[test]
    fn a_preloaded_track_starts_with_no_resolver_call_on_the_critical_path() {
        let f = Fake::default();
        let mut p = Preloader::new(f.clone());
        let d = Deadline::from_history(&[]);
        p.want(Some("v2"));
        settle(&mut p, &d);
        assert_eq!(calls(&f), ["v2"]);
        let (rx, hit) = p.acquire("v2", &d, 0);
        assert!(hit);
        assert_eq!(rx.try_recv().unwrap().result.unwrap().video_id, "v2");
        assert_eq!(calls(&f), ["v2"]);
    }

    #[test]
    fn a_track_that_was_not_preloaded_is_resolved_on_demand() {
        let f = Fake::default();
        let mut p = Preloader::new(f.clone());
        let d = Deadline::from_history(&[]);
        p.want(Some("v2"));
        settle(&mut p, &d);
        let (rx, hit) = p.acquire("v3", &d, 0);
        assert!(!hit);
        assert_eq!(rx.recv().unwrap().result.unwrap().video_id, "v3");
        assert_eq!(calls(&f), ["v2", "v3"]);
    }

    #[test]
    fn a_link_with_less_time_left_than_the_resolve_took_is_resolved_again() {
        let f = Fake {
            took: Duration::from_millis(2000),
            ..Fake::default()
        };
        *f.expires_ms.lock().unwrap() = Some(1_000_000 + 1999);
        let mut p = Preloader::new(f.clone());
        let d = Deadline::from_history(&[]);
        p.want(Some("v2"));
        settle(&mut p, &d);
        let (rx, hit) = p.acquire("v2", &d, 1_000_000);
        assert!(!hit);
        rx.recv().unwrap();
        assert_eq!(calls(&f), ["v2", "v2"]);
    }

    #[test]
    fn a_link_with_exactly_the_resolve_time_left_is_kept() {
        let f = Fake {
            took: Duration::from_millis(2000),
            ..Fake::default()
        };
        *f.expires_ms.lock().unwrap() = Some(1_000_000 + 2000);
        let mut p = Preloader::new(f.clone());
        let d = Deadline::from_history(&[]);
        p.want(Some("v2"));
        settle(&mut p, &d);
        assert!(p.acquire("v2", &d, 1_000_000).1);
        assert_eq!(calls(&f), ["v2"]);
    }

    #[test]
    fn changing_what_is_wanted_drops_the_preload() {
        let f = Fake::default();
        let mut p = Preloader::new(f.clone());
        let d = Deadline::from_history(&[]);
        p.want(Some("v2"));
        settle(&mut p, &d);
        p.want(Some("v3"));
        assert_eq!(p.ready_id(), None);
        assert!(!p.acquire("v2", &d, 0).1);
        p.invalidate();
        p.poll(&d);
        assert_eq!(p.ready_id(), None);
    }

    #[test]
    fn at_most_one_resolve_is_in_flight() {
        let f = Fake::default();
        let mut p = Preloader::new(f.clone());
        let d = Deadline::from_history(&[]);
        p.want(Some("v2"));
        p.poll(&d);
        p.want(Some("v3"));
        for _ in 0..50 {
            p.poll(&d);
            std::thread::sleep(Duration::from_millis(2));
        }
        let c = calls(&f);
        assert!(
            c.len() <= 2 && c.first().map(String::as_str) == Some("v2"),
            "{c:?}"
        );
    }

    #[test]
    fn a_failed_preload_is_not_retried_for_the_same_track() {
        struct Bad(Arc<Mutex<u32>>);
        impl Resolver for Bad {
            fn resolve(&self, _: &str, _: Mode, _: &Deadline) -> Run {
                *self.0.lock().unwrap() += 1;
                Run {
                    result: Err(ytdlp::ResolveError::Bad("x".into())),
                    took: Duration::ZERO,
                }
            }
        }
        let n = Arc::new(Mutex::new(0));
        let mut p = Preloader::new(Bad(n.clone()));
        let d = Deadline::from_history(&[]);
        p.want(Some("v2"));
        for _ in 0..50 {
            p.poll(&d);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(*n.lock().unwrap(), 1);
        assert!(!p.acquire("v2", &d, 0).1);
    }
}
