use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use crate::sound::OutputDevice;
use glass_bench::core::gestures::{Gesture, Pointer, PointerEvent};
use glass_bench::core::input::{Button, Event, KeyName, Point};
use glass_bench::render::image_out::write_png;
use glass_bench::winit_keys::key_name_physical;
use glass_bench::{Gpu, Painter, Rect, Renderer, Skin};
use tunebench_core::net;
use tunebench_core::store::Store;
use tunebench_core::timing::Kind;
use tunebench_core::{import, now_ms};
use tunebench_ui::app::{Action, App, Playback, View};
use tunebench_ui::screen::{Hit, Hits, Model, NO_CHANNELS_HINT, Now, Row, Screen, VolumeModel};
use tunebench_ui::settings::{DAY_MS, Facts, Request, cutoff_ms, facts_from};
use tunebench_ui::settings_view::{Closed, SettingsView};
use tunebench_ui::theme::look_for;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use crate::checks::fmt_dur;
use crate::logging;
use crate::playback::{LuminaPlayback, Measured, Timings};
use tunebench_core::config::Key;

pub const IMPORT_FILES: [&str; 3] = [
    "subscriptions.json",
    "subscriptions.csv",
    "subscriptions.opml",
];
pub const EXPORT_FILE: &str = "liked.txt";

fn ms_dur(ms: i64) -> Duration {
    Duration::from_millis(ms.max(0) as u64)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Key(KeyName),
    Type(String),
    Wait(Duration),
    Shot(PathBuf),
    Quit,
}

