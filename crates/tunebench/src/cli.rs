use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Id(String),
    Url(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cmd {
    Version,
    Help,
    Check {
        subscriptions: PathBuf,
        all: bool,
    },
    DbCheck,
    PlayCheck {
        target: Target,
        seconds: Option<u64>,
        from: Option<u64>,
    },
    PlayNext {
        first: String,
        next: String,
        seconds: u64,
        preload: bool,
    },
    PlayVideo {
        target: Target,
        audio_only: bool,
        area: Option<u32>,
        seconds: u64,
        switch: bool,
    },
    Import {
        file: PathBuf,
    },
    Refresh,
    Window {
        script: Option<String>,
    },
    LogPath,
    LogTail {
        lines: usize,
    },
    LogExport {
        to: PathBuf,
    },
    LogLevel {
        spec: Option<String>,
    },
    ConfigGet {
        key: Option<String>,
    },
    ConfigSet {
        key: String,
        value: String,
    },
    ConfigExport,
    ConfigImport {
        file: PathBuf,
    },
    LogCanary {
        secret: String,
        url: String,
    },
    LogStats,
}

pub const USAGE: &str = "usage:
  tunebench
      open the player window
  tunebench --script <steps>
      open the window and run steps such as key:space,type:mon,wait:3000,shot:/tmp/a.png,quit
  tunebench import <subscriptions file>
      add the channels from a JSON list, a Takeout subscriptions.csv or an OPML file
  tunebench refresh
      fetch the latest uploads of every channel that is switched on
  tunebench --version
  tunebench --help
  tunebench check <subscriptions file> [--all]
      headless: import the file into a temporary store, refresh one channel (or --all),
      resolve the oldest new track with yt-dlp and report; never touches your data
  tunebench db check
      open your store, run an integrity check and print what it holds
  tunebench play check <video id> [--seconds N] [--from N]
      headless: resolve and play the track to a null sink (from N seconds in), report
      time to first sound, the playback clock and whether the end was reached
  tunebench play check --url <http url> [--seconds N] [--from N]
      the same straight from a stream or manifest url, with no resolver and no yt-dlp;
      for a stream that stays up, like the public Mux test streams
  tunebench play video <video id> [--audio-only] [--area HEIGHT_PX] [--seconds N] [--switch]
      headless: resolve and play with the picture (or audio only) to a null sink, report time to
      first picture and first sound, the variant chosen for the area, and with --switch re-open
      in the other mode at the current position and report the gap
  tunebench play video --url <http url> [--audio-only] [--area HEIGHT_PX] [--seconds N] [--switch]
      the same straight from a stream or manifest url, with no resolver and no yt-dlp
  tunebench play next <first id> <next id> [--seconds N] [--no-preload]
      headless: play the first track N seconds (default 10) to a null sink, then advance to
      the next and report the time to its first sound, with the resolve preloaded or not
  tunebench log path
      print the log folder and the current log file
  tunebench log tail [N]
      print the last N lines of the current log (default 50)
  tunebench log export <file>
      write every kept log file, oldest first, into one file
  tunebench log stats
      measure the kept log (lines, bytes per line, lines per minute, largest
      minute and session) and print the rotation size and kept count derived from it
  tunebench log level [spec]
      print or set the stored log level (off, error, warn, info, debug, trace,
      or per module like info,lumina_video_core=debug); TUNEBENCH_LOG overrides it
  tunebench config get [key]
      print one setting, or every setting with its meaning
  tunebench config set <key> <value>
      change a setting in the store
  tunebench config export
      print every setting as key = \"value\" lines
  tunebench config import <file>
      read key = \"value\" lines into the store";

pub const DEFAULT_TAIL: usize = 50;
pub const PLAY_NEXT_SECONDS: u64 = 10;

pub fn parse(args: &[String]) -> Result<Cmd, String> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["--version"] | ["-V"] => Ok(Cmd::Version),
        ["--help"] | ["-h"] | ["help"] => Ok(Cmd::Help),
        ["check", file] if !file.starts_with('-') => Ok(Cmd::Check {
            subscriptions: PathBuf::from(file),
            all: false,
        }),
        ["check", file, "--all"] | ["check", "--all", file] if !file.starts_with('-') => {
            Ok(Cmd::Check {
                subscriptions: PathBuf::from(file),
                all: true,
            })
        }
        ["db", "check"] => Ok(Cmd::DbCheck),
        ["play", "check", "--url", url, rest @ ..] if stream_url_ok(url) => {
            let (seconds, from) = parse_play_range(rest, "play check")?;
            Ok(Cmd::PlayCheck {
                target: Target::Url(url.to_string()),
                seconds,
                from,
            })
        }
        ["play", "check", id, rest @ ..] if video_id_ok(id) => {
            let (seconds, from) = parse_play_range(rest, "play check")?;
            Ok(Cmd::PlayCheck {
                target: Target::Id(id.to_string()),
                seconds,
                from,
            })
        }
        ["play", "video", "--url", url, rest @ ..] if stream_url_ok(url) => {
            let (audio_only, area, seconds, switch) = parse_play_video(rest)?;
            Ok(Cmd::PlayVideo {
                target: Target::Url(url.to_string()),
                audio_only,
                area,
                seconds,
                switch,
            })
        }
        ["play", "video", id, rest @ ..] if video_id_ok(id) => {
            let (audio_only, area, seconds, switch) = parse_play_video(rest)?;
            Ok(Cmd::PlayVideo {
                target: Target::Id(id.to_string()),
                audio_only,
                area,
                seconds,
                switch,
            })
        }
        ["play", "next", first, next, rest @ ..] if video_id_ok(first) && video_id_ok(next) => {
            let mut seconds = None;
            let mut preload = true;
            let mut it = rest.iter();
            while let Some(flag) = it.next() {
                match *flag {
                    "--no-preload" if preload => preload = false,
                    "--seconds" if seconds.is_none() => {
                        let n = it.next().ok_or_else(|| format!("{flag} wants a number"))?;
                        seconds =
                            Some(n.parse::<u64>().ok().filter(|n| *n > 0).ok_or_else(|| {
                                format!("{flag} wants a whole number above 0, got {n}")
                            })?);
                    }
                    other => return Err(format!("unknown play next argument: {other}")),
                }
            }
            Ok(Cmd::PlayNext {
                first: first.to_string(),
                next: next.to_string(),
                seconds: seconds.unwrap_or(PLAY_NEXT_SECONDS),
                preload,
            })
        }
        ["import", file] if !file.starts_with('-') => Ok(Cmd::Import {
            file: PathBuf::from(file),
        }),
        ["refresh"] => Ok(Cmd::Refresh),
        ["log", "path"] => Ok(Cmd::LogPath),
        ["log", "stats"] => Ok(Cmd::LogStats),
        ["log", "tail"] => Ok(Cmd::LogTail {
            lines: DEFAULT_TAIL,
        }),
        ["log", "tail", n] => n
            .parse()
            .ok()
            .filter(|n| *n > 0)
            .map(|lines| Cmd::LogTail { lines })
            .ok_or_else(|| format!("log tail wants a whole number above 0, got {n}")),
        ["log", "export", to] if !to.starts_with('-') => Ok(Cmd::LogExport {
            to: PathBuf::from(to),
        }),
        ["log", "level"] => Ok(Cmd::LogLevel { spec: None }),
        ["log", "level", spec] if !spec.starts_with('-') => Ok(Cmd::LogLevel {
            spec: Some(spec.to_string()),
        }),
        ["config", "get"] => Ok(Cmd::ConfigGet { key: None }),
        ["config", "get", key] => Ok(Cmd::ConfigGet {
            key: Some(key.to_string()),
        }),
        ["config", "set", key, value] => Ok(Cmd::ConfigSet {
            key: key.to_string(),
            value: value.to_string(),
        }),
        ["config", "export"] => Ok(Cmd::ConfigExport),
        ["log", "canary", secret, url] => Ok(Cmd::LogCanary {
            secret: secret.to_string(),
            url: url.to_string(),
        }),
        ["config", "import", file] if !file.starts_with('-') => Ok(Cmd::ConfigImport {
            file: PathBuf::from(file),
        }),
        [] => Ok(Cmd::Window { script: None }),
        ["--script", steps] => Ok(Cmd::Window {
            script: Some(steps.to_string()),
        }),
        _ => Err(format!("unknown arguments: {}", a.join(" "))),
    }
}

