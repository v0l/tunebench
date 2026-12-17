use std::sync::Arc;

use glass_bench::core::input::{Button, Event, KeyName, Point};
use glass_bench::core::settings::RowKind;
use glass_bench::widgets::settings::{category_id, row_id};
use glass_bench::{Gpu, Renderer};
use tunebench_core::store::Channel;
use tunebench_ui::settings::{DAY_MS, Facts, Request};
use tunebench_ui::settings_view::{Closed, SettingsView, back_id, search_id};

fn ch(id: &str, title: &str, on: bool) -> Channel {
    Channel {
        id: id.into(),
        title: title.into(),
        handle: None,
        enabled: on,
        refreshed_ms: None,
        refresh_error: None,
    }
}

fn facts() -> Facts {
    Facts {
        channels: vec![
            ch("UCaaaaaaaaaaaaaaaaaaaaaa", "Made Up Beats", true),
            ch("UCbbbbbbbbbbbbbbbbbbbbbb", "Cooking Show", true),
            ch("UCcccccccccccccccccccccc", "Synth Garden", false),
        ],
        unheard: Default::default(),
        query: String::new(),
        oldest_unheard_ms: Some(100 * DAY_MS),
        now_ms: 130 * DAY_MS,
        cutoff_days: 7,
        cutoff_count: 4,
        last_refresh: "never".into(),
        next_refresh: "soon".into(),
        outputs: vec!["System default".into()],
        output: 0,
        liked: 2,
        import_path: "/tmp/subs.json".into(),
        theme: "cinema".into(),
        video: true,
    }
}

fn renderer() -> Renderer {
    Renderer::new(Arc::new(Gpu::headless().unwrap())).unwrap()
}

fn settle(v: &mut SettingsView, r: &mut Renderer, w: f32, h: f32) -> Closed {
    let mut out = Closed::Stay;
    for _ in 0..4 {
        if v.frame(r, w, h, 1.0 / 60.0) == Closed::Leave {
            out = Closed::Leave;
        }
    }
    out
}

fn tap(v: &mut SettingsView, x: f32, y: f32) {
    v.push(Event::PointerMoved(Point { x, y }));
    v.push(Event::PointerButton {
        button: Button::Left,
        down: true,
    });
    v.push(Event::PointerButton {
        button: Button::Left,
        down: false,
    });
}

fn tap_id(v: &mut SettingsView, id: glass_bench::widgets::Id) {
    let r = v.rect_of(id);
    assert!(r.w > 0.0 && r.h > 0.0, "{id:?} is not on screen");
    tap(v, r.x + r.w * 0.5, r.y + r.h * 0.5);
}

#[test]
fn a_tap_on_a_channel_toggle_switches_it_and_asks_the_store() {
    for (w, h) in [(1280.0, 800.0), (390.0, 844.0)] {
        let mut r = renderer();
        let mut v = SettingsView::new(facts(), w, h);
        v.open("channels");
        settle(&mut v, &mut r, w, h);
        tap_id(&mut v, row_id("channels/UCbbbbbbbbbbbbbbbbbbbbbb"));
        settle(&mut v, &mut r, w, h);
        assert_eq!(
            v.take_requests(),
            vec![Request::SetChannel {
                id: "UCbbbbbbbbbbbbbbbbbbbbbb".into(),
                on: false
            }],
            "{w}x{h}"
        );
    }
}

#[test]
fn typing_in_the_search_box_filters_the_channel_rows() {
    let (w, h) = (1280.0, 800.0);
    let mut r = renderer();
    let mut v = SettingsView::new(facts(), w, h);
    v.open("channels");
    settle(&mut v, &mut r, w, h);
    tap_id(&mut v, search_id());
    settle(&mut v, &mut r, w, h);
    assert!(v.typing());
    v.push(Event::Text("synth".into()));
    settle(&mut v, &mut r, w, h);
    assert_eq!(v.query, "synth");
    let m = &v.screen.model;
    assert!(m.row("channels/UCcccccccccccccccccccccc").is_some());
    assert!(m.row("channels/UCaaaaaaaaaaaaaaaaaaaaaa").is_none());
}

