use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line<'a> {
    pub at_ms: i64,
    pub bytes: usize,
    pub text: &'a str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Volume {
    pub lines: usize,
    pub bytes: usize,
    pub span: Duration,
    pub sessions: usize,
    pub bytes_per_line: f64,
    pub lines_per_minute: f64,
    pub largest_session_bytes: usize,
    pub largest_minute_bytes: usize,
}

pub const SESSION_MARK: &str = " starting: ";
pub const BURST_WINDOW: Duration = Duration::from_secs(60);

pub fn stamp_ms(line: &str) -> Option<i64> {
    let inner = line.strip_prefix('[')?.split(']').next()?;
    chrono::DateTime::parse_from_str(inner, "%Y-%m-%d %H:%M:%S%.f %:z")
        .ok()
        .map(|d| d.timestamp_millis())
}

pub fn lines(text: &str) -> Vec<Line<'_>> {
    let mut out: Vec<Line> = Vec::new();
    for l in text.split_inclusive('\n') {
        match stamp_ms(l) {
            Some(at_ms) => out.push(Line {
                at_ms,
                bytes: l.len(),
                text: l,
            }),
            None => {
                if let Some(last) = out.last_mut() {
                    last.bytes += l.len();
                }
            }
        }
    }
    out
}

pub fn volume(text: &str) -> Option<Volume> {
    let ls = lines(text);
    let first = ls.first()?.at_ms;
    let last = ls.last()?.at_ms;
    let bytes: usize = ls.iter().map(|l| l.bytes).sum();
    let mut sessions: Vec<usize> = Vec::new();
    for l in &ls {
        if l.text.contains(SESSION_MARK) || sessions.is_empty() {
            sessions.push(0);
        }
        if let Some(s) = sessions.last_mut() {
            *s += l.bytes;
        }
    }
    let mut largest_minute = 0;
    let mut start = 0;
    let mut in_window = 0;
    let minute_ms = BURST_WINDOW.as_millis() as i64;
    for l in &ls {
        in_window += l.bytes;
        while ls[start].at_ms + minute_ms <= l.at_ms {
            in_window -= ls[start].bytes;
            start += 1;
        }
        largest_minute = largest_minute.max(in_window);
    }
    let span = Duration::from_millis((last - first).max(0) as u64);
    let minutes = span.as_secs_f64() / 60.0;
    Some(Volume {
        lines: ls.len(),
        bytes,
        span,
        sessions: sessions.len(),
        bytes_per_line: bytes as f64 / ls.len() as f64,
        lines_per_minute: if minutes > 0.0 {
            ls.len() as f64 / minutes
        } else {
            ls.len() as f64
        },
        largest_session_bytes: sessions.into_iter().max().unwrap_or(0),
        largest_minute_bytes: largest_minute,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "[2026-12-16 13:00:00.000000 +00:00] INFO [a] x.rs:1: tunebench 0.1.0 revision r starting: window\n\
[2026-12-16 13:00:10.000000 +00:00] INFO [a] x.rs:2: crash in thread\n   0: frame\n   1: frame\n\
[2026-12-16 13:01:30.000000 +00:00] INFO [a] x.rs:3: tunebench 0.1.0 revision r starting: refresh\n\
[2026-12-16 13:02:00.000000 +00:00] INFO [a] x.rs:4: done\n";

    #[test]
    fn continuation_lines_belong_to_the_entry_above_and_sessions_split_at_starting() {
        let ls = lines(LOG);
        assert_eq!(ls.len(), 4);
        assert!(ls[1].bytes > ls[1].text.len());
        let v = volume(LOG).unwrap();
        assert_eq!(v.lines, 4);
        assert_eq!(v.bytes, LOG.len());
        assert_eq!(v.sessions, 2);
        assert_eq!(v.span, Duration::from_secs(120));
        assert_eq!(v.lines_per_minute, 2.0);
        assert_eq!(v.largest_session_bytes, ls[0].bytes + ls[1].bytes);
        assert_eq!(v.largest_minute_bytes, ls[0].bytes + ls[1].bytes);
        assert!(volume("").is_none());
        assert_eq!(stamp_ms("no stamp"), None);
    }
}