pub fn parse_script(text: &str) -> Result<Vec<Step>, String> {
    text.split([',', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| match s.split_once(':') {
            Some(("wait", ms)) => ms
                .parse()
                .map(|m| Step::Wait(Duration::from_millis(m)))
                .map_err(|_| format!("wait wants milliseconds, got {ms}")),
            Some(("shot", path)) => Ok(Step::Shot(PathBuf::from(path))),
            Some(("type", text)) => Ok(Step::Type(text.to_string())),
            Some(("key", k)) => key_by_name(k)
                .map(Step::Key)
                .ok_or_else(|| format!("unknown key {k}")),
            None if s == "quit" => Ok(Step::Quit),
            _ => Err(format!("unknown script step {s}")),
        })
        .collect()
}

fn key_by_name(k: &str) -> Option<KeyName> {
    Some(match k {
        "space" => KeyName::Space,
        "enter" => KeyName::Enter,
        "escape" => KeyName::Escape,
        "up" => KeyName::Up,
        "down" => KeyName::Down,
        "left" => KeyName::Left,
        "right" => KeyName::Right,
        c if c.chars().count() == 1 => KeyName::Char(c.chars().next()?),
        _ => return None,
    })
}

type Texture = Option<(glass_bench::TextureId, (u32, u32))>;
type Decoded = Option<(u32, u32, Vec<u8>)>;

type RefreshDone = Receiver<Result<net::RefreshRun, String>>;
type Refresher = Box<dyn FnMut(&Path) -> RefreshDone>;

struct Thumbs {
    cache: HashMap<String, Texture>,
    fetching: HashMap<String, Receiver<Decoded>>,
    dir: PathBuf,
}

impl Thumbs {
    fn cached(&self, id: &str) -> Texture {
        self.cache.get(id).copied().flatten()
    }

    fn get(&mut self, r: &mut Renderer, id: &str, url: Option<&str>) -> Texture {
        if let Some(t) = self.cache.get(id) {
            return *t;
        }
        if let Some(rx) = self.fetching.get(id) {
            let got = rx.try_recv().ok()?;
            self.fetching.remove(id);
            let t = got.map(|(w, h, rgba)| (r.create_texture(w, h, &rgba), (w, h)));
            self.cache.insert(id.to_string(), t);
            return t;
        }
        let (tx, rx) = channel();
        let path = self.dir.join(format!("{id}.jpg"));
        let url = url.map(str::to_string);
        std::thread::spawn(move || {
            let _ = tx.send(load_thumb(&path, url.as_deref()));
        });
        self.fetching.insert(id.to_string(), rx);
        None
    }
}

fn load_thumb(path: &Path, url: Option<&str>) -> Decoded {
    if !path.exists() {
        let url = url?;
        let mut resp = ureq::get(url).call().ok()?;
        let bytes = resp.body_mut().read_to_vec().ok()?;
        std::fs::create_dir_all(path.parent()?).ok()?;
        std::fs::write(path, &bytes).ok()?;
    }
    let img = image::open(path).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    Some((w, h, img.into_raw()))
}

struct ShownPicture {
    tex: glass_bench::TextureId,
    size: (u32, u32),
}

struct Live {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
}

pub struct Ui {
    app: App<LuminaPlayback>,
    screen: Screen,
    skin: Skin,
    live: Option<Live>,
    hits: Hits,
    visible: std::ops::Range<usize>,
    cursor: (f32, f32),
    thumbs: Thumbs,
    picture: Option<ShownPicture>,
    last: Instant,
    last_save: Instant,
    last_frame_key: Option<u64>,
    paced_interval: Duration,
    refresh: Option<Receiver<Result<net::RefreshRun, String>>>,
    next_refresh: Option<Instant>,
    next_refresh_waited: Option<Duration>,
    refresher: Refresher,
    script: Vec<Step>,
    shot_to: Option<PathBuf>,
    wait_until: Option<Instant>,
    error: Option<String>,
    settings: Option<SettingsView>,
    cutoff_days: u32,
    outputs: Vec<OutputDevice>,
    start_error: Option<String>,
    area_height: Option<u32>,
}

fn timings(store: &Store) -> Result<Timings, String> {
    Ok(Timings {
        resolve: store.deadline(Kind::Resolve)?,
        first_sound: store.deadline(Kind::FirstSound)?,
        first_sound_video: store.deadline(Kind::FirstSoundVideo)?,
    })
}

impl Ui {
    pub fn new(script: Vec<Step>) -> Result<Ui, String> {
        let store = Store::open_default()?;
        let volume = tunebench_core::config::get(&store, Key::Volume)?
            .parse()
            .map_err(|e| format!("stored {} is not a number: {e}", Key::Volume.name()))?;
        let thumbs_dir = store
            .path()
            .parent()
            .map(|p| p.join("thumbs"))
            .ok_or("store has no folder")?;
        let playback = LuminaPlayback::new(timings(&store)?);
        if let Some(id) = store
            .setting(Key::AudioOutput.name())?
            .filter(|s| !s.is_empty())
        {
            crate::sound::set_preferred_output(Some(id));
        }
        let export_to = store
            .path()
            .parent()
            .map(|p| p.join(EXPORT_FILE))
            .ok_or("store has no folder")?;
        let mut app = App::new(store, playback, volume)?;
        app.export_to = export_to;
        let theme = tunebench_core::config::get(&app.store, Key::Theme)?;
        let skin = Skin::new(look_for(&theme).theme);
        Ok(Ui {
            screen: Screen::new(&skin),
            app,
            skin,
            live: None,
            hits: Hits::default(),
            visible: 0..0,
            cursor: (0.0, 0.0),
            thumbs: Thumbs {
                cache: HashMap::new(),
                fetching: HashMap::new(),
                dir: thumbs_dir,
            },
            last: Instant::now(),
            last_save: Instant::now(),
            last_frame_key: None,
            paced_interval: Duration::ZERO,
            refresh: None,
            next_refresh: Some(Instant::now()),
            next_refresh_waited: None,
            refresher: Box::new(|path| {
                let (tx, rx) = channel();
                let path = path.to_path_buf();
                std::thread::spawn(move || {
                    let out = Store::open(&path).and_then(|s| net::refresh_enabled(&s));
                    let _ = tx.send(out);
                });
                rx
            }),
            script,
            shot_to: None,
            wait_until: None,
            error: None,
            settings: None,
            cutoff_days: 0,
            outputs: Vec::new(),
            start_error: None,
            area_height: None,
            picture: None,
        })
    }

    fn enabled_channels(&self) -> Option<usize> {
        self.app
            .store
            .enabled_channel_count()
            .ok()
            .filter(|n| *n > 0)
    }

    fn default_cutoff_days(&self) -> u32 {
        net::next_refresh(&self.app.store)
            .ok()
            .and_then(|p| p.shortest_window)
            .map(|w| (w.as_millis() as i64 / DAY_MS) as u32)
            .unwrap_or(0)
    }

    fn subscriptions_file(&self) -> PathBuf {
        if let Some(p) = self
            .app
            .store
            .setting(Key::ImportPath.name())
            .ok()
            .flatten()
        {
            return PathBuf::from(p);
        }
        let dir = self.config_dir();
        IMPORT_FILES
            .iter()
            .map(|f| dir.join(f))
            .find(|p| p.exists())
            .unwrap_or_else(|| dir.join(IMPORT_FILES[0]))
    }

    fn config_dir(&self) -> PathBuf {
        self.app
            .store
            .path()
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    }

    fn facts(&self) -> Result<Facts, String> {
        let query = self
            .settings
            .as_ref()
            .map(|s| s.query.clone())
            .unwrap_or_default();
        self.facts_with(&query)
    }

    fn facts_with(&self, query: &str) -> Result<Facts, String> {
        let mut f = facts_from(&self.app.store, query, self.cutoff_days, now_ms())?;
        if let Some((started, _)) = self.app.store.last_refresh()? {
            f.last_refresh = format!("{} ago", fmt_dur(Some(ms_dur(now_ms() - started))));
        }
        f.next_refresh = if self.refresh.is_some() {
            "running now".into()
        } else if self.enabled_channels().is_none() {
            NO_CHANNELS_HINT.to_string()
        } else {
            match self.next_refresh {
                Some(at) => format!(
                    "in {}",
                    fmt_dur(Some(at.saturating_duration_since(Instant::now())))
                ),
                None => "when the channel set changes".into(),
            }
        };
        f.outputs = std::iter::once("System default".to_string())
            .chain(self.outputs.iter().map(|o| o.name.clone()))
            .collect();
        let chosen = self.app.store.setting(Key::AudioOutput.name())?;
        f.output = chosen
            .and_then(|id| self.outputs.iter().position(|o| o.id == id))
            .map(|i| i + 1)
            .unwrap_or(0);
        f.import_path = self.subscriptions_file().display().to_string();
        Ok(f)
    }

    fn open_settings(&mut self) {
        self.outputs = crate::sound::output_devices();
        if self.cutoff_days == 0 {
            self.cutoff_days = self.default_cutoff_days();
        }
        let (w, h) = self.size();
        let query = self
            .settings
            .as_ref()
            .map(|s| s.query.clone())
            .unwrap_or_default();
        match self.facts_with(&query) {
            Ok(f) => {
                let theme = f.theme.clone();
                self.settings = Some(SettingsView::with_look(f, w, h, look_for(&theme)))
            }
            Err(e) => self.screen.say(&e),
        }
    }

    fn size(&self) -> (f32, f32) {
        self.live
            .as_ref()
            .map(|l| (l.config.width as f32, l.config.height as f32))
            .unwrap_or((1.0, 1.0))
    }

    fn settings_requests(&mut self) {
        let Some(view) = self.settings.as_mut() else {
            return;
        };
        let requests = view.take_requests();
        if requests.is_empty() && view.theme_changed().is_none() {
            return;
        }
        for r in requests {
            let out = self.handle(r);
            self.act(out);
        }
        let changed_theme = self.settings.as_mut().and_then(|v| v.theme_changed());
        if changed_theme.is_some() {
            self.apply_theme();
        }
        match self.facts() {
            Ok(f) => {
                if let Some(v) = self.settings.as_mut() {
                    v.refresh(f);
                }
            }
            Err(e) => self.screen.say(&e),
        }
    }

    fn handle(&mut self, r: Request) -> Result<(), String> {
        log::info!("settings request {r:?}");
        let store = &self.app.store;
        match r {
            Request::SetChannel { id, on } => {
                store.set_channel_enabled(&id, on)?;
                self.app.reload()?;
                self.after_channels_changed();
            }
            Request::Import => {
                let file = self.subscriptions_file();
                let text = std::fs::read_to_string(&file)
                    .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
                let channels = import::import(&text)?;
                let rep = store.import_channels(&channels, now_ms())?;
                self.screen.say(&format!(
                    "Imported {} channels, {} new",
                    channels.len(),
                    rep.added
                ));
                self.after_channels_changed();
            }
            Request::Refresh => {
                if self.refresh.is_none() {
                    self.screen.say("Refreshing");
                    self.start_refresh();
                }
            }
            Request::CutoffDays(d) => self.cutoff_days = d,
            Request::MarkHeard => {
                let f = self.facts()?;
                let n = self.app.store.mark_heard_before(cutoff_ms(&f), now_ms())?;
                self.app.reload()?;
                self.screen.say(&format!("Marked {n} tracks heard"));
            }
            Request::RetryUnavailable => {
                let n = store.clear_unavailable()?;
                self.app.reload()?;
                self.screen.say(&format!("{n} tracks will be tried again"));
            }
            Request::ExportLiked => self.app.act(Action::ExportLiked, now_ms())?,
            Request::Output(i) => {
                let chosen = i.checked_sub(1).and_then(|k| self.outputs.get(k)).cloned();
                let id = chosen.as_ref().map(|o| o.id.clone());
                crate::sound::set_preferred_output(id.clone());
                self.app
                    .store
                    .set_setting(Key::AudioOutput.name(), id.as_deref().unwrap_or(""))?;
                self.screen.say(&format!(
                    "Audio output: {}, from the next track",
                    chosen
                        .map(|o| o.name)
                        .unwrap_or_else(|| "System default".into())
                ));
            }
            Request::Video(on) => {
                self.app.set_video(on)?;
                self.screen.say(if on { "Video on" } else { "Audio only" });
            }
            Request::Theme(name) => {
                tunebench_core::config::set(store, Key::Theme, &name)?;
                self.apply_theme();
                self.screen.say(&format!("Theme: {name}"));
            }
        }
        Ok(())
    }

    fn theme(&self) -> String {
        tunebench_core::config::get(&self.app.store, Key::Theme)
            .unwrap_or_else(|_| Key::Theme.default_value())
    }

    fn apply_theme(&mut self) {
        let name = self.theme();
        let look = look_for(&name);
        let pointer = self.live.is_some();
        self.skin = Skin::new(look.theme).with_pointer(pointer);
        self.screen = Screen::new(&self.skin);
        self.screen.poke_hints();
        log::info!("theme applied: {name}");
    }

    fn cycle_theme(&mut self) {
        let current = self.theme();
        let next = tunebench_ui::theme::next(&current);
        let _ = tunebench_core::config::set(&self.app.store, Key::Theme, &next);
        log::info!("theme {current} -> {next}");
        self.apply_theme();
        if let Some(v) = self.settings.as_mut() {
            let mut f = v.facts().clone();
            f.theme = next.clone();
            v.refresh(f);
            v.set_look(tunebench_ui::theme::look_for(&next));
        }
        self.screen.say(&format!("Theme: {next}"));
    }

    fn after_channels_changed(&mut self) {
        if self.refresh.is_some() {
            return;
        }
        match self.enabled_channels() {
            Some(_) => {
                self.error = None;
                self.next_refresh = Some(Instant::now());
            }
            None => self.next_refresh = None,
        }
    }

    fn start_refresh(&mut self) {
        let Some(channels) = self.enabled_channels() else {
            self.next_refresh = None;
            self.no_channels();
            return;
        };
        log::debug!("refresh started for {channels} channels");
        let path = self.app.store.path().to_path_buf();
        let rx = (self.refresher)(&path);
        self.refresh = Some(rx);
    }

    fn no_channels(&mut self) {
        if self.error.is_none() {
            log::info!("{NO_CHANNELS_HINT}");
            self.screen.say(NO_CHANNELS_HINT);
        }
        self.error = Some(NO_CHANNELS_HINT.to_string());
    }

    fn schedule(&mut self, feed: Option<Duration>) {
        match net::wait(&self.app.store, feed) {
            Ok(wait) => {
                let waited = wait.waited();
                if self.next_refresh_waited != Some(waited) {
                    log::debug!("next refresh in {}", fmt_dur(Some(waited)));
                    self.next_refresh_waited = Some(waited);
                }
                self.next_refresh = Some(Instant::now() + waited);
            }
            Err(e) => {
                log::warn!("cannot read the next refresh wait: {e}");
                self.next_refresh = None;
            }
        }
    }

    fn due(&self) -> bool {
        self.enabled_channels().is_some()
            && self.next_refresh.is_some_and(|at| Instant::now() >= at)
    }

    fn check_channels(&mut self) {
        if self.enabled_channels().is_none() {
            self.no_channels();
        } else if self.next_refresh.is_none() {
            self.after_channels_changed();
        }
    }

    fn poll_refresh(&mut self) {
        let Some(rx) = self.refresh.take() else {
            self.check_channels();
            if self.due() {
                self.start_refresh();
            }
            return;
        };
        let Ok(result) = rx.try_recv() else {
            self.refresh = Some(rx);
            return;
        };
        match result {
            Ok(run) => {
                if run.new > 0 {
                    self.screen.say(&format!("{} new uploads", run.new));
                }
                let _ = self.app.reload();
                let feed = run.feed;
                drop(rx);
                self.schedule(feed);
            }
            Err(e) => {
                self.screen.say(&format!("Refresh failed: {e}"));
                drop(rx);
                self.schedule(None);
            }
        }
    }

    fn act(&mut self, result: Result<(), String>) {
        if let Err(e) = result {
            self.screen.say(&e);
            log::warn!("{e}");
        }
        for t in self.app.toasts.drain(..) {
            self.screen.say(&t);
        }
        if let Some(url) = self.app.take_open_request()
            && let Err(e) = crate::opener::open_url(&url)
        {
            self.screen.say(&e);
            log::warn!("{e}");
        }
    }

    fn key(&mut self, k: KeyName, repeat: bool) {
        self.screen.poke_hints();
        if self.settings.is_some() {
            if k == KeyName::Char('t') && !self.settings.as_ref().unwrap().typing() {
                self.cycle_theme();
            }
            if let Some(v) = self.settings.as_mut() {
                v.key(k, repeat);
            }
            return;
        }
        let r = match (k, self.screen.volume_focused()) {
            (KeyName::Up, true) => self.app.act(Action::VolumeUp, now_ms()),
            (KeyName::Down, true) => self.app.act(Action::VolumeDown, now_ms()),
            _ => self.app.key(k, repeat, now_ms()).map(|_| ()),
        };
        self.act(r);
        self.sync_settings();
        if k == KeyName::Char('t') && self.app.view != View::Settings {
            self.apply_theme();
        }
    }

    fn text(&mut self, t: &str) {
        if let Some(v) = self.settings.as_mut() {
            v.push(Event::Text(t.to_string()));
        }
    }

    fn sync_settings(&mut self) {
        if self.app.view == View::Settings && self.settings.is_none() {
            self.open_settings();
        }
    }

    fn pointer(&mut self, ev: PointerEvent) -> Vec<Gesture> {
        self.screen.poke_hints();
        if self.settings.is_some() {
            return Vec::new();
        }
        let out = self.screen.pointer(ev);
        self.apply_dragged_volume();
        out
    }

    fn apply_dragged_volume(&mut self) {
        if let Some(v) = self.screen.take_volume() {
            let r = self.app.set_volume(v);
            self.act(r);
        }
    }

    fn release(&mut self, at: Point) -> bool {
        let gestures = self.screen.pointer(PointerEvent::Up(at));
        self.apply_dragged_volume();
        self.settings.is_some() || gestures.iter().any(|g| matches!(g, Gesture::Tap(_)))
    }

    fn click(&mut self) {
        if let Some(v) = self.settings.as_mut() {
            let at = Point {
                x: self.cursor.0,
                y: self.cursor.1,
            };
            v.push(Event::PointerMoved(at));
            v.push(Event::PointerButton {
                button: Button::Left,
                down: true,
            });
            v.push(Event::PointerButton {
                button: Button::Left,
                down: false,
            });
            return;
        }
        let Some(hit) = self.hits.at(self.cursor.0, self.cursor.1) else {
            return;
        };
        let r = match hit {
            Hit::Action(a) => self.app.act(a, now_ms()),
            Hit::Tab(v) => self.app.act(
                match v {
                    View::Playing => Action::ShowPlaying,
                    View::Queue => Action::ShowQueue,
                    View::Liked => Action::ShowLiked,
                    View::Settings => Action::OpenSettings,
                },
                now_ms(),
            ),
            Hit::Row(i) => {
                self.app.cursor = i;
                self.app.act(Action::PlayCursor, now_ms())
            }
        };
        self.act(r);
        self.sync_settings();
    }

    fn upload_picture(&mut self, r: &mut Renderer) {
        if !self.app.video_on().unwrap_or(true) {
            if let Some(old) = self.picture.take() {
                r.remove_texture(old.tex);
            }
            return;
        }
        let Some(pic) = self.app.player.take_picture() else {
            return;
        };
        if let Some(old) = self.picture.take() {
            r.remove_texture(old.tex);
        }
        let size = (pic.width, pic.height);
        self.picture = Some(ShownPicture {
            tex: r.create_texture(pic.width, pic.height, &pic.rgba),
            size,
        });
    }

    fn model(&mut self, r: &mut Renderer) -> Model {
        let a = &self.app;
        let row = |t: &tunebench_core::store::Track, thumb| Row {
            title: t.title.clone(),
            channel: t.author.clone(),
            published_ms: t.published_ms,
            thumb,
            liked: t.liked_ms.is_some(),
            unavailable: t.unavailable.is_some(),
        };
        let now = a.now.as_ref().map(|n| Now {
            row: row(
                &n.track,
                self.thumbs
                    .get(r, &n.track.video_id, n.track.thumbnail.as_deref()),
            ),
            position_ms: if a.paused && a.player.position_ms() == 0 {
                n.position_ms
            } else {
                a.player.position_ms()
            },
            duration_ms: n.track.duration_ms,
            from_liked: n.context == tunebench_core::store::Context::Liked,
            picture: self.picture.as_ref().map(|p| (p.tex, p.size)),
            video_on: a.video_on().unwrap_or(true),
        });
        let visible = self.visible.clone();
        let shown: Vec<Row> = a
            .list()
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let thumb = if visible.contains(&i) {
                    self.thumbs.get(r, &t.video_id, t.thumbnail.as_deref())
                } else {
                    self.thumbs.cached(&t.video_id)
                };
                row(t, thumb)
            })
            .collect();
        Model {
            volume: VolumeModel {
                value: a.volume,
                min: *a.volume_range().start(),
                max: *a.volume_range().end(),
                step: tunebench_ui::app::volume_step(&a.volume_range()),
                muted: a.muted,
            },
            view: a.view,
            now,
            rows: shown,
            cursor: a.cursor,
            unheard: a.queue.len(),
            liked: a.liked.len(),
            paused: a.paused,
            now_ms: now_ms(),
            status: self.error.clone(),
        }
    }

    fn record_measurements(&mut self) {
        let mut recorded = false;
        for m in self.app.player.measured.drain(..) {
            recorded = true;
            let (kind, took, ok) = match m {
                Measured::Resolve(t, ok) => (Kind::Resolve, t, ok),
                Measured::FirstSound(t, ok, video) => (Kind::first_sound(video), t, ok),
                Measured::FirstPicture(t) => {
                    log::info!("first picture {} ms", t.as_millis());
                    continue;
                }
                Measured::Switch(t) => {
                    log::info!("mode switch gap {} ms", t.as_millis());
                    continue;
                }
            };
            if let Err(e) = self.app.store.record_timing(kind, now_ms(), took, ok) {
                log::warn!("{e}");
            }
            if matches!(kind, Kind::FirstSound | Kind::FirstSoundVideo) {
                log::info!("first sound {} ms", took.as_millis());
            }
        }
        if recorded {
            match timings(&self.app.store) {
                Ok(t) => self.app.player.set_timings(t),
                Err(e) => log::warn!("cannot read the measured deadlines: {e}"),
            }
        }
    }

    fn run_script(&mut self, el: &ActiveEventLoop) {
        if self.wait_until.is_some_and(|t| Instant::now() < t) {
            return;
        }
        self.wait_until = None;
        while !self.script.is_empty() {
            match self.script.remove(0) {
                Step::Key(k) => self.key(k, false),
                Step::Type(t) => {
                    if self.settings.as_ref().is_some_and(SettingsView::typing) {
                        self.text(&t);
                    } else {
                        for c in t.chars() {
                            self.key(KeyName::Char(c), false);
                        }
                    }
                }
                Step::Wait(d) => {
                    self.wait_until = Some(Instant::now() + d);
                    return;
                }
                Step::Shot(path) => {
                    self.shot_to = Some(path);
                    return;
                }
                Step::Quit => {
                    self.quit();
                    el.exit();
                    return;
                }
            }
        }
    }

    fn quit(&mut self) {
        let r = self.app.save_position();
        if let Err(e) = r {
            log::warn!("{e}");
        }
        log::info!("window closed");
    }

    fn fail_start(&mut self, el: &ActiveEventLoop, cause: String) {
        log::error!("{cause}");
        self.start_error = Some(cause);
        el.exit();
    }
}

