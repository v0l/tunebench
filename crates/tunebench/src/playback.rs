use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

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
}

impl LuminaPlayback {
    pub fn new(timings: Timings) -> LuminaPlayback {
        LuminaPlayback {
            player: None,
            pending: None,
            pending_reopen: None,
            paused: true,
            volume: 100,
            position_ms: 0,
            events: Vec::new(),
            measured: Vec::new(),
            timings,
            start_span: None,
        }
    }

    fn resolve(&mut self, video_id: String, from_ms: i64, attempt: u32) {
        let (tx, rx) = channel();
        let deadline = self.timings.resolve.clone();
        let id = video_id.clone();
        std::thread::spawn(move || {
            let _ = tx.send(ytdlp::resolve(&id, &deadline));
        });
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
    }

    fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if let Some(p) = self.player.as_mut() {
            p.set_paused(paused);
        }
    }

    fn seek_ms(&mut self, to_ms: i64) {
        self.position_ms = to_ms;
        if let Some(p) = self.player.as_ref() {
            p.seek(Duration::from_millis(to_ms.max(0) as u64));
        }
    }

    fn set_volume(&mut self, percent: u32) {
        self.volume = percent;
        if let Some(p) = self.player.as_ref() {
            p.set_volume(percent);
        }
    }

    fn position_ms(&self) -> i64 {
        self.position_ms
    }

    fn poll(&mut self) -> Vec<PlaybackEvent> {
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
                        self.pending_reopen = None;
                        if let Some(s) = self.start_span.take() {
                            s.ok(&format!("first sound {} ms after open", after.as_millis()));
                        }
                        self.events.push(PlaybackEvent::Started);
                    }
                    PlayerEvent::Position(pos) => self.position_ms = pos.as_millis() as i64,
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
        if let Some((id, from, attempt)) = reopen {
            log::info!("reopening {id}: attempt {attempt} with a fresh link");
            self.player = None;
            self.start_span = None;
            self.resolve(id, from, attempt);
        }
        std::mem::take(&mut self.events)
    }
}
