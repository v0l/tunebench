use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use tunebench_core::mode::Mode;
use tunebench_core::preload::{PlatformResolver, Preloader, Resolver};
use tunebench_core::probe::{Verdict, vet_reopen};
use tunebench_core::progress::Progress;
use tunebench_core::store::Track;
use tunebench_core::timing::Deadline;
use tunebench_core::ytdlp::{self, ResolveError, Resolved};
use tunebench_ui::app::{Picture, Playback, PlaybackEvent};

use crate::player::{Player, PlayerEvent};
use tunebench_core::redact::redact_urls;

pub struct Timings {
    pub resolve: Deadline,
    pub first_sound: Deadline,
    pub first_sound_video: Deadline,
}

impl Timings {
    pub fn first_sound_for(&self, video: bool) -> &Deadline {
        if video {
            &self.first_sound_video
        } else {
            &self.first_sound
        }
    }
}

pub enum Measured {
    Resolve(Duration, bool),
    FirstSound(Duration, bool, bool),
    FirstPicture(Duration),
    Switch(Duration),
}

struct Pending {
    video_id: String,
    from_ms: i64,
    attempt: u32,
    mode: Mode,
    rx: Receiver<ytdlp::Run>,
}

struct Opening {
    video_id: String,
    from_ms: i64,
    attempt: u32,
    mode: Mode,
    since: std::time::Instant,
}

pub struct LuminaPlayback<R: Resolver = PlatformResolver> {
    player: Option<Player>,
    pending: Option<Pending>,
    pending_reopen: Option<Opening>,
    host: Option<String>,
    paused: bool,
    volume: u32,
    position_ms: i64,
    events: Vec<PlaybackEvent>,
    pub measured: Vec<Measured>,
    timings: Timings,
    start_span: Option<tunebench_core::span::Span>,
    playing: Option<Playing>,
    preloader: Preloader<R>,
    video: bool,
    area_height: Option<u32>,
    current: Option<String>,
    audio_only_for_track: bool,
    switching_since: Option<Instant>,
    pub opened_with: Vec<Mode>,
}

struct Playing {
    video_id: String,
    attempt: u32,
    from_ms: i64,
    progress: Progress,
}

impl LuminaPlayback<PlatformResolver> {
    pub fn new(timings: Timings) -> LuminaPlayback<PlatformResolver> {
        LuminaPlayback::with_resolver(timings, PlatformResolver::default())
    }
}

impl<R: Resolver> LuminaPlayback<R> {
    pub fn with_resolver(timings: Timings, resolver: R) -> LuminaPlayback<R> {
        LuminaPlayback {
            player: None,
            pending: None,
            pending_reopen: None,
            host: None,
            paused: true,
            volume: *crate::player::volume_range().end(),
            position_ms: 0,
            events: Vec::new(),
            measured: Vec::new(),
            timings,
            start_span: None,
            playing: None,
            preloader: Preloader::new(resolver),
            video: true,
            area_height: None,
            current: None,
            audio_only_for_track: false,
            switching_since: None,
            opened_with: Vec::new(),
        }
    }

    pub fn set_timings(&mut self, timings: Timings) {
        self.timings = timings;
    }

    fn mode(&self) -> Mode {
        if self.audio_only_for_track {
            Mode::Audio
        } else {
            Mode::for_setting(self.video, self.area_height)
        }
    }

    fn resolve(&mut self, video_id: String, from_ms: i64, attempt: u32) {
        let deadline = self.timings.resolve.clone();
        let mode = self.mode();
        self.preloader
            .set_mode(Mode::for_setting(self.video, self.area_height));
        let (rx, preloaded) = if mode.is_video() == self.preloader.mode().is_video() {
            self.preloader
                .acquire(&video_id, &deadline, tunebench_core::now_ms())
        } else {
            self.preloader.acquire_as(&video_id, mode, &deadline)
        };
        if preloaded {
            log::info!("resolve {video_id}: preloaded, no wait");
        }
        self.pending = Some(Pending {
            video_id,
            from_ms,
            attempt,
            mode,
            rx,
        });
    }

    fn fall_back_to_audio(&mut self, video_id: String, from_ms: i64, why: &str) {
        log::warn!("{video_id}: no video ({why}), playing audio only");
        self.audio_only_for_track = true;
        self.events.push(PlaybackEvent::Notice(
            "Video unavailable, playing audio only".into(),
        ));
        self.player = None;
        self.start_span = None;
        self.playing = None;
        self.pending_reopen = None;
        self.resolve(video_id, from_ms, 1);
    }

