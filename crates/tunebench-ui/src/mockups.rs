use glass_bench::core::scale::{COMPACT_WIDTH_DP, MIN_TOUCH_DP};
use glass_bench::render::Renderer;
use glass_bench::ui::{
    ChipState, ColumnWidth, CoverLayer, Glow, Hint, Icon, ListMetrics, ListView, SeekSpec,
    Segment, SegmentedConfig, SegmentedState, ThemedText, ToastConfig, ToastStack, chip,
    chip_ink, cover_image, cover_layers, dimmed_backdrop, fade_to_ink, glass, glowing_backdrop,
    hint_bar, hint_bar_layout, icon, layout_segments, layout_toasts, list_view, measure_segments,
    measure_toasts, seek_bar, seek_times, segmented_control, themed_text, toast_stack,
};
use glass_bench::{Color, Painter, Rect, Scale, Skin, TextAlign, TextureId};

pub const PHONE_CANVAS_DP: f32 = 600.0;

#[derive(Clone, Debug)]
pub struct Item {
    pub title: String,
    pub channel: String,
    pub published_ms: i64,
    pub duration_s: Option<u64>,
    pub thumb: Option<(TextureId, (u32, u32))>,
    pub liked: bool,
}

#[derive(Clone, Debug)]
pub struct Data {
    pub items: Vec<Item>,
    pub unheard: usize,
    pub liked: usize,
    pub now_ms: i64,
    pub position_s: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Side,
    Stage,
    Bar,
}

pub const LAYOUTS: [Layout; 3] = [Layout::Side, Layout::Stage, Layout::Bar];

impl Layout {
    pub fn name(self) -> &'static str {
        match self {
            Layout::Side => "a-side",
            Layout::Stage => "b-stage",
            Layout::Bar => "c-bar",
        }
    }
}

pub fn scale_for(w: f32, h: f32) -> Scale {
    if is_compact(w, h) {
        Scale::fit(w, h, h * PHONE_CANVAS_DP / w, PHONE_CANVAS_DP)
    } else {
        Scale::fit(w, h, 1080.0, 1500.0)
    }
}

pub fn is_compact(w: f32, h: f32) -> bool {
    w < h || w < COMPACT_WIDTH_DP
}

pub fn clock(s: u64) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

pub fn waited(published_ms: i64, now_ms: i64) -> String {
    let h = (now_ms - published_ms).max(0) / 3_600_000;
    match h {
        0 => "this hour".into(),
        1..=47 => format!("{h} h ago"),
        _ => format!("{} days ago", h / 24),
    }
}

pub fn paint(r: &mut Renderer, s: &Skin, d: &Data, layout: Layout, w: f32, h: f32) -> Painter {
    let sc = scale_for(w, h);
    let compact = is_compact(w, h);
    let mut p = Painter::new(w, h);
    let full_px = Rect::new(0.0, 0.0, w, h);
    art_backdrop(&mut p, s, d.items.first(), full_px);
    p.push_scale_about(0.0, 0.0, sc.factor);
    let full = Rect::new(0.0, 0.0, sc.width_dp, sc.height_dp);
    match (layout, compact) {
        (Layout::Side, false) => side(&mut p, r, s, d, full),
        (Layout::Side, true) => tabs(&mut p, r, s, d, full),
        (Layout::Stage, false) => stage(&mut p, r, s, d, full),
        (Layout::Stage, true) => stage_phone(&mut p, s, d, full),
        (Layout::Bar, _) => bar(&mut p, r, s, d, full, compact),
    }
    p.pop_transform();
    p
}

fn gap(s: &Skin) -> f32 {
    s.theme.spacing.tab_pad
}