impl ApplicationHandler for Ui {
    fn suspended(&mut self, _: &ActiveEventLoop) {
        if self.live.take().is_some() {
            self.thumbs.cache.clear();
            self.thumbs.fetching.clear();
            self.picture = None;
            log::info!("window suspended, drawing surface and textures dropped");
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.live.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("tunebench");
        let window = match el.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.fail_start(
                    el,
                    format!("cannot open a window: {}", logging::error_chain(&e)),
                );
                return;
            }
        };
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = match instance.create_surface(window.clone()) {
            Ok(s) => s,
            Err(e) => {
                self.fail_start(
                    el,
                    format!(
                        "cannot make a drawing surface: {}",
                        logging::error_chain(&e)
                    ),
                );
                return;
            }
        };
        let gpu = match Gpu::with_instance(instance, Some(&surface)) {
            Ok(g) => Arc::new(g),
            Err(e) => {
                self.fail_start(el, format!("no usable GPU adapter: {e}"));
                return;
            }
        };
        let info = gpu.adapter.get_info();
        log::info!(
            "gpu adapter {} ({:?}, driver {} {})",
            info.name,
            info.backend,
            info.driver,
            info.driver_info
        );
        let size = window.inner_size();
        let Some(mut config) =
            surface.get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
        else {
            self.fail_start(el, "the GPU adapter cannot draw to this window".into());
            return;
        };
        config.format = config.format.remove_srgb_suffix();
        config.view_formats = vec![];
        config.present_mode = wgpu::PresentMode::Fifo;
        surface.configure(&gpu.device, &config);
        log::info!(
            "window {}x{} px, surface {:?}, present {:?}, scale {:.2}",
            config.width,
            config.height,
            config.format,
            config.present_mode,
            window.scale_factor()
        );
        let renderer = match Renderer::new(gpu) {
            Ok(r) => r,
            Err(e) => {
                self.fail_start(el, format!("cannot start the renderer: {e}"));
                return;
            }
        };
        self.live = Some(Live {
            window,
            surface,
            config,
            renderer,
        });
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                self.quit();
                el.exit();
            }
            WindowEvent::Resized(s) => {
                if let Some(l) = self.live.as_mut() {
                    l.config.width = s.width.max(1);
                    l.config.height = s.height.max(1);
                    l.surface.configure(&l.renderer.gpu.device, &l.config);
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let k = match event.logical_key {
                    winit::keyboard::Key::Named(winit::keyboard::NamedKey::BrowserBack) => {
                        KeyName::Escape
                    }
                    _ => key_name_physical(&event.logical_key, &event.physical_key),
                };
                let typed = event
                    .text
                    .as_deref()
                    .filter(|t| t.chars().all(|c| !c.is_control()))
                    .map(str::to_string);
                match (
                    self.settings.as_ref().is_some_and(SettingsView::typing),
                    typed,
                ) {
                    (true, Some(t)) => self.text(&t),
                    _ => self.key(k, event.repeat),
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
                self.pointer(PointerEvent::Move(Point {
                    x: self.cursor.0,
                    y: self.cursor.1,
                }));
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                let at = Point {
                    x: self.cursor.0,
                    y: self.cursor.1,
                };
                self.pointer(PointerEvent::Down(at, Pointer::Mouse));
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                let at = Point {
                    x: self.cursor.0,
                    y: self.cursor.1,
                };
                if self.release(at) {
                    self.click();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy, lines) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x, y, true),
                    MouseScrollDelta::PixelDelta(p) => (p.x as f32, p.y as f32, false),
                };
                self.pointer(PointerEvent::Wheel { dx, dy, lines });
            }
            WindowEvent::Touch(t) => {
                let at = Point {
                    x: t.location.x as f32,
                    y: t.location.y as f32,
                };
                self.cursor = (at.x, at.y);
                match t.phase {
                    TouchPhase::Started => {
                        self.pointer(PointerEvent::Move(at));
                        self.pointer(PointerEvent::Down(at, Pointer::Touch));
                    }
                    TouchPhase::Moved => {
                        self.pointer(PointerEvent::Move(at));
                    }
                    TouchPhase::Ended => {
                        if self.release(at) {
                            self.click();
                        }
                    }
                    TouchPhase::Cancelled => {
                        self.pointer(PointerEvent::Cancel);
                    }
                }
            }
            WindowEvent::RedrawRequested => self.frame(el),
            _ => {}
        }
    }
}

