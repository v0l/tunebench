use std::time::{Duration, Instant};

use lumina_video_core::audio::AudioHandle;
use lumina_video_core::frame_queue::AudioThread;

pub fn volume_range() -> std::ops::RangeInclusive<u32> {
    let probe = AudioHandle::new();
    probe.set_volume(0);
    let lowest = probe.volume();
    probe.set_volume(u32::MAX);
    lowest..=probe.volume()
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEvent {
    FirstSound { after: Duration },
    Position(Duration),
    Ended,
    Failed(String),
}

pub struct Player {
    pipe: AudioThread,
    handle: AudioHandle,
    opened: Instant,
    first_sound: Option<Duration>,
    ended: bool,
    drained_at: Option<u64>,
    failed: bool,
    paused: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub position: Duration,
    pub samples_played: u64,
    pub decoded_frames: u64,
    pub peak: f32,
    pub codec: Option<String>,
    pub source_rate: u32,
    pub source_channels: u32,
    pub output: Option<String>,
    pub underruns: u64,
}

impl Player {
    pub fn set_null_output(on: bool) {
        lumina_video_core::audio_output::set_null_output(on);
    }

    pub fn open(url: &str, start: Duration, volume: u32) -> Result<Player, String> {
        let opened = Instant::now();
        let pipe = AudioThread::new(url, None, None)
            .ok_or("this build of lumina has no audio decoder")?;
        let handle = pipe.handle();
        handle.set_volume(volume);
        handle.start_playback_epoch();
        if !start.is_zero() {
            pipe.seek(start);
        }
        pipe.play();
        Ok(Player {
            pipe,
            handle,
            opened,
            first_sound: None,
            ended: false,
            drained_at: None,
            failed: false,
            paused: false,
        })
    }

    pub fn position(&self) -> Duration {
        self.handle.position()
    }

    pub fn clock_tolerance(&self) -> Duration {
        self.handle.clock_tolerance()
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        if paused {
            self.pipe.pause();
        } else {
            self.pipe.play();
        }
    }

    pub fn set_volume(&self, percent: u32) {
        self.handle.set_volume(percent);
    }

    pub fn seek(&self, to: Duration) {
        self.pipe.seek(to);
    }

    pub fn reading(&self) -> Reading {
        let m = self.handle.meter();
        let s = self.handle.status();
        let out = self.handle.output_report();
        Reading {
            position: self.handle.position(),
            samples_played: self.handle.samples_played(),
            decoded_frames: m.frames,
            peak: m.peak,
            codec: s.codec,
            source_rate: s.source_rate,
            source_channels: s.source_channels,
            output: out.as_ref().map(|o| o.device.clone()),
            underruns: self.handle.underruns(),
        }
    }

    pub fn poll(&mut self) -> Vec<PlayerEvent> {
        let mut out = Vec::new();
        if self.failed || self.ended {
            return out;
        }
        let status = self.handle.status();
        if self.first_sound.is_none() {
            if let Some(e) = status.error.clone() {
                self.failed = true;
                out.push(PlayerEvent::Failed(e));
                return out;
            }
            if self.handle.samples_played() > 0 {
                let after = self.opened.elapsed();
                self.first_sound = Some(after);
                out.push(PlayerEvent::FirstSound { after });
            }
        }
        out.push(PlayerEvent::Position(self.handle.position()));
        if status.ended && !self.paused {
            let played = self.handle.samples_played();
            if self.drained_at == Some(played) {
                self.ended = true;
                out.push(PlayerEvent::Ended);
            }
            self.drained_at = Some(played);
        }
        out
    }

    pub fn first_sound(&self) -> Option<Duration> {
        self.first_sound
    }

    pub fn decoded_to_end(&self) -> bool {
        self.ended || self.handle.status().ended
    }
}
