use std::ops::RangeInclusive;
use std::path::Path;
use std::sync::OnceLock;

use crate::store::{Result, Store};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Volume,
    AudioOutput,
    ImportPath,
    LogLevel,
    LogKeepFiles,
    RefreshIntervalMinutes,
    Theme,
    PlayerVideo,
}

pub const ALL: [Key; 8] = [
    Key::Volume,
    Key::AudioOutput,
    Key::ImportPath,
    Key::LogLevel,
    Key::LogKeepFiles,
    Key::RefreshIntervalMinutes,
    Key::Theme,
    Key::PlayerVideo,
];

static VOLUME_RANGE: OnceLock<RangeInclusive<u32>> = OnceLock::new();

pub fn register_volume_range(range: RangeInclusive<u32>) {
    let _ = VOLUME_RANGE.set(range);
}

pub fn volume_range() -> RangeInclusive<u32> {
    VOLUME_RANGE.get().cloned().unwrap_or(0..=0)
}

pub const THEMES: [&str; 5] = ["cinema", "flat", "neon", "daylight", "compact"];

pub const SEED_FILE: &str = "tunebench.toml.seed";
pub const SEEDED_KEY: &str = "seeded_from";
pub const LEVELS: [&str; 6] = ["off", "error", "warn", "info", "debug", "trace"];

impl Key {
    pub fn name(self) -> &'static str {
        match self {
            Key::Volume => "player.volume",
            Key::AudioOutput => "audio_output",
            Key::ImportPath => "import_path",
            Key::LogLevel => "log_level",
            Key::LogKeepFiles => "log_keep_files",
            Key::RefreshIntervalMinutes => "refresh_interval_minutes",
            Key::Theme => "theme",
            Key::PlayerVideo => "player.video",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Key::Volume => {
                "player volume within the player's own range; the default is the top of that range, so the system mixer stays the level control until you turn the app down"
            }
            Key::AudioOutput => {
                "audio output device id from the Audio settings, empty for the system default"
            }
            Key::ImportPath => "subscriptions file that Import in settings reads",
            Key::LogLevel => {
                "log level: off, error, warn, info, debug or trace, or a module spec like info,lumina_video_core=debug"
            }
            Key::LogKeepFiles => {
                "rotated log files to keep; empty means derived from the measured log (see tunebench log stats)"
            }
            Key::RefreshIntervalMinutes => {
                "minutes to wait between refreshes when no upload rate is measured yet; the feeds Cache-Control max-age wins when it says less, and the length of the last refresh keeps a slow refresh from overlapping"
            }
            Key::Theme => "colour theme: cinema, flat, neon, daylight or compact",
            Key::PlayerVideo => {
                "play the video with the sound, true by default; false plays audio only, which saves bandwidth and starts faster"
            }
        }
    }

    pub fn default_value(self) -> String {
        match self {
            Key::Volume => volume_range().end().to_string(),
            Key::AudioOutput | Key::ImportPath | Key::LogKeepFiles => String::new(),
            Key::LogLevel => "info".to_string(),
            Key::RefreshIntervalMinutes => crate::refresh::DEFAULT_REFRESH_MINUTES.to_string(),
            Key::Theme => THEMES[0].to_string(),
            Key::PlayerVideo => "true".to_string(),
        }
    }

    pub fn parse(name: &str) -> std::result::Result<Key, String> {
        ALL.into_iter().find(|k| k.name() == name).ok_or_else(|| {
            format!(
                "unknown setting {name}; known: {}",
                ALL.map(Key::name).join(", ")
            )
        })
    }

    pub fn check(self, value: &str) -> std::result::Result<(), String> {
        match self {
            Key::Volume => {
                let range = volume_range();
                value
                    .parse::<u32>()
                    .ok()
                    .filter(|v| range.contains(v))
                    .map(|_| ())
                    .ok_or_else(|| {
                        format!(
                            "player.volume wants a whole number from {} to {} (the player's own range), got {value:?}",
                            range.start(),
                            range.end()
                        )
                    })
            }
            Key::LogLevel => level_ok(value),
            Key::LogKeepFiles if value.is_empty() => Ok(()),
            Key::LogKeepFiles => value
                .parse::<usize>()
                .ok()
                .filter(|v| *v > 0)
                .map(|_| ())
                .ok_or_else(|| format!("log_keep_files wants a whole number above 0, or empty for the measured value, got {value:?}")),
            Key::AudioOutput | Key::ImportPath => Ok(()),
            Key::PlayerVideo => match value {
                "true" | "false" => Ok(()),
                _ => Err(format!("player.video wants true or false, got {value:?}")),
            },
            Key::Theme if THEMES.contains(&value) => Ok(()),
            Key::Theme => Err(format!(
                "theme wants one of {}, got {value:?}",
                THEMES.join(", ")
            )),
            Key::RefreshIntervalMinutes => value
                .parse::<u32>()
                .ok()
                .filter(|m| *m > 0)
                .map(|_| ())
                .ok_or_else(|| {
                    format!(
                        "refresh_interval_minutes wants a whole number of minutes above 0, got {value:?}"
                    )
                }),
        }
    }
}

pub fn level_ok(spec: &str) -> std::result::Result<(), String> {
    let bad: Vec<&str> = spec
        .split(',')
        .map(|part| part.rsplit('=').next().unwrap_or(part).trim())
        .filter(|l| !LEVELS.contains(&l.to_ascii_lowercase().as_str()))
        .collect();
    match (spec.trim().is_empty(), bad.is_empty()) {
        (false, true) => Ok(()),
        _ => Err(format!(
            "log level {spec:?} is not one of {} (optionally per module, like info,lumina_video_core=debug)",
            LEVELS.join(", ")
        )),
    }
}

