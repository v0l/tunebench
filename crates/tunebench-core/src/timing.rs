use std::time::Duration;

pub const HUNG_FACTOR: u32 = 4;

pub const LITERAL_LIMITS: &[(&str, &str)] = &[
    (
        "HUNG_FACTOR",
        "a run that takes this many times the slowest run ever recorded of the same kind is treated as hung; the base is measured, only the margin is chosen",
    ),
    (
        "REOPENS_AFTER_REFUSAL",
        "googlevideo refuses single requests with 403 (measured 2 of about 45 opens, 0 of 30 repeats on the same URLs), so one fresh resolve and reopen is tried before a track is shown as unavailable",
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Feed,
    Resolve,
    FirstSound,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Feed => "feed",
            Kind::Resolve => "resolve",
            Kind::FirstSound => "first_sound",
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
    fn every_literal_limit_in_the_crate_is_in_the_allowlist() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let names: Vec<&str> = LITERAL_LIMITS.iter().map(|(n, _)| *n).collect();
        for entry in std::fs::read_dir(&src).unwrap() {
            let path = entry.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let text = text.split("#[cfg(test)]").next().unwrap_or("");
            for line in text.lines() {
                let t = line.trim_start();
                let Some(rest) = t.strip_prefix("pub const ").or_else(|| t.strip_prefix("const ")) else {
                    continue;
                };
                let name = rest.split(':').next().unwrap_or("").trim();
                let ty = rest.split(':').nth(1).unwrap_or("").trim_start();
                let numeric = ["u8", "u16", "u32", "u64", "usize", "i32", "i64", "f32", "f64", "Duration"]
                    .iter()
                    .any(|n| ty.starts_with(n));
                let fixture = path.file_name().is_some_and(|f| f.to_string_lossy().contains("tests"));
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
