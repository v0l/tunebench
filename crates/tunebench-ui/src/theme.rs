use glass_bench::core::Color;
use glass_bench::ui::{
    FrameStyleOverride, Framed, Fx, Insets, Look, Stack, Surface, SurfaceStyle, Theme, Tone,
};

pub const PRESETS: [&str; 5] = ["cinema", "flat", "neon", "daylight", "compact"];

pub fn theme_for(name: &str) -> Theme {
    match name {
        "flat" => {
            let day = Theme::daylight();
            Theme::cinema()
                .with_name("flat")
                .with_colours(day.paper, day.ink, day.accent)
        }
        "neon" => neon_theme(),
        "daylight" => Theme::daylight(),
        "compact" => compact(),
        _ => Theme::cinema(),
    }
}

pub fn look_for(name: &str) -> Look {
    let mut look = match name {
        "flat" => flat(),
        "neon" => neon(),
        _ => Look::from_theme(theme_for(name)),
    };
    look.theme = theme_for(name);
    look
}

pub fn next(name: &str) -> String {
    let i = PRESETS.iter().position(|p| *p == name).unwrap_or(0);
    PRESETS[(i + 1) % PRESETS.len()].to_string()
}

trait Named {
    fn with_name(self, name: &'static str) -> Theme;
    fn with_colours(self, paper: Color, ink: Color, accent: Color) -> Theme;
}

impl Named for Theme {
    fn with_name(mut self, name: &'static str) -> Theme {
        self.name = name;
        self
    }

