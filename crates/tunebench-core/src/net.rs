use std::time::{Duration, Instant};

use crate::config::Key;
use crate::feed::{Feed, feed_url, parse_cache_control, parse_feed};
use crate::refresh::Wait;
use crate::store::{FeedCache, Store};
use crate::timing::{Deadline, Kind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshRun {
    pub channels: usize,
    pub new: usize,
    pub failed: usize,
    pub feed: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelRefresh {
    pub channel_id: String,
    pub took: Duration,
    pub max_age: Option<Duration>,
    pub result: Result<(usize, usize), String>,
}

pub fn agent(deadline: &Deadline) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(deadline.limit)
        .http_status_as_error(false)
        .build()
        .into()
}

pub enum Fetched {
    Changed(Feed, FeedCache),
    Unchanged(Option<Duration>),
}

fn header(resp: &ureq::http::Response<ureq::Body>, name: &str) -> Option<String> {
    resp.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

fn horizon(now_ms: i64, max_age: Option<Duration>) -> Option<i64> {
    max_age.map(|a| now_ms + a.as_millis() as i64)
}

pub fn fetch_feed(
    agent: &ureq::Agent,
    channel_id: &str,
    cached: &FeedCache,
) -> Result<Fetched, String> {
    let url = feed_url(channel_id);
    let mut request = agent.get(&url);
    if let Some(etag) = &cached.etag {
        request = request.header("If-None-Match", etag);
    }
    if let Some(modified) = &cached.last_modified {
        request = request.header("If-Modified-Since", modified);
    }
    let mut resp = request
        .call()
        .map_err(|e| format!("feed request failed: {e}"))?;
    let status = resp.status();
    let cache_control = header(&resp, "cache-control");
    if status.as_u16() == 304 {
        return Ok(Fetched::Unchanged(
            cache_control.as_deref().and_then(parse_cache_control),
        ));
    }
    let etag = header(&resp, "etag");
    let last_modified = header(&resp, "last-modified");
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("feed body: {e}"))?;
    if !status.is_success() {
        return Err(format!("feed answered HTTP {}", status.as_u16()));
    }
    let feed = parse_feed(&body, cache_control.as_deref())?;
    let cache = FeedCache {
        etag,
        last_modified,
        fresh_until_ms: horizon(crate::now_ms(), feed.max_age),
    };
    Ok(Fetched::Changed(feed, cache))
}

pub fn refresh_channel(store: &Store, agent: &ureq::Agent, channel_id: &str) -> ChannelRefresh {
    let started = Instant::now();
    let cached = store.feed_cache(channel_id).unwrap_or_default();
    let now = crate::now_ms();
    if let Some(left) = cached.fresh_until_ms.filter(|f| *f > now) {
        log::debug!(
            "feed {channel_id} is fresh for another {} ms, not requested",
            left - now
        );
        return ChannelRefresh {
            channel_id: channel_id.to_string(),
            took: started.elapsed(),
            max_age: Some(Duration::from_millis((left - now) as u64)),
            result: Ok((0, 0)),
        };
    }
    let fetched = fetch_feed(agent, channel_id, &cached);
    let took = started.elapsed();
    let _ = store.record_timing(Kind::Feed, crate::now_ms(), took, fetched.is_ok());
    match fetched {
        Ok(Fetched::Changed(feed, cache)) => {
            let max_age = feed.max_age;
            let result = store
                .apply_feed(channel_id, &feed, crate::now_ms())
                .and_then(|r| store.set_feed_cache(channel_id, &cache).map(|_| r))
                .map(|r| (r.new, r.known));
            ChannelRefresh {
                channel_id: channel_id.to_string(),
                took,
                max_age,
                result,
            }
        }
        Ok(Fetched::Unchanged(max_age)) => {
            let now = crate::now_ms();
            let result = store
                .note_feed_checked(channel_id, now, horizon(now, max_age))
                .map(|_| (0, 0));
            ChannelRefresh {
                channel_id: channel_id.to_string(),
                took,
                max_age,
                result,
            }
        }
        Err(e) => {
            let _ = store.note_refresh_error(channel_id, &e);
            ChannelRefresh {
                channel_id: channel_id.to_string(),
                took,
                max_age: None,
                result: Err(e),
            }
        }
    }
}

pub fn refresh_enabled(store: &Store) -> Result<RefreshRun, String> {
    let started_ms = crate::now_ms();
    let started = Instant::now();
    let agent = agent(&store.deadline(Kind::Feed)?);
    let ids: Vec<String> = store.enabled_channels()?;
    let worked = !ids.is_empty();
    let span = crate::span::Span::start(format!("refresh of {} channels", ids.len())).with_level(
        if worked {
            log::Level::Info
        } else {
            log::Level::Debug
        },
    );
    let out: Vec<ChannelRefresh> = ids
        .iter()
        .enumerate()
        .map(|(n, id)| {
            let r = refresh_channel(store, &agent, id);
            match &r.result {
                Ok((new, known)) => log::debug!(
                    "feed {} of {}: {new} new, {known} known in {} ms",
                    n + 1,
                    ids.len(),
                    r.took.as_millis()
                ),
                Err(e) => log::warn!(
                    "feed {} of {} {id}: failed after {} ms: {e}",
                    n + 1,
                    ids.len(),
                    r.took.as_millis()
                ),
            }
            r
        })
        .collect();
    store.record_refresh(started_ms, started.elapsed().as_millis() as i64, ids.len())?;
    let new: usize = out
        .iter()
        .filter_map(|r| r.result.as_ref().ok())
        .map(|(n, _)| n)
        .sum();
    let failed = out.iter().filter(|r| r.result.is_err()).count();
    let feed = out.iter().filter_map(|r| r.max_age).max();
    let span = span.with_level(if worked || new > 0 {
        log::Level::Info
    } else {
        log::Level::Debug
    });
    span.ok(&format!("{new} new tracks, {failed} feeds failed"));
    Ok(RefreshRun {
        channels: ids.len(),
        new,
        failed,
        feed,
    })
}

pub fn wait(store: &Store, feed: Option<Duration>) -> Result<Wait, String> {
    let plan = next_refresh(store)?;
    let setting = store
        .setting(Key::RefreshIntervalMinutes.name())?
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|m| *m > 0)
        .map(|m| Duration::from_secs(m * 60));
    let last = store
        .last_refresh()?
        .map(|(_, took)| Duration::from_millis(took.max(0) as u64));
    Ok(crate::refresh::Wait::new(
        plan.interval,
        feed,
        setting,
        last,
    ))
}

pub fn next_refresh(store: &Store) -> Result<crate::refresh::RefreshPlan, String> {
    let last = store.last_refresh()?.map(|(_, took)| took);
    Ok(crate::refresh::plan(&store.enabled_feed_windows()?, last))
}
