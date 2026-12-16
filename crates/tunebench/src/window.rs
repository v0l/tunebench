use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use glass_bench::core::input::{Button, Event, KeyName, Point};
use glass_bench::render::image_out::write_png;
use glass_bench::winit_keys::key_name_physical;
use glass_bench::{Gpu, Painter, Rect, Renderer, Skin, Theme};
use lumina_video_core::audio_output::OutputDevice;
use tunebench_core::net;
use tunebench_core::store::Store;
use tunebench_core::timing::Kind;
use tunebench_core::{import, now_ms};
use tunebench_ui::app::{Action, App, Playback, View};
use tunebench_ui::screen::{Hit, Hits, Model, Now, Row, Screen};
use tunebench_ui::settings::{DAY_MS, Facts, Request, cutoff_ms, facts_from};
use tunebench_ui::settings_view::{Closed, SettingsView};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use crate::checks::fmt_dur;
use crate::logging;
use crate::playback::{LuminaPlayback, Measured, Timings};
use tunebench_core::config::Key;

pub const IMPORT_FILES: [&str; 3] = ["subscriptions.json", "subscriptions.csv", "subscriptions.opml"];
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
    last: Instant,
    last_save: Instant,
    refresh: Option<Receiver<Result<usize, String>>>,
    next_refresh: Instant,
    script: Vec<Step>,
    shot_to: Option<PathBuf>,
    wait_until: Option<Instant>,
    error: Option<String>,
    settings: Option<SettingsView>,
    cutoff_days: u32,
    outputs: Vec<OutputDevice>,
    start_error: Option<String>,
}

fn timings(store: &Store) -> Result<Timings, String> {
    Ok(Timings {
        resolve: store.deadline(Kind::Resolve)?,
        first_sound: store.deadline(Kind::FirstSound)?,
    })
}