    fn with_colours(mut self, paper: Color, ink: Color, accent: Color) -> Theme {
        self.paper = paper;
        self.ink = ink;
        self.accent = accent;
        self
    }
}

fn flat() -> Look {
    let solid = |a: f32| {
        Stack::new()
            .with(Fx::Fill { tone: Tone::Ink, a })
            .with(Fx::Border {
                tone: Tone::Paper,
                w: 1.0,
                a: 0.3,
                grow: 0.0,
            })
    };
    let mut look = Look::from_theme(Theme::cinema());
    look.set(Surface::Panel, SurfaceStyle::new(solid(0.96)));
    look.set(Surface::Overlay, SurfaceStyle::new(solid(0.98)));
    look.set(
        Surface::Raised,
        SurfaceStyle::new(solid(0.9)).focus(
            Stack::new()
                .with(Fx::Fill {
                    tone: Tone::Ink,
                    a: 0.9,
                })
                .with(Fx::Border {
                    tone: Tone::Accent,
                    w: 3.0,
                    a: 1.0,
                    grow: 0.0,
                }),
        ),
    );
    let ring = Stack::new().with(paper(0.9)).with(Fx::Border {
        tone: Tone::Accent,
        w: 2.0,
        a: 1.0,
        grow: 0.0,
    });
    for s in [Surface::Row, Surface::Pill, Surface::Field] {
        let rest = look.style(s).rest;
        look.set(s, SurfaceStyle::new(rest).focus(ring).pointer_focus(ring));
    }
    look
}

fn neon() -> Look {
    let glow = |a: f32, blur: f32| {
        Stack::new()
            .with(Fx::Glow {
                tone: Tone::Accent,
                a,
                blur,
                grow: 2.0,
            })
            .with(Fx::Fill {
                tone: Tone::Accent,
                a: 0.9,
            })
    };
    let mut look = Look::from_theme(Theme::cinema());
    for s in [Surface::Row, Surface::Pill, Surface::Field] {
        let rest = look.style(s).rest;
        look.set(
            s,
            SurfaceStyle::new(rest)
                .focus(glow(0.9, 44.0))
                .pointer_focus(glow(0.9, 44.0)),
        );
    }
    look.set(
        Surface::Panel,
        SurfaceStyle::new(
            Stack::new()
                .with(Fx::Blur {
                    amount: 1.0,
                    tone: Tone::Ink,
                    tint: 0.55,
                })
                .with(Fx::Gradient {
                    from: Tone::Accent,
                    to: Tone::Paper,
                    a: 0.08,
                    angle: 160.0,
                })
                .with(Fx::Border {
                    tone: Tone::Accent,
                    w: 1.5,
                    a: 0.5,
                    grow: 0.0,
                }),
        ),
    );
    look
}

fn paper(a: f32) -> Fx {
    Fx::Fill {
        tone: Tone::Paper,
        a,
    }
}

fn neon_theme() -> Theme {
    let green = Color::new(0.2, 0.95, 0.75, 1.0);
    let mut t = Theme::cinema();
    t.name = "neon";
    t.accent = green;
    t.glass.tint = 0.03;
    t.glass.ring_alpha = 0.35;
    t.glass.ring_width = 2.0;
    t.focus.glow_alpha = 0.55;
    t.focus.tab_glow_blur = 44.0;
    t.focus.button_glow_alpha = 0.7;
    t.card.dim = 0.2;
    t.card.accent_ring_alpha = 0.7;
    t.list.zebra_alpha = 0.09;
    t.list.focus_glow = 26.0;
    t.segmented.track_dark = 0.5;
    t.segmented.selected_ring_alpha = 0.8;
    t.segmented.focus_glow = 0.8;
    t.text_input.underline_height = 2.0;
    t.text_input.glow_blur = 30.0;
    t.slider.fill_alpha = 1.0;
    t.slider.thumb_d = 20.0;
    t.chart.bar_alpha = 0.95;
    t
}

fn compact() -> Theme {
    let mut t = Theme::cinema();
    t.name = "compact";
    t.radii.panel = 10.0;
    t.radii.card = 6.0;
    t.radii.skeleton = 6.0;
    t.settings.row_h = 40.0;
    t.settings.gap = 2.0;
    t.settings.column_gap = 12.0;
    t.settings.search_gap = 6.0;
    t.spacing.tab_height = 56.0;
    t.spacing.button_height = 56.0;
    t.spacing.button_pad = 24.0;
    t.spacing.small_radius = 2.0;
    t.type_scale.title = 26.0;
    t.type_scale.hint = 20.0;
    t.toast.radius = 8.0;
    t.toast.pad = 12.0;
    for part in [
        Framed::Panel,
        Framed::Card,
        Framed::Skeleton,
        Framed::TextInput,
        Framed::Segmented,
        Framed::Toast,
        Framed::Settings,
    ] {
        let o = t.frames.get_mut(part);
        o.radius = Some(if matches!(part, Framed::Segmented | Framed::Toast) {
            8.0
        } else {
            6.0
        });
    }
    t.frames.panel.pad = Some(Insets::all(10.0));
    t.frames.text_input.pad = Some(Insets::all(10.0));
    t.frames.text_input.min_height = Some(36.0);
    t.frames.segmented.pad = Some(Insets::all(8.0));
    t.frames.segmented.min_height = Some(40.0);
    t.frames.toast.pad = Some(Insets::all(12.0));
    t.frames.settings.gap = Some(2.0);
    t.frames.settings.min_height = Some(40.0);
    let _ = FrameStyleOverride::NONE;
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_has_a_look_and_the_cycle_walks_all_of_them() {
        for p in PRESETS.iter() {
            let theme = theme_for(p);
            assert_eq!(theme.name, *p, "preset {p} renders its own theme");
            let look = look_for(p);
            assert_eq!(
                look.theme.name, *p,
                "the look for {p} carries its own theme"
            );
        }
        let mut name = "cinema".to_string();
        let mut seen = vec![name.clone()];
        for _ in 0..PRESETS.len() {
            let n = next(&name);
            seen.push(n.clone());
            name = n;
        }
        assert_eq!(
            seen,
            ["cinema", "flat", "neon", "daylight", "compact", "cinema"].map(String::from)
        );
        assert_eq!(next("nonsense"), "flat");
    }

    #[test]
    fn compact_shrinks_rows_paddings_and_rounding_instead_of_only_colours() {
        let c = compact();
        let base = Theme::cinema();
        assert!(c.settings.row_h < base.settings.row_h);
        assert!(c.settings.gap < base.settings.gap);
        assert!(c.radii.card < base.radii.card);
        assert!(c.radii.panel < base.radii.panel);
        assert!(
            c.frames.text_input.radius.unwrap_or(0.0)
                < base.frames.text_input.radius.unwrap_or(f32::INFINITY)
        );
        assert!(c.spacing.tab_height < base.spacing.tab_height);
        assert!(c.spacing.button_height < base.spacing.button_height);
        assert!(c.type_scale.title < base.type_scale.title);
        assert!(c.toast.pad < base.toast.pad);
        assert_eq!(c.paper, base.paper);
        assert_eq!(c.ink, base.ink);
    }

    #[test]
    fn flat_and_neon_build_their_surfaces_their_own_way() {
        for p in ["flat", "neon"] {
            assert!(
                look_for(p).style(Surface::Panel) != Look::cinema().style(Surface::Panel),
                "{p} does not just recolour cinema"
            );
        }
    }
}
