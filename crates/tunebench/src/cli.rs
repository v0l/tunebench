use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cmd {
    Version,
    Help,
    Check { subscriptions: PathBuf, all: bool },
    DbCheck,
    PlayCheck { video_id: String, seconds: Option<u64> },
}

pub const USAGE: &str = "usage:
  tunebench --version
  tunebench --help
  tunebench check <subscriptions file> [--all]
      headless: import the file into a temporary store, refresh one channel (or --all),
      resolve the oldest new track with yt-dlp and report; never touches your data
  tunebench db check
      open your store, run an integrity check and print what it holds
  tunebench play check <video id> [--seconds N]
      headless: resolve and play the track to a null sink, report time to first sound
      and the playback clock";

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
        ["play", "check", id] if video_id_ok(id) => Ok(Cmd::PlayCheck {
            video_id: id.to_string(),
            seconds: None,
        }),
        ["play", "check", id, "--seconds", n] if video_id_ok(id) => {
            let n: u64 = n
                .parse()
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| format!("--seconds wants a whole number above 0, got {n}"))?;
            Ok(Cmd::PlayCheck {
                video_id: id.to_string(),
                seconds: Some(n),
            })
        }
        [] => Err("the desktop window is not built yet; give a command".into()),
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
                seconds: Some(5)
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
            vec![],
        ] {
            assert!(p(&bad).is_err(), "{bad:?} should be refused");
        }
    }
}
