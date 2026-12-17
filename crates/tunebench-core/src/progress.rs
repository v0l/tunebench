use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    position_ms: i64,
    since: Instant,
}

impl Progress {
    pub fn new(position_ms: i64, now: Instant) -> Progress {
        Progress {
            position_ms,
            since: now,
        }
    }

    pub fn see(&mut self, position_ms: i64, now: Instant) {
        if position_ms != self.position_ms {
            self.position_ms = position_ms;
            self.since = now;
        }
    }

    pub fn restart(&mut self, now: Instant) {
        self.since = now;
    }

    pub fn position_ms(&self) -> i64 {
        self.position_ms
    }

    pub fn stalled_for(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.since)
    }

    pub fn stalled(&self, now: Instant, limit: Option<Duration>) -> bool {
        limit.is_some_and(|l| self.stalled_for(now) > l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_that_stops_moving_is_stalled_only_after_the_measured_limit() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut p = Progress::new(0, t0);
        p.see(500, t0 + ms(500));
        p.see(500, t0 + ms(900));
        assert!(!p.stalled(t0 + ms(1000), Some(ms(600))));
        assert!(p.stalled(t0 + ms(1200), Some(ms(600))));
        assert!(!p.stalled(t0 + ms(9000), None));
        p.restart(t0 + ms(1200));
        assert!(!p.stalled(t0 + ms(1700), Some(ms(600))));
        p.see(700, t0 + ms(1700));
        assert_eq!(p.position_ms(), 700);
        assert_eq!(p.stalled_for(t0 + ms(1800)), ms(100));
    }
}
