use glass_bench::core::settings::{Category, Row, Section, SettingsModel, Value};
use tunebench_core::config::{self, Key};
use tunebench_core::store::{Channel, Store};

pub const CHANNELS: &str = "channels";
pub const LIBRARY: &str = "library";
pub const AUDIO: &str = "audio";
pub const SEARCH: &str = "search";
pub const APPEARANCE: &str = "appearance";
pub const IMPORT: &str = "import";
pub const REFRESH: &str = "refresh";
pub const HEARD_BEFORE: &str = "heard_before";
pub const MARK_HEARD: &str = "mark_heard";
pub const RETRY_UNAVAILABLE: &str = "retry";
pub const EXPORT_LIKED: &str = "export_liked";
pub const OUTPUT: &str = "output";
pub const THEME: &str = "theme";
pub const VIDEO: &str = "video";
pub const DAY_MS: i64 = 86_400_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    pub channels: Vec<Channel>,
    pub unheard: std::collections::HashMap<String, usize>,
    pub query: String,
    pub oldest_unheard_ms: Option<i64>,
    pub now_ms: i64,
    pub cutoff_days: u32,
    pub cutoff_count: usize,
    pub last_refresh: String,
    pub next_refresh: String,
    pub outputs: Vec<String>,
    pub output: usize,
    pub liked: usize,
    pub import_path: String,
    pub theme: String,
    pub video: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    SetChannel { id: String, on: bool },
    Import,
    Refresh,
    CutoffDays(u32),
    MarkHeard,
    RetryUnavailable,
    ExportLiked,
    Output(usize),
    Theme(String),
    Video(bool),
}

pub fn date(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| ms.to_string())
}

pub fn cutoff_ms(f: &Facts) -> i64 {
    f.now_ms - i64::from(f.cutoff_days) * DAY_MS
}

pub fn max_cutoff_days(f: &Facts) -> u32 {
    f.oldest_unheard_ms
        .map(|o| ((f.now_ms - o).max(0) / DAY_MS + 1) as u32)
        .unwrap_or(1)
        .max(1)
}

pub fn matches(c: &Channel, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.is_empty()
        || c.title.to_lowercase().contains(&q)
        || c.handle
            .as_deref()
            .is_some_and(|h| h.to_lowercase().contains(&q))
}

pub fn model(f: &Facts) -> SettingsModel {
    let on = f.channels.iter().filter(|c| c.enabled).count();
    let shown: Vec<Row> = f
        .channels
        .iter()
        .filter(|c| matches(c, &f.query))
        .map(|c| {
            let unheard = f.unheard.get(&c.id).copied().unwrap_or(0);
            let detail = match (&c.refresh_error, c.handle.as_deref()) {
                (Some(e), _) => format!("{unheard} unheard, last refresh failed: {e}"),
                (None, Some(h)) => format!("{h}, {unheard} unheard"),
                (None, None) => format!("{unheard} unheard"),
            };
            Row::toggle(&c.id, &c.title, c.enabled).detail(&detail)
        })
        .collect();
    let mut channel_sections = vec![Section::new(
        "Find",
        vec![Row::custom(SEARCH, "Search channels")],
    )];
    channel_sections.push(Section::new(
        &format!("{} of {} shown, {on} on", shown.len(), f.channels.len()),
        if shown.is_empty() {
            vec![Row::info("none", "No channel matches", "")]
        } else {
            shown
        },
    ));
    let max_days = max_cutoff_days(f);
    let days = f.cutoff_days.min(max_days);
    let library = vec![
        Section::new(
            "Subscriptions",
            vec![
                Row::action(IMPORT, "Import subscriptions")
                    .detail(&format!(
                        "JSON list, Takeout subscriptions.csv or OPML at {}",
                        f.import_path
                    ))
                    .value("Import"),
                Row::action(REFRESH, "Refresh now")
                    .detail(&format!("Last {}, next {}", f.last_refresh, f.next_refresh))
                    .value("Refresh"),
            ],
        ),
        Section::new(
            "First run",
            vec![
                Row::number(
                    HEARD_BEFORE,
                    "Heard before, days ago",
                    days as f32,
                    0.0,
                    max_days as f32,
                    1.0,
                )
                .unit("d")
                .detail(&format!("Published before {}", date(cutoff_ms(f)))),
                Row::action(MARK_HEARD, "Mark them heard")
                    .detail(&format!("{} unheard tracks are older", f.cutoff_count))
                    .value("Mark"),
                Row::action(RETRY_UNAVAILABLE, "Retry unavailable tracks").value("Retry"),
            ],
        ),
        Section::new(
            "Liked",
            vec![
                Row::action(EXPORT_LIKED, "Export Liked")
                    .detail(&format!(
                        "{} {} as watch URLs",
                        f.liked,
                        if f.liked == 1 { "track" } else { "tracks" }
                    ))
                    .value("Export"),
            ],
        ),
    ];
    let outputs: Vec<&str> = f.outputs.iter().map(String::as_str).collect();
    SettingsModel::new(vec![
        Category::sections(CHANNELS, "Channels", channel_sections)
            .icon("C")
            .summary(&format!("{on} of {} on", f.channels.len())),
        Category::sections(LIBRARY, "Library", library)
            .icon("L")
            .summary("Import, refresh, first run"),
        Category::new(
            APPEARANCE,
            "Appearance",
            vec![
                Row::picker(
                    THEME,
                    "Theme",
                    &crate::theme::PRESETS,
                    presets_selected(f.theme.as_str()),
                )
                .detail("Colours and glass; the t key cycles them everywhere"),
            ],
        )
        .icon("P")
        .summary(&f.theme),
        Category::new(
            AUDIO,
            "Audio",
            vec![
                Row::toggle(VIDEO, "Play the video", f.video).detail(
                    "On by default; off plays audio only, which starts faster and uses less data",
                ),
                Row::picker(
                    OUTPUT,
                    "Output",
                    &outputs,
                    f.output.min(outputs.len().saturating_sub(1)),
                ),
            ],
        )
        .icon("A")
        .summary(outputs.get(f.output).copied().unwrap_or("System default")),
    ])
}