    fn open(&mut self, r: Resolved, mode: Mode, from_ms: i64) {
        if let Some(d) = r.duration {
            self.events
                .push(PlaybackEvent::Duration(d.as_millis() as i64));
        }
        self.host = Some(ytdlp::url_host(&r.url).to_string());
        let start = Duration::from_millis(from_ms.max(0) as u64);
        let opened = match mode {
            Mode::Video { height } if r.picture => {
                Player::open_video(&r.url, start, self.volume, height)
            }
            _ => Player::open(&r.url, start, self.volume),
        };
        match opened {
            Ok(mut p) => {
                self.opened_with
                    .push(if p.has_video() { mode } else { Mode::Audio });
                p.set_paused(self.paused);
                self.player = Some(p);
                self.start_span = Some(tunebench_core::span::Span::start(format!(
                    "start of playback {} from {} ms",
                    r.video_id, from_ms
                )));
            }
            Err(e) => {
                let e = redact_urls(&e);
                log::warn!("open {} failed: {e}", r.video_id);
                self.events.push(PlaybackEvent::Failed {
                    unavailable: false,
                    reason: e,
                })
            }
        }
    }
}

impl<R: Resolver> Playback for LuminaPlayback<R> {
    fn load(&mut self, track: &Track, from_ms: i64) -> Result<(), String> {
        self.stop();
        self.audio_only_for_track = false;
        self.current = Some(track.video_id.clone());
        self.position_ms = from_ms;
        self.resolve(track.video_id.clone(), from_ms, 1);
        Ok(())
    }

    fn stop(&mut self) {
        self.player = None;
        self.pending = None;
        self.pending_reopen = None;
        self.start_span = None;
        self.playing = None;
        self.switching_since = None;
    }

    fn set_video(&mut self, on: bool) {
        if self.video == on {
            return;
        }
        self.video = on;
        self.preloader
            .set_mode(Mode::for_setting(self.video, self.area_height));
        let Some(id) = self.current.clone() else {
            return;
        };
        if self.player.is_none() && self.pending.is_none() {
            return;
        }
        let at = self.position_ms;
        log::info!(
            "switching {id} to {} at {at} ms",
            if on { "video" } else { "audio only" }
        );
        self.stop();
        self.audio_only_for_track = false;
        self.switching_since = Some(Instant::now());
        self.resolve(id, at, 1);
    }

    fn set_area_height(&mut self, px: Option<u32>) {
        self.area_height = px;
        self.preloader
            .set_mode(Mode::for_setting(self.video, self.area_height));
    }

    fn take_picture(&mut self) -> Option<Picture> {
        self.player.as_mut().and_then(Player::take_picture)
    }

    fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if let Some(p) = self.playing.as_mut() {
            p.progress.restart(Instant::now());
        }
        if let Some(p) = self.player.as_mut() {
            p.set_paused(paused);
        }
    }

    fn seek_ms(&mut self, to_ms: i64) {
        self.position_ms = to_ms;
        if let Some(p) = self.playing.as_mut() {
            p.progress.restart(Instant::now());
        }
        if let Some(p) = self.player.as_mut() {
            p.seek(Duration::from_millis(to_ms.max(0) as u64));
        }
    }

    fn volume_range(&self) -> std::ops::RangeInclusive<u32> {
        crate::player::volume_range()
    }

    fn set_volume(&mut self, percent: u32) {
        self.volume = percent;
        if let Some(p) = self.player.as_ref() {
            p.set_volume(percent);
        }
    }

    fn preload(&mut self, next: Option<&str>) {
        self.preloader.want(next);
    }

    fn position_ms(&self) -> i64 {
        self.position_ms
    }

    fn poll(&mut self) -> Vec<PlaybackEvent> {
        if self.playing.is_some() {
            let deadline = self.timings.resolve.clone();
            self.preloader.poll(&deadline);
        }
        if let Some(pending) = self.pending.as_ref()
            && let Ok(run) = pending.rx.try_recv()
        {
            let Pending {
                video_id,
                from_ms,
                attempt,
                mode,
                ..
            } = self.pending.take().expect("pending was just read");
            self.measured
                .push(Measured::Resolve(run.took, run.result.is_ok()));
            match run.result {
                Ok(r) => {
                    if mode.is_video() && !r.picture {
                        self.fall_back_to_audio(
                            video_id.clone(),
                            from_ms,
                            "no format with a picture",
                        );
                        return std::mem::take(&mut self.events);
                    }
                    match vet_reopen(&r, attempt, from_ms, self.timings.resolve.limit) {
                        Verdict::Open => {}
                        Verdict::ResolveAgain {
                            attempt: next,
                            line,
                        } => {
                            log::info!("{line}");
                            self.resolve(video_id, from_ms, next);
                            return std::mem::take(&mut self.events);
                        }
                        Verdict::GiveUp(cause) => {
                            log::warn!("{video_id}: {cause}; giving up");
                            self.events.push(PlaybackEvent::Failed {
                                unavailable: false,
                                reason: cause,
                            });
                            return std::mem::take(&mut self.events);
                        }
                    }
                    self.open(r, mode, from_ms);
                    if self.player.is_some() {
                        self.pending_reopen = Some(Opening {
                            video_id,
                            from_ms,
                            attempt,
                            mode,
                            since: std::time::Instant::now(),
                        });
                    }
                }
                Err(e) if mode.is_video() && !matches!(e, ResolveError::Off(_)) => {
                    self.fall_back_to_audio(video_id, from_ms, &e.to_string());
                    return std::mem::take(&mut self.events);
                }
                Err(e) => self.events.push(PlaybackEvent::Failed {
                    unavailable: matches!(e, ResolveError::Unavailable(_)),
                    reason: e.to_string(),
                }),
            }
        }
        let mut reopen = None;
        if let Some(p) = self.player.as_mut() {
            for ev in p.poll() {
                match ev {
                    PlayerEvent::FirstPicture { after } => {
                        self.measured.push(Measured::FirstPicture(after));
                        if let Some(since) = self.switching_since.take() {
                            self.measured.push(Measured::Switch(since.elapsed()));
                        }
                    }
                    PlayerEvent::FirstSound { after } => {
                        self.measured
                            .push(Measured::FirstSound(after, true, p.has_video()));
                        if let Some(since) = self.switching_since.filter(|_| !p.has_video()) {
                            self.measured.push(Measured::Switch(since.elapsed()));
                            self.switching_since = None;
                        }
                        if let Some(o) = self.pending_reopen.take() {
                            self.playing = Some(Playing {
                                video_id: o.video_id,
                                attempt: o.attempt,
                                from_ms: o.from_ms,
                                progress: Progress::new(self.position_ms, Instant::now()),
                            });
                        }
                        if let Some(s) = self.start_span.take() {
                            s.ok(&format!("first sound {} ms after open", after.as_millis()));
                        }
                        self.events.push(PlaybackEvent::Started);
                    }
                    PlayerEvent::Position(pos) => {
                        self.position_ms = pos.as_millis() as i64;
                        if let Some(p) = self.playing.as_mut() {
                            p.progress.see(self.position_ms, Instant::now());
                        }
                    }
                    PlayerEvent::Ended => self.events.push(PlaybackEvent::Ended),
                    PlayerEvent::Failed(e) => {
                        let e = redact_urls(&e);
                        if let Some(s) = self.start_span.take() {
                            s.fail(&e);
                        } else {
                            log::warn!("playback failed: {e}");
                        }
                        match self.pending_reopen.take() {
                            None if ytdlp::link_gave_out(&e) && self.playing.is_some() => {
                                let p = self.playing.take().expect("checked above");
                                let at = p.progress.position_ms();
                                if let Some(next) = ytdlp::reopen_attempt(p.attempt, p.from_ms, at)
                                {
                                    log::warn!("{} refused mid track at {at} ms: {e}", p.video_id);
                                    reopen = Some((p.video_id, at, next, e.clone()));
                                } else {
                                    self.events.push(PlaybackEvent::Failed {
                                        unavailable: false,
                                        reason: e,
                                    });
                                }
                            }
                            Some(o) if o.mode.is_video() && !ytdlp::link_gave_out(&e) => {
                                self.fall_back_to_audio(o.video_id, o.from_ms, &e);
                                return std::mem::take(&mut self.events);
                            }
                            Some(o)
                                if ytdlp::link_gave_out(&e)
                                    && ytdlp::reopen_attempt(o.attempt, o.from_ms, o.from_ms)
                                        .is_some() =>
                            {
                                reopen = Some((
                                    o.video_id,
                                    o.from_ms,
                                    o.attempt + 1,
                                    "no sound".to_string(),
                                ));
                            }
                            _ => self.events.push(PlaybackEvent::Failed {
                                unavailable: false,
                                reason: e,
                            }),
                        }
                    }
                }
            }
        }
        let opening_video = self
            .pending_reopen
            .as_ref()
            .is_some_and(|o| o.mode.is_video())
            && self.player.as_ref().is_some_and(Player::has_video);
        let stalled = self.pending_reopen.as_ref().is_some_and(|o| {
            self.timings
                .first_sound_for(opening_video)
                .limit
                .is_some_and(|l| o.since.elapsed() > l)
        });
        if stalled
            && !self.paused
            && let Some(o) = self.pending_reopen.take()
        {
            self.measured.push(Measured::FirstSound(
                o.since.elapsed(),
                false,
                opening_video,
            ));
            if let Some(s) = self.start_span.take() {
                s.fail(&format!(
                    "no sound within {}",
                    self.timings.first_sound_for(opening_video).describe()
                ));
            }
            if let Some(next) = ytdlp::reopen_attempt(o.attempt, o.from_ms, o.from_ms) {
                reopen = Some((o.video_id, o.from_ms, next, "no sound".to_string()));
            } else {
                self.player = None;
                self.events.push(PlaybackEvent::Failed {
                    unavailable: false,
                    reason: format!(
                        "no sound within {}",
                        self.timings.first_sound_for(opening_video).describe()
                    ),
                });
            }
        }
        let playing_video = self.player.as_ref().is_some_and(Player::has_video);
        let limit = self.timings.first_sound_for(playing_video).limit;
        let mid_track_stall = !self.paused
            && reopen.is_none()
            && self.player.as_ref().is_some_and(|p| !p.decoded_to_end())
            && self
                .playing
                .as_ref()
                .is_some_and(|p| p.progress.stalled(Instant::now(), limit));
        if mid_track_stall && let Some(p) = self.playing.take() {
            let at = p.progress.position_ms();
            let cause = format!(
                "position stuck at {at} ms for {} ms, over the first sound deadline {}",
                p.progress.stalled_for(Instant::now()).as_millis(),
                self.timings.first_sound_for(playing_video).describe()
            );
            if let Some(next) = ytdlp::reopen_attempt(p.attempt, p.from_ms, at) {
                log::warn!(
                    "{} stalled mid track: {cause}; reopening from {at} ms",
                    p.video_id
                );
                reopen = Some((p.video_id, at, next, cause.clone()));
            } else {
                log::warn!("{} stalled mid track again: {cause}; giving up", p.video_id);
                self.player = None;
                self.events.push(PlaybackEvent::Failed {
                    unavailable: false,
                    reason: format!("the stream stopped: {cause}"),
                });
            }
        }
        if let Some((id, from, attempt, cause)) = reopen {
            log::info!(
                "{}",
                ytdlp::reopen_line(&id, attempt, from, &cause, self.host.as_deref())
            );
            self.player = None;
            self.start_span = None;
            self.playing = None;
            self.resolve(id, from, attempt);
        }
        std::mem::take(&mut self.events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tunebench_core::store::Track;
    use tunebench_core::ytdlp::Run;

    #[derive(Clone, Default)]
    struct Recording {
        modes: Arc<Mutex<Vec<Mode>>>,
        no_picture: bool,
        fail_video: bool,
    }

    impl Resolver for Recording {
        fn resolve(&self, id: &str, mode: Mode, _: &Deadline) -> Run {
            self.modes.lock().unwrap().push(mode);
            if mode.is_video() && self.fail_video {
                return Run {
                    result: Err(ResolveError::Bad("no video format".into())),
                    took: Duration::ZERO,
                };
            }
            Run {
                result: Ok(Resolved {
                    video_id: id.into(),
                    url: "/nonexistent/none.m3u8".into(),
                    duration: Some(Duration::from_secs(60)),
                    uploader: None,
                    channel_id: None,
                    format_id: None,
                    container: None,
                    codec: None,
                    bitrate_kbps: None,
                    sample_rate: None,
                    channels: None,
                    headers: vec![],
                    expires_ms: None,
                    picture: mode.is_video() && !self.no_picture,
                }),
                took: Duration::ZERO,
            }
        }
    }

    fn track() -> Track {
        Track {
            video_id: "v1".into(),
            channel_id: "c".into(),
            title: "t".into(),
            author: "a".into(),
            published_ms: 0,
            thumbnail: None,
            duration_ms: None,
            listened_ms: None,
            liked_ms: None,
            unavailable: None,
        }
    }

    fn timings() -> Timings {
        Timings {
            resolve: Deadline::from_history(&[]),
            first_sound: Deadline::from_history(&[]),
            first_sound_video: Deadline::from_history(&[]),
        }
    }

    fn settle(p: &mut LuminaPlayback<Recording>) -> Vec<PlaybackEvent> {
        let mut all = Vec::new();
        for _ in 0..200 {
            all.extend(p.poll());
            if p.pending.is_none() && p.opened_with.len() + all.len() > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        all
    }

    #[test]
    fn the_first_resolve_asks_for_video_by_default_and_audio_when_the_switch_is_off() {
        let r = Recording::default();
        let mut p = LuminaPlayback::with_resolver(timings(), r.clone());
        p.set_area_height(Some(450));
        p.load(&track(), 0).unwrap();
        settle(&mut p);
        assert_eq!(
            r.modes.lock().unwrap()[0],
            Mode::Video { height: Some(450) }
        );
        let r = Recording::default();
        let mut p = LuminaPlayback::with_resolver(timings(), r.clone());
        p.set_video(false);
        p.load(&track(), 0).unwrap();
        settle(&mut p);
        assert_eq!(r.modes.lock().unwrap()[0], Mode::Audio);
    }

    #[test]
    fn a_track_with_no_video_format_falls_back_to_audio_with_a_notice_and_is_not_failed() {
        for r in [
            Recording {
                no_picture: true,
                ..Recording::default()
            },
            Recording {
                fail_video: true,
                ..Recording::default()
            },
        ] {
            let mut p = LuminaPlayback::with_resolver(timings(), r.clone());
            p.load(&track(), 0).unwrap();
            let mut events = Vec::new();
            for _ in 0..200 {
                events.extend(p.poll());
                if r.modes.lock().unwrap().len() >= 2 && p.pending.is_none() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(
                events.contains(&PlaybackEvent::Notice(
                    "Video unavailable, playing audio only".into()
                )),
                "{events:?}"
            );
            assert!(!events.iter().any(|e| matches!(
                e,
                PlaybackEvent::Failed {
                    unavailable: true,
                    ..
                }
            )));
            let modes = r.modes.lock().unwrap().clone();
            assert!(modes[0].is_video() && modes[1] == Mode::Audio, "{modes:?}");
        }
    }

    #[test]
    fn a_build_with_playback_off_fails_the_track_without_a_video_fallback_notice() {
        let mut p = LuminaPlayback::with_resolver(timings(), tunebench_core::preload::PlaybackOff);
        p.load(&track(), 0).unwrap();
        let mut events = Vec::new();
        for _ in 0..200 {
            events.extend(p.poll());
            if events
                .iter()
                .any(|e| matches!(e, PlaybackEvent::Failed { .. }))
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            events,
            [PlaybackEvent::Failed {
                unavailable: false,
                reason: tunebench_core::preload::PLAYBACK_OFF.into()
            }]
        );
    }

    #[test]
    fn switching_mode_during_playback_resolves_the_other_mode_from_the_current_position() {
        let r = Recording::default();
        let mut p = LuminaPlayback::with_resolver(timings(), r.clone());
        p.load(&track(), 0).unwrap();
        settle(&mut p);
        p.position_ms = 42_000;
        p.set_video(false);
        assert_eq!(p.pending.as_ref().map(|x| x.from_ms), Some(42_000));
        assert_eq!(p.pending.as_ref().map(|x| x.mode), Some(Mode::Audio));
        settle(&mut p);
        let modes = r.modes.lock().unwrap().clone();
        assert!(
            modes[0].is_video() && modes.last() == Some(&Mode::Audio),
            "{modes:?}"
        );
    }

    #[test]
    fn the_first_sound_deadline_follows_the_mode_being_opened() {
        let t = Timings {
            resolve: Deadline::from_history(&[]),
            first_sound: Deadline::from_history(&[Duration::from_millis(560)]),
            first_sound_video: Deadline::from_history(&[Duration::from_millis(7000)]),
        };
        assert_eq!(
            t.first_sound_for(false).slowest,
            Some(Duration::from_millis(560))
        );
        assert_eq!(
            t.first_sound_for(true).slowest,
            Some(Duration::from_millis(7000))
        );
        assert!(t.first_sound_for(true).limit > t.first_sound_for(false).limit);
    }

    #[test]
    fn a_stall_after_progress_earns_a_fresh_reopen_but_a_stall_where_it_reopened_does_not() {
        assert_eq!(ytdlp::reopen_attempt(2, 0, 63_673), Some(2));
        assert_eq!(ytdlp::reopen_attempt(2, 63_673, 63_673), Some(3));
        assert_eq!(ytdlp::reopen_attempt(1, 63_673, 90_000), Some(2));
        let limit = ytdlp::REOPENS_AFTER_REFUSAL;
        assert_eq!(ytdlp::reopen_attempt(limit + 1, 63_673, 63_673), None);
        assert!(ytdlp::reopen_attempt(limit + 1, 0, 63_673).is_some());
    }
}
