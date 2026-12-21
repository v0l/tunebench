use glass_bench::core::gestures::{Gesture, Gestures, PointerEvent};
use glass_bench::core::input::{Command, Point};
use glass_bench::core::scale::{COMPACT_WIDTH_DP, MIN_TOUCH_DP};
use glass_bench::core::scroll::{Axis, FocusVia};
use glass_bench::render::Renderer;
use glass_bench::ui::ScrollController;
use glass_bench::ui::{
    ChipState, ColumnWidth, CoverLayer, Glow, Glyph, Hint, Icon, ListMetrics, ListView, SeekSpec,
    Segment, SegmentedConfig, SegmentedState, SliderLayout, SliderSpec, SliderState, TextMeasure,
    ThemedText, ToastConfig, ToastStack, chip, chip_ink, chip_label, cover_image, cover_layers,
    dimmed_backdrop, fade_to_ink, glass, glowing_backdrop, glyph, hint_bar, hint_bar_layout, icon,
    layout_segments, layout_toasts_broken, list_view, measure_segments, measure_toasts, message_in,
    seek_bar, seek_times, segmented_control, slider, slider_layout, themed_text, toast_stack,
};
use glass_bench::{Color, Painter, Rect, Scale, Skin, TextAlign, TextStyle, TextureId};

use crate::app::{Action, View};

pub const PHONE_CANVAS_DP: f32 = 600.0;
pub const DESIGN_H_DP: f32 = 1080.0;
pub const DESIGN_MIN_W_DP: f32 = 1500.0;

#[derive(Clone, Debug)]
pub struct Row {
    pub title: String,
    pub channel: String,
    pub published_ms: i64,
    pub thumb: Option<(TextureId, (u32, u32))>,
    pub liked: bool,
    pub unavailable: bool,
}

