use std::time::Duration;

pub const HUNG_FACTOR: u32 = 4;

pub const LITERAL_LIMITS: &[(&str, &str)] = &[
    (
        "HUNG_FACTOR",
        "a run that takes this many times the slowest run ever recorded of the same kind is treated as hung; the base is measured, only the margin is chosen",
    ),
    (
        "REOPENS_AFTER_REFUSAL",
        "googlevideo hands out signed links that serve only the first megabyte and then answer every later range with 403; measured 5 of 12 fresh links for one track, so a track is reopened on a fresh link up to this many times (a chance of 0.4 per try leaves 0.4 to the fourth power, about 3 in 100, failing all four)",
    ),
    (
        "BT709_FROM_HEIGHT",
        "colour matrix choice when the stream does not say: pictures below this height are BT.601 and the rest BT.709, the convention lumina uses for its own draw path",
    ),
    (
        "DEFAULT_TAIL",
        "lines printed by log tail when no count is given, a terminal screen",
    ),
    (
        "PLAY_NEXT_SECONDS",
        "seconds the first track plays in play next before it advances, a check length like the other play check flags",
    ),
    (
        "SEEK_STEP_S",
        "seek step of the comma and full stop keys, a design choice like a remote's skip button",
    ),
    (
        "VOLUME_STEPS_ACROSS",
        "number of key and wheel steps across the player's own volume range, a design choice; the step in player units is derived from the range",
    ),
    (
        "HINTS_SHOWN_SECONDS",
        "seconds the key bar stays after the last key or pointer activity, a design choice like a toast length",
    ),
    (
        "HINTS_FADE_SECONDS",
        "length of the key bar fade out, a design choice like the toast fade",
    ),
    ("DAY_MS", "milliseconds in a day, a unit fact"),
    (
        "BITS_PER_KILOBIT",
        "a unit fact: YouTube reports stream bitrate in bits per second and the resolved record keeps kilobits",
    ),
    (
        "MAX_LINK_REDRAWS",
        "a link drawn under a bad visitor id is refused past its first megabyte; 4 of 14 sampled ids were bad, so each redraw succeeds about 3 times in 4 and four redraws leave under 1 in 250 failing",
    ),
    (
        "MILLIS_PER_SECOND",
        "a unit fact: stream links expire in seconds and the record keeps milliseconds",
    ),
    (
        "PHONE_CANVAS_DP",
        "design canvas width of the phone layout in dp, scaled to the window",
    ),
    (
        "DESIGN_H_DP",
        "design canvas height of the wide layout in dp, scaled to the window",
    ),
    (
        "DESIGN_MIN_W_DP",
        "narrowest wide design canvas in dp before the layout scales down",
    ),
    (
        "ROOT",
        "navigation stack id of the settings root, an enum value",
    ),
    (
        "PAGE",
        "navigation stack id of a settings page, an enum value",
    ),
    ("H", "milliseconds in an hour, a unit fact"),
    (
        "MINUTES_PER_HOUR",
        "a unit fact; the log file holds an hour at the largest measured minute",
    ),
    (
        "DEFAULT_FEED_MAX_AGE_SECONDS",
        "the Cache-Control max-age the YouTube feeds answered with on 16 Dec 2026 (max-age=900), the wait used when no upload rate is measured yet",
    ),
    (
        "SECONDS_PER_MINUTE",
        "a unit fact; the refresh interval setting is in minutes and the feed answer is in seconds",
    ),
    (
        "DEFAULT_REFRESH_MINUTES",
        "the refresh_interval_minutes default, derived from the feeds own max-age answer divided by a minute",
    ),
    (
        "MINUTES_PER_DAY",
        "a unit fact; the kept log files hold a day of use at the measured rate",
    ),
    (
        "BURST_WINDOW",
        "one minute, the unit the log burst is measured in; rotation is an hour of the worst minute",
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Feed,
    Resolve,
    FirstSound,
    FirstSoundVideo,
}

impl Kind {
    pub const ALL: [Kind; 4] = [
        Kind::Feed,
        Kind::Resolve,
        Kind::FirstSound,
        Kind::FirstSoundVideo,
    ];

    pub fn first_sound(video: bool) -> Kind {
        if video {
            Kind::FirstSoundVideo
        } else {
            Kind::FirstSound
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Kind::Feed => "feed",
            Kind::Resolve => "resolve",
            Kind::FirstSound => "first_sound",
            Kind::FirstSoundVideo => "first_sound_video",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deadline {
    pub limit: Option<Duration>,
    pub slowest: Option<Duration>,
    pub samples: usize,
}

impl Deadline {
    pub fn from_history(history: &[Duration]) -> Deadline {
        Deadline::from_slowest(history.iter().max().copied(), history.len())
    }

    pub fn from_slowest(slowest: Option<Duration>, samples: usize) -> Deadline {
        Deadline {
            limit: slowest.map(|s| s * HUNG_FACTOR),
            slowest,
            samples,
        }
    }

    pub fn describe(&self) -> String {
        match (self.limit, self.slowest) {
            (Some(l), Some(s)) => format!(
                "{} ms ({HUNG_FACTOR} x the slowest of {} recorded runs, {} ms)",
                l.as_millis(),
                self.samples,
                s.as_millis()
            ),
            _ => "none yet (no run recorded, waiting for the child to finish)".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_video_start_is_judged_by_video_history_and_an_audio_start_by_audio_history() {
        assert_eq!(Kind::first_sound(true), Kind::FirstSoundVideo);
        assert_eq!(Kind::first_sound(false), Kind::FirstSound);
        let keys: Vec<&str> = Kind::ALL.iter().map(|k| k.key()).collect();
        let mut unique = keys.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(
            keys.len(),
            unique.len(),
            "every kind keeps its own history: {keys:?}"
        );
        let audio = Deadline::from_history(&[Duration::from_millis(560)]);
        let video = Deadline::from_history(&[Duration::from_millis(7000)]);
        assert!(video.limit > audio.limit);
        assert!(Duration::from_millis(7000) > audio.limit.unwrap());
    }

    #[test]
    fn the_deadline_comes_from_the_slowest_recorded_run() {
        let d = Deadline::from_history(&[Duration::from_millis(1700), Duration::from_millis(2100)]);
        assert_eq!(d.limit, Some(Duration::from_millis(2100) * HUNG_FACTOR));
        assert!(d.describe().contains("2100 ms"), "{}", d.describe());
    }

    #[test]
    fn with_no_history_there_is_no_deadline() {
        let d = Deadline::from_history(&[]);
        assert_eq!(d.limit, None);
        assert!(d.describe().contains("none yet"));
    }

    #[test]
    fn every_literal_limit_in_the_workspace_is_in_the_allowlist() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let names: Vec<&str> = LITERAL_LIMITS.iter().map(|(n, _)| *n).collect();
        let mut files = Vec::new();
        for krate in std::fs::read_dir(&crates).unwrap() {
            let src = krate.unwrap().path().join("src");
            if let Ok(rd) = std::fs::read_dir(&src) {
                files.extend(rd.map(|e| e.unwrap().path()));
            }
        }
        assert!(files.len() > 10, "scanned only {} files", files.len());
        for path in files {
            let text = std::fs::read_to_string(&path).unwrap();
            let text = text.split("#[cfg(test)]").next().unwrap_or("");
            for line in text.lines() {
                let t = line.trim_start();
                let Some(rest) = t
                    .strip_prefix("pub const ")
                    .or_else(|| t.strip_prefix("const "))
                else {
                    continue;
                };
                let name = rest.split(':').next().unwrap_or("").trim();
                let ty = rest.split(':').nth(1).unwrap_or("").trim_start();
                let numeric = [
                    "u8", "u16", "u32", "u64", "usize", "i32", "i64", "f32", "f64", "Duration",
                ]
                .iter()
                .any(|n| ty.starts_with(n));
                let fixture = path
                    .file_name()
                    .is_some_and(|f| f.to_string_lossy().contains("tests"));
                if numeric && !fixture {
                    assert!(
                        names.contains(&name),
                        "{}: numeric constant {name} is a literal limit without a reason in LITERAL_LIMITS",
                        path.display()
                    );
                }
            }
        }
    }
}
