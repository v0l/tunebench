use std::sync::Arc;

use glass_bench::core::gestures::{Pointer, PointerEvent};
use glass_bench::core::input::Point;
use glass_bench::core::scale::MIN_TOUCH_DP;
use glass_bench::render::Quality;
use glass_bench::render::governor::Ladder;
use glass_bench::{Gpu, Renderer, Skin, Theme};
use tunebench_ui::app::{Action, View};
use tunebench_ui::screen::{Model, NO_CHANNELS_HINT, Now, Row, Screen, VolumeModel, scale_for};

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
        volume: VolumeModel {
            value: 40,
            min: 0,
            max: 100,
            step: 5,
            muted: false,
        },
        view,
        now: now.then(|| Now {
            row: row(0),
            position_ms: 83_000,
            duration_ms: Some(296_000),
            from_liked: false,
            picture: None,
            video_on: true,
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
                    assert!(
                        !a.0.intersects(&b.0),
                        "{w}x{h} {view:?}: {a:?} overlaps {b:?}"
                    );
                }
                for (row, _) in &hits.rows {
                    assert!(!a.0.intersects(row), "{w}x{h} {view:?}: {a:?} covers a row");
                }
            }
            for (row, _) in &hits.rows {
                assert!(
                    row.right() <= w + 0.5 && row.x >= 0.0,
                    "{w}x{h} {view:?}: row {row:?} scrolls sideways"
                );
            }
        }
    }
}

#[test]
fn the_phone_layout_stays_inside_the_system_bars() {
    let mut r = renderer();
    let skin = Skin::new(Theme::cinema());
    let insets = [12.0, 96.0, 12.0, 72.0];
    for (w, h) in [(390.0, 844.0), (412.0, 900.0)] {
        for view in [View::Playing, View::Queue, View::Liked] {
            let mut screen = Screen::new(&skin);
            screen.set_insets_px(insets[0], insets[1], insets[2], insets[3]);
            let (_, hits) = screen.paint(&mut r, &skin, &model(view, 40, true), w, h);
            let all: Vec<_> = hits
                .buttons
                .iter()
                .map(|(r, _)| *r)
                .chain(hits.tabs.iter().map(|(r, _)| *r))
                .collect();
            assert!(!all.is_empty());
            for b in &all {
                assert!(
                    b.x >= insets[0] - 0.5
                        && b.y >= insets[1] - 0.5
                        && b.right() <= w - insets[2] + 0.5
                        && b.bottom() <= h - insets[3] + 0.5,
                    "{w}x{h} {view:?}: {b:?} enters a system bar"
                );
            }
        }
    }
}

