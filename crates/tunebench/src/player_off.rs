use std::time::Duration;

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

pub struct Player;

impl Player {
    pub fn open(_url: &str, _start: Duration, _volume: u32) -> Result<Player, String> {
        Err(OFF.into())
    }

    pub fn open_video(
        _url: &str,
        _start: Duration,
        _volume: u32,
        _want_height: Option<u32>,
    ) -> Result<Player, String> {
        Err(OFF.into())
    }

    pub fn has_video(&self) -> bool {
        false
    }

    pub fn take_picture(&mut self) -> Option<Picture> {
        None
    }

    pub fn set_paused(&mut self, _paused: bool) {}

    pub fn set_volume(&self, _percent: u32) {}

    pub fn seek(&mut self, _to: Duration) {}

    pub fn poll(&mut self) -> Vec<PlayerEvent> {
        Vec::new()
    }

    pub fn decoded_to_end(&self) -> bool {
        true
    }
}