fn art_backdrop(p: &mut Painter, s: &Skin, now: Option<&Item>, full: Rect) {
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

fn line_h(s: &Skin, size: f32) -> f32 {
    size * s.theme.type_scale.line_height
}

fn art(p: &mut Painter, s: &Skin, item: &Item, rect: Rect, radius: f32) {
    match item.thumb {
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
        None => p.fill(rect, radius, s.paper(0.08)),
    }
}

fn now_text(p: &mut Painter, s: &Skin, item: &Item, x: f32, y: f32, width: f32, title: f32) -> f32 {
    let t = &s.theme.type_scale;
    text(p, s, (x, y), &item.title, style(title, t.bold, 0.97, width, 2));
    let y = y + line_h(s, title) * 2.0 + t.hint * 0.4;
    text(p, s, (x, y), &item.channel, style(t.hint, t.medium, 0.7, width, 1));
    y + line_h(s, t.hint)
}

fn seek(p: &mut Painter, s: &Skin, d: &Data, x: f32, y: f32, w: f32) -> f32 {
    let t = &s.theme.type_scale;
    let dur = d.items.first().and_then(|i| i.duration_s).unwrap_or(0);
    let side = t.hint * 3.2;
    let track_h = s.theme.list.bar_width * 1.5;
    let track = Rect::new(x + side + gap(s) * 0.4, y, (w - (side + gap(s) * 0.4) * 2.0).max(track_h), track_h);
    seek_bar(
        p,
        s,
        track,
        &SeekSpec {
            shown: if dur > 0 { d.position_s as f32 / dur as f32 } else { 0.0 },
            marks: &[],
            accent: s.theme.accent,
            focus: false,
        },
    );
    seek_times(
        p,
        s,
        track,
        &clock(d.position_s),
        &format!("-{}", clock(dur.saturating_sub(d.position_s))),
        t.hint * 0.85,
        side,
        gap(s) * 0.4,
    );
    y + track_h
}

pub struct Transport {
    pub prev: Rect,
    pub play: Rect,
    pub next: Rect,
    pub like: Rect,
}

fn transport_rects(s: &Skin, x: f32, y: f32, centred_in: Option<f32>) -> Transport {
    let small = s.theme.spacing.tab_height.max(MIN_TOUCH_DP);
    let big = s.theme.spacing.button_height.max(small);
    let g = s.theme.spacing.pill_gap;
    let total = small * 3.0 + big + g * 3.0 + gap(s);
    let x = match centred_in {
        Some(w) => x + (w - total) * 0.5,
        None => x,
    };
    let mid = y + big * 0.5;
    let at = |x: f32, side: f32| Rect::new(x, mid - side * 0.5, side, side);
    let prev = at(x, small);
    let play = at(prev.right() + g, big);
    let next = at(play.right() + g, small);
    let like = at(next.right() + g + gap(s), small);
    Transport {
        prev,
        play,
        next,
        like,
    }
}

fn transport(p: &mut Painter, s: &Skin, t: &Transport, liked: bool) {
    let th = &s.theme;
    let bold = th.type_scale.bold;
    for (rect, which, state) in [
        (t.prev, Icon::Previous, ChipState::Rest),
        (t.play, Icon::Pause, ChipState::Focus),
        (t.next, Icon::Next, ChipState::Rest),
        (
            t.like,
            if liked { Icon::Liked } else { Icon::Like },
            if liked { ChipState::Open } else { ChipState::Rest },
        ),
    ] {
        chip(p, s, rect, state, th.accent);
        icon(p, rect, which, "", bold, chip_ink(s, state));
    }
}

fn queue_header(p: &mut Painter, s: &Skin, d: &Data, x: f32, y: f32, w: f32) -> f32 {
    let t = &s.theme.type_scale;
    text(p, s, (x, y), "Up next", style(t.title, t.bold, 0.95, w * 0.6, 1));
    themed_text(
        p,
        s,
        (x, y + (t.title - t.hint) * 0.5),
        &format!("{} unheard, oldest first", d.unheard),
        ThemedText {
            size: t.hint,
            weight: t.medium,
            alpha: 0.6,
            width: w,
            lines: 1,
            align: TextAlign::Right,
        },
    );
    y + line_h(s, t.title) + gap(s) * 0.5
}

fn queue(p: &mut Painter, s: &Skin, d: &Data, area: Rect, narrow: bool, playing_row: bool) {
    let th = &s.theme;
    let t = &th.type_scale;
    let row_h = line_h(s, t.hint) * 2.0 + th.list.cell_pad * 2.0;
    let thumb_w = if narrow {
        row_h - th.list.cell_pad
    } else {
        row_h * 16.0 / 9.0 - th.list.cell_pad
    };
    let mut cols = vec![ColumnWidth::Fixed(thumb_w)];
    cols.push(ColumnWidth::Flex(1.0));
    let start = usize::from(!playing_row);
    let items = &d.items[start..];
    let view = ListView {
        area,
        metrics: ListMetrics::new(items.len(), row_h, th.spacing.control_inset, 2),
        columns: &cols,
        focus: Some((usize::from(playing_row) + 1, 1.0)),
        selected: playing_row.then_some(0),
        loading: None,
    };
    list_view(p, s, &view, &0.0f32, |p, row| {
        let item = &items[row.index];
        let flipped = row.focus > 0.5 && th.focus.text_flip > 0.5;
        let text_cell = *row.cells.last().unwrap_or(&row.rect);
        {
            let c = row.cells[0];
            let r = Rect::new(c.x, row.rect.y + th.list.cell_pad * 0.5, c.w, row.rect.h - th.list.cell_pad);
            art(p, s, item, r, th.list.row_radius);
            if playing_row && row.index == 0 {
                p.fill(r, th.list.row_radius, s.ink(0.55));
                icon(p, r, Icon::Waveform, "", t.bold, s.paper(0.95));
            }
        }
        let colour = |a: f32| if flipped { th.ink.alpha(a) } else { s.txt(a) };
        let y = row.rect.y + th.list.cell_pad;
        p.text(
            text_cell.x,
            y,
            &item.title,
            glass_bench::TextStyle::new(t.hint, t.medium, colour(0.95)).width(text_cell.w).lines(1),
        );
        let meta = match (item.liked, narrow) {
            (true, false) => format!("{}, liked", item.channel),
            (true, true) => format!("{}, liked, {}", item.channel, waited(item.published_ms, d.now_ms)),
            (false, true) => format!("{}, {}", item.channel, waited(item.published_ms, d.now_ms)),
            (false, false) => item.channel.clone(),
        };
        p.text(
            text_cell.x,
            y + line_h(s, t.hint),
            &meta,
            glass_bench::TextStyle::new(t.hint, t.regular, colour(0.6))
                .width(if narrow { text_cell.w } else { text_cell.w * 0.65 })
                .lines(1),
        );
        if narrow {
            return;
        }
        p.text(
            text_cell.x,
            y + line_h(s, t.hint),
            &waited(item.published_ms, d.now_ms),
            glass_bench::TextStyle::new(t.hint, t.regular, colour(0.6))
                .width(text_cell.w)
                .align(TextAlign::Right)
                .lines(1),
        );
    });
}

fn hints(p: &mut Painter, r: &mut Renderer, s: &Skin, full: Rect, bottom: f32) {
    let list = [
        Hint { key: "Space", label: "play" },
        Hint { key: "N", label: "next" },
        Hint { key: "L", label: "like" },
        Hint { key: "Up Down", label: "queue" },
        Hint { key: "S", label: "settings" },
    ];
    let probe = hint_bar_layout(r, s, &list, full, 0.0);
    let l = hint_bar_layout(r, s, &list, full, bottom - probe.bar.h);
    hint_bar(p, s, &list, &l, 1.0);
}

fn liked_toast(p: &mut Painter, r: &mut Renderer, s: &Skin, area: Rect) {
    let cfg = ToastConfig::default();
    let mut toasts = ToastStack::new(&s.theme, cfg);
    toasts.say("Added to Liked");
    for _ in 0..60 {
        toasts.step(1.0 / 60.0);
    }
    let views = toasts.views();
    let m = measure_toasts(r, s, &views);
    let l = layout_toasts(&s.theme, &cfg, &views, &m, area);
    toast_stack(p, s, &views, &l);
}

fn side(p: &mut Painter, r: &mut Renderer, s: &Skin, d: &Data, full: Rect) {
    let g = gap(s) * 1.5;
    let Some(now) = d.items.first() else { return };
    let left_w = full.w * 0.42;
    let art_w = left_w - g * 2.0;
    let art_r = Rect::new(g, g * 1.5, art_w, art_w * 9.0 / 16.0);
    art(p, s, now, art_r, s.theme.radii.card);
    let y = now_text(p, s, now, g, art_r.bottom() + g, art_w, s.theme.type_scale.title);
    let y = seek(p, s, d, g, y + g, art_w) + g;
    let t = transport_rects(s, g, y, Some(art_w));
    transport(p, s, &t, now.liked);
    let panel = Rect::new(left_w, g, full.w - left_w - g, full.h - g * 2.0 - s.theme.spacing.tab_height);
    glass(p, s, panel, s.theme.radii.panel * 0.5, 0.45);
    let inner = Rect::new(panel.x + g * 0.6, panel.y + g * 0.6, panel.w - g * 1.2, panel.h - g * 1.2);
    let y = queue_header(p, s, d, inner.x, inner.y, inner.w);
    queue(p, s, d, Rect::new(inner.x, y, inner.w, inner.bottom() - y), false, false);
    hints(p, r, s, full, full.h - g * 0.5);
    liked_toast(p, r, s, Rect::new(g, g * 0.5, left_w - g * 2.0, full.h * 0.2));
}

fn stage(p: &mut Painter, r: &mut Renderer, s: &Skin, d: &Data, full: Rect) {
    let g = gap(s) * 1.5;
    let Some(now) = d.items.first() else { return };
    let art_h = full.h * 0.42;
    let art_r = Rect::new(g * 1.5, g * 1.5, art_h * 16.0 / 9.0, art_h);
    art(p, s, now, art_r, s.theme.radii.card);
    let tx = art_r.right() + g * 1.5;
    let tw = full.w - tx - g * 1.5;
    text(p, s, (tx, art_r.y), "Now playing", style(s.theme.type_scale.hint, s.theme.type_scale.medium, 0.6, tw, 1));
    let y = now_text(
        p,
        s,
        now,
        tx,
        art_r.y + line_h(s, s.theme.type_scale.hint) * 1.4,
        tw,
        s.theme.type_scale.display,
    );
    let t = transport_rects(s, tx, y + g, None);
    transport(p, s, &t, now.liked);
    seek(p, s, d, g * 1.5, art_r.bottom() + g * 1.2, full.w - g * 3.0);
    let qy = art_r.bottom() + g * 2.4;
    let y = queue_header(p, s, d, g * 1.5, qy, full.w - g * 3.0);
    let bottom = full.h - s.theme.spacing.tab_height - g * 0.5;
    queue(p, s, d, Rect::new(g * 1.5, y, full.w - g * 3.0, bottom - y), false, false);
    hints(p, r, s, full, full.h - g * 0.5);
}

fn stage_phone(p: &mut Painter, s: &Skin, d: &Data, full: Rect) {
    let g = gap(s);
    let Some(now) = d.items.first() else { return };
    let art_w = full.w - g * 2.0;
    let art_r = Rect::new(g, g * 2.0, art_w, art_w * 9.0 / 16.0);
    art(p, s, now, art_r, s.theme.radii.card);
    let y = now_text(p, s, now, g, art_r.bottom() + g, art_w, s.theme.type_scale.title);
    let y = seek(p, s, d, g, y + g, art_w) + g;
    let t = transport_rects(s, g, y, Some(art_w));
    transport(p, s, &t, now.liked);
    let y = t.play.bottom() + g;
    let y = queue_header(p, s, d, g, y, art_w);
    queue(p, s, d, Rect::new(g, y, art_w, full.h - y), true, false);
}

fn tabs(p: &mut Painter, r: &mut Renderer, s: &Skin, d: &Data, full: Rect) {
    let g = gap(s);
    let Some(now) = d.items.first() else { return };
    let segs = [
        Segment::new("Playing"),
        Segment::new("Queue").count(d.unheard as u32),
        Segment::new("Liked").count(d.liked as u32),
    ];
    let cfg = SegmentedConfig::default();
    let m = measure_segments(r, s, &segs, &cfg);
    let l = layout_segments(&s.theme.segmented, &m, Rect::new(g, g * 1.5, full.w - g * 2.0, 0.0), &cfg);
    let mut st = SegmentedState::new(&s.theme, segs.len(), 0);
    st.sync_focus(None);
    st.fit(&l);
    for _ in 0..120 {
        st.step(1.0 / 60.0);
    }
    st.fit(&l);
    segmented_control(p, s, &segs, &l, &st);
    let art_w = full.w - g * 2.0;
    let top = l.track.bottom() + g * 1.5;
    let art_r = Rect::new(g, top, art_w, art_w * 9.0 / 16.0);
    art(p, s, now, art_r, s.theme.radii.panel * 0.5);
    let y = now_text(p, s, now, g, art_r.bottom() + g, art_w, s.theme.type_scale.display * 0.75);
    let y = seek(p, s, d, g, y + g, art_w) + g * 1.5;
    let t = transport_rects(s, g, y, Some(art_w));
    transport(p, s, &t, now.liked);
    if let Some(next) = d.items.get(1) {
        let peek = Rect::new(g, full.h - g * 3.2, art_w, g * 2.4);
        glass(p, s, peek, peek.h * 0.5, 0.45);
        let t = &s.theme.type_scale;
        text(
            p,
            s,
            (peek.x + g, peek.y + (peek.h - line_h(s, t.hint)) * 0.5),
            &format!("Next: {}", next.title),
            style(t.hint, t.medium, 0.8, peek.w - g * 2.0, 1),
        );
    }
}

fn bar(p: &mut Painter, r: &mut Renderer, s: &Skin, d: &Data, full: Rect, compact: bool) {
    let g = gap(s) * if compact { 1.0 } else { 1.5 };
    let Some(now) = d.items.first() else { return };
    let th = &s.theme;
    let t = &th.type_scale;
    let bar_h = th.spacing.button_height + g * 1.4;
    let hint_room = if compact { 0.0 } else { th.spacing.tab_height + g * 0.3 };
    let bar_r = Rect::new(g * 0.5, full.h - bar_h - g * 0.5 - hint_room, full.w - g, bar_h);
    let y = queue_header(p, s, d, g, g * 1.5, full.w - g * 2.0);
    queue(p, s, d, Rect::new(g, y, full.w - g * 2.0, bar_r.y - y - g * 0.5), compact, true);
    glass(p, s, bar_r, th.radii.card, 0.7);
    let pad = (bar_h - th.spacing.button_height) * 0.5;
    let thumb_h = bar_h - pad * 2.0;
    let thumb = Rect::new(
        bar_r.x + pad,
        bar_r.y + pad,
        if compact { thumb_h } else { thumb_h * 16.0 / 9.0 },
        thumb_h,
    );
    art(p, s, now, thumb, th.list.row_radius);
    let tr = if compact {
        let small = th.spacing.tab_height.max(MIN_TOUCH_DP);
        let big = th.spacing.button_height;
        let play = Rect::new(bar_r.right() - pad - big, bar_r.y + pad, big, big);
        let like = Rect::new(play.x - th.spacing.pill_gap - small, play.y + (big - small) * 0.5, small, small);
        Transport {
            prev: Rect::new(0.0, 0.0, 0.0, 0.0),
            play,
            next: Rect::new(0.0, 0.0, 0.0, 0.0),
            like,
        }
    } else {
        let probe = transport_rects(s, 0.0, 0.0, None);
        let w = probe.like.right();
        transport_rects(s, bar_r.right() - pad - w, bar_r.y + pad, None)
    };
    let text_x = thumb.right() + g * 0.6;
    let text_w = (if compact { tr.like.x } else { tr.prev.x }) - text_x - g * 0.6;
    text(p, s, (text_x, thumb.y), &now.title, style(t.hint, t.bold, 0.97, text_w, 1));
    text(p, s, (text_x, thumb.y + line_h(s, t.hint)), &now.channel, style(t.hint, t.regular, 0.65, text_w, 1));
    if compact {
        for (rect, which, state) in [
            (tr.like, if now.liked { Icon::Liked } else { Icon::Like }, ChipState::Rest),
            (tr.play, Icon::Pause, ChipState::Focus),
        ] {
            chip(p, s, rect, state, th.accent);
            icon(p, rect, which, "", t.bold, chip_ink(s, state));
        }
        let dur = now.duration_s.unwrap_or(1).max(1);
        let track = Rect::new(bar_r.x + th.radii.card, bar_r.bottom() - th.list.bar_width * 0.5, bar_r.w - th.radii.card * 2.0, th.list.bar_width * 0.5);
        p.fill(track, track.h * 0.5, s.paper(0.15));
        p.fill(
            Rect::new(track.x, track.y, track.w * d.position_s as f32 / dur as f32, track.h),
            track.h * 0.5,
            s.paper(0.9),
        );
    } else {
        transport(p, s, &tr, now.liked);
        seek(p, s, d, text_x, thumb.bottom() - th.list.bar_width, text_w);
        hints(p, r, s, full, full.h - g * 0.3);
    }
}