#[test]
fn the_wide_layout_shows_the_queue_beside_now_playing_and_the_phone_layout_uses_tabs() {
    let mut r = renderer();
    let skin = Skin::new(Theme::cinema());
    let mut screen = Screen::new(&skin);
    let (_, wide) = screen.paint(
        &mut r,
        &skin,
        &model(View::Playing, 40, true),
        1280.0,
        800.0,
    );
    assert!(wide.tabs.is_empty());
    assert!(!wide.rows.is_empty());
    let play = wide
        .buttons
        .iter()
        .map(|(r, _)| r.x)
        .fold(f32::MAX, f32::min);
    assert!(wide.rows.iter().all(|(r, _)| r.x > play));
    let (_, phone) = screen.paint(&mut r, &skin, &model(View::Playing, 40, true), 390.0, 844.0);
    assert!(phone.rows.is_empty());
    assert!(phone.tabs.len() >= 3);
    let first = phone.tabs[0].0.y;
    assert!(
        phone
            .tabs
            .iter()
            .take(3)
            .all(|(r, _)| (r.y - first).abs() < 1.0),
        "phone tabs wrap: {:?}",
        phone.tabs
    );
    let (_, phone_q) = screen.paint(&mut r, &skin, &model(View::Queue, 40, true), 390.0, 844.0);
    assert!(!phone_q.rows.is_empty());
    assert!(
        phone_q
            .buttons
            .iter()
            .all(|(_, a)| *a == Action::OpenSettings)
    );
    assert!(
        phone
            .buttons
            .iter()
            .any(|(_, a)| *a == Action::OpenSettings)
    );
    assert!(wide.buttons.iter().any(|(_, a)| *a == Action::OpenSettings));
    for (w, h) in [(1280.0, 800.0), (390.0, 844.0)] {
        let (_, liked) = screen.paint(&mut r, &skin, &model(View::Liked, 40, true), w, h);
        for a in [Action::ExportLiked, Action::UnlikeCursor] {
            assert!(
                liked.buttons.iter().any(|(_, x)| *x == a),
                "{w}x{h}: no {a:?} button"
            );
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

fn first_row(hits: &tunebench_ui::screen::Hits) -> usize {
    hits.rows.iter().map(|(_, i)| *i).min().unwrap()
}

fn queue_screen(rows: usize) -> (Renderer, Skin, Screen, Model) {
    let skin = Skin::new(Theme::cinema());
    let screen = Screen::new(&skin);
    let mut m = model(View::Queue, rows, true);
    m.cursor = 1;
    (renderer(), skin, screen, m)
}

fn centre(hits: &tunebench_ui::screen::Hits) -> Point {
    let (r, _) = hits.rows[hits.rows.len() / 2];
    Point {
        x: r.x + r.w * 0.5,
        y: r.y + r.h * 0.5,
    }
}

fn settle(screen: &mut Screen) {
    for _ in 0..600 {
        screen.step(1.0 / 60.0);
    }
}

#[test]
fn the_wheel_scrolls_the_queue_list_and_the_cursor_row_stays_selected() {
    let (mut r, skin, mut screen, m) = queue_screen(200);
    let (_, hits) = screen.paint(&mut r, &skin, &m, 1280.0, 800.0);
    let before = first_row(&hits);
    screen.pointer(PointerEvent::Move(centre(&hits)));
    screen.pointer(PointerEvent::Wheel {
        dx: 0.0,
        dy: -6.0,
        lines: true,
    });
    settle(&mut screen);
    let (_, after) = screen.paint(&mut r, &skin, &m, 1280.0, 800.0);
    assert!(
        first_row(&after) > before,
        "wheel left the first row at {before}"
    );
    assert_eq!(m.cursor, 1);
    settle(&mut screen);
    let (_, later) = screen.paint(&mut r, &skin, &m, 1280.0, 800.0);
    assert_eq!(
        first_row(&later),
        first_row(&after),
        "the list snapped back to the cursor"
    );
}

#[test]
fn a_touch_drag_scrolls_and_a_fling_carries_further_then_stops() {
    let (mut r, skin, mut screen, m) = queue_screen(400);
    let (_, hits) = screen.paint(&mut r, &skin, &m, 390.0, 844.0);
    let start = centre(&hits);
    screen.pointer(PointerEvent::Down(start, Pointer::Touch));
    let mut y = start.y;
    for _ in 0..8 {
        y -= 20.0;
        screen.pointer(PointerEvent::Move(Point { x: start.x, y }));
        screen.step(1.0 / 120.0);
    }
    let dragged = screen.list_offset();
    assert!(dragged > 0.0, "a drag did not scroll");
    screen.pointer(PointerEvent::Up(Point { x: start.x, y }));
    settle(&mut screen);
    let flung = screen.list_offset();
    assert!(
        flung > dragged * 1.5,
        "the fling stopped at {flung}, drag was {dragged}"
    );
    screen.step(1.0 / 60.0);
    assert_eq!(screen.list_offset(), flung, "the fling never stops");
    let (_, after) = screen.paint(&mut r, &skin, &m, 390.0, 844.0);
    assert!(first_row(&after) > 1);
    assert_eq!(m.cursor, 1);
}

#[test]
fn a_picture_keeps_its_aspect_and_is_letterboxed_inside_the_area() {
    use glass_bench::Rect;
    use tunebench_ui::screen::contain;
    let area = Rect::new(10.0, 20.0, 400.0, 225.0);
    let wide = contain((1920, 1080), area);
    assert!((wide.w - 400.0).abs() < 0.01 && (wide.h - 225.0).abs() < 0.01);
    let square = contain((100, 100), area);
    assert!((square.w - 225.0).abs() < 0.01 && (square.h - 225.0).abs() < 0.01);
    assert!((square.x - (10.0 + (400.0 - 225.0) * 0.5)).abs() < 0.01);
    let tall = contain((90, 160), Rect::new(0.0, 0.0, 300.0, 300.0));
    assert!(tall.w < tall.h && tall.h <= 300.0 + 0.01);
}

#[test]
fn mid_scroll_stills() {
    let Ok(dir) = std::env::var("TB_STILLS") else {
        return;
    };
    for (w, h) in [(1280.0, 800.0), (390.0, 844.0)] {
        let (mut r, skin, mut screen, m) = queue_screen(300);
        let (_, hits) = screen.paint(&mut r, &skin, &m, w, h);
        screen.pointer(PointerEvent::Move(centre(&hits)));
        screen.pointer(PointerEvent::Wheel {
            dx: 0.0,
            dy: -9.0,
            lines: true,
        });
        for _ in 0..20 {
            screen.step(1.0 / 60.0);
        }
        let (p, _) = screen.paint(&mut r, &skin, &m, w, h);
        r.render(&p).unwrap();
        let (pw, ph, rgba) = r.read_rgba().unwrap();
        glass_bench::render::image_out::write_png(
            &std::path::Path::new(&dir).join(format!("scroll_{w}x{h}.png")),
            pw,
            ph,
            &rgba,
        )
        .unwrap();
    }
}

#[test]
fn the_last_row_reaches_the_anchor_line_and_a_long_queue_builds_only_the_rows_a_short_queue_builds()
{
    let rows = 5000;
    let (w, h) = (390.0, 844.0);
    let budget_ms = Ladder::new(Quality::High).interval_ms();
    let (mut r, skin, mut short_screen, short) = queue_screen(40);
    let (_, short_hits) = short_screen.paint(&mut r, &skin, &short, w, h);
    let (_, skin, mut screen, m) = queue_screen(rows);
    let t = std::time::Instant::now();
    let (_, hits) = screen.paint(&mut r, &skin, &m, w, h);
    let took = t.elapsed();
    assert!(
        short_hits.rows_built < 40,
        "the short queue fits the window, nothing to compare"
    );
    assert_eq!(
        hits.rows_built, short_hits.rows_built,
        "{rows} rows built {} rows, 40 rows built {} (paint took {took:?}, frame is {budget_ms} ms)",
        hits.rows_built, short_hits.rows_built
    );
    screen.pointer(PointerEvent::Move(centre(&hits)));
    screen.pointer(PointerEvent::Wheel {
        dx: 0.0,
        dy: -1.0e7,
        lines: false,
    });
    settle(&mut screen);
    let (_, end) = screen.paint(&mut r, &skin, &m, w, h);
    let last = end
        .rows
        .iter()
        .find(|(_, i)| *i == rows - 1)
        .expect("last row not reachable")
        .0;
    let list_top = end.rows.iter().map(|(r, _)| r.y).fold(f32::MAX, f32::min);
    assert!(
        last.y > list_top + last.h * 2.0,
        "the last row stops at the top of the list"
    );
    assert!(last.bottom() < h, "the last row is cut off");
}

fn playing(skin: &Skin) -> (Renderer, Screen, Model) {
    (renderer(), Screen::new(skin), model(View::Playing, 8, true))
}

#[test]
fn view_stills() {
    let Ok(dir) = std::env::var("TB_STILLS") else {
        return;
    };
    let skin = Skin::new(tunebench_ui::theme::look_for("cinema").theme);
    for (name, view) in [
        ("queue", View::Queue),
        ("liked", View::Liked),
        ("player", View::Playing),
    ] {
        for (w, h) in [(1280.0, 800.0), (390.0, 844.0)] {
            let mut r = renderer();
            let mut screen = Screen::new(&skin);
            let m = model(view, 12, true);
            screen.paint(&mut r, &skin, &m, w, h);
            for _ in 0..30 {
                screen.step(1.0 / 60.0);
            }
            let (p, _) = screen.paint(&mut r, &skin, &m, w, h);
            r.render(&p).unwrap();
            let (pw, ph, rgba) = r.read_rgba().unwrap();
            glass_bench::render::image_out::write_png(
                &std::path::Path::new(&dir).join(format!("{name}_{w}x{h}.png")),
                pw,
                ph,
                &rgba,
            )
            .unwrap();
        }
    }
}

#[test]
fn the_open_source_button_sits_on_the_now_playing_row_in_every_theme_at_every_size() {
    let mut r = renderer();
    for name in tunebench_ui::theme::PRESETS {
        let skin = Skin::new(tunebench_ui::theme::look_for(name).theme);
        for (w, h) in SIZES {
            let mut screen = Screen::new(&skin);
            let (_, hits) = screen.paint(&mut r, &skin, &model(View::Playing, 8, true), w, h);
            let source = hits
                .buttons
                .iter()
                .find(|(_, a)| *a == Action::OpenSource)
                .unwrap_or_else(|| panic!("{name} {w}x{h}: no open source button"))
                .0;
            let video = hits
                .buttons
                .iter()
                .find(|(_, a)| *a == Action::ToggleVideo)
                .unwrap()
                .0;
            let min = scale_for(w, h).px(MIN_TOUCH_DP) - 0.5;
            assert!(
                source.w >= min && source.h >= min,
                "{name} {w}x{h}: {source:?} under {min}"
            );
            assert!(
                source.x >= 0.0 && source.right() <= w + 0.5,
                "{name} {w}x{h}: {source:?} leaves the window sideways"
            );
            assert!(
                source.x >= video.right(),
                "{name} {w}x{h}: not after the video button"
            );
            assert!(
                (source.y - video.y).abs() < 1.0,
                "{name} {w}x{h}: not on the video button's row"
            );
            for (b, a) in &hits.buttons {
                if *a != Action::OpenSource {
                    assert!(
                        !b.intersects(&source),
                        "{name} {w}x{h}: {a:?} overlaps the button"
                    );
                }
            }
        }
    }
}

#[test]
fn the_volume_slider_is_a_touch_target_inside_the_window_clear_of_every_button_in_every_theme() {
    let mut r = renderer();
    for name in tunebench_ui::theme::PRESETS {
        let skin = Skin::new(tunebench_ui::theme::look_for(name).theme);
        for (w, h) in SIZES.into_iter().chain([(1280.0, 800.0), (390.0, 844.0)]) {
            let mut screen = Screen::new(&skin);
            let (_, hits) = screen.paint(&mut r, &skin, &model(View::Playing, 8, true), w, h);
            let hit = screen
                .volume_hit()
                .unwrap_or_else(|| panic!("{name} {w}x{h}: no slider"));
            let min = scale_for(w, h).px(MIN_TOUCH_DP) - 0.5;
            assert!(
                hit.h >= min,
                "{name} {w}x{h}: slider {hit:?} under {min} px"
            );
            assert!(
                hit.x >= 0.0 && hit.y >= 0.0 && hit.right() <= w + 0.5 && hit.bottom() <= h + 0.5,
                "{name} {w}x{h}: {hit:?} leaves the window"
            );
            for (b, a) in &hits.buttons {
                if *a != Action::ToggleMute {
                    assert!(
                        !b.intersects(&hit),
                        "{name} {w}x{h}: {a:?} overlaps the slider"
                    );
                }
            }
        }
    }
}

#[test]
fn dragging_the_slider_and_the_wheel_over_it_report_values_inside_its_range() {
    let skin = Skin::new(Theme::cinema());
    for (w, h) in [(1280.0, 800.0), (390.0, 844.0)] {
        let (mut r, mut screen, m) = playing(&skin);
        screen.paint(&mut r, &skin, &m, w, h);
        let hit = screen.volume_hit().unwrap();
        let y = hit.y + hit.h * 0.5;
        screen.pointer(PointerEvent::Move(Point { x: hit.x + 4.0, y }));
        screen.pointer(PointerEvent::Down(
            Point {
                x: hit.x + hit.w * 0.3,
                y,
            },
            Pointer::Mouse,
        ));
        let first = screen.take_volume().expect("press sets a value");
        screen.pointer(PointerEvent::Move(Point {
            x: hit.x + hit.w * 0.5,
            y,
        }));
        screen.pointer(PointerEvent::Move(Point {
            x: hit.x + hit.w * 0.9,
            y,
        }));
        let dragged = screen.take_volume().expect("drag sets a value");
        assert!(dragged > first, "{w}x{h}: {dragged} after {first}");
        screen.pointer(PointerEvent::Up(Point {
            x: hit.x + hit.w * 0.9,
            y,
        }));
        for _ in 0..30 {
            screen.pointer(PointerEvent::Wheel {
                dx: 0.0,
                dy: 1.0,
                lines: true,
            });
        }
        let top = screen.take_volume();
        assert!(
            top.is_none_or(|v| v <= m.volume.max),
            "{w}x{h}: wheel left the range"
        );
    }
}

#[test]
fn volume_stills() {
    let Ok(dir) = std::env::var("TB_STILLS") else {
        return;
    };
    for name in ["cinema", "compact"] {
        let skin = Skin::new(tunebench_ui::theme::look_for(name).theme);
        for (w, h) in [(1280.0, 800.0), (390.0, 844.0)] {
            let (mut r, mut screen, m) = playing(&skin);
            screen.paint(&mut r, &skin, &m, w, h);
            let hit = screen.volume_hit().unwrap();
            let at = Point {
                x: hit.x + hit.w * 0.4,
                y: hit.y + hit.h * 0.5,
            };
            screen.pointer(PointerEvent::Move(at));
            screen.pointer(PointerEvent::Down(at, Pointer::Mouse));
            for _ in 0..30 {
                screen.step(1.0 / 60.0);
            }
            let (p, _) = screen.paint(&mut r, &skin, &m, w, h);
            r.render(&p).unwrap();
            let (pw, ph, rgba) = r.read_rgba().unwrap();
            let file = format!("volume_{name}_{w}x{h}.png");
            glass_bench::render::image_out::write_png(
                &std::path::Path::new(&dir).join(file),
                pw,
                ph,
                &rgba,
            )
            .unwrap();
        }
    }
}
