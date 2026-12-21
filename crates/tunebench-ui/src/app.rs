use glass_bench::core::input::KeyName;
use glass_bench::core::keymap::{Dispatch, KeyMap, Mode, RemoteButton};
use tunebench_core::store::{Context, NowPlaying, Store, Track};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    PlayPause,
    Next,
    Previous,
    Like,
    CursorUp,
    CursorDown,
    PlayCursor,
    SeekBack,
    SeekForward,
    VolumeUp,
    VolumeDown,
    ToggleMute,
    ShowQueue,
    ShowLiked,
    ShowPlaying,
    UnlikeCursor,
    ExportLiked,
    OpenSettings,
    CycleTheme,
    ToggleVideo,
    OpenSource,
}

pub const ALL_ACTIONS: [Action; 21] = [
    Action::PlayPause,
    Action::Next,
    Action::Previous,
    Action::Like,
    Action::CursorUp,
    Action::CursorDown,
    Action::PlayCursor,
    Action::SeekBack,
    Action::SeekForward,
    Action::VolumeUp,
    Action::VolumeDown,
    Action::ToggleMute,
    Action::ShowQueue,
    Action::ShowLiked,
    Action::ShowPlaying,
    Action::UnlikeCursor,
    Action::ExportLiked,
    Action::OpenSettings,
    Action::CycleTheme,
    Action::ToggleVideo,
    Action::OpenSource,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Playing,
    Queue,
    Liked,
    Settings,
}

pub const SEEK_STEP_S: u64 = 10;
pub const VOLUME_STEPS_ACROSS: u32 = 20;

pub fn volume_step(range: &std::ops::RangeInclusive<u32>) -> u32 {
    ((range.end() - range.start()) / VOLUME_STEPS_ACROSS).max(1)
}

pub const EXPORT_FILE: &str = "tunebench-liked.txt";

pub fn keymap() -> KeyMap<Action> {
    KeyMap::new()
        .bind(KeyName::Space, Mode::Any, Action::PlayPause)
        .bind(KeyName::PlayPause, Mode::Any, Action::PlayPause)
        .bind(KeyName::Play, Mode::Any, Action::PlayPause)
        .bind(KeyName::Pause, Mode::Any, Action::PlayPause)
        .bind(RemoteButton::Play, Mode::Any, Action::PlayPause)
        .bind(KeyName::Char('n'), Mode::Any, Action::Next)
        .bind(KeyName::Right, Mode::Any, Action::Next)
        .bind(KeyName::FastForward, Mode::Any, Action::Next)
        .bind(KeyName::Char('p'), Mode::Any, Action::Previous)
        .bind(KeyName::Left, Mode::Any, Action::Previous)
        .bind(KeyName::Rewind, Mode::Any, Action::Previous)
        .bind(KeyName::Char('l'), Mode::Any, Action::Like)
        .bind(KeyName::Green, Mode::Any, Action::Like)
        .bind_repeating(KeyName::Up, Mode::Any, Action::CursorUp)
        .bind_repeating(KeyName::Down, Mode::Any, Action::CursorDown)
        .bind(KeyName::Enter, Mode::Any, Action::PlayCursor)
        .bind_repeating(KeyName::Char(','), Mode::Any, Action::SeekBack)
        .bind_repeating(KeyName::Char('.'), Mode::Any, Action::SeekForward)
        .bind_repeating(KeyName::Char('='), Mode::Any, Action::VolumeUp)
        .bind_repeating(KeyName::Char('-'), Mode::Any, Action::VolumeDown)
        .bind(KeyName::Char('m'), Mode::Any, Action::ToggleMute)
        .bind(KeyName::Char('q'), Mode::Any, Action::ShowQueue)
        .bind(KeyName::Char('k'), Mode::Any, Action::ShowLiked)
        .bind(KeyName::Char('o'), Mode::Any, Action::ShowPlaying)
        .bind(KeyName::Char('u'), Mode::Any, Action::UnlikeCursor)
        .bind(KeyName::Delete, Mode::Any, Action::UnlikeCursor)
        .bind(KeyName::Char('e'), Mode::Any, Action::ExportLiked)
        .bind(KeyName::Char('s'), Mode::Any, Action::OpenSettings)
        .bind(KeyName::Char('t'), Mode::Any, Action::CycleTheme)
        .bind(KeyName::Char('v'), Mode::Any, Action::ToggleVideo)
        .bind(KeyName::Char('g'), Mode::Any, Action::OpenSource)
}