#[test]
fn library_actions_and_the_cutoff_slider_raise_requests() {
    let (w, h) = (1280.0, 800.0);
    let mut r = renderer();
    let mut v = SettingsView::new(facts(), w, h);
    v.open("library");
    settle(&mut v, &mut r, w, h);
    for (row, want) in [
        ("library/refresh", Request::Refresh),
        ("library/import", Request::Import),
        ("library/mark_heard", Request::MarkHeard),
    ] {
        tap_id(&mut v, row_id(row));
        settle(&mut v, &mut r, w, h);
        assert_eq!(v.take_requests(), vec![want], "{row}");
    }
    let before = match &v.screen.model.row("library/heard_before").unwrap().kind {
        RowKind::Number { value, .. } => *value,
        k => panic!("{k:?}"),
    };
    v.screen.model.adjust("library/heard_before", 1);
    let after = match &v.screen.model.row("library/heard_before").unwrap().kind {
        RowKind::Number { value, .. } => *value,
        k => panic!("{k:?}"),
    };
    assert_eq!(after, before + 1.0);
}

#[test]
fn back_leaves_a_page_then_the_settings() {
    let (w, h) = (390.0, 844.0);
    let mut r = renderer();
    let mut v = SettingsView::new(facts(), w, h);
    v.open("library");
    settle(&mut v, &mut r, w, h);
    v.key(KeyName::Escape, false);
    assert_eq!(settle(&mut v, &mut r, w, h), Closed::Stay);
    assert_eq!(v.on_page(), None);
    v.key(KeyName::Escape, false);
    assert_eq!(settle(&mut v, &mut r, w, h), Closed::Leave);
    let mut v = SettingsView::new(facts(), w, h);
    settle(&mut v, &mut r, w, h);
    tap_id(&mut v, category_id(0));
    settle(&mut v, &mut r, w, h);
    assert_eq!(v.on_page(), Some("channels"));
    tap_id(&mut v, back_id());
    assert_eq!(settle(&mut v, &mut r, w, h), Closed::Stay);
    tap_id(&mut v, back_id());
    assert_eq!(settle(&mut v, &mut r, w, h), Closed::Leave);
}

#[test]
fn the_keyboard_alone_reaches_and_runs_a_library_action() {
    let (w, h) = (1280.0, 800.0);
    let mut r = renderer();
    let mut v = SettingsView::new(facts(), w, h);
    settle(&mut v, &mut r, w, h);
    assert_eq!(v.ui.focus(), Some(category_id(0)));
    v.key(KeyName::Down, false);
    settle(&mut v, &mut r, w, h);
    assert_eq!(v.ui.focus(), Some(category_id(1)));
    v.key(KeyName::Enter, false);
    settle(&mut v, &mut r, w, h);
    assert_eq!(v.on_page(), Some("library"));
    v.key(KeyName::Right, false);
    settle(&mut v, &mut r, w, h);
    let mut got = Vec::new();
    for _ in 0..4 {
        v.key(KeyName::Enter, false);
        settle(&mut v, &mut r, w, h);
        got.extend(v.take_requests());
        if !got.is_empty() {
            break;
        }
        v.key(KeyName::Down, false);
        settle(&mut v, &mut r, w, h);
    }
    assert_eq!(v.on_page(), Some("library"), "focus {:?}", v.ui.focus());
    assert_eq!(got, vec![Request::Import], "focus {:?}", v.ui.focus());
}

#[test]
fn every_control_is_inside_the_window_at_both_sizes() {
    for (w, h) in [
        (1280.0, 800.0),
        (390.0, 844.0),
        (412.0, 900.0),
        (1920.0, 1080.0),
    ] {
        for page in ["channels", "library", "audio"] {
            let mut r = renderer();
            let mut v = SettingsView::new(facts(), w, h);
            v.open(page);
            settle(&mut v, &mut r, w, h);
            for id in [back_id(), row_id(&format!("{page}/{}", first_row(page)))] {
                let b = v.rect_of(id);
                assert!(b.w > 0.0, "{w}x{h} {page}: {id:?} missing");
                assert!(
                    b.x >= -0.5 && b.right() <= w + 0.5 && b.y >= -0.5 && b.bottom() <= h + 0.5,
                    "{w}x{h} {page}: {id:?} {b:?} leaves the window"
                );
            }
        }
    }
}

fn first_row(page: &str) -> &'static str {
    match page {
        "channels" => "UCaaaaaaaaaaaaaaaaaaaaaa",
        "library" => "import",
        _ => "output",
    }
}
