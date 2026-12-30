use std::time::{Duration, Instant};

use lumina_video_core::audio::AudioHandle;
use lumina_video_core::player::CorePlayer;
use lumina_video_core::video::VideoState;
use tunebench_ui::app::Picture;

pub const OFF: &str = "Playback is off in this Android build";

pub fn volume_range() -> std::ops::RangeInclusive<u32> {
    0..=100
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEvent {
    FirstSound { after: Duration },
    FirstPicture { after: Duration },
    Position(Duration),
    Ended,
    Failed(String),
}

pub struct Player {
    core: CorePlayer,
    handle: AudioHandle,
    opened: Instant,
    start: Duration,
    volume: u32,
    want_play: bool,
    ready: bool,
    video: bool,
    first_sound: Option<Duration>,
    ended: bool,
    failed: bool,
}

impl Player {
    pub fn open(url: &str, start: Duration, volume: u32) -> Result<Player, String> {
        Ok(Self::start(url, start, volume, false))
    }

    pub fn open_video(
        url: &str,
        start: Duration,
        volume: u32,
        _want_height: Option<u32>,
    ) -> Result<Player, String> {
        Ok(Self::start(url, start, volume, true))
    }

    fn start(url: &str, start: Duration, volume: u32, video: bool) -> Player {
        let mut core = CorePlayer::new(url);
        core.init_decoder();
        let handle = core.audio_handle().clone();
        Player {
            core,
            handle,
            opened: Instant::now(),
            start,
            volume,
            want_play: true,
            ready: false,
            video,
            first_sound: None,
            ended: false,
            failed: false,
        }
    }

    pub fn has_video(&self) -> bool {
        self.video
    }

    pub fn take_picture(&mut self) -> Option<Picture> {
        None
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.want_play = !paused;
        if self.ready {
            if paused {
                self.core.pause();
            } else {
                self.core.play();
            }
        }
    }

    pub fn set_volume(&self, percent: u32) {
        self.handle.set_volume(percent);
    }

    pub fn seek(&mut self, to: Duration) {
        if self.ready {
            self.core.seek(to);
        } else {
            self.start = to;
        }
    }

    pub fn poll(&mut self) -> Vec<PlayerEvent> {
        let mut out = Vec::new();
        if self.failed || self.ended {
            return out;
        }
        if !self.ready && !self.ready_now(&mut out) {
            return out;
        }
        let _ = self.core.poll_new_frame();
        let position = self.core.position();
        if self.first_sound.is_none() && self.core.is_playing() && !position.is_zero() {
            let after = self.opened.elapsed();
            self.first_sound = Some(after);
            out.push(PlayerEvent::FirstSound { after });
        }
        if self.first_sound.is_some() {
            out.push(PlayerEvent::Position(position));
        }
        if matches!(self.core.state(), VideoState::Ended) {
            self.ended = true;
            out.push(PlayerEvent::Ended);
        }
        out
    }

    fn ready_now(&mut self, out: &mut Vec<PlayerEvent>) -> bool {
        if !self.core.check_init_complete() {
            return false;
        }
        if let VideoState::Error(e) = self.core.state() {
            self.failed = true;
            out.push(PlayerEvent::Failed(e.to_string()));
            return false;
        }
        self.handle = self.core.audio_handle().clone();
        self.handle.set_volume(self.volume);
        if !self.start.is_zero() {
            self.core.seek(self.start);
        }
        if self.want_play {
            self.core.play();
        }
        self.ready = true;
        true
    }

    pub fn decoded_to_end(&self) -> bool {
        self.ended || self.core.is_eos()
    }
}