pub trait Playback {
    fn load(&mut self, track: &Track, from_ms: i64) -> Result<(), String>;
    fn stop(&mut self);
    fn set_paused(&mut self, paused: bool);
    fn seek_ms(&mut self, to_ms: i64);
    fn set_volume(&mut self, percent: u32);
    fn volume_range(&self) -> std::ops::RangeInclusive<u32>;
    fn position_ms(&self) -> i64;
    fn poll(&mut self) -> Vec<PlaybackEvent>;
    fn preload(&mut self, _next: Option<&str>) {}
    fn set_video(&mut self, _on: bool) {}
    fn set_area_height(&mut self, _px: Option<u32>) {}
    fn take_picture(&mut self) -> Option<Picture> {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlaybackEvent {
    Started,
    Ended,
    Failed { unavailable: bool, reason: String },
    Duration(i64),
    Notice(String),
}

pub fn write_atomically(path: &std::path::Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    let mut part = path.as_os_str().to_owned();
    part.push(".partial");
    let part = std::path::PathBuf::from(part);
    std::fs::write(&part, text).map_err(|e| format!("cannot write {}: {e}", part.display()))?;
    std::fs::rename(&part, path).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

pub struct App<P: Playback> {
    pub store: Store,
    pub player: P,
    pub view: View,
    pub cursor: usize,
    pub now: Option<NowPlaying>,
    pub queue: Vec<Track>,
    pub liked: Vec<Track>,
    pub paused: bool,
    pub volume: u32,
    pub muted: bool,
    pub toasts: Vec<String>,
    pub export_to: std::path::PathBuf,
    pub last_export: Option<std::path::PathBuf>,
    open_request: Option<String>,
    loaded: Option<String>,
    preload_stale: bool,
    keymap: KeyMap<Action>,
}

impl<P: Playback> App<P> {
    pub fn new(store: Store, player: P, volume: u32) -> Result<App<P>, String> {
        let mut app = App {
            store,
            player,
            view: View::Playing,
            cursor: 0,
            now: None,
            queue: Vec::new(),
            liked: Vec::new(),
            paused: true,
            volume,
            muted: false,
            toasts: Vec::new(),
            export_to: std::env::temp_dir().join(EXPORT_FILE),
            last_export: None,
            open_request: None,
            loaded: None,
            preload_stale: true,
            keymap: keymap(),
        };
        tunebench_core::config::register_volume_range(app.player.volume_range());
        app.player.set_volume(volume);
        app.player.set_video(app.video_on()?);
        app.reload()?;
        Ok(app)
    }

    pub fn video_on(&self) -> Result<bool, String> {
        Ok(
            tunebench_core::config::get(&self.store, tunebench_core::config::Key::PlayerVideo)?
                == "true",
        )
    }

    pub fn set_video(&mut self, on: bool) -> Result<(), String> {
        tunebench_core::config::set(
            &self.store,
            tunebench_core::config::Key::PlayerVideo,
            if on { "true" } else { "false" },
        )?;
        self.player.set_video(on);
        log::info!("player.video {on}");
        Ok(())
    }

    pub fn reload(&mut self) -> Result<(), String> {
        self.now = self.store.resume_or_head()?;
        self.queue = self.store.queue()?;
        self.liked = self.store.liked()?;
        let len = self.list().len();
        self.cursor = self.cursor.min(len.saturating_sub(1));
        self.preload_stale = true;
        Ok(())
    }

    pub fn volume_range(&self) -> std::ops::RangeInclusive<u32> {
        self.player.volume_range()
    }

    pub fn shown_volume(&self) -> u32 {
        if self.muted {
            *self.volume_range().start()
        } else {
            self.volume
        }
    }

    pub fn set_volume(&mut self, percent: u32) -> Result<(), String> {
        let range = self.volume_range();
        let v = percent.clamp(*range.start(), *range.end());
        tunebench_core::config::set(
            &self.store,
            tunebench_core::config::Key::Volume,
            &v.to_string(),
        )?;
        self.volume = v;
        self.muted = false;
        self.player.set_volume(v);
        log::debug!("volume {v} of {}..={}", range.start(), range.end());
        Ok(())
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        self.player.set_volume(self.shown_volume());
        log::debug!("muted {}", self.muted);
    }

    pub fn list(&self) -> &[Track] {
        match self.view {
            View::Liked => &self.liked,
            _ => &self.queue,
        }
    }

    pub fn key(&mut self, k: KeyName, repeat: bool, now_ms: i64) -> Result<bool, String> {
        match self.keymap.dispatch(k, Mode::Any, repeat) {
            Dispatch::Action(a) => self.act(a, now_ms).map(|_| true),
            Dispatch::Back if self.view != View::Playing => {
                self.view = View::Playing;
                self.cursor = 0;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    fn current_id(&self) -> Option<String> {
        self.now.as_ref().map(|n| n.track.video_id.clone())
    }

    pub fn take_open_request(&mut self) -> Option<String> {
        self.open_request.take()
    }

    fn start_current(&mut self) -> Result<(), String> {
        let Some(np) = self.now.clone() else {
            self.player.stop();
            self.loaded = None;
            return Ok(());
        };
        if self.loaded.as_deref() == Some(np.track.video_id.as_str()) {
            return Ok(());
        }
        self.loaded = Some(np.track.video_id.clone());
        log::info!(
            "loading {} at {} ms ({:?})",
            np.track.video_id,
            np.position_ms,
            np.context
        );
        match self.player.load(&np.track, np.position_ms) {
            Ok(()) => {
                self.player.set_paused(self.paused);
                Ok(())
            }
            Err(e) => {
                self.loaded = None;
                Err(e)
            }
        }
    }

    pub fn act(&mut self, a: Action, now_ms: i64) -> Result<(), String> {
        log::debug!("action {a:?} in {:?}", self.view);
        match a {
            Action::PlayPause => {
                if self.now.is_none() {
                    return Ok(());
                }
                self.paused = !self.paused;
                if self.loaded.is_none() {
                    self.start_current()?;
                }
                self.player.set_paused(self.paused);
                self.save_position()?;
            }
            Action::Next => {
                if let Some(id) = self.current_id() {
                    self.store.move_past(&id, now_ms)?;
                    self.reload()?;
                    self.restart_player()?;
                }
            }
            Action::Previous => {
                self.save_position()?;
                self.store.previous()?;
                self.reload()?;
                self.restart_player()?;
            }
            Action::Like => {
                if let Some(id) = self.current_id() {
                    let liked = self.store.toggle_like(&id, now_ms)?;
                    self.toasts.push(
                        if liked {
                            "Added to Liked"
                        } else {
                            "Removed from Liked"
                        }
                        .into(),
                    );
                    self.reload()?;
                }
            }
            Action::CursorUp => self.cursor = self.cursor.saturating_sub(1),
            Action::CursorDown => {
                self.cursor = (self.cursor + 1).min(self.list().len().saturating_sub(1))
            }
            Action::PlayCursor => {
                if let Some(t) = self.list().get(self.cursor).cloned() {
                    self.save_position()?;
                    let ctx = if self.view == View::Liked {
                        Context::Liked
                    } else {
                        Context::Queue
                    };
                    self.store.play(&t.video_id, ctx)?;
                    self.paused = false;
                    self.reload()?;
                    self.restart_player()?;
                }
            }
            Action::SeekBack | Action::SeekForward => {
                let step = SEEK_STEP_S as i64 * 1000;
                let at = self.player.position_ms();
                let to = if a == Action::SeekBack {
                    at - step
                } else {
                    at + step
                };
                self.player.seek_ms(to.max(0));
            }
            Action::VolumeUp => {
                let step = volume_step(&self.volume_range());
                self.set_volume(self.volume.saturating_add(step))?;
            }
            Action::VolumeDown => {
                let step = volume_step(&self.volume_range());
                self.set_volume(self.volume.saturating_sub(step))?;
            }
            Action::ToggleMute => self.toggle_mute(),
            Action::ShowQueue => {
                self.view = View::Queue;
                self.cursor = 0;
            }
            Action::ShowLiked => {
                self.view = View::Liked;
                self.cursor = 0;
            }
            Action::ShowPlaying => self.view = View::Playing,
            Action::OpenSettings => self.view = View::Settings,
            Action::UnlikeCursor => {
                if self.view == View::Liked
                    && let Some(t) = self.liked.get(self.cursor).cloned()
                {
                    self.store.toggle_like(&t.video_id, now_ms)?;
                    self.toasts.push(format!("Removed from Liked: {}", t.title));
                    self.reload()?;
                }
            }
            Action::ExportLiked => {
                let text = self.store.liked_export()?;
                let n = text.lines().count();
                write_atomically(&self.export_to, &text)?;
                log::info!("exported {n} liked tracks to {}", self.export_to.display());
                let noun = if n == 1 { "track" } else { "tracks" };
                self.toasts.push(format!(
                    "Exported {n} liked {noun} to {}",
                    self.export_to.display()
                ));
                self.last_export = Some(self.export_to.clone());
            }
            Action::ToggleVideo => {
                let on = !self.video_on()?;
                self.set_video(on)?;
                self.toasts
                    .push(if on { "Video on" } else { "Audio only" }.into());
            }
            Action::OpenSource => {
                let track = match self.view {
                    View::Queue => self.queue.get(self.cursor),
                    View::Liked => self.liked.get(self.cursor),
                    _ => self.now.as_ref().map(|n| &n.track),
                };
                if let Some(t) = track {
                    log::info!("open source page of {}", t.video_id);
                    self.toasts.push(format!("Opening {}", t.title));
                    self.open_request = Some(tunebench_core::feed::watch_url(&t.video_id));
                }
            }
            Action::CycleTheme => {
                let current =
                    tunebench_core::config::get(&self.store, tunebench_core::config::Key::Theme)?;
                let next = crate::theme::next(&current);
                tunebench_core::config::set(
                    &self.store,
                    tunebench_core::config::Key::Theme,
                    &next,
                )?;
                log::info!("theme {current} -> {next}");
                self.toasts.push(format!("Theme: {next}"));
            }
        }
        Ok(())
    }

    fn restart_player(&mut self) -> Result<(), String> {
        self.loaded = None;
        self.player.stop();
        if self.paused {
            return Ok(());
        }
        self.start_current()
    }

    pub fn save_position(&mut self) -> Result<(), String> {
        if let (Some(id), Some(_)) = (self.current_id(), self.loaded.as_ref()) {
            self.store.set_position(&id, self.player.position_ms())?;
        }
        Ok(())
    }

    pub fn tick(&mut self, now_ms: i64) -> Result<(), String> {
        let result = self.handle_playback_events(now_ms);
        if self.preload_stale {
            self.preload_stale = false;
            let next = self.store.next_after_current()?;
            self.player.preload(next.as_deref());
        }
        result
    }

    fn handle_playback_events(&mut self, now_ms: i64) -> Result<(), String> {
        for ev in self.player.poll() {
            match ev {
                PlaybackEvent::Started => {}
                PlaybackEvent::Notice(text) => self.toasts.push(text),
                PlaybackEvent::Duration(ms) => {
                    if let Some(id) = self.current_id() {
                        self.store.set_duration(&id, ms)?;
                        if let Some(n) = self.now.as_mut() {
                            n.track.duration_ms = Some(ms);
                        }
                    }
                }
                PlaybackEvent::Ended => {
                    if let Some(id) = self.current_id() {
                        self.store.move_past(&id, now_ms)?;
                        self.reload()?;
                        self.restart_player()?;
                    }
                }
                PlaybackEvent::Failed {
                    unavailable,
                    reason,
                } => {
                    let Some(id) = self.current_id() else {
                        continue;
                    };
                    log::warn!(
                        "track {id} {}: {reason}",
                        if unavailable {
                            "skipped as unavailable"
                        } else {
                            "failed, paused"
                        }
                    );
                    self.toasts.push(format!("Skipped: {reason}"));
                    if unavailable {
                        self.store.mark_unavailable(&id, &reason, now_ms)?;
                    } else {
                        self.paused = true;
                    }
                    self.reload()?;
                    self.restart_player()?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tunebench_core::feed::{Feed, FeedEntry};
    use tunebench_core::import::ImportedChannel;

    #[derive(Default)]
    struct Fake {
        loaded: Vec<(String, i64)>,
        paused: bool,
        position: i64,
        events: Vec<PlaybackEvent>,
        fail_next_load: Option<String>,
        volume: u32,
        preloads: Vec<Option<String>>,
        video: Vec<bool>,
    }

    impl Playback for Fake {
        fn load(&mut self, t: &Track, from: i64) -> Result<(), String> {
            if let Some(e) = self.fail_next_load.take() {
                return Err(e);
            }
            self.loaded.push((t.video_id.clone(), from));
            self.position = from;
            Ok(())
        }
        fn stop(&mut self) {}
        fn set_paused(&mut self, p: bool) {
            self.paused = p;
        }
        fn seek_ms(&mut self, to: i64) {
            self.position = to;
        }
        fn volume_range(&self) -> std::ops::RangeInclusive<u32> {
            0..=100
        }
        fn set_volume(&mut self, v: u32) {
            self.volume = v;
        }
        fn set_video(&mut self, on: bool) {
            self.video.push(on);
        }
        fn position_ms(&self) -> i64 {
            self.position
        }
        fn poll(&mut self) -> Vec<PlaybackEvent> {
            std::mem::take(&mut self.events)
        }
        fn preload(&mut self, next: Option<&str>) {
            self.preloads.push(next.map(str::to_string));
        }
    }

    const A: &str = "UCaaaaaaaaaaaaaaaaaaaaaa";

    fn app(dir: &std::path::Path) -> App<Fake> {
        let s = Store::open(&dir.join("t.db")).unwrap();
        s.import_channels(
            &[ImportedChannel {
                id: A.into(),
                title: "Alpha".into(),
                handle: None,
            }],
            0,
        )
        .unwrap();
        let entries = ["v1", "v2", "v3"]
            .iter()
            .enumerate()
            .map(|(i, id)| FeedEntry {
                video_id: id.to_string(),
                channel_id: A.into(),
                title: id.to_string(),
                author: "Alpha".into(),
                published_ms: i as i64 * 1000,
                thumbnail: None,
                views: None,
            })
            .collect();
        s.apply_feed(
            A,
            &Feed {
                channel_id: Some(A.into()),
                title: None,
                max_age: None,
                entries,
            },
            0,
        )
        .unwrap();
        App::new(s, Fake::default(), 80).unwrap()
    }

    fn current(a: &App<Fake>) -> &str {
        &a.now.as_ref().unwrap().track.video_id
    }

    #[test]
    fn video_is_on_by_default_and_the_v_key_switches_audio_only_and_back_through_the_store() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        assert!(a.video_on().unwrap());
        assert_eq!(a.player.video, vec![true]);
        a.key(KeyName::Char('v'), false, 1).unwrap();
        assert!(!a.video_on().unwrap());
        assert_eq!(a.player.video, vec![true, false]);
        assert_eq!(a.toasts.last().unwrap(), "Audio only");
        a.key(KeyName::Char('v'), false, 2).unwrap();
        assert!(a.video_on().unwrap());
        assert_eq!(a.toasts.last().unwrap(), "Video on");
    }

    #[test]
    fn a_playback_notice_becomes_a_toast_and_does_not_skip_the_track() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        a.player.events.push(PlaybackEvent::Notice(
            "Video unavailable, playing audio only".into(),
        ));
        let before = current(&a).to_string();
        a.tick(1).unwrap();
        assert_eq!(
            a.toasts.last().unwrap(),
            "Video unavailable, playing audio only"
        );
        assert_eq!(current(&a), before);
    }

    #[test]
    fn the_next_track_is_offered_for_preload_without_being_marked_heard() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        a.tick(0).unwrap();
        assert_eq!(a.player.preloads.last(), Some(&Some("v2".to_string())));
        assert_eq!(a.store.track("v2").unwrap().unwrap().listened_ms, None);
        a.act(Action::Like, 5).unwrap();
        a.tick(6).unwrap();
        assert_eq!(a.player.preloads.last(), Some(&Some("v2".to_string())));
        a.act(Action::Next, 7).unwrap();
        a.tick(8).unwrap();
        assert_eq!(a.player.preloads.last(), Some(&Some("v3".to_string())));
        assert_eq!(a.store.track("v2").unwrap().unwrap().listened_ms, None);
    }

    #[test]
    fn a_preload_then_a_restart_leaves_the_track_unheard() {
        let d = tempfile::tempdir().unwrap();
        {
            let mut a = app(d.path());
            a.tick(0).unwrap();
            assert_eq!(a.player.preloads.last(), Some(&Some("v2".to_string())));
        }
        let a = App::new(
            Store::open(&d.path().join("t.db")).unwrap(),
            Fake::default(),
            80,
        )
        .unwrap();
        assert_eq!(current(&a), "v1");
        assert_eq!(a.store.track("v2").unwrap().unwrap().listened_ms, None);
        assert_eq!(a.store.track("v1").unwrap().unwrap().listened_ms, None);
    }

    #[test]
    fn opening_selects_the_oldest_unheard_track_paused_without_loading_it() {
        let d = tempfile::tempdir().unwrap();
        let a = app(d.path());
        assert_eq!(current(&a), "v1");
        assert!(a.paused);
        assert!(a.player.loaded.is_empty());
    }

    #[test]
    fn space_starts_the_current_track_and_n_marks_it_and_moves_on() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        a.key(KeyName::Space, false, 1).unwrap();
        assert_eq!(a.player.loaded, vec![("v1".into(), 0)]);
        assert!(!a.player.paused);
        a.key(KeyName::Char('n'), false, 2).unwrap();
        assert_eq!(current(&a), "v2");
        assert_eq!(a.player.loaded.last().unwrap().0, "v2");
        assert!(!a.store.track("v1").unwrap().unwrap().is_unheard());
        assert_eq!(a.queue.len(), 2);
    }

    #[test]
    fn the_end_of_a_track_marks_it_listened_and_plays_the_next() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        a.act(Action::PlayPause, 1).unwrap();
        a.player.events.push(PlaybackEvent::Ended);
        a.tick(5).unwrap();
        assert_eq!(current(&a), "v2");
        assert_eq!(a.store.track("v1").unwrap().unwrap().listened_ms, Some(5));
    }

    #[test]
    fn a_duration_from_the_player_reaches_the_current_track_and_the_store() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        a.act(Action::PlayPause, 1).unwrap();
        a.player.events.push(PlaybackEvent::Duration(296_000));
        a.tick(2).unwrap();
        assert_eq!(a.now.as_ref().unwrap().track.duration_ms, Some(296_000));
        assert_eq!(
            a.store.track("v1").unwrap().unwrap().duration_ms,
            Some(296_000)
        );
    }

    #[test]
    fn l_likes_without_skipping_or_marking() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        a.act(Action::PlayPause, 1).unwrap();
        a.key(KeyName::Char('l'), false, 2).unwrap();
        assert_eq!(current(&a), "v1");
        assert!(a.store.track("v1").unwrap().unwrap().is_unheard());
        assert_eq!(a.liked.len(), 1);
        assert_eq!(a.toasts, vec!["Added to Liked".to_string()]);
        a.key(KeyName::Char('l'), false, 3).unwrap();
        assert!(a.liked.is_empty());
    }

    #[test]
    fn an_unavailable_track_is_skipped_unheard_and_a_player_error_pauses() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        a.act(Action::PlayPause, 1).unwrap();
        a.player.events.push(PlaybackEvent::Failed {
            unavailable: true,
            reason: "private video".into(),
        });
        a.tick(2).unwrap();
        assert_eq!(current(&a), "v2");
        assert!(a.store.track("v1").unwrap().unwrap().is_unheard());
        a.player.events.push(PlaybackEvent::Failed {
            unavailable: false,
            reason: "network down".into(),
        });
        a.tick(3).unwrap();
        assert_eq!(current(&a), "v2");
        assert!(a.paused);
        assert!(a.store.track("v2").unwrap().unwrap().is_unheard());
    }

    #[test]
    fn quitting_mid_track_resumes_at_the_saved_position() {
        let d = tempfile::tempdir().unwrap();
        {
            let mut a = app(d.path());
            a.act(Action::PlayPause, 1).unwrap();
            a.player.position = 42_000;
            a.save_position().unwrap();
        }
        let s = Store::open(&d.path().join("t.db")).unwrap();
        let mut a = App::new(s, Fake::default(), 80).unwrap();
        assert_eq!(current(&a), "v1");
        a.act(Action::PlayPause, 2).unwrap();
        assert_eq!(a.player.loaded, vec![("v1".into(), 42_000)]);
    }

    #[test]
    fn the_queue_cursor_plays_a_chosen_track_and_back_leaves_the_view() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        a.key(KeyName::Char('q'), false, 1).unwrap();
        assert_eq!(a.view, View::Queue);
        a.key(KeyName::Down, false, 1).unwrap();
        a.key(KeyName::Down, false, 1).unwrap();
        a.key(KeyName::Down, false, 1).unwrap();
        assert_eq!(a.cursor, 2);
        a.key(KeyName::Enter, false, 1).unwrap();
        assert_eq!(current(&a), "v3");
        assert_eq!(a.player.loaded.last().unwrap().0, "v3");
        assert!(a.key(KeyName::Escape, false, 1).unwrap());
        assert_eq!(a.view, View::Playing);
        assert!(!a.key(KeyName::Escape, false, 1).unwrap());
    }

    #[test]
    fn volume_and_seek_keys_reach_the_player_within_their_range() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        for _ in 0..10 {
            a.key(KeyName::Char('='), false, 1).unwrap();
        }
        assert_eq!(a.player.volume, 100);
        a.key(KeyName::Char(','), false, 1).unwrap();
        assert_eq!(a.player.position, 0);
        a.key(KeyName::Char('.'), false, 1).unwrap();
        assert_eq!(a.player.position, SEEK_STEP_S as i64 * 1000);
    }