impl Ui {
    fn frame(&mut self, el: &ActiveEventLoop) {
        let dt = self.last.elapsed().as_secs_f32();
        self.last = Instant::now();
        let r = self.app.tick(now_ms());
        self.act(r);
        self.record_measurements();
        self.poll_refresh();
        if self.last_save.elapsed() >= Duration::from_secs(1) {
            self.last_save = Instant::now();
            if !self.app.paused {
                let r = self.app.save_position();
                self.act(r);
            }
        }
        self.screen.step(dt);
        self.run_script(el);
        let Some(mut l) = self.live.take() else {
            return;
        };
        let (w, h) = (l.config.width as f32, l.config.height as f32);
        #[cfg(target_os = "android")]
        {
            let [a, b, c, d] = crate::android::insets_px(w, h);
            self.screen.set_insets_px(a, b, c, d);
        }
        self.upload_picture(&mut l.renderer);
        let model = self.model(&mut l.renderer);
        let (mut p, hits) = self.screen.paint(&mut l.renderer, &self.skin, &model, w, h);
        self.hits = hits;
        let height = self
            .hits
            .picture_area
            .and_then(|r| tunebench_core::mode::video_area_height((r.w, r.h)));
        if self.area_height != height {
            self.area_height = height;
            self.app.player.set_area_height(height);
        }
        self.visible = self.hits.rows.iter().map(|(_, i)| *i).min().unwrap_or(0)
            ..self
                .hits
                .rows
                .iter()
                .map(|(_, i)| *i + 1)
                .max()
                .unwrap_or(0);
        if let Some(v) = self.settings.as_mut() {
            #[cfg(target_os = "android")]
            v.set_insets_px(crate::android::insets_px(w, h));
            let closed = v.frame(&mut l.renderer, w, h, dt);
            p = Painter::new(w, h);
            tunebench_ui::screen::backdrop(
                &mut p,
                &self.skin,
                model.now.as_ref().map(|n| &n.row),
                Rect::new(0.0, 0.0, w, h),
            );
            v.paint(&mut p);
            self.screen
                .paint_toasts(&mut p, &mut l.renderer, &self.skin, w, h);
            if closed == Closed::Leave {
                self.settings = None;
                self.app.view = View::Playing;
            }
        }
        self.settings_requests();
        if let Some(path) = self.shot_to.take() {
            match l.renderer.render(&p).and_then(|_| l.renderer.read_rgba()) {
                Ok((pw, ph, rgba)) => match write_png(&path, pw, ph, &rgba) {
                    Ok(()) => {
                        log::info!("shot {}", path.display());
                        println!("shot {}", path.display())
                    }
                    Err(e) => log::warn!("shot {}: {e}", path.display()),
                },
                Err(e) => log::warn!("shot failed: {e}"),
            }
        }
        let key = l.renderer.frame_key(&p);
        let unchanged = key.is_some() && key == self.last_frame_key;
        self.last_frame_key = key;
        if !unchanged {
            let drawn = Instant::now();
            if let wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) = l.surface.get_current_texture()
            {
                let view = f.texture.create_view(&Default::default());
                if let Err(e) = l.renderer.render_to(&p, Some((&view, l.config.format))) {
                    log::warn!("render: {e}");
                }
                l.renderer.gpu.queue.present(f);
            }
            self.paced_interval = drawn.elapsed();
        } else {
            std::thread::sleep(self.paced_interval);
        }
        l.window.request_redraw();
        self.live = Some(l);
    }
}