pub fn request(path: &str, value: Option<&Value>) -> Option<Request> {
    let (page, row) = path.rsplit_once('/')?;
    let top = page.split('/').next().unwrap_or(page);
    match (top, row, value) {
        (CHANNELS, SEARCH, _) => None,
        (CHANNELS, id, Some(Value::Bool(on))) => Some(Request::SetChannel {
            id: id.to_string(),
            on: *on,
        }),
        (LIBRARY, IMPORT, None) => Some(Request::Import),
        (LIBRARY, REFRESH, None) => Some(Request::Refresh),
        (LIBRARY, HEARD_BEFORE, Some(Value::Number(n))) => {
            Some(Request::CutoffDays(n.max(0.0) as u32))
        }
        (LIBRARY, MARK_HEARD, None) => Some(Request::MarkHeard),
        (LIBRARY, RETRY_UNAVAILABLE, None) => Some(Request::RetryUnavailable),
        (LIBRARY, EXPORT_LIKED, None) => Some(Request::ExportLiked),
        (AUDIO, OUTPUT, Some(Value::Index(i))) => Some(Request::Output(*i)),
        (AUDIO, VIDEO, Some(Value::Bool(on))) => Some(Request::Video(*on)),
        (APPEARANCE, THEME, Some(Value::Index(i))) => crate::theme::PRESETS
            .get(*i)
            .map(|p| Request::Theme(p.to_string())),
        _ => None,
    }
}

pub fn presets_selected(theme: &str) -> usize {
    crate::theme::PRESETS
        .iter()
        .position(|p| *p == theme)
        .unwrap_or(0)
}

