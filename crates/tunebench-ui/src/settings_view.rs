use glass_bench::core::input::{Event, KeyName, Mods};
use glass_bench::core::nav::NavStack;
use glass_bench::core::settings::{Layout, Value, layout_for_size};
use glass_bench::render::Renderer;
use glass_bench::widgets::settings::Page;
use glass_bench::widgets::{
    Align, BackKind, Id, Look, Query, Responses, SettingsChange, SettingsScreen, Space, Tree, Ui,
};
use glass_bench::{Painter, Rect};

use crate::screen::scale_for;
use crate::settings::{Facts, Request, SEARCH, model, request};

pub fn search_id() -> Id {
    Id::new("channel-search")
}

pub fn back_id() -> Id {
    Id::new("settings-back")
}

pub const ROOT: u32 = 0;
pub const PAGE: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    Stay,
    Leave,
}

pub struct SettingsView {
    pub ui: Ui,
    pub nav: NavStack<u32>,
    pub screen: SettingsScreen,
    pub query: String,
    requests: Vec<Request>,
    queue: Vec<Event>,
    facts: Facts,
    focused_once: bool,
    insets_px: [f32; 4],
}

impl SettingsView {
    pub fn new(facts: Facts, w: f32, h: f32) -> SettingsView {
        SettingsView::with_look(facts, w, h, Look::cinema())
    }

    pub fn with_look(facts: Facts, w: f32, h: f32, look: Look) -> SettingsView {
        let mut nav = NavStack::new(ROOT);
        nav.push(PAGE);
        SettingsView {
            ui: Ui::new(look, scale_for(w, h)),
            nav,
            screen: SettingsScreen::new(model(&facts)),
            query: facts.query.clone(),
            requests: Vec::new(),
            queue: Vec::new(),
            facts,
            focused_once: false,
            insets_px: [0.0; 4],
        }
    }

    pub fn open(&mut self, path: &str) {
        self.screen.open(path);
    }

    pub fn refresh(&mut self, facts: Facts) {
        let page = self.screen.page.clone();
        let picker = self.screen.picker.clone();
        self.screen.model = model(&facts);
        self.screen.page = page;
        self.screen.picker = picker;
        self.facts = facts;
    }

    pub fn facts(&self) -> &Facts {
        &self.facts
    }

    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    pub fn push(&mut self, e: Event) {
        self.queue.push(e);
    }

    pub fn key(&mut self, key: KeyName, repeat: bool) {
        for down in [true, false] {
            self.queue.push(Event::Key {
                key,
                down,
                mods: Mods::default(),
                repeat,
            });
        }
    }

    pub fn typing(&self) -> bool {
        self.ui.focus() == Some(search_id())
    }

    pub fn set_look(&mut self, look: Look) {
        self.ui.look = look;
        self.ui.reduced = look.theme.reduced_motion;
    }

    fn leave_or_stay(&mut self) -> Closed {
        if self.screen.back() {
            Closed::Stay
        } else {
            Closed::Leave
        }
    }

    pub fn set_insets_px(&mut self, insets: [f32; 4]) {
        self.insets_px = insets;
    }

    pub fn frame(&mut self, r: &mut Renderer, w: f32, h: f32, dt: f32) -> Closed {
        self.ui.scale = scale_for(w, h);
        self.ui.safe = self.insets_px.map(|v| v / self.ui.scale.factor);
        let wide =
            layout_for_size(self.ui.scale.width_dp, self.ui.scale.height_dp) == Layout::Columns;
        self.screen.set_columns(wide);
        let events = std::mem::take(&mut self.queue);
        let screen = &mut self.screen;
        let mut typed = String::new();
        let mut back_pressed = false;
        let mut build = |t: &mut Tree, resp: &Responses, q: &Query| {
            screen.apply(resp);
            back_pressed |= resp.acted(back_id());
            typed = q.field_text(search_id()).to_string();
            t.col().align(Align::Stretch).gap(Space::Sm);
            t.row().pad_xy(Space::Md, Space::Sm).align(Align::Center);
            t.button(back_id(), "Back");
            t.end();
            let rows = screen.row_count();
            let win = q.window(screen.list_id(), rows, screen.pitch());
            screen.build_with(t, win, &mut |t, row, _| {
                if row.id == SEARCH {
                    t.field(search_id(), "Search channels").flex(1.0);
                }
            });
            t.end();
        };
        let info = self.ui.frame(&mut self.nav, &events, dt, r, &mut build);
        if !self.focused_once {
            self.focused_once = true;
            if self.screen.columns || self.screen.page == Page::Categories {
                self.ui
                    .set_focus(glass_bench::widgets::settings::category_id(
                        self.screen.active_category(),
                    ));
            }
        }
        if typed != self.query {
            self.query = typed;
            let mut f = self.facts.clone();
            f.query = self.query.clone();
            self.refresh(f);
        }
        for e in std::mem::take(&mut self.screen.events) {
            let (path, value) = match e {
                SettingsChange::Changed { path, value } => (path, Some(value)),
                SettingsChange::Run(path) => (path, None),
                SettingsChange::Opened(_) | SettingsChange::EditText(_) => continue,
            };
            if let Some(req) = request(&path, value.as_ref()) {
                self.requests.push(req);
            }
        }
        let backed = matches!(info.back, Some(BackKind::Popped) | Some(BackKind::Exit));
        if backed {
            self.nav.push(PAGE);
        }
        if backed || back_pressed {
            return self.leave_or_stay();
        }
        Closed::Stay
    }

    pub fn paint(&mut self, p: &mut Painter) {
        self.ui.paint(p);
    }

    pub fn rect_of(&self, id: Id) -> Rect {
        let r = self.ui.responses.get(id).rect;
        let k = self.ui.scale.factor;
        Rect::new(r.x * k, r.y * k, r.w * k, r.h * k)
    }

    pub fn set_value(&mut self, path: &str, v: Value) {
        self.screen.model.set(path, v);
    }

    pub fn theme_changed(&mut self) -> Option<String> {
        let on_page =
            matches!(&self.screen.page, Page::Path(p) if p == crate::settings::APPEARANCE);
        if !on_page {
            return None;
        }
        let picked = match &self.screen.model.row(crate::settings::THEME)?.kind {
            glass_bench::core::settings::RowKind::Picker { selected, .. } => *selected,
            _ => return None,
        };
        let name = crate::theme::PRESETS.get(picked)?.to_string();
        if name == self.facts.theme {
            return None;
        }
        self.facts.theme = name.clone();
        Some(name)
    }

    pub fn on_page(&self) -> Option<&str> {
        match &self.screen.page {
            Page::Path(p) => Some(p),
            Page::Categories => None,
        }
    }
}
