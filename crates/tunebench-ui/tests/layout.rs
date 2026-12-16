use std::sync::Arc;

use glass_bench::core::scale::MIN_TOUCH_DP;
use glass_bench::{Gpu, Renderer, Skin, Theme};
use tunebench_ui::app::{Action, View};
use tunebench_ui::screen::{Model, NO_CHANNELS_HINT, Now, Row, Screen, scale_for};

pub const SIZES: [(f32, f32); 5] = [
    (1280.0, 800.0),
    (1920.0, 1080.0),
    (1280.0, 720.0),
    (390.0, 844.0),
    (412.0, 900.0),
];

fn row(i: usize) -> Row {
    Row {
        title: format!("Made Up Artist {i} - A Rather Long Track Title That Has To Be Cut"),
        channel: "Made Up Beats".into(),
        published_ms: i as i64 * 86_400_000,
        thumb: None,
        liked: i.is_multiple_of(3),
        unavailable: i == 4,
    }
}

fn model(view: View, rows: usize, now: bool) -> Model {
    model_with(view, rows, now, None)
}

fn model_with(view: View, rows: usize, now: bool, status: Option<&str>) -> Model {
    Model {
        view,
        now: now.then(|| Now {
            row: row(0),
            position_ms: 83_000,
            duration_ms: Some(296_000),
            from_liked: false,
        }),
        rows: (0..rows).map(row).collect(),
        cursor: 1.min(rows.saturating_sub(1)),
        unheard: rows * 25,
        liked: rows * 3,
        paused: false,
        now_ms: rows as i64 * 86_400_000,
        status: status.map(str::to_string),
    }
}

fn renderer() -> Renderer {
    Renderer::new(Arc::new(Gpu::headless().unwrap())).unwrap()
}

#[test]
fn every_control_fits_the_window_and_is_a_full_touch_target_at_every_size() {
    let mut r = renderer();
    let skin = Skin::new(Theme::cinema());
    for (w, h) in SIZES {
        let min = scale_for(w, h).px(MIN_TOUCH_DP) - 0.5;
        for view in [View::Playing, View::Queue, View::Liked] {
            let mut screen = Screen::new(&skin);
            let (_, hits) = screen.paint(&mut r, &skin, &model(view, 40, true), w, h);
            let all: Vec<_> = hits
                .buttons
                .iter()
                .map(|(r, _)| *r)
                .chain(hits.tabs.iter().map(|(r, _)| *r))
                .collect();
            for b in &all {
                assert!(
                    b.x >= 0.0 && b.y >= 0.0 && b.right() <= w + 0.5 && b.bottom() <= h + 0.5,
                    "{w}x{h} {view:?}: {b:?} leaves the window"
                );
                assert!(b.h >= min, "{w}x{h} {view:?}: {b:?} is under {min} px tall");
            }
            for (i, a) in hits.buttons.iter().enumerate() {
                for b in hits.buttons.iter().skip(i + 1) {
                    assert!(!a.0.intersects(&b.0), "{w}x{h} {view:?}: {a:?} overlaps {b:?}");
                }
                for (row, _) in &hits.rows {
                    assert!(!a.0.intersects(row), "{w}x{h} {view:?}: {a:?} covers a row");
                }
            }
            for (row, _) in &hits.rows {
                assert!(row.right() <= w + 0.5 && row.x >= 0.0, "{w}x{h} {view:?}: row {row:?} scrolls sideways");
            }
        }
    }
}

#[test]
fn the_wide_layout_shows_the_queue_beside_now_playing_and_the_phone_layout_uses_tabs() {
    let mut r = renderer();
    let skin = Skin::new(Theme::cinema());
    let mut screen = Screen::new(&skin);
    let (_, wide) = screen.paint(&mut r, &skin, &model(View::Playing, 40, true), 1280.0, 800.0);
    assert!(wide.tabs.is_empty());
    assert!(!wide.rows.is_empty());
    let play = wide.buttons.iter().map(|(r, _)| r.x).fold(f32::MAX, f32::min);
    assert!(wide.rows.iter().all(|(r, _)| r.x > play));
    let (_, phone) = screen.paint(&mut r, &skin, &model(View::Playing, 40, true), 390.0, 844.0);
    assert!(phone.rows.is_empty());
    assert!(phone.tabs.len() >= 3);
    let first = phone.tabs[0].0.y;
    assert!(
        phone.tabs.iter().take(3).all(|(r, _)| (r.y - first).abs() < 1.0),
        "phone tabs wrap: {:?}",
        phone.tabs
    );
    let (_, phone_q) = screen.paint(&mut r, &skin, &model(View::Queue, 40, true), 390.0, 844.0);
    assert!(!phone_q.rows.is_empty());
    assert!(phone_q.buttons.iter().all(|(_, a)| *a == Action::OpenSettings));
    assert!(phone.buttons.iter().any(|(_, a)| *a == Action::OpenSettings));
    assert!(wide.buttons.iter().any(|(_, a)| *a == Action::OpenSettings));
    for (w, h) in [(1280.0, 800.0), (390.0, 844.0)] {
        let (_, liked) = screen.paint(&mut r, &skin, &model(View::Liked, 40, true), w, h);
        for a in [Action::ExportLiked, Action::UnlikeCursor] {
            assert!(liked.buttons.iter().any(|(_, x)| *x == a), "{w}x{h}: no {a:?} button");
        }
    }
}

#[test]
fn an_empty_store_says_to_import_and_lays_out_at_every_size() {
    let mut r = renderer();
    let skin = Skin::new(Theme::cinema());
    for (w, h) in SIZES {
        for view in [View::Playing, View::Queue, View::Liked] {
            let mut screen = Screen::new(&skin);
            let (_, hits) = screen.paint(
                &mut r,
                &skin,
                &model_with(view, 0, false, Some(NO_CHANNELS_HINT)),
                w,
                h,
            );
            assert!(hits.rows.is_empty());
            assert!(
                hits.buttons.iter().all(|(_, a)| *a == Action::OpenSettings),
                "{w}x{h} {view:?}: {:?}",
                hits.buttons
            );
        }
    }
}