pub fn facts_from(
    store: &Store,
    query: &str,
    cutoff_days: u32,
    now_ms: i64,
) -> Result<Facts, String> {
    let mut f = Facts {
        channels: store.channels()?,
        unheard: store.unheard_by_channel()?,
        query: query.to_string(),
        oldest_unheard_ms: store.oldest_unheard_ms()?,
        now_ms,
        cutoff_days,
        cutoff_count: 0,
        last_refresh: "never".into(),
        next_refresh: "after the first refresh".into(),
        outputs: vec!["System default".into()],
        output: 0,
        liked: store.liked()?.len(),
        import_path: String::new(),
        theme: config::get(store, Key::Theme)?,
        video: config::get(store, Key::PlayerVideo)? == "true",
    };
    f.cutoff_days = cutoff_days.min(max_cutoff_days(&f));
    f.cutoff_count = store.unheard_before(cutoff_ms(&f))?;
    Ok(f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_view::SettingsView;
    use glass_bench::core::input::{Button, Event, Point};
    use glass_bench::core::settings::RowKind;
    use glass_bench::{Gpu, Renderer};

    fn ch(id: &str, title: &str, handle: Option<&str>, on: bool) -> Channel {
        Channel {
            id: id.into(),
            title: title.into(),
            handle: handle.map(str::to_string),
            enabled: on,
            refreshed_ms: None,
            refresh_error: None,
        }
    }

    fn facts() -> Facts {
        Facts {
            channels: vec![
                ch("UCa", "Made Up Beats", Some("@madeup"), true),
                ch("UCb", "Cooking Show", None, false),
            ],
            unheard: [("UCa".to_string(), 12)].into_iter().collect(),
            query: String::new(),
            oldest_unheard_ms: Some(100 * DAY_MS),
            now_ms: 130 * DAY_MS,
            cutoff_days: 7,
            cutoff_count: 9,
            last_refresh: "5 min ago".into(),
            next_refresh: "in 47 min".into(),
            outputs: vec!["System default".into(), "USB DAC".into()],
            output: 1,
            liked: 3,
            import_path: "/tmp/subs.json".into(),
            theme: "cinema".into(),
            video: true,
        }
    }

    #[test]
    fn every_row_the_settings_hold_maps_to_a_request_and_nothing_else_does() {
        let f = facts();
        let m = model(&f);
        let expect = |path: &str, v: Option<Value>, r: Option<Request>| {
            assert!(m.row(path).is_some(), "{path} is missing from the model");
            assert_eq!(request(path, v.as_ref()), r, "{path}");
        };
        expect(
            "channels/UCb",
            Some(Value::Bool(true)),
            Some(Request::SetChannel {
                id: "UCb".into(),
                on: true,
            }),
        );
        expect("channels/search", None, None);
        expect("library/import", None, Some(Request::Import));
        expect("library/refresh", None, Some(Request::Refresh));
        expect(
            "library/heard_before",
            Some(Value::Number(30.0)),
            Some(Request::CutoffDays(30)),
        );
        expect("library/mark_heard", None, Some(Request::MarkHeard));
        expect("library/retry", None, Some(Request::RetryUnavailable));
        expect("library/export_liked", None, Some(Request::ExportLiked));
        expect(
            "audio/output",
            Some(Value::Index(1)),
            Some(Request::Output(1)),
        );
        expect(
            "appearance/theme",
            Some(Value::Index(2)),
            Some(Request::Theme("neon".into())),
        );
        expect("appearance/theme", Some(Value::Index(9)), None);
        assert_eq!(request("nowhere/x", None), None);
    }

    #[test]
    fn the_appearance_category_offers_the_theme_picker_with_the_stored_choice_selected() {
        let mut f = facts();
        f.theme = "flat".into();
        let m = model(&f);
        match &m.row("appearance/theme").unwrap().kind {
            RowKind::Picker { options, selected } => {
                assert_eq!(
                    options,
                    &crate::theme::PRESETS
                        .iter()
                        .map(|s| s.to_string())
                        .collect::<Vec<_>>()
                );
                assert_eq!(*selected, 1);
            }
            k => panic!("{k:?}"),
        }
        let cat = m.categories().iter().find(|c| c.id == APPEARANCE).unwrap();
        assert_eq!(cat.summary.as_deref(), Some("flat"));
    }

    #[test]
    fn the_theme_picker_lists_all_presets_without_truncation() {
        for (w, h) in [(1920.0, 1080.0), (784.0, 620.0)] {
            let mut r = Renderer::new(std::sync::Arc::new(Gpu::headless().unwrap())).unwrap();
            let mut v = SettingsView::with_look(facts(), w, h, crate::theme::look_for("flat"));
            v.open(APPEARANCE);
            for _ in 0..4 {
                v.frame(&mut r, w, h, 1.0 / 60.0);
            }
            let row = v.rect_of(glass_bench::widgets::settings::row_id(&format!(
                "{APPEARANCE}/{THEME}"
            )));
            let mut tap = |v: &mut SettingsView, x: f32, y: f32| {
                v.push(Event::PointerMoved(Point { x, y }));
                v.push(Event::PointerButton {
                    button: Button::Left,
                    down: true,
                });
                v.push(Event::PointerButton {
                    button: Button::Left,
                    down: false,
                });
                for _ in 0..4 {
                    v.frame(&mut r, w, h, 1.0 / 60.0);
                }
            };
            tap(&mut v, row.x + row.w * 0.5, row.y + row.h * 0.5);
            for (i, name) in crate::theme::PRESETS.iter().enumerate() {
                let opt = v.rect_of(glass_bench::widgets::settings::option_id(i));
                assert!(
                    opt.w > 0.0 && opt.x + opt.w <= w,
                    "option {name} fits at {w}x{h}, got {opt:?}"
                );
            }
        }
    }

    #[test]
    fn the_search_filters_channels_by_title_or_handle_and_says_how_many_are_on() {
        let mut f = facts();
        f.query = "MADE".into();
        let m = model(&f);
        assert!(m.row("channels/UCa").is_some());
        assert!(m.row("channels/UCb").is_none());
        f.query = "@madeup".into();
        assert!(model(&f).row("channels/UCa").is_some());
        f.query = "nothing like this".into();
        let m = model(&f);
        assert!(m.row("channels/none").is_some());
        assert_eq!(m.categories()[0].summary.as_deref(), Some("1 of 2 on"));
    }

    #[test]
    fn the_cutoff_slider_spans_back_to_the_oldest_unheard_track() {
        let f = facts();
        assert_eq!(max_cutoff_days(&f), 31);
        let m = model(&f);
        match &m.row("library/heard_before").unwrap().kind {
            RowKind::Number { value, max, .. } => {
                assert_eq!(*value, 7.0);
                assert_eq!(*max, 31.0);
            }
            k => panic!("{k:?}"),
        }
        assert_eq!(cutoff_ms(&f), 123 * DAY_MS);
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(20_438 * DAY_MS), "2025-12-16");
    }

    #[test]
    fn the_output_picker_lists_what_the_device_offers() {
        let m = model(&facts());
        match &m.row("audio/output").unwrap().kind {
            RowKind::Picker { options, selected } => {
                assert_eq!(
                    options,
                    &vec!["System default".to_string(), "USB DAC".to_string()]
                );
                assert_eq!(*selected, 1);
            }
            k => panic!("{k:?}"),
        }
    }
}
