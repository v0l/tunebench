use std::time::Duration;

use crate::net::agent;
use crate::timing::Deadline;
use crate::ytdlp::{self, Resolved};

const REFUSAL_STATUSES: [u16; 3] = [401, 403, 410];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    Served,
    Refused(u16),
    NotProbed,
}

pub fn is_refusal(status: u16) -> bool {
    REFUSAL_STATUSES.contains(&status)
}

fn ranged(
    agent: &ureq::Agent,
    resolved: &Resolved,
    first: u64,
) -> Option<ureq::http::Response<ureq::Body>> {
    let mut request = agent
        .get(&resolved.url)
        .header("Range", format!("bytes={first}-{first}"));
    for (name, value) in &resolved.headers {
        if !name.eq_ignore_ascii_case("range") {
            request = request.header(name, value);
        }
    }
    let response = request.call().ok()?;
    log::info!(
        "probe track={} byte={first} status={} host={}",
        resolved.video_id,
        response.status().as_u16(),
        ytdlp::url_host(&resolved.url)
    );
    Some(response)
}

fn total_bytes(response: &ureq::http::Response<ureq::Body>) -> Option<u64> {
    response
        .headers()
        .get("content-range")?
        .to_str()
        .ok()?
        .rsplit('/')
        .next()?
        .trim()
        .parse()
        .ok()
}

pub fn byte_offset(pos_ms: i64, resolved: &Resolved, total: Option<u64>) -> Option<u64> {
    if let Some(kbps) = resolved.bitrate_kbps {
        return Some((pos_ms as f64 * kbps / 8.0) as u64);
    }
    let duration = resolved.duration?.as_millis() as f64;
    let total = total?;
    (duration > 0.0).then_some((total as f64 * pos_ms as f64 / duration) as u64)
}

pub fn probe_at(resolved: &Resolved, pos_ms: i64, limit: Option<Duration>) -> Probe {
    if pos_ms <= 0
        || !resolved.url.starts_with("http")
        || (resolved.bitrate_kbps.is_none() && resolved.duration.is_none())
    {
        return Probe::NotProbed;
    }
    let agent = agent(&Deadline {
        limit,
        slowest: None,
        samples: 0,
    });
    let mut total = None;
    if resolved.bitrate_kbps.is_none() {
        let Some(first) = ranged(&agent, resolved, 0) else {
            return Probe::NotProbed;
        };
        let status = first.status().as_u16();
        if is_refusal(status) {
            return Probe::Refused(status);
        }
        total = total_bytes(&first);
    }
    let Some(offset) = byte_offset(pos_ms, resolved, total) else {
        return Probe::NotProbed;
    };
    let offset = total.map_or(offset, |t| offset.min(t.saturating_sub(1)));
    let Some(response) = ranged(&agent, resolved, offset) else {
        return Probe::NotProbed;
    };
    let status = response.status().as_u16();
    if is_refusal(status) {
        Probe::Refused(status)
    } else {
        Probe::Served
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Open,
    ResolveAgain { attempt: u32, line: String },
    GiveUp(String),
}

pub fn vet_reopen(
    resolved: &Resolved,
    attempt: u32,
    at_ms: i64,
    limit: Option<Duration>,
) -> Verdict {
    let Probe::Refused(status) = probe_at(resolved, at_ms, limit) else {
        return Verdict::Open;
    };
    let cause = refusal_cause(at_ms, status);
    match ytdlp::reopen_attempt(attempt, at_ms, at_ms) {
        Some(next) => Verdict::ResolveAgain {
            attempt: next,
            line: ytdlp::reopen_line(
                &resolved.video_id,
                next,
                at_ms,
                &cause,
                Some(ytdlp::url_host(&resolved.url)),
            ),
        },
        None => Verdict::GiveUp(cause),
    }
}

pub fn refusal_cause(pos_ms: i64, status: u16) -> String {
    format!(
        "probe at {pos_ms} ms refused with HTTP status {status}, the url will not serve the position"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_refusal_cause_carries_the_status_the_reopen_line_prints() {
        let cause = refusal_cause(64_993, 403);
        assert_eq!(ytdlp::refusal_status(&cause), Some(403));
        assert!(ytdlp::link_gave_out(&cause));
    }

    #[test]
    fn a_position_of_zero_or_a_local_file_is_not_probed() {
        let r = ytdlp::direct("https://h.example/v?sig=SECRET", false);
        assert_eq!(probe_at(&r, 0, None), Probe::NotProbed);
        let local = ytdlp::direct("/tmp/a.webm", false);
        assert_eq!(probe_at(&local, 5_000, None), Probe::NotProbed);
    }

    #[test]
    fn the_offset_follows_the_bitrate_or_the_fraction_of_the_duration() {
        let mut r = ytdlp::direct("https://h.example/v", false);
        r.bitrate_kbps = Some(128.0);
        assert_eq!(byte_offset(10_000, &r, None), Some(160_000));
        r.bitrate_kbps = None;
        assert_eq!(byte_offset(10_000, &r, Some(1_000)), None);
        r.duration = Some(Duration::from_secs(20));
        assert_eq!(byte_offset(10_000, &r, Some(1_000)), Some(500));
        assert_eq!(byte_offset(10_000, &r, None), None);
    }
}