pub fn run(script: Vec<Step>) -> Result<(), String> {
    let el = EventLoop::new().map_err(|e| {
        format!(
            "no display to open a window on: {}",
            logging::error_chain(&e)
        )
    })?;
    el.set_control_flow(ControlFlow::Poll);
    run_on(el, script)
}

pub fn run_on(el: EventLoop<()>, script: Vec<Step>) -> Result<(), String> {
    let mut ui = Ui::new(script)?;
    el.run_app(&mut ui).map_err(|e| logging::error_chain(&e))?;
    match ui.start_error.take() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::Player;

    fn counted_refresher(runs: &std::sync::Arc<std::sync::atomic::AtomicUsize>) -> Refresher {
        let runs = runs.clone();
        Box::new(move |_| {
            runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let (tx, rx) = channel();
            let _ = tx.send(Ok(net::RefreshRun {
                channels: 1,
                new: 0,
                failed: 0,
                feed: None,
            }));
            rx
        })
    }

    #[test]
    fn stills_with_a_decoded_video_frame() {
        let Ok(out) = std::env::var("TB_STILLS") else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("clip.mp4");
        let made = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1280x720:rate=30:duration=3",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=3",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
            ])
            .arg(&clip)
            .status()
            .unwrap();
        assert!(made.success());
        Player::set_null_output(true);
        let mut player =
            Player::open_video(clip.to_str().unwrap(), Duration::ZERO, 100, Some(450)).unwrap();
        let started = Instant::now();
        let mut picture = None;
        while picture.is_none() && started.elapsed() < Duration::from_secs(30) {
            player.poll();
            picture = player.take_picture();
            std::thread::sleep(Duration::from_millis(10));
        }
        let picture = picture.expect("a decoded frame from the generated clip");
        assert_eq!((picture.width, picture.height), (1280, 720));
        let mut u = ui(dir.path());
        u.app
            .store
            .import_channels(
                &[tunebench_core::import::ImportedChannel {
                    id: "UCaaaaaaaaaaaaaaaaaaaaaa".into(),
                    title: "Made Up Beats".into(),
                    handle: None,
                }],
                0,
            )
            .unwrap();
        let entry = tunebench_core::feed::FeedEntry {
            video_id: "vid00000001".into(),
            channel_id: "UCaaaaaaaaaaaaaaaaaaaaaa".into(),
            title: "Generated test pattern".into(),
            author: "Made Up Beats".into(),
            published_ms: 1000,
            thumbnail: None,
            views: None,
        };
        let feed = tunebench_core::feed::Feed {
            channel_id: Some("UCaaaaaaaaaaaaaaaaaaaaaa".into()),
            title: None,
            max_age: None,
            entries: vec![entry],
        };
        u.app
            .store
            .apply_feed("UCaaaaaaaaaaaaaaaaaaaaaa", &feed, 0)
            .unwrap();
        u.app.reload().unwrap();
        for theme in ["cinema", "compact"] {
            tunebench_core::config::set(&u.app.store, Key::Theme, theme).unwrap();
            u.apply_theme();
            for (w, h) in [(1280u32, 800u32), (390, 844)] {
                let gpu = std::sync::Arc::new(glass_bench::Gpu::headless().unwrap());
                let mut r = Renderer::new(gpu).unwrap();
                let tex = r.create_texture(picture.width, picture.height, &picture.rgba);
                u.picture = Some(ShownPicture {
                    tex,
                    size: (picture.width, picture.height),
                });
                let model = u.model(&mut r);
                let (p, hits) = u.screen.paint(&mut r, &u.skin, &model, w as f32, h as f32);
                assert!(hits.picture_area.is_some());
                r.render(&p).unwrap();
                let (pw, ph, rgba) = r.read_rgba().unwrap();
                write_png(
                    &std::path::Path::new(&out).join(format!("video_{theme}_{w}x{h}.png")),
                    pw,
                    ph,
                    &rgba,
                )
                .unwrap();
            }
        }
    }

    fn ui(dir: &std::path::Path) -> Ui {
        let store = Store::open(&dir.join("tunebench.db")).unwrap();
        let playback = LuminaPlayback::new(timings(&store).unwrap());
        let app = App::new(store, playback, 80).unwrap();
        let skin = Skin::new(
            look_for(&tunebench_core::config::get(&app.store, Key::Theme).unwrap()).theme,
        );
        let screen = Screen::new(&skin);
        let thumbs_dir = dir.join("thumbs");
        Ui {
            screen,
            app,
            skin,
            live: None,
            hits: Hits::default(),
            visible: 0..0,
            cursor: (0.0, 0.0),
            thumbs: Thumbs {
                cache: HashMap::new(),
                fetching: HashMap::new(),
                dir: thumbs_dir,
            },
            last: Instant::now(),
            last_save: Instant::now(),
            last_frame_key: None,
            paced_interval: Duration::ZERO,
            refresh: None,
            next_refresh: Some(Instant::now()),
            next_refresh_waited: None,
            refresher: Box::new(|_| unreachable!("a test never refreshes for real")),
            script: Vec::new(),
            shot_to: None,
            wait_until: None,
            error: None,
            settings: None,
            cutoff_days: 0,
            outputs: Vec::new(),
            start_error: None,
            area_height: None,
            picture: None,
        }
    }

    const SUBS: &str = r#"[{"id":"UCaaaaaaaaaaaaaaaaaaaaaa","title":"Made Up Beats"}]"#;

    fn import_them(ui: &mut Ui) {
        ui.handle(Request::Import).unwrap();
    }

    #[test]
    fn choosing_a_theme_in_settings_reskins_the_screen_and_survives_a_restart() {
        let d = tempfile::tempdir().unwrap();
        let mut ui = ui(d.path());
        std::fs::write(d.path().join("subscriptions.json"), SUBS).unwrap();
        import_them(&mut ui);
        ui.open_settings();
        ui.settings
            .as_mut()
            .unwrap()
            .open(tunebench_ui::settings::APPEARANCE);
        let mut r = Renderer::new(Arc::new(Gpu::headless().unwrap())).unwrap();
        for _ in 0..4 {
            ui.settings
                .as_mut()
                .unwrap()
                .frame(&mut r, 1280.0, 800.0, 1.0 / 60.0);
        }
        let row = glass_bench::widgets::Id::new("settings-row")
            .child(tunebench_ui::settings::APPEARANCE)
            .child(tunebench_ui::settings::THEME);
        let rect = ui.settings.as_ref().unwrap().rect_of(row);
        assert!(rect.w > 0.0, "the theme row is on screen, got {rect:?}");
        assert_eq!(ui.screen.skin().theme.name, "cinema");
        let (cx, cy) = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
        let option = {
            ui.settings
                .as_mut()
                .unwrap()
                .push(Event::PointerMoved(Point { x: cx, y: cy }));
            ui.settings.as_mut().unwrap().push(Event::PointerButton {
                button: Button::Left,
                down: true,
            });
            ui.settings.as_mut().unwrap().push(Event::PointerButton {
                button: Button::Left,
                down: false,
            });
            for _ in 0..4 {
                ui.settings
                    .as_mut()
                    .unwrap()
                    .frame(&mut r, 1280.0, 800.0, 1.0 / 60.0);
            }
            let o = ui
                .settings
                .as_ref()
                .unwrap()
                .rect_of(glass_bench::widgets::settings::option_id(2));
            assert!(
                o.w > 0.0,
                "the neon option is on screen after the row tap, page {:?}",
                ui.settings.as_ref().unwrap().on_page()
            );
            o
        };
        let (ox, oy) = (option.x + option.w * 0.5, option.y + option.h * 0.5);
        ui.settings
            .as_mut()
            .unwrap()
            .push(Event::PointerMoved(Point { x: ox, y: oy }));
        ui.settings.as_mut().unwrap().push(Event::PointerButton {
            button: Button::Left,
            down: true,
        });
        ui.settings.as_mut().unwrap().push(Event::PointerButton {
            button: Button::Left,
            down: false,
        });
        for _ in 0..4 {
            ui.settings
                .as_mut()
                .unwrap()
                .frame(&mut r, 1280.0, 800.0, 1.0 / 60.0);
        }
        ui.settings_requests();
        let reqs = ui.settings.as_mut().unwrap().take_requests();
        println!("picker requests={reqs:?} skin={}", ui.skin.theme.name);
        let chosen = ui.skin.theme.name == "neon";
        assert!(chosen, "tapping the row then the neon option applies it");
        assert_eq!(
            ui.screen.skin().theme.name,
            "neon",
            "the screen carries the theme it draws with"
        );
        for _ in 0..4 {
            ui.settings
                .as_mut()
                .unwrap()
                .frame(&mut r, 1280.0, 800.0, 1.0 / 60.0);
        }
        assert_eq!(
            ui.skin.theme.name, "neon",
            "the pick is kept while settings stay open"
        );
        assert_eq!(
            tunebench_core::config::get(&ui.app.store, Key::Theme).unwrap(),
            "neon"
        );
        let restarted = {
            #[allow(unused_unsafe)]
            let dir = std::env::var_os(tunebench_core::paths::CONFIG_DIR_VAR);
            #[allow(unsafe_code)]
            unsafe {
                std::env::set_var(tunebench_core::paths::CONFIG_DIR_VAR, d.path());
            }
            let u = Ui::new(vec![]).unwrap();
            #[allow(unsafe_code)]
            unsafe {
                match dir {
                    Some(v) => std::env::set_var(tunebench_core::paths::CONFIG_DIR_VAR, v),
                    None => std::env::remove_var(tunebench_core::paths::CONFIG_DIR_VAR),
                }
            }
            u
        };
        assert_eq!(restarted.skin.theme.name, "neon");
    }

    #[test]
    fn an_empty_store_never_starts_a_refresh_over_a_thousand_frames() {
        let d = tempfile::tempdir().unwrap();
        let mut ui = ui(d.path());
        let runs = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        ui.refresher = counted_refresher(&runs);
        for _ in 0..1000 {
            ui.poll_refresh();
        }
        assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(ui.refresh.is_none());
        assert_eq!(ui.error.as_deref(), Some(NO_CHANNELS_HINT));
    }

    #[test]
    fn importing_channels_starts_exactly_one_refresh() {
        let d = tempfile::tempdir().unwrap();
        let mut ui = ui(d.path());
        let runs = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        ui.refresher = counted_refresher(&runs);
        std::fs::write(d.path().join("subscriptions.json"), SUBS).unwrap();
        import_them(&mut ui);
        for _ in 0..200 {
            ui.poll_refresh();
        }
        assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(ui.next_refresh.is_some());
    }

    #[test]
    fn switching_every_channel_off_stops_the_refresh_loop() {
        let d = tempfile::tempdir().unwrap();
        let mut ui = ui(d.path());
        std::fs::write(d.path().join("subscriptions.json"), SUBS).unwrap();
        import_them(&mut ui);
        ui.handle(Request::SetChannel {
            id: "UCaaaaaaaaaaaaaaaaaaaaaa".into(),
            on: false,
        })
        .unwrap();
        let runs = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        ui.refresher = counted_refresher(&runs);
        for _ in 0..200 {
            ui.poll_refresh();
        }
        assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert_eq!(ui.error.as_deref(), Some(NO_CHANNELS_HINT));
    }

    #[test]
    fn a_store_with_no_upload_rate_waits_the_configured_interval_and_not_the_last_run() {
        let d = tempfile::tempdir().unwrap();
        let mut ui = ui(d.path());
        ui.app.store.record_refresh(now_ms(), 2, 0).unwrap();
        ui.app
            .store
            .set_setting("refresh_interval_minutes", "30")
            .unwrap();
        let started = Instant::now();
        ui.schedule(None);
        let waited = ui.next_refresh.unwrap().saturating_duration_since(started);
        assert!(
            waited >= Duration::from_secs(30 * 60),
            "{waited:?} is far too short for a 2 ms last run"
        );
    }

    #[test]
    fn the_wait_is_logged_only_when_it_changes() {
        let d = tempfile::tempdir().unwrap();
        let mut ui = ui(d.path());
        let first = ui.next_refresh_waited;
        ui.schedule(None);
        let after_first = ui.next_refresh_waited;
        ui.schedule(None);
        assert_eq!(ui.next_refresh_waited, after_first);
        assert_ne!(first, after_first);
    }

    #[test]
    fn a_script_reads_keys_waits_shots_and_quit() {
        let s =
            parse_script("key:space, wait:500, key:l, type:mon, shot:/tmp/a.png, quit").unwrap();
        assert_eq!(
            s,
            vec![
                Step::Key(KeyName::Space),
                Step::Wait(Duration::from_millis(500)),
                Step::Key(KeyName::Char('l')),
                Step::Type("mon".into()),
                Step::Shot(PathBuf::from("/tmp/a.png")),
                Step::Quit,
            ]
        );
        assert!(parse_script("key:hyper").is_err());
        assert!(parse_script("wait:soon").is_err());
        assert!(parse_script("dance").is_err());
    }
}
