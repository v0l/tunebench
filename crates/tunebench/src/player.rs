use std::time::{Duration, Instant};

use lumina_video_core::audio::{AudioHandle, AudioStreamEnd};
use lumina_video_core::frame_queue::AudioThread;
use lumina_video_core::player::CorePlayer;
use lumina_video_core::video::{DecodedFrame, VideoState};
use tunebench_core::mode::{VariantHeight, pick_variant};

use crate::picture;
use tunebench_ui::app::Picture;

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
    FirstPicture { after: Duration },
    Position(Duration),
    Ended,
    Failed(String),
}

enum Source {
    Audio(AudioThread),
    Video(Box<VideoSource>),
}

struct VideoSource {
    core: CorePlayer,
    start: Duration,
    volume: u32,
    want_play: bool,
    ready: bool,
    want_height: Option<u32>,
    chosen: Option<(u32, Option<u32>)>,
    frames: u64,
}

pub struct Player {
    source: Source,
    handle: AudioHandle,
    opened: Instant,
    first_sound: Option<Duration>,
    first_picture: Option<Duration>,
    picture: Option<Picture>,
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
    pub frames_shown: u64,
    pub picture_size: Option<(u32, u32)>,
    pub variant_height: Option<u32>,
}

impl Player {
    pub fn set_null_output(on: bool) {
        lumina_video_core::audio_output::set_null_output(on);
    }

    pub fn open(url: &str, start: Duration, volume: u32) -> Result<Player, String> {
        let opened = Instant::now();
        let pipe =
            AudioThread::new(url, None, None).ok_or("this build of lumina has no audio decoder")?;
        let handle = pipe.handle();
        handle.set_volume(volume);
        handle.start_playback_epoch();
        if !start.is_zero() {
            pipe.seek(start);
        }
        pipe.play();
        Ok(Player::from_source(Source::Audio(pipe), handle, opened))
    }

    pub fn open_video(
        url: &str,
        start: Duration,
        volume: u32,
        want_height: Option<u32>,
    ) -> Result<Player, String> {
        let opened = Instant::now();
        let mut core = CorePlayer::new(url);
        core.set_variant_height(want_height);
        core.init_decoder();
        let handle = core.audio_handle().clone();
        handle.set_volume(volume);
        let source = Source::Video(Box::new(VideoSource {
            core,
            start,
            volume,
            want_play: true,
            ready: false,
            want_height,
            chosen: None,
            frames: 0,
        }));
        Ok(Player::from_source(source, handle, opened))
    }

    fn from_source(source: Source, handle: AudioHandle, opened: Instant) -> Player {
        Player {
            source,
            handle,
            opened,
            first_sound: None,
            first_picture: None,
            picture: None,
            ended: false,
            drained_at: None,
            failed: false,
            paused: false,
        }
    }

    pub fn has_video(&self) -> bool {
        matches!(self.source, Source::Video(_))
    }

    pub fn position(&self) -> Duration {
        self.handle.position()
    }

    pub fn clock_tolerance(&self) -> Duration {
        self.handle.clock_tolerance()
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        match &mut self.source {
            Source::Audio(pipe) => {
                if paused {
                    pipe.pause();
                } else {
                    pipe.play();
                }
            }
            Source::Video(v) => {
                v.want_play = !paused;
                if v.ready {
                    if paused {
                        v.core.pause();
                    } else {
                        v.core.play();
                    }
                }
            }
        }
    }

    pub fn set_volume(&self, percent: u32) {
        self.handle.set_volume(percent);
    }

    pub fn seek(&mut self, to: Duration) {
        match &mut self.source {
            Source::Audio(pipe) => pipe.seek(to),
            Source::Video(v) => {
                if v.ready {
                    v.core.seek(to);
                } else {
                    v.start = to;
                }
            }
        }
    }

    pub fn take_picture(&mut self) -> Option<Picture> {
        self.picture.take()
    }

    pub fn reading(&self) -> Reading {
        let m = self.handle.meter();
        let s = self.handle.status();
        let out = self.handle.output_report();
        let (frames_shown, picture_size, variant_height) = match &self.source {
            Source::Video(v) => (v.frames, v.core.dimensions(), v.chosen.and_then(|(_, h)| h)),
            Source::Audio(_) => (0, None, None),
        };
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
            frames_shown,
            picture_size,
            variant_height,
        }
    }

    fn advance_video(&mut self, out: &mut Vec<PlayerEvent>) {
        let Source::Video(v) = &mut self.source else {
            return;
        };
        if !v.ready {
            if !v.core.check_init_complete() {
                return;
            }
            if let VideoState::Error(e) = v.core.state() {
                self.failed = true;
                out.push(PlayerEvent::Failed(e.to_string()));
                return;
            }
            self.handle = v.core.audio_handle().clone();
            self.handle.set_volume(v.volume);
            self.handle.start_playback_epoch();
            let variants: Vec<VariantHeight> = v
                .core
                .media_info()
                .variants
                .iter()
                .map(|x| VariantHeight {
                    index: x.index,
                    height: x.height,
                })
                .collect();
            if let Some(i) = pick_variant(&variants, v.want_height) {
                let h = variants
                    .iter()
                    .find(|x| x.index == i)
                    .and_then(|x| x.height);
                log::info!(
                    "variant {i} ({} px tall) of {} for a picture area {} px tall",
                    h.map(|h| h.to_string()).unwrap_or("?".into()),
                    variants.len(),
                    v.want_height
                        .map(|h| h.to_string())
                        .unwrap_or("unknown".into())
                );
                v.core.select_variant(Some(i));
                v.chosen = Some((i, h));
            }
            if !v.start.is_zero() {
                v.core.seek(v.start);
            }
            if v.want_play {
                v.core.play();
            }
            v.ready = true;
        }
        if let Some(frame) = v.core.poll_new_frame() {
            let cpu = match &frame.frame {
                DecodedFrame::Cpu(c) => Some(c),
                #[cfg(target_os = "linux")]
                DecodedFrame::Linux(s) => s.cpu_fallback.as_ref(),
                #[allow(unreachable_patterns)]
                _ => None,
            };
            if let Some(p) = cpu.and_then(picture::to_rgba) {
                v.frames += 1;
                self.picture = Some(p);
                if self.first_picture.is_none() {
                    let after = self.opened.elapsed();
                    self.first_picture = Some(after);
                    out.push(PlayerEvent::FirstPicture { after });
                }
            }
        }
    }

    pub fn poll(&mut self) -> Vec<PlayerEvent> {
        let mut out = Vec::new();
        if self.failed || self.ended {
            return out;
        }
        self.advance_video(&mut out);
        if self.failed {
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
        if self.first_sound.is_some() {
            out.push(PlayerEvent::Position(self.handle.position()));
        }
        if let Some(AudioStreamEnd::Errored(cause)) = status.stream_end.clone() {
            self.failed = true;
            out.push(PlayerEvent::Failed(cause));
            return out;
        }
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