pub fn video_id_ok(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn stream_url_ok(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

fn parse_play_range(rest: &[&str], cmd: &str) -> Result<(Option<u64>, Option<u64>), String> {
    let mut seconds = None;
    let mut from = None;
    let mut it = rest.iter();
    while let Some(flag) = it.next() {
        let slot = match *flag {
            "--seconds" if seconds.is_none() => &mut seconds,
            "--from" if from.is_none() => &mut from,
            other => return Err(format!("unknown {cmd} argument: {other}")),
        };
        let n = it.next().ok_or_else(|| format!("{flag} wants a number"))?;
        let n: u64 = n
            .parse()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("{flag} wants a whole number above 0, got {n}"))?;
        *slot = Some(n);
    }
    Ok((seconds, from))
}

fn parse_play_video(rest: &[&str]) -> Result<(bool, Option<u32>, u64, bool), String> {
    let (mut audio_only, mut switch, mut area, mut seconds) =
        (false, false, None, PLAY_NEXT_SECONDS);
    let mut it = rest.iter();
    while let Some(flag) = it.next() {
        let number = |it: &mut std::slice::Iter<&str>| -> Result<u64, String> {
            let n = it.next().ok_or_else(|| format!("{flag} wants a number"))?;
            n.parse::<u64>()
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| format!("{flag} wants a whole number above 0, got {n}"))
        };
        match *flag {
            "--audio-only" if !audio_only => audio_only = true,
            "--switch" if !switch => switch = true,
            "--area" if area.is_none() => area = Some(number(&mut it)? as u32),
            "--seconds" => seconds = number(&mut it)?,
            other => return Err(format!("unknown play video argument: {other}")),
        }
    }
    Ok((audio_only, area, seconds, switch))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &[&str]) -> Result<Cmd, String> {
        parse(&s.iter().map(|x| x.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn known_commands_parse() {
        assert_eq!(p(&["--version"]), Ok(Cmd::Version));
        assert_eq!(p(&["db", "check"]), Ok(Cmd::DbCheck));
        assert_eq!(
            p(&["check", "subs.json"]),
            Ok(Cmd::Check {
                subscriptions: "subs.json".into(),
                all: false
            })
        );
        assert_eq!(
            p(&["check", "--all", "subs.json"]),
            Ok(Cmd::Check {
                subscriptions: "subs.json".into(),
                all: true
            })
        );
        assert_eq!(
            p(&["play", "check", "PvXoR5-Opoo", "--seconds", "5"]),
            Ok(Cmd::PlayCheck {
                target: Target::Id("PvXoR5-Opoo".into()),
                seconds: Some(5),
                from: None,
            })
        );
        assert_eq!(
            p(&["play", "check", "PvXoR5-Opoo", "--from", "290"]),
            Ok(Cmd::PlayCheck {
                target: Target::Id("PvXoR5-Opoo".into()),
                seconds: None,
                from: Some(290),
            })
        );
        assert_eq!(
            p(&[
                "play",
                "check",
                "--url",
                "https://stream.mux.com/a.m3u8",
                "--seconds",
                "10"
            ]),
            Ok(Cmd::PlayCheck {
                target: Target::Url("https://stream.mux.com/a.m3u8".into()),
                seconds: Some(10),
                from: None,
            })
        );
        assert_eq!(
            p(&[
                "play",
                "video",
                "--url",
                "https://stream.mux.com/a.m3u8",
                "--seconds",
                "10"
            ]),
            Ok(Cmd::PlayVideo {
                target: Target::Url("https://stream.mux.com/a.m3u8".into()),
                audio_only: false,
                area: None,
                seconds: 10,
                switch: false,
            })
        );
        assert!(p(&["play", "check", "--url", "file:///tmp/a.m3u8"]).is_err());
        assert_eq!(p(&["log", "tail", "20"]), Ok(Cmd::LogTail { lines: 20 }));
        assert_eq!(
            p(&["log", "level", "debug"]),
            Ok(Cmd::LogLevel {
                spec: Some("debug".into())
            })
        );
        assert_eq!(
            p(&["config", "set", "volume", "40"]),
            Ok(Cmd::ConfigSet {
                key: "volume".into(),
                value: "40".into()
            })
        );
        assert_eq!(p(&["config", "export"]), Ok(Cmd::ConfigExport));
        assert_eq!(p(&[]), Ok(Cmd::Window { script: None }));
        assert_eq!(p(&["refresh"]), Ok(Cmd::Refresh));
        assert_eq!(
            p(&["import", "subs.csv"]),
            Ok(Cmd::Import {
                file: "subs.csv".into()
            })
        );
        assert_eq!(
            p(&["--script", "key:space,quit"]),
            Ok(Cmd::Window {
                script: Some("key:space,quit".into())
            })
        );
    }

    #[test]
    fn play_next_takes_two_ids_and_its_flags() {
        assert_eq!(
            p(&["play", "next", "a", "b", "--no-preload", "--seconds", "3"]),
            Ok(Cmd::PlayNext {
                first: "a".into(),
                next: "b".into(),
                seconds: 3,
                preload: false
            })
        );
        assert_eq!(
            p(&["play", "next", "a", "b"]),
            Ok(Cmd::PlayNext {
                first: "a".into(),
                next: "b".into(),
                seconds: PLAY_NEXT_SECONDS,
                preload: true
            })
        );
        assert!(p(&["play", "next", "a"]).is_err());
        assert!(p(&["play", "next", "a", "b", "--seconds", "0"]).is_err());
    }

    #[test]
    fn unknown_or_malformed_arguments_are_refused() {
        for bad in [
            vec!["--frobnicate"],
            vec!["db"],
            vec!["db", "check", "extra"],
            vec!["check"],
            vec!["check", "--all"],
            vec!["play", "check", "a/b"],
            vec!["play", "check", "x", "--seconds", "0"],
            vec!["play", "check", "x", "--seconds", "soon"],
            vec!["play", "check", "x", "--seconds"],
            vec!["play", "check", "x", "--seconds", "1", "--seconds", "2"],
            vec!["play", "check", "x", "--loud", "1"],
            vec!["import"],
            vec!["refresh", "now"],
            vec!["--script"],
            vec!["log"],
            vec!["log", "tail", "0"],
            vec!["log", "tail", "many"],
            vec!["log", "export"],
            vec!["log", "rotate"],
            vec!["config"],
            vec!["config", "set", "volume"],
            vec!["config", "import"],
            vec!["config", "wipe"],
            vec!["--log"],
            vec!["play"],
        ] {
            assert!(p(&bad).is_err(), "{bad:?} should be refused");
        }
    }
}
