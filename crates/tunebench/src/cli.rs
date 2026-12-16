use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cmd {
    Version,
    Help,
    Check { subscriptions: PathBuf, all: bool },
    DbCheck,
    PlayCheck { video_id: String, seconds: Option<u64>, from: Option<u64> },
    Import { file: PathBuf },
    Refresh,
    Window { script: Option<String> },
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
      time to first sound, the playback clock and whether the end was reached";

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
        ["play", "check", id, rest @ ..] if video_id_ok(id) => {
            let mut seconds = None;
            let mut from = None;
            let mut it = rest.iter();
            while let Some(flag) = it.next() {
                let slot = match *flag {
                    "--seconds" if seconds.is_none() => &mut seconds,
                    "--from" if from.is_none() => &mut from,
                    other => return Err(format!("unknown play check argument: {other}")),
                };
                let n = it.next().ok_or_else(|| format!("{flag} wants a number"))?;
                let n: u64 = n
                    .parse()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| format!("{flag} wants a whole number above 0, got {n}"))?;
                *slot = Some(n);
            }
            Ok(Cmd::PlayCheck {
                video_id: id.to_string(),
                seconds,
                from,
            })
        }
        ["import", file] if !file.starts_with('-') => Ok(Cmd::Import {
            file: PathBuf::from(file),
        }),
        ["refresh"] => Ok(Cmd::Refresh),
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
                video_id: "PvXoR5-Opoo".into(),
                seconds: Some(5),
                from: None,
            })
        );
        assert_eq!(
            p(&["play", "check", "PvXoR5-Opoo", "--from", "290"]),
            Ok(Cmd::PlayCheck {
                video_id: "PvXoR5-Opoo".into(),
                seconds: None,
                from: Some(290),
            })
        );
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
        ] {
            assert!(p(&bad).is_err(), "{bad:?} should be refused");
        }
    }
}