    #[test]
    fn setting_forty_reaches_the_player_and_survives_a_restart() {
        let d = tempfile::tempdir().unwrap();
        {
            let mut a = app(d.path());
            a.set_volume(40).unwrap();
            assert_eq!(a.player.volume, 40);
        }
        let s = Store::open(&d.path().join("t.db")).unwrap();
        let stored: u32 = tunebench_core::config::get(&s, tunebench_core::config::Key::Volume)
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(stored, 40);
        let a = App::new(s, Fake::default(), stored).unwrap();
        assert_eq!(a.player.volume, 40);
    }

    #[test]
    fn mute_silences_the_player_and_unmute_restores_the_previous_value() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        a.set_volume(65).unwrap();
        a.key(KeyName::Char('m'), false, 1).unwrap();
        assert_eq!(a.player.volume, 0);
        assert!(a.muted);
        a.key(KeyName::Char('m'), false, 1).unwrap();
        assert_eq!(a.player.volume, 65);
        assert!(!a.muted);
    }

    #[test]
    fn the_volume_never_leaves_the_players_range() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        a.set_volume(1000).unwrap();
        assert_eq!(a.player.volume, *a.volume_range().end());
        for _ in 0..40 {
            a.act(Action::VolumeDown, 1).unwrap();
        }
        assert_eq!(a.player.volume, *a.volume_range().start());
    }

    #[test]
    fn the_t_key_walks_the_themes_and_keeps_the_choice() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        let stored = |a: &App<Fake>| {
            tunebench_core::config::get(&a.store, tunebench_core::config::Key::Theme).unwrap()
        };
        assert_eq!(stored(&a), "cinema");
        a.key(KeyName::Char('t'), false, 1).unwrap();
        assert_eq!(stored(&a), "flat");
        a.key(KeyName::Char('t'), false, 1).unwrap();
        assert_eq!(stored(&a), "neon");
        a.key(KeyName::Char('t'), false, 1).unwrap();
        assert_eq!(stored(&a), "daylight");
        a.key(KeyName::Char('t'), false, 1).unwrap();
        assert_eq!(stored(&a), "compact");
        a.key(KeyName::Char('t'), false, 1).unwrap();
        assert_eq!(stored(&a), "cinema");
        assert!(a.toasts.last().unwrap().starts_with("Theme: "));
    }

    #[test]
    fn every_action_has_a_key() {
        let m = keymap();
        let named = |a: Action| match a {
            Action::PlayPause => 0,
            Action::Next => 1,
            Action::Previous => 2,
            Action::Like => 3,
            Action::CursorUp => 4,
            Action::CursorDown => 5,
            Action::PlayCursor => 6,
            Action::SeekBack => 7,
            Action::SeekForward => 8,
            Action::VolumeUp => 9,
            Action::VolumeDown => 10,
            Action::ToggleMute => 18,
            Action::ShowQueue => 11,
            Action::ShowLiked => 12,
            Action::ShowPlaying => 13,
            Action::UnlikeCursor => 14,
            Action::ExportLiked => 15,
            Action::OpenSettings => 16,
            Action::CycleTheme => 17,
            Action::ToggleVideo => 19,
            Action::OpenSource => 20,
        };
        let mut seen: Vec<usize> = ALL_ACTIONS.iter().map(|a| named(*a)).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen, (0..ALL_ACTIONS.len()).collect::<Vec<_>>());
        for a in ALL_ACTIONS {
            assert!(!m.triggers_for(Mode::Any, |x| *x == a).is_empty(), "{a:?}");
        }
    }

    #[test]
    fn g_asks_to_open_the_source_page_of_the_playing_track_and_nothing_else() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        assert_eq!(a.take_open_request(), None);
        a.key(KeyName::Char('g'), false, 1).unwrap();
        let np = a.now.clone().expect("a track is playing");
        assert_eq!(
            a.take_open_request(),
            Some(tunebench_core::feed::watch_url(&np.track.video_id))
        );
        assert_eq!(a.take_open_request(), None, "the request is taken once");
        assert!(a.toasts.last().unwrap().starts_with("Opening "));
    }

    #[test]
    fn the_source_page_follows_the_cursor_in_the_lists_and_the_playing_track_on_now() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        a.store.toggle_like("v2", 10).unwrap();
        a.reload().unwrap();
        a.act(Action::ShowLiked, 11).unwrap();
        a.act(Action::OpenSource, 12).unwrap();
        assert_eq!(
            a.take_open_request(),
            Some(tunebench_core::feed::watch_url(&a.liked[a.cursor].video_id))
        );
        a.act(Action::ShowQueue, 13).unwrap();
        a.cursor = 1;
        a.act(Action::OpenSource, 14).unwrap();
        assert_eq!(
            a.take_open_request(),
            Some(tunebench_core::feed::watch_url(&a.queue[1].video_id))
        );
        a.act(Action::ShowPlaying, 15).unwrap();
        a.act(Action::OpenSource, 16).unwrap();
        let playing = a.now.as_ref().unwrap().track.video_id.clone();
        assert_eq!(
            a.take_open_request(),
            Some(tunebench_core::feed::watch_url(&playing))
        );
    }

    #[test]
    fn with_nothing_playing_the_source_button_does_nothing() {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(&d.path().join("empty.db")).unwrap();
        let mut a = App::new(s, Fake::default(), 50).unwrap();
        a.act(Action::OpenSource, 1).unwrap();
        assert_eq!(a.take_open_request(), None);
        assert!(a.toasts.is_empty());
    }

    #[test]
    fn u_in_the_liked_view_unlikes_the_row_under_the_cursor_and_nowhere_else() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        a.store.toggle_like("v2", 10).unwrap();
        a.store.toggle_like("v3", 20).unwrap();
        a.reload().unwrap();
        a.key(KeyName::Char('u'), false, 30).unwrap();
        assert_eq!(a.liked.len(), 2);
        a.key(KeyName::Char('k'), false, 30).unwrap();
        a.key(KeyName::Down, false, 30).unwrap();
        a.key(KeyName::Char('u'), false, 30).unwrap();
        let ids: Vec<_> = a.liked.iter().map(|t| t.video_id.as_str()).collect();
        assert_eq!(ids, ["v3"]);
        assert!(a.store.track("v2").unwrap().unwrap().is_unheard());
        assert_eq!(a.cursor, 0);
        a.key(KeyName::Delete, false, 31).unwrap();
        assert!(a.liked.is_empty());
    }

    #[test]
    fn e_exports_the_liked_list_as_watch_urls_newest_first() {
        let d = tempfile::tempdir().unwrap();
        let mut a = app(d.path());
        a.export_to = d.path().join("out").join("liked.txt");
        a.store.toggle_like("v1", 10).unwrap();
        a.store.toggle_like("v3", 20).unwrap();
        a.key(KeyName::Char('e'), false, 30).unwrap();
        let text = std::fs::read_to_string(&a.export_to).unwrap();
        assert_eq!(
            text,
            "https://www.youtube.com/watch?v=v3\nhttps://www.youtube.com/watch?v=v1\n"
        );
        assert_eq!(a.last_export.as_deref(), Some(a.export_to.as_path()));
        assert!(
            a.toasts
                .last()
                .unwrap()
                .starts_with("Exported 2 liked tracks")
        );
        assert!(!d.path().join("out").join("liked.txt.partial").exists());
    }
}
