use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use tunebench_core::preload::{Preloader, YtDlp};
use tunebench_core::progress::Progress;
use tunebench_core::store::Track;
use tunebench_core::timing::Deadline;
use tunebench_core::ytdlp::{self, ResolveError, Resolved};
use tunebench_ui::app::{Playback, PlaybackEvent};

use tunebench_core::redact::redact_urls;
use crate::player::{Player, PlayerEvent};

pub struct Timings {
    pub resolve: Deadline,
    pub first_sound: Deadline,
}

pub enum Measured {
    Resolve(Duration, bool),
    FirstSound(Duration, bool),
}

struct Pending {
    video_id: String,
    from_ms: i64,
    attempt: u32,
    rx: Receiver<ytdlp::Run>,
}

struct Opening {
    video_id: String,
    from_ms: i64,
    attempt: u32,
    since: std::time::Instant,
}

pub struct LuminaPlayback {
    player: Option<Player>,
    pending: Option<Pending>,
    pending_reopen: Option<Opening>,
    paused: bool,
    volume: u32,
    position_ms: i64,
    events: Vec<PlaybackEvent>,
    pub measured: Vec<Measured>,
    timings: Timings,
    start_span: Option<tunebench_core::span::Span>,
    playing: Option<Playing>,
    preloader: Preloader<YtDlp>,
}

struct Playing {
    video_id: String,
    attempt: u32,
    from_ms: i64,
    progress: Progress,
}

fn attempt_after_stall(attempt: u32, from_ms: i64, stuck_at_ms: i64) -> u32 {
    if stuck_at_ms > from_ms { 1 } else { attempt }
}

impl LuminaPlayback {
    pub fn new(timings: Timings) -> LuminaPlayback {
        LuminaPlayback {
            player: None,
            pending: None,
            pending_reopen: None,
            paused: true,
            volume: *crate::player::volume_range().end(),
            position_ms: 0,
            events: Vec::new(),
            measured: Vec::new(),
            timings,
            start_span: None,
            playing: None,
            preloader: Preloader::new(YtDlp),
        }
    }

    pub fn set_timings(&mut self, timings: Timings) {
        self.timings = timings;
    }

    fn resolve(&mut self, video_id: String, from_ms: i64, attempt: u32) {
        let deadline = self.timings.resolve.clone();
        let (rx, preloaded) = self
            .preloader
            .acquire(&video_id, &deadline, tunebench_core::now_ms());
        if preloaded {
            log::info!("resolve {video_id}: preloaded, no wait");
        }
        self.pending = Some(Pending {
            video_id,
            from_ms,
            attempt,
            rx,
        });
    }

    fn open(&mut self, r: Resolved, from_ms: i64) {
        if let Some(d) = r.duration {
            self.events.push(PlaybackEvent::Duration(d.as_millis() as i64));
        }
        match Player::open(&r.url, Duration::from_millis(from_ms.max(0) as u64), self.volume) {
            Ok(mut p) => {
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

impl Playback for LuminaPlayback {
    fn load(&mut self, track: &Track, from_ms: i64) -> Result<(), String> {
        self.stop();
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
        if let Some(p) = self.player.as_ref() {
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
                ..
            } = self.pending.take().expect("pending was just read");
            self.measured
                .push(Measured::Resolve(run.took, run.result.is_ok()));
            match run.result {
                Ok(r) => {
                    self.open(r, from_ms);
                    if self.player.is_some() {
                        self.pending_reopen = Some(Opening {
                            video_id,
                            from_ms,
                            attempt,
                            since: std::time::Instant::now(),
                        });
                    }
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
                    PlayerEvent::FirstSound { after } => {
                        self.measured.push(Measured::FirstSound(after, true));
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
                            Some(o)
                                if ytdlp::open_was_refused(&e)
                                    && o.attempt <= ytdlp::REOPENS_AFTER_REFUSAL =>
                            {
                                reopen = Some((o.video_id, o.from_ms, o.attempt + 1));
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
        let stalled = self.pending_reopen.as_ref().is_some_and(|o| {
            self.timings
                .first_sound
                .limit
                .is_some_and(|l| o.since.elapsed() > l)
        });
        if stalled && !self.paused && let Some(o) = self.pending_reopen.take() {
            self.measured
                .push(Measured::FirstSound(o.since.elapsed(), false));
            if let Some(s) = self.start_span.take() {
                s.fail(&format!(
                    "no sound within {}",
                    self.timings.first_sound.describe()
                ));
            }
            if o.attempt <= ytdlp::REOPENS_AFTER_REFUSAL {
                reopen = Some((o.video_id, o.from_ms, o.attempt + 1));
            } else {
                self.player = None;
                self.events.push(PlaybackEvent::Failed {
                    unavailable: false,
                    reason: format!(
                        "no sound within {}",
                        self.timings.first_sound.describe()
                    ),
                });
            }
        }
        let limit = self.timings.first_sound.limit;
        let mid_track_stall = !self.paused
            && reopen.is_none()
            && self.player.as_ref().is_some_and(|p| !p.decoded_to_end())
            && self
                .playing
                .as_ref()
                .is_some_and(|p| p.progress.stalled(Instant::now(), limit));
        if mid_track_stall && let Some(p) = self.playing.take() {
            let at = p.progress.position_ms();
            let attempt = attempt_after_stall(p.attempt, p.from_ms, at);
            let cause = format!(
                "position stuck at {at} ms for {} ms, over the first sound deadline {}",
                p.progress.stalled_for(Instant::now()).as_millis(),
                self.timings.first_sound.describe()
            );
            if attempt <= ytdlp::REOPENS_AFTER_REFUSAL {
                log::warn!("{} stalled mid track: {cause}; reopening from {at} ms", p.video_id);
                reopen = Some((p.video_id, at, attempt + 1));
            } else {
                log::warn!("{} stalled mid track again: {cause}; giving up", p.video_id);
                self.player = None;
                self.events.push(PlaybackEvent::Failed {
                    unavailable: false,
                    reason: format!("the stream stopped: {cause}"),
                });
            }
        }
        if let Some((id, from, attempt)) = reopen {
            log::info!("reopening {id}: attempt {attempt} with a fresh link");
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

    #[test]
    fn a_stall_after_progress_earns_a_fresh_reopen_but_a_stall_where_it_reopened_does_not() {
        assert_eq!(attempt_after_stall(2, 0, 63_673), 1);
        assert_eq!(attempt_after_stall(2, 63_673, 63_673), 2);
        assert_eq!(attempt_after_stall(1, 63_673, 90_000), 1);
        assert!(attempt_after_stall(2, 63_673, 63_673) > ytdlp::REOPENS_AFTER_REFUSAL);
    }
}