pub fn get(store: &Store, key: Key) -> Result<String> {
    Ok(store
        .setting(key.name())?
        .unwrap_or_else(|| key.default_value().to_string()))
}

pub fn set(store: &Store, key: Key, value: &str) -> Result<()> {
    key.check(value)?;
    store.set_setting(key.name(), value)
}

pub fn export(store: &Store) -> Result<String> {
    let mut out = String::new();
    for k in ALL {
        out.push_str(&format!(
            "# {}\n{} = {}\n",
            k.about(),
            k.name(),
            quote(&get(store, k)?)
        ));
    }
    Ok(out)
}

fn quote(v: &str) -> String {
    format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
}

fn unquote(v: &str) -> std::result::Result<String, String> {
    let v = v.trim();
    let inner = v
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .ok_or_else(|| format!("value {v} must be in double quotes"))?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push(chars.next().ok_or("value ends with a lone backslash")?),
            '"' => return Err(format!("value {v} has an unescaped quote")),
            c => out.push(c),
        }
    }
    Ok(out)
}

pub fn parse(text: &str) -> std::result::Result<Vec<(Key, String)>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (k, v) = line
            .split_once('=')
            .ok_or_else(|| format!("line {}: expected key = \"value\"", n + 1))?;
        let key = Key::parse(k.trim()).map_err(|e| format!("line {}: {e}", n + 1))?;
        let value = unquote(v).map_err(|e| format!("line {}: {e}", n + 1))?;
        key.check(&value)
            .map_err(|e| format!("line {}: {e}", n + 1))?;
        out.push((key, value));
    }
    Ok(out)
}

pub fn import(store: &Store, text: &str) -> Result<usize> {
    let pairs = parse(text)?;
    for (k, v) in &pairs {
        store.set_setting(k.name(), v)?;
    }
    Ok(pairs.len())
}

pub fn seed_once(store: &Store, dir: &Path) -> Result<Option<usize>> {
    let file = dir.join(SEED_FILE);
    if store.setting(SEEDED_KEY)?.is_some() || !file.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&file)
        .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let n = import(store, &text)?;
    store.set_setting(SEEDED_KEY, &file.to_string_lossy())?;
    Ok(Some(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(d: &Path) -> Store {
        register_volume_range(0..=100);
        Store::open(&d.join("t.db")).unwrap()
    }

    #[test]
    fn the_default_volume_is_the_top_of_the_range_the_player_registers() {
        register_volume_range(0..=100);
        assert_eq!(
            Key::Volume.default_value(),
            volume_range().end().to_string()
        );
        assert_ne!(Key::Volume.default_value(), "0");
    }

    #[test]
    fn every_key_has_a_name_a_description_and_a_valid_default() {
        for k in ALL {
            assert_eq!(Key::parse(k.name()), Ok(k));
            assert!(!k.about().is_empty());
            k.check(&k.default_value()).unwrap();
        }
    }

    #[test]
    fn the_theme_key_defaults_to_cinema_and_refuses_unknown_names() {
        let d = tempfile::tempdir().unwrap();
        let s = store(d.path());
        assert_eq!(get(&s, Key::Theme).unwrap(), "cinema");
        for t in THEMES {
            set(&s, Key::Theme, t).unwrap();
            assert_eq!(get(&s, Key::Theme).unwrap(), t);
        }
        assert!(set(&s, Key::Theme, "neon-ish").is_err());
        set(&s, Key::Theme, "neon").unwrap();
    }

    #[test]
    fn set_refuses_bad_values_and_unknown_keys_name_the_key() {
        let d = tempfile::tempdir().unwrap();
        let s = store(d.path());
        assert!(set(&s, Key::Volume, "101").is_err());
        assert!(set(&s, Key::LogLevel, "loud").is_err());
        set(&s, Key::LogLevel, "info,lumina_video_core=debug").unwrap();
        let e = Key::parse("colour").unwrap_err();
        assert!(e.contains("colour") && e.contains("volume"), "{e}");
        assert_eq!(get(&s, Key::Volume).unwrap(), "100");
    }

    #[test]
    fn export_then_import_round_trips_through_a_second_store() {
        let d = tempfile::tempdir().unwrap();
        let a = store(d.path());
        set(&a, Key::Volume, "40").unwrap();
        set(&a, Key::ImportPath, "/tmp/a \"b\".json").unwrap();
        let text = export(&a).unwrap();
        let e = tempfile::tempdir().unwrap();
        let b = store(e.path());
        assert_eq!(import(&b, &text).unwrap(), ALL.len());
        for k in ALL {
            assert_eq!(get(&b, k).unwrap(), get(&a, k).unwrap(), "{}", k.name());
        }
        assert!(parse("player.volume = 40").is_err());
        assert!(parse("loudness = \"3\"").unwrap_err().contains("line 1"));
    }

    #[test]
    fn the_seed_file_is_read_once_and_left_in_place() {
        let d = tempfile::tempdir().unwrap();
        let s = store(d.path());
        assert_eq!(seed_once(&s, d.path()).unwrap(), None);
        std::fs::write(d.path().join(SEED_FILE), "player.volume = \"30\"\n").unwrap();
        assert_eq!(seed_once(&s, d.path()).unwrap(), Some(1));
        assert_eq!(get(&s, Key::Volume).unwrap(), "30");
        set(&s, Key::Volume, "70").unwrap();
        assert_eq!(seed_once(&s, d.path()).unwrap(), None);
        assert_eq!(get(&s, Key::Volume).unwrap(), "70");
        assert!(d.path().join(SEED_FILE).exists());
    }
}