impl Ui {
    pub fn new(script: Vec<Step>) -> Result<Ui, String> {
        let store = Store::open_default()?;
        let volume = store
            .setting(Key::Volume.name())?
            .and_then(|v| v.parse().ok())
            .unwrap_or(100);
        let thumbs_dir = store
            .path()
            .parent()
            .map(|p| p.join("thumbs"))
            .ok_or("store has no folder")?;
        let playback = LuminaPlayback::new(timings(&store)?);
        if let Some(id) = store.setting(Key::AudioOutput.name())?.filter(|s| !s.is_empty()) {
            lumina_video_core::audio_output::set_preferred_output(Some(id));
        }
        let export_to = store
            .path()
            .parent()
            .map(|p| p.join(EXPORT_FILE))
            .ok_or("store has no folder")?;
        let mut app = App::new(store, playback, volume)?;
        app.export_to = export_to;
        let skin = Skin::new(Theme::cinema());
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
            refresh: None,
            next_refresh: Instant::now(),
            script,
            shot_to: None,
            wait_until: None,
            error: None,
            settings: None,
            cutoff_days: 0,
            outputs: Vec::new(),
            start_error: None,
        })
    }

    fn default_cutoff_days(&self) -> u32 {
        net::next_refresh(&self.app.store)
            .ok()
            .and_then(|p| p.shortest_window)
            .map(|w| (w.as_millis() as i64 / DAY_MS) as u32)
            .unwrap_or(0)
    }

    fn subscriptions_file(&self) -> PathBuf {
        if let Some(p) = self.app.store.setting(Key::ImportPath.name()).ok().flatten() {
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
        let query = self.settings.as_ref().map(|s| s.query.clone()).unwrap_or_default();
        let mut f = facts_from(&self.app.store, &query, self.cutoff_days, now_ms())?;
        if let Some((started, _)) = self.app.store.last_refresh()? {
            f.last_refresh = format!("{} ago", fmt_dur(Some(ms_dur(now_ms() - started))));
        }
        f.next_refresh = if self.refresh.is_some() {
            "running now".into()
        } else {
            format!(
                "in {}",
                fmt_dur(Some(self.next_refresh.saturating_duration_since(Instant::now())))
            )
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
        self.outputs = lumina_video_core::audio_output::output_devices();
        if self.cutoff_days == 0 {
            self.cutoff_days = self.default_cutoff_days();
        }
        let (w, h) = self.size();
        match self.facts() {
            Ok(f) => self.settings = Some(SettingsView::new(f, w, h)),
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
        let Some(view) = self.settings.as_mut() else { return };
        let requests = view.take_requests();
        if requests.is_empty() {
            return;
        }
        for r in requests {
            let out = self.handle(r);
            self.act(out);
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
                self.next_refresh = Instant::now();
            }
            Request::Refresh => {
                if self.refresh.is_none() {
                    self.start_refresh();
                    self.screen.say("Refreshing");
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
                lumina_video_core::audio_output::set_preferred_output(id.clone());
                self.app.store.set_setting(Key::AudioOutput.name(), id.as_deref().unwrap_or(""))?;
                self.screen.say(&format!(
                    "Audio output: {}, from the next track",
                    chosen.map(|o| o.name).unwrap_or_else(|| "System default".into())
                ));
            }
        }
        Ok(())
    }

    fn start_refresh(&mut self) {
        let path = self.app.store.path().to_path_buf();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let out = Store::open(&path).and_then(|s| net::refresh_enabled(&s)).map(|r| {
                r.iter()
                    .filter_map(|c| c.result.as_ref().ok())
                    .map(|(new, _)| new)
                    .sum()
            });
            let _ = tx.send(out);
        });
        self.refresh = Some(rx);
    }

    fn poll_refresh(&mut self) {
        let Some(rx) = self.refresh.as_ref() else {
            if Instant::now() >= self.next_refresh {
                self.start_refresh();
            }
            return;
        };
        let Ok(result) = rx.try_recv() else { return };
        self.refresh = None;
        match result {
            Ok(new) => {
                if new > 0 {
                    self.screen.say(&format!("{new} new uploads"));
                }
                let _ = self.app.reload();
            }
            Err(e) => self.screen.say(&format!("Refresh failed: {e}")),
        }
        let plan = net::next_refresh(&self.app.store).ok();
        let wait = plan.and_then(|p| p.interval).or_else(|| {
            self.app
                .store
                .last_refresh()
                .ok()
                .flatten()
                .map(|(_, took)| Duration::from_millis(took.max(0) as u64))
        });
        self.next_refresh = Instant::now() + wait.unwrap_or_default();
        log::info!("next refresh in {}", fmt_dur(wait));
    }

    fn act(&mut self, result: Result<(), String>) {
        if let Err(e) = result {
            self.screen.say(&e);
            log::warn!("{e}");
        }
        for t in self.app.toasts.drain(..) {
            self.screen.say(&t);
        }
    }

    fn key(&mut self, k: KeyName, repeat: bool) {
        if let Some(v) = self.settings.as_mut() {
            v.key(k, repeat);
            return;
        }
        let r = self.app.key(k, repeat, now_ms()).map(|_| ());
        self.act(r);
        self.sync_settings();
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
                self.thumbs.get(r, &n.track.video_id, n.track.thumbnail.as_deref()),
            ),
            position_ms: if a.paused && a.player.position_ms() == 0 {
                n.position_ms
            } else {
                a.player.position_ms()
            },
            duration_ms: n.track.duration_ms,
            from_liked: n.context == tunebench_core::store::Context::Liked,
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
                Measured::FirstSound(t, ok) => (Kind::FirstSound, t, ok),
            };
            if let Err(e) = self.app.store.record_timing(kind, now_ms(), took, ok) {
                log::warn!("{e}");
            }
            if kind == Kind::FirstSound {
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
        let v = self.app.store.set_setting(Key::Volume.name(), &self.app.volume.to_string());
        if let Err(e) = r.and(v) {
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
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.live.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("tunebench");
        let window = match el.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.fail_start(el, format!("cannot open a window: {}", logging::error_chain(&e)));
                return;
            }
        };
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = match instance.create_surface(window.clone()) {
            Ok(s) => s,
            Err(e) => {
                self.fail_start(el, format!("cannot make a drawing surface: {}", logging::error_chain(&e)));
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
        surface.configure(&gpu.device, &config);
        log::info!(
            "window {}x{} px, surface {:?}, scale {:.2}",
            config.width,
            config.height,
            config.format,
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
                let k = key_name_physical(&event.logical_key, &event.physical_key);
                let typed = event
                    .text
                    .as_deref()
                    .filter(|t| t.chars().all(|c| !c.is_control()))
                    .map(str::to_string);
                match (self.settings.as_ref().is_some_and(SettingsView::typing), typed) {
                    (true, Some(t)) => self.text(&t),
                    _ => self.key(k, event.repeat),
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = (position.x as f32, position.y as f32);
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => self.click(),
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
        let Some(mut l) = self.live.take() else { return };
        let (w, h) = (l.config.width as f32, l.config.height as f32);
        let model = self.model(&mut l.renderer);
        let (mut p, hits) = self.screen.paint(&mut l.renderer, &self.skin, &model, w, h);
        self.hits = hits;
        self.visible = self.hits.rows.iter().map(|(_, i)| *i).min().unwrap_or(0)
            ..self.hits.rows.iter().map(|(_, i)| *i + 1).max().unwrap_or(0);
        if let Some(v) = self.settings.as_mut() {
            let closed = v.frame(&mut l.renderer, w, h, dt);
            p = Painter::new(w, h);
            tunebench_ui::screen::backdrop(
                &mut p,
                &self.skin,
                model.now.as_ref().map(|n| &n.row),
                Rect::new(0.0, 0.0, w, h),
            );
            v.paint(&mut p);
            self.screen.paint_toasts(&mut p, &mut l.renderer, &self.skin, w, h);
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
        if let wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) =
            l.surface.get_current_texture()
        {
            let view = f.texture.create_view(&Default::default());
            if let Err(e) = l.renderer.render_to(&p, Some((&view, l.config.format))) {
                log::warn!("render: {e}");
            }
            l.renderer.gpu.queue.present(f);
        }
        l.window.request_redraw();
        self.live = Some(l);
    }
}

pub fn run(script: Vec<Step>) -> Result<(), String> {
    let mut ui = Ui::new(script)?;
    let el = EventLoop::new().map_err(|e| format!("no display to open a window on: {}", logging::error_chain(&e)))?;
    el.set_control_flow(ControlFlow::Poll);
    el.run_app(&mut ui).map_err(|e| logging::error_chain(&e))?;
    match ui.start_error.take() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_reads_keys_waits_shots_and_quit() {
        let s = parse_script("key:space, wait:500, key:l, type:mon, shot:/tmp/a.png, quit").unwrap();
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
