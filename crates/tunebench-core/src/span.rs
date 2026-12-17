use std::time::Instant;

#[must_use]
pub struct Span {
    what: String,
    started: Instant,
    level: Option<log::Level>,
    done: bool,
}

impl Span {
    pub fn start(what: impl Into<String>) -> Span {
        let what = what.into();
        log::info!("{what}: start");
        Span {
            what,
            started: Instant::now(),
            level: None,
            done: false,
        }
    }

    pub fn with_level(mut self, level: log::Level) -> Span {
        self.level = Some(level);
        self
    }

    fn done_level(&self) -> log::Level {
        self.level.unwrap_or(log::Level::Info)
    }

    pub fn elapsed_ms(&self) -> u128 {
        self.started.elapsed().as_millis()
    }

    pub fn ok(mut self, detail: &str) {
        self.done = true;
        log::log!(
            self.done_level(),
            "{}: done in {} ms{}{detail}",
            self.what,
            self.elapsed_ms(),
            if detail.is_empty() { "" } else { ", " }
        );
    }

    pub fn fail(mut self, cause: &str) {
        self.done = true;
        log::warn!(
            "{}: failed after {} ms: {cause}",
            self.what,
            self.elapsed_ms()
        );
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        if !self.done {
            log::log!(
                self.done_level(),
                "{}: abandoned after {} ms",
                self.what,
                self.elapsed_ms()
            );
        }
    }
}