#[derive(Clone, Debug)]
pub struct Now {
    pub row: Row,
    pub position_ms: i64,
    pub duration_ms: Option<i64>,
    pub from_liked: bool,
    pub picture: Option<(TextureId, (u32, u32))>,
    pub video_on: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VolumeModel {
    pub value: u32,
    pub min: u32,
    pub max: u32,
    pub step: u32,
    pub muted: bool,
}

#[derive(Clone, Debug)]
pub struct Model {
    pub volume: VolumeModel,
    pub view: View,
    pub now: Option<Now>,
    pub rows: Vec<Row>,
    pub cursor: usize,
    pub unheard: usize,
    pub liked: usize,
    pub paused: bool,
    pub now_ms: i64,
    pub status: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Hits {
    pub buttons: Vec<(Rect, Action)>,
    pub rows: Vec<(Rect, usize)>,
    pub rows_built: usize,
    pub tabs: Vec<(Rect, View)>,
    pub picture_area: Option<Rect>,
}

impl Hits {
    pub fn at(&self, x: f32, y: f32) -> Option<Hit> {
        if let Some((_, a)) = self.buttons.iter().find(|(r, _)| r.contains(x, y)) {
            return Some(Hit::Action(*a));
        }
        if let Some((_, v)) = self.tabs.iter().find(|(r, _)| r.contains(x, y)) {
            return Some(Hit::Tab(*v));
        }
        self.rows
            .iter()
            .find(|(r, _)| r.contains(x, y))
            .map(|(_, i)| Hit::Row(*i))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Action(Action),
    Tab(View),
    Row(usize),
}

pub fn toast_config() -> ToastConfig {
    ToastConfig {
        max_lines: 3,
        ..ToastConfig::default()
    }
}

pub fn is_compact(w: f32, h: f32) -> bool {
    w < h || Scale::fit(w, h, DESIGN_H_DP, DESIGN_MIN_W_DP).width_dp < COMPACT_WIDTH_DP
}

pub fn scale_for(w: f32, h: f32) -> Scale {
    if is_compact(w, h) {
        Scale::fit(w, h, h * PHONE_CANVAS_DP / w.max(1.0), PHONE_CANVAS_DP)
    } else {
        Scale::fit(w, h, DESIGN_H_DP, DESIGN_MIN_W_DP)
    }
}

pub fn clock(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

pub fn waited(published_ms: i64, now_ms: i64) -> String {
    let (Some(published), Some(now)) = (
        chrono::DateTime::from_timestamp_millis(published_ms),
        chrono::DateTime::from_timestamp_millis(now_ms),
    ) else {
        return "this hour".into();
    };
    if now
        .checked_sub_months(chrono::Months::new(12))
        .is_some_and(|year_ago| published < year_ago)
    {
        return published.format("%-d %b %Y").to_string();
    }
    let h = (now_ms - published_ms).max(0) / 3_600_000;
    match h {
        0 => "this hour".into(),
        1..=47 => format!("{h} h ago"),
        _ => format!("{} days ago", h / 24),
    }
}

pub struct ListScroll {
    ctl: ScrollController,
    area: Rect,
    factor: f32,
    followed: Option<(View, usize)>,
}

impl ListScroll {
    fn new(s: &Skin) -> ListScroll {
        ListScroll {
            ctl: ScrollController::new(&s.theme, Axis::Vertical)
                .anchored(s.theme.spacing.scroll_anchor),
            area: Rect::new(0.0, 0.0, 0.0, 0.0),
            factor: 1.0,
            followed: None,
        }
    }

    fn sync(&mut self, view: View, cursor: usize, metrics: &ListMetrics, area: Rect) {
        self.area = area;
        let viewport = area.h;
        let trailing = self
            .ctl
            .scroller()
            .config()
            .target
            .trailing_for(metrics.row_h(), viewport);
        self.ctl.scroller_mut().set_insets(0.0, trailing);
        self.ctl.set_extent(metrics.content_height(), viewport);
        if self.followed != Some((view, cursor)) {
            self.followed = Some((view, cursor));
            self.ctl
                .follow_row(metrics.row_top(cursor), metrics.row_h(), FocusVia::Key);
        }
    }

    fn gesture(&mut self, g: Gesture) {
        let f = self.factor.max(f32::EPSILON);
        let g = match g {
            Gesture::Wheel { dx, dy, at } => Gesture::Wheel {
                dx: dx / f,
                dy: dy / f,
                at,
            },
            Gesture::Drag { dx, dy, at } => Gesture::Drag {
                dx: dx / f,
                dy: dy / f,
                at,
            },
            other => other,
        };
        let a = self.area;
        let area = Rect::new(a.x * f, a.y * f, a.w * f, a.h * f);
        self.ctl.gesture(&g, area);
    }
}

pub struct Screen {
    volume: SliderState,
    volume_layout: Option<SliderLayout>,
    volume_pending: Option<u32>,
    volume_focus: bool,
    volume_hover: bool,
    factor: f32,
    list: ListScroll,
    gestures: Gestures,
    toasts: ToastStack,
    tabs: SegmentedState,
    skin: Skin,
    hints_left: f32,
    insets_px: [f32; 4],
}

pub const HINTS_SHOWN_SECONDS: f32 = 4.0;
pub const HINTS_FADE_SECONDS: f32 = 0.6;

impl Screen {
    pub fn new(s: &Skin) -> Screen {
        Screen {
            volume: SliderState::new(&s.theme, SliderSpec::new(0.0, 1.0, 1.0), 0.0),
            volume_layout: None,
            volume_pending: None,
            volume_focus: false,
            volume_hover: false,
            factor: 1.0,
            list: ListScroll::new(s),
            gestures: Gestures::new(scale_for(1280.0, 800.0), 1280.0),
            toasts: ToastStack::new(&s.theme, toast_config()),
            tabs: SegmentedState::new(&s.theme, 3, 0),
            skin: *s,
            hints_left: HINTS_SHOWN_SECONDS,
            insets_px: [0.0; 4],
        }
    }

    pub fn set_insets_px(&mut self, left: f32, top: f32, right: f32, bottom: f32) {
        self.insets_px = [left, top, right, bottom];
    }

    pub fn poke_hints(&mut self) {
        self.hints_left = HINTS_SHOWN_SECONDS;
    }

    pub fn hints_alpha(&self) -> f32 {
        (self.hints_left / HINTS_FADE_SECONDS).clamp(0.0, 1.0)
    }

    pub fn say(&mut self, text: &str) {
        self.toasts.say(text.to_string());
    }

    pub fn step(&mut self, dt: f32) {
        self.volume.step(dt);
        self.toasts.step(dt);
        self.tabs.step(dt);
        self.list.ctl.step(dt);
        self.gestures.tick(dt);
        self.hints_left = (self.hints_left - dt).max(0.0);
    }

    pub fn settled(&self) -> bool {
        self.toasts.is_settled()
            && self.tabs.is_settled()
            && !self.list.ctl.is_moving()
            && self.hints_left <= 0.0
    }

    pub fn pointer(&mut self, ev: PointerEvent) -> Vec<Gesture> {
        let out = self.gestures.handle(ev);
        if let PointerEvent::Up(at) = ev {
            self.volume_apply(Command::Release { at: self.dp(at) });
        }
        for g in &out {
            if !self.volume_gesture(*g) {
                self.list.gesture(*g);
            }
        }
        out
    }

    pub fn volume_hit(&self) -> Option<Rect> {
        let f = self.factor;
        self.volume_layout
            .map(|l| Rect::new(l.hit.x * f, l.hit.y * f, l.hit.w * f, l.hit.h * f))
    }

    pub fn take_volume(&mut self) -> Option<u32> {
        self.volume_pending.take()
    }

    pub fn volume_focused(&self) -> bool {
        self.volume_focus
    }

    fn dp(&self, p: Point) -> Point {
        let f = self.factor.max(f32::EPSILON);
        Point {
            x: p.x / f,
            y: p.y / f,
        }
    }

    fn volume_apply(&mut self, cmd: Command) {
        let Some(l) = self.volume_layout else { return };
        if let Some(v) = self.volume.apply(&cmd, &l) {
            self.volume_pending = Some(v.round() as u32);
        }
    }

    fn volume_gesture(&mut self, g: Gesture) -> bool {
        let Some(l) = self.volume_layout else {
            return false;
        };
        match g {
            Gesture::Press(p) => {
                let at = self.dp(p);
                self.volume_focus = l.track_hit(at.x, at.y);
                if self.volume_focus {
                    self.volume_apply(Command::Press { at, clicks: 1 });
                }
                self.volume_focus
            }
            Gesture::Drag { at, .. } if self.volume.is_dragging() => {
                self.volume_apply(Command::Drag(self.dp(at)));
                true
            }
            Gesture::DragStart { .. } | Gesture::DragEnd { .. } => self.volume.is_dragging(),
            Gesture::Wheel { dx, dy, at } => {
                let f = self.factor.max(f32::EPSILON);
                let at = self.dp(at);
                let over = l.hit.contains(at.x, at.y);
                if over {
                    self.volume_apply(Command::Scroll {
                        at,
                        dx: dx / f,
                        dy: dy / f,
                        touch: false,
                    });
                }
                over
            }
            Gesture::Hover(p) => {
                let at = self.dp(p);
                self.volume_hover = l.hit.contains(at.x, at.y);
                false
            }
            _ => false,
        }
    }

    fn volume_row(
        &mut self,
        p: &mut Painter,
        s: &Skin,
        m: &Model,
        at: Rect,
        hits: &mut Hits,
    ) -> f32 {
        let (x, y, w) = (at.x, at.y, at.w);
        let v = m.volume;
        let spec = SliderSpec::new(v.min as f32, v.max as f32, v.step as f32);
        if self.volume.spec() != spec {
            self.volume = SliderState::new(&s.theme, spec, v.value as f32);
        }
        if !self.volume.is_dragging() {
            self.volume.set_value(v.value as f32);
        }
        let small = small_button(s);
        let mute = Rect::new(x, y, small, small);
        let gap = s.theme.spacing.pill_gap;
        let area = Rect::new(mute.right() + gap, y, (w - small - gap).max(small), small);
        let l = slider_layout(&s.theme.slider, area);
        self.volume_layout = Some(l);
        let state = if v.muted {
            ChipState::Open
        } else {
            ChipState::Rest
        };
        chip(p, s, mute, state, s.theme.accent);
        icon(
            p,
            mute,
            if v.muted { Icon::Muted } else { Icon::Volume },
            "",
            s.theme.type_scale.bold,
            chip_ink(s, state),
        );
        hits.buttons.push((mute, Action::ToggleMute));
        let shown = self.volume.is_dragging() || self.volume_hover || self.volume_focus;
        let label = match (shown, v.muted) {
            (false, _) => String::new(),
            (true, true) => "Muted".to_string(),
            (true, false) => format!("{}%", self.volume.value().round() as u32),
        };
        slider(
            p,
            s,
            &l,
            &self.volume,
            if self.volume_focus { 1.0 } else { 0.0 },
            &label,
        );
        mute.bottom().max(l.hit.bottom())
    }

    pub fn list_offset(&self) -> f32 {
        self.list.ctl.scroller().display_offset()
    }

    pub fn skin(&self) -> &Skin {
        &self.skin
    }

    pub fn paint(
        &mut self,
        r: &mut Renderer,
        s: &Skin,
        m: &Model,
        w: f32,
        h: f32,
    ) -> (Painter, Hits) {
        let sc = scale_for(w, h);
        self.gestures.set_scale(sc, w);
        self.list.factor = sc.factor;
        self.factor = sc.factor;
        self.volume_layout = None;
        let mut p = Painter::new(w, h);
        let mut hits = Hits::default();
        backdrop(
            &mut p,
            s,
            m.now.as_ref().map(|n| &n.row),
            Rect::new(0.0, 0.0, w, h),
        );
        p.push_scale_about(0.0, 0.0, sc.factor);
        let [il, it, ir, ib] = self.insets_px.map(|v| v / sc.factor);
        let full = Rect::new(
            il,
            it,
            (sc.width_dp - il - ir).max(0.0),
            (sc.height_dp - it - ib).max(0.0),
        );
        if is_compact(w, h) {
            self.phone(&mut p, r, s, m, full, &mut hits);
        } else {
            self.wide(&mut p, r, s, m, full, &mut hits);
        }
        p.pop_transform();
        self.paint_toasts(&mut p, r, s, w, h);
        let f = sc.factor;
        let px = |r: Rect| Rect::new(r.x * f, r.y * f, r.w * f, r.h * f);
        hits.buttons.iter_mut().for_each(|(r, _)| *r = px(*r));
        hits.rows.iter_mut().for_each(|(r, _)| *r = px(*r));
        hits.tabs.iter_mut().for_each(|(r, _)| *r = px(*r));
        hits.picture_area = hits.picture_area.map(px);
        (p, hits)
    }

    pub fn paint_toasts(&mut self, p: &mut Painter, r: &mut Renderer, s: &Skin, w: f32, h: f32) {
        let sc = scale_for(w, h);
        let full = Rect::new(0.0, 0.0, sc.width_dp, sc.height_dp);
        p.push_scale_about(0.0, 0.0, sc.factor);
        let cfg = toast_config();
        let toast_area = Rect::new(gap(s), gap(s) * 0.5, full.w - gap(s) * 2.0, full.h * 0.5);
        let views = self.toasts.views();
        let measured = measure_toasts(r, s, &views);
        let l = layout_toasts_broken(r, s, &cfg, &views, &measured, toast_area);
        toast_stack(p, s, &views, &l);
        p.pop_transform();
    }

    fn wide(
        &mut self,
        p: &mut Painter,
        r: &mut Renderer,
        s: &Skin,
        m: &Model,
        full: Rect,
        hits: &mut Hits,
    ) {
        let g = gap(s) * 1.5;
        let left_w = full.w * 0.42;
        let art_w = left_w - g * 2.0;
        let list_bottom = full.h - s.theme.spacing.tab_height - g * 0.5 - hint_reserve(s);
        match &m.now {
            Some(now) => {
                let art_r = Rect::new(g, g * 1.5, art_w, art_w * 9.0 / 16.0);
                art(p, s, &now.row, art_r, s.theme.radii.card);
                art_picture(p, s, now, art_r, s.theme.radii.card, hits);
                let y = now_text(
                    p,
                    s,
                    now,
                    g,
                    art_r.bottom() + g,
                    art_w,
                    s.theme.type_scale.title,
                );
                let y = seek(p, s, now, g, y + g, art_w) + g;
                let t = transport_rects(s, g, y, Some(art_w));
                transport(p, s, &t, m.paused, now.row.liked, now.video_on, hits);
                self.volume_row(p, s, m, Rect::new(g, t.play.bottom() + g, art_w, 0.0), hits);
            }
            None => empty(p, s, m, Rect::new(g, g, art_w, list_bottom - g)),
        }
        let panel = Rect::new(left_w, g, full.w - left_w - g, list_bottom - g);
        glass(p, s, panel, s.theme.radii.panel * 0.5, 0.45);
        let inner = Rect::new(
            panel.x + g * 0.6,
            panel.y + g * 0.6,
            panel.w - g * 1.2,
            panel.h - g * 1.2,
        );
        let y = list_header(p, r, s, m, inner.x, inner.y, inner.w, hits);
        list(
            p,
            s,
            m,
            &mut self.list,
            Rect::new(inner.x, y, inner.w, inner.bottom() - y),
            false,
            hits,
        );
        hints(
            p,
            r,
            s,
            m,
            full,
            full.h - g * 0.5 - hint_reserve(s),
            self.hints_alpha(),
        );
        let gear = small_button(s);
        let at = Rect::new(full.w - g - gear, full.h - g * 0.5 - gear, gear, gear);
        gear_button(p, s, at, hits);
    }

    fn phone(
        &mut self,
        p: &mut Painter,
        r: &mut Renderer,
        s: &Skin,
        m: &Model,
        full: Rect,
        hits: &mut Hits,
    ) {
        let g = gap(s);
        let views = [View::Playing, View::Queue, View::Liked];
        let segs = [
            Segment::new("Now"),
            Segment::new("Queue").count(m.unheard as u32),
            Segment::new("Liked").count(m.liked as u32),
        ];
        let cfg = SegmentedConfig::default();
        let gear = small_button(s);
        let gear_at = Rect::new(full.x + full.w - g - gear, full.y + g * 1.5, gear, gear);
        let tabs_w = gear_at.x - full.x - g - s.theme.spacing.pill_gap;
        let area = Rect::new(full.x + g, full.y + g * 1.5, tabs_w, 0.0);
        let measured = measure_segments(r, s, &segs, &cfg);
        let mut l = layout_segments(&s.theme.segmented, &measured, area, &cfg);
        let plain = [
            Segment::new("Now"),
            Segment::new("Queue"),
            Segment::new("Liked"),
        ];
        let segs: &[Segment] = if l.rows > 1 {
            let measured = measure_segments(r, s, &plain, &cfg);
            l = layout_segments(&s.theme.segmented, &measured, area, &cfg);
            &plain
        } else {
            &segs
        };
        let selected = views.iter().position(|v| *v == m.view).unwrap_or(0);
        self.tabs.set_selected(selected);
        self.tabs.sync_focus(None);
        self.tabs.fit(&l);
        segmented_control(p, s, segs, &l, &self.tabs);
        for (i, rect) in l.rects.iter().enumerate() {
            hits.tabs.push((*rect, views[i]));
        }
        let gear_at = Rect::new(gear_at.x, l.track.y + (l.track.h - gear) * 0.5, gear, gear);
        gear_button(p, s, gear_at, hits);
        let top = l.track.bottom().max(gear_at.bottom()) + g * 1.5;
        let body = Rect::new(full.x + g, top, full.w - g * 2.0, full.bottom() - top - g);
        if m.view != View::Playing {
            let y = list_header(p, r, s, m, body.x, body.y, body.w, hits);
            list(
                p,
                s,
                m,
                &mut self.list,
                Rect::new(body.x, y, body.w, body.bottom() - y),
                true,
                hits,
            );
            return;
        }
        let Some(now) = &m.now else {
            empty(p, s, m, body);
            return;
        };
        let art_r = Rect::new(body.x, body.y, body.w, body.w * 9.0 / 16.0);
        art(p, s, &now.row, art_r, s.theme.radii.panel * 0.5);
        art_picture(p, s, now, art_r, s.theme.radii.panel * 0.5, hits);
        let y = now_text(
            p,
            s,
            now,
            body.x,
            art_r.bottom() + g,
            body.w,
            s.theme.type_scale.display * 0.75,
        );
        let y = seek(p, s, now, body.x, y + g, body.w) + g * 1.5;
        let t = transport_rects(s, body.x, y, Some(body.w));
        transport(p, s, &t, m.paused, now.row.liked, now.video_on, hits);
        self.volume_row(
            p,
            s,
            m,
            Rect::new(body.x, t.play.bottom() + g, body.w, 0.0),
            hits,
        );
        if let Some(next) = m.rows.iter().find(|r| r.title != now.row.title) {
            let peek = Rect::new(body.x, full.bottom() - g * 3.2, body.w, g * 2.4);
            glass(p, s, peek, peek.h * 0.5, 0.45);
            let t = &s.theme.type_scale;
            text(
                p,
                s,
                (peek.x + g, peek.y + (peek.h - line_h(s, t.hint)) * 0.5),
                &format!("Next: {}", next.title),
                style(t.hint, t.medium, 0.8, peek.w - g * 2.0, 1),
            );
            hits.tabs.push((peek, View::Queue));
        }
    }
}

fn gap(s: &Skin) -> f32 {
    s.theme.spacing.tab_pad
}

pub fn hint_reserve(s: &Skin) -> f32 {
    s.theme.spacing.tab_height
}

fn line_h(s: &Skin, size: f32) -> f32 {
    size * s.theme.type_scale.line_height
}

fn style(size: f32, weight: u16, alpha: f32, width: f32, lines: usize) -> ThemedText {
    ThemedText {
        size,
        weight,
        alpha,
        width,
        lines,
        align: TextAlign::Left,
    }
}

fn text(p: &mut Painter, s: &Skin, at: (f32, f32), t: &str, look: ThemedText) {
    themed_text(p, s, at, t, look);
}

pub fn backdrop(p: &mut Painter, s: &Skin, now: Option<&Row>, full: Rect) {
    let th = &s.theme;
    glowing_backdrop(
        p,
        full,
        th.ink,
        th.accent.alpha(0.25),
        100.0,
        &[Glow {
            rect: Rect::new(-full.w * 0.2, -full.h * 0.3, full.w * 0.9, full.h * 0.9),
            color: th.accent.alpha(0.3),
        }],
    );
    if let Some((tex, size)) = now.and_then(|i| i.thumb) {
        cover_layers(
            p,
            full,
            &[CoverLayer {
                tex,
                size,
                fade: 1.0,
            }],
            (0.5, 0.5),
            Color::WHITE,
            0.9,
        );
        dimmed_backdrop(p, s, full, 1.0, 0.78);
        fade_to_ink(p, s, full, 0.6, 90.0);
    }
}

pub fn contain(size: (u32, u32), area: Rect) -> Rect {
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let k = (area.w / w).min(area.h / h);
    let (cw, ch) = (w * k, h * k);
    Rect::new(
        area.x + (area.w - cw) * 0.5,
        area.y + (area.h - ch) * 0.5,
        cw,
        ch,
    )
}

fn art_picture(p: &mut Painter, s: &Skin, now: &Now, rect: Rect, radius: f32, hits: &mut Hits) {
    if !now.video_on {
        return;
    }
    hits.picture_area = Some(rect);
    let Some((tex, size)) = now.picture else {
        return;
    };
    p.fill(rect, radius, s.ink(1.0));
    p.image(
        tex,
        contain(size, rect),
        0.0,
        Rect::new(0.0, 0.0, 1.0, 1.0),
        Color::WHITE,
    );
}

fn art(p: &mut Painter, s: &Skin, row: &Row, rect: Rect, radius: f32) {
    match row.thumb {
        Some((tex, size)) => {
            p.shadow(rect, radius, gap(s), s.ink(0.6), 0.0, gap(s) * 0.3);
            cover_image(
                p,
                CoverLayer {
                    tex,
                    size,
                    fade: 1.0,
                },
                rect,
                radius,
                (0.5, 0.5),
                Color::WHITE,
                1.0,
            );
        }
        None => {
            p.fill(rect, radius, s.paper(0.08));
            icon(
                p,
                rect,
                Icon::Waveform,
                "",
                s.theme.type_scale.bold,
                s.paper(0.4),
            );
        }
    }
}

pub const NO_CHANNELS_HINT: &str = "No channels yet: import your subscriptions";

pub const EMPTY_HINT: &str =
    "Import your subscriptions with tunebench import <file>, then they refresh here.";

fn empty(p: &mut Painter, s: &Skin, m: &Model, area: Rect) {
    let hint = m.status.clone().unwrap_or_else(|| EMPTY_HINT.to_string());
    message_in(p, s, area, "Nothing unheard", &hint, true);
}

fn now_text(p: &mut Painter, s: &Skin, now: &Now, x: f32, y: f32, width: f32, title: f32) -> f32 {
    let t = &s.theme.type_scale;
    text(
        p,
        s,
        (x, y),
        &now.row.title,
        style(title, t.bold, 0.97, width, 2),
    );
    let y = y + line_h(s, title) * 2.0 + t.hint * 0.4;
    let from = if now.from_liked {
        format!("{}, from Liked", now.row.channel)
    } else {
        now.row.channel.clone()
    };
    text(p, s, (x, y), &from, style(t.hint, t.medium, 0.7, width, 1));
    y + line_h(s, t.hint)
}

fn seek(p: &mut Painter, s: &Skin, now: &Now, x: f32, y: f32, w: f32) -> f32 {
    let t = &s.theme.type_scale;
    let side = t.hint * 3.2;
    let track_h = s.theme.list.bar_width * 1.5;
    let inset = side + gap(s) * 0.4;
    let track = Rect::new(x + inset, y, (w - inset * 2.0).max(track_h), track_h);
    let shown = match now.duration_ms {
        Some(d) if d > 0 => now.position_ms as f32 / d as f32,
        _ => 0.0,
    };
    seek_bar(
        p,
        s,
        track,
        &SeekSpec {
            shown,
            marks: &[],
            accent: s.theme.accent,
            focus: false,
        },
    );
    let left = now
        .duration_ms
        .map(|d| format!("-{}", clock(d - now.position_ms)))
        .unwrap_or_default();
    seek_times(
        p,
        s,
        track,
        &clock(now.position_ms),
        &left,
        t.hint * 0.85,
        side,
        gap(s) * 0.4,
    );
    y + track_h
}

struct Transport {
    prev: Rect,
    play: Rect,
    next: Rect,
    like: Rect,
    video: Rect,
    source: Rect,
}

fn transport_rects(s: &Skin, x: f32, y: f32, centred_in: Option<f32>) -> Transport {
    let wanted_small = s.theme.spacing.tab_height.max(MIN_TOUCH_DP);
    let wanted_big = s.theme.spacing.button_height.max(wanted_small);
    let g = s.theme.spacing.pill_gap;
    let group = gap(s);
    let spans = |small: f32, big: f32| small * 5.0 + big + g * 5.0 + group * 2.0;
    let fit = centred_in
        .map(|w| (w / spans(wanted_small, wanted_big)).min(1.0))
        .unwrap_or(1.0);
    let small = (wanted_small * fit).max(MIN_TOUCH_DP.min(wanted_small));
    let big = (wanted_big * fit).max(small);
    let total = spans(small, big);
    let x = centred_in.map_or(x, |w| x + (w - total) * 0.5);
    let mid = y + big * 0.5;
    let at = |x: f32, side: f32| Rect::new(x, mid - side * 0.5, side, side);
    let prev = at(x, small);
    let play = at(prev.right() + g, big);
    let next = at(play.right() + g, small);
    let like = at(next.right() + g + group, small);
    let video = at(like.right() + g + group, small);
    let source = at(video.right() + g, small);
    Transport {
        prev,
        play,
        next,
        like,
        video,
        source,
    }
}

fn transport(
    p: &mut Painter,
    s: &Skin,
    t: &Transport,
    paused: bool,
    liked: bool,
    video_on: bool,
    hits: &mut Hits,
) {
    let th = &s.theme;
    for (rect, which, state, action) in [
        (t.prev, Icon::Previous, ChipState::Rest, Action::Previous),
        (
            t.play,
            if paused { Icon::Play } else { Icon::Pause },
            ChipState::Focus,
            Action::PlayPause,
        ),
        (t.next, Icon::Next, ChipState::Rest, Action::Next),
        (
            t.like,
            if liked { Icon::Liked } else { Icon::Like },
            if liked {
                ChipState::Open
            } else {
                ChipState::Rest
            },
            Action::Like,
        ),
        (
            t.video,
            if video_on { Icon::Fit } else { Icon::Waveform },
            if video_on {
                ChipState::Rest
            } else {
                ChipState::Open
            },
            Action::ToggleVideo,
        ),
        (
            t.source,
            Icon::External,
            ChipState::Rest,
            Action::OpenSource,
        ),
    ] {
        chip(p, s, rect, state, th.accent);
        icon(p, rect, which, "", th.type_scale.bold, chip_ink(s, state));
        hits.buttons.push((rect, action));
    }
}

fn small_button(s: &Skin) -> f32 {
    s.theme.spacing.tab_height.max(MIN_TOUCH_DP)
}

fn gear_button(p: &mut Painter, s: &Skin, at: Rect, hits: &mut Hits) {
    chip(p, s, at, ChipState::Rest, s.theme.accent);
    glyph(p, at, Glyph::Gear, chip_ink(s, ChipState::Rest));
    hits.buttons.push((at, Action::OpenSettings));
}

#[allow(clippy::too_many_arguments)]
fn list_header(
    p: &mut Painter,
    r: &mut Renderer,
    s: &Skin,
    m: &Model,
    x: f32,
    y: f32,
    w: f32,
    hits: &mut Hits,
) -> f32 {
    let t = &s.theme.type_scale;
    let (title, sub) = match m.view {
        View::Liked => (
            "Liked".to_string(),
            match m.liked {
                0 => "none yet".to_string(),
                1 => "1 track".to_string(),
                n => format!("{n} tracks, newest like first"),
            },
        ),
        _ => (
            "Up next".to_string(),
            format!("{} unheard, oldest first", m.unheard),
        ),
    };
    text(
        p,
        s,
        (x, y),
        &title,
        style(t.title, t.bold, 0.95, w * 0.5, 1),
    );
    themed_text(
        p,
        s,
        (x + w * 0.4, y + (t.title - t.hint) * 0.5),
        &sub,
        ThemedText {
            size: t.hint,
            weight: t.medium,
            alpha: 0.6,
            width: w * 0.6,
            lines: 1,
            align: TextAlign::Right,
        },
    );
    let mut y = y + line_h(s, t.title) + gap(s) * 0.5;
    if m.view == View::Liked && m.liked > 0 {
        let h = small_button(s);
        let size = t.hint;
        let mut bx = x;
        for (label, action, state) in [
            ("Export", Action::ExportLiked, ChipState::Focus),
            ("Unlike", Action::UnlikeCursor, ChipState::Rest),
        ] {
            let bw = r.width(label, size, t.bold) + h;
            let rect = Rect::new(bx, y, bw, h);
            chip(p, s, rect, state, s.theme.accent);
            chip_label(p, s, rect, label, size, state);
            hits.buttons.push((rect, action));
            bx += bw + s.theme.spacing.pill_gap;
        }
        y += h + gap(s) * 0.5;
    }
    y
}

fn list(
    p: &mut Painter,
    s: &Skin,
    m: &Model,
    scroll: &mut ListScroll,
    area: Rect,
    narrow: bool,
    hits: &mut Hits,
) {
    let th = &s.theme;
    let t = &th.type_scale;
    if m.rows.is_empty() {
        let hint = match m.view {
            View::Liked => "Press L while a track plays to keep it here.",
            _ => "Everything is heard. New uploads appear after the next refresh.",
        };
        message_in(p, s, area, "Empty", hint, true);
        return;
    }
    let row_h = line_h(s, t.hint) * 2.0 + th.list.cell_pad * 2.0;
    let thumb_w = if narrow {
        row_h - th.list.cell_pad
    } else {
        row_h * 16.0 / 9.0 - th.list.cell_pad
    };
    let cols = [ColumnWidth::Fixed(thumb_w), ColumnWidth::Flex(1.0)];
    let metrics = ListMetrics::new(m.rows.len(), row_h, th.spacing.control_inset, 2);
    scroll.sync(m.view, m.cursor, &metrics, area);
    let view = ListView {
        area,
        metrics,
        columns: &cols,
        focus: Some((m.cursor, 1.0)),
        selected: None,
        loading: None,
    };
    let now_title = m.now.as_ref().map(|n| n.row.title.as_str());
    let built = list_view(p, s, &view, &scroll.ctl, |p, row| {
        let item = &m.rows[row.index];
        if let Some(r) = row.rect.intersect(&area) {
            hits.rows.push((r, row.index));
        }
        let flipped = row.focus > 0.5 && th.focus.text_flip > 0.5;
        let colour = |a: f32| if flipped { th.ink.alpha(a) } else { s.txt(a) };
        let c = row.cells[0];
        let thumb = Rect::new(
            c.x,
            row.rect.y + th.list.cell_pad * 0.5,
            c.w,
            row.rect.h - th.list.cell_pad,
        );
        art(p, s, item, thumb, th.list.row_radius);
        if Some(item.title.as_str()) == now_title {
            p.fill(thumb, th.list.row_radius, s.ink(0.55));
            icon(p, thumb, Icon::Waveform, "", t.bold, s.paper(0.95));
        }
        let cell = row.cells[1];
        let y = row.rect.y + th.list.cell_pad;
        p.text(
            cell.x,
            y,
            &item.title,
            TextStyle::new(
                t.hint,
                t.medium,
                colour(if item.unavailable { 0.45 } else { 0.95 }),
            )
            .width(cell.w)
            .lines(1),
        );
        let mut meta = item.channel.clone();
        if item.liked && m.view != View::Liked {
            meta.push_str(", liked");
        }
        if item.unavailable {
            meta.push_str(", unavailable");
        }
        let when = waited(item.published_ms, m.now_ms);
        if narrow {
            meta = format!("{when}, {meta}");
        }
        let meta_w = if narrow { cell.w } else { cell.w * 0.65 };
        p.text(
            cell.x,
            y + line_h(s, t.hint),
            &meta,
            TextStyle::new(t.hint, t.regular, colour(0.6))
                .width(meta_w)
                .lines(1),
        );
        if !narrow {
            p.text(
                cell.x,
                y + line_h(s, t.hint),
                &when,
                TextStyle::new(t.hint, t.regular, colour(0.6))
                    .width(cell.w)
                    .align(TextAlign::Right)
                    .lines(1),
            );
        }
    });
    hits.rows_built = built.len();
}

fn hints(
    p: &mut Painter,
    r: &mut Renderer,
    s: &Skin,
    m: &Model,
    full: Rect,
    bottom: f32,
    alpha: f32,
) {
    if alpha <= 0.0 {
        return;
    }
    let mut items = vec![
        Hint {
            key: "Space",
            label: if m.paused { "play" } else { "pause" },
        },
        Hint {
            key: "N",
            label: "next",
        },
        Hint {
            key: "L",
            label: "like",
        },
    ];
    match m.view {
        View::Liked => {
            items.push(Hint {
                key: "U",
                label: "unlike",
            });
            items.push(Hint {
                key: "E",
                label: "export",
            });
        }
        _ => items.push(Hint {
            key: "K",
            label: "liked",
        }),
    }
    items.push(Hint {
        key: "S",
        label: "settings",
    });
    if m.view != View::Playing {
        items.push(Hint {
            key: "Esc",
            label: "back",
        });
    }
    let probe = hint_bar_layout(r, s, &items, full, 0.0);
    let l = hint_bar_layout(r, s, &items, full, bottom - probe.bar.h);
    hint_bar(p, s, &items, &l, alpha);
}

#[cfg(test)]
mod hint_tests {
    use super::*;
    use glass_bench::Theme;

    fn screen() -> Screen {
        Screen::new(&Skin::new(Theme::cinema()))
    }

    #[test]
    fn the_key_bar_shows_after_activity_fades_out_and_is_not_drawn_when_idle() {
        let mut s = screen();
        assert_eq!(s.hints_alpha(), 1.0);
        s.step(HINTS_SHOWN_SECONDS - HINTS_FADE_SECONDS * 0.5);
        let fading = s.hints_alpha();
        assert!(fading > 0.0 && fading < 1.0, "fading, got {fading}");
        s.step(HINTS_FADE_SECONDS);
        assert_eq!(s.hints_alpha(), 0.0);
        assert!(s.settled());
        s.poke_hints();
        assert_eq!(s.hints_alpha(), 1.0);
        assert!(!s.settled());
    }
}

#[cfg(test)]
mod waited_tests {
    use super::waited;
    use chrono::{TimeZone, Utc};

    fn ms(y: i32, m: u32, d: u32, h: u32) -> i64 {
        Utc.with_ymd_and_hms(y, m, d, h, 0, 0)
            .unwrap()
            .timestamp_millis()
    }

    #[test]
    fn under_a_year_shows_days() {
        let now = ms(2025, 6, 15, 12);
        assert_eq!(waited(now - 364 * 86_400_000, now), "364 days ago");
    }

    #[test]
    fn over_a_year_shows_the_date() {
        let now = ms(2025, 6, 15, 12);
        assert_eq!(waited(now - 366 * 86_400_000, now), "14 Jun 2024");
    }

    #[test]
    fn exactly_one_year_still_shows_days() {
        let now = ms(2025, 6, 15, 12);
        assert_eq!(waited(ms(2024, 6, 15, 12), now), "365 days ago");
        assert_eq!(waited(ms(2024, 6, 15, 11), now), "15 Jun 2024");
    }

    #[test]
    fn leap_day_boundary() {
        assert_eq!(
            waited(ms(2024, 2, 29, 12), ms(2025, 2, 28, 12)),
            "365 days ago"
        );
        assert_eq!(
            waited(ms(2024, 2, 29, 12), ms(2025, 3, 1, 12)),
            "29 Feb 2024"
        );
        assert_eq!(
            waited(ms(2024, 2, 28, 12), ms(2025, 2, 28, 12)),
            "366 days ago"
        );
        assert_eq!(
            waited(ms(2024, 2, 28, 11), ms(2025, 2, 28, 12)),
            "28 Feb 2024"
        );
    }

    #[test]
    fn future_shows_this_hour() {
        let now = ms(2025, 6, 15, 12);
        assert_eq!(waited(now + 5 * 3_600_000, now), "this hour");
    }

    #[test]
    fn short_ages_unchanged() {
        let now = ms(2025, 6, 15, 12);
        assert_eq!(waited(now - 5 * 3_600_000, now), "5 h ago");
        assert_eq!(waited(now - 3 * 86_400_000, now), "3 days ago");
    }
}
