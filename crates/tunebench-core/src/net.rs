use std::time::{Duration, Instant};

use crate::feed::{Feed, feed_url, parse_feed};
use crate::store::Store;
use crate::timing::{Deadline, Kind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelRefresh {
    pub channel_id: String,
    pub took: Duration,
    pub result: Result<(usize, usize), String>,
}

pub fn agent(deadline: &Deadline) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(deadline.limit)
        .http_status_as_error(false)
        .build()
        .into()
}

pub fn fetch_feed(agent: &ureq::Agent, channel_id: &str) -> Result<Feed, String> {
    let url = feed_url(channel_id);
    let mut resp = agent
        .get(&url)
        .call()
        .map_err(|e| format!("feed request failed: {e}"))?;
    let status = resp.status();
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("feed body: {e}"))?;
    if !status.is_success() {
        return Err(format!("feed answered HTTP {}", status.as_u16()));
    }
    parse_feed(&body)
}

pub fn refresh_channel(store: &Store, agent: &ureq::Agent, channel_id: &str) -> ChannelRefresh {
    let started = Instant::now();
    let fetched = fetch_feed(agent, channel_id);
    let took = started.elapsed();
    let _ = store.record_timing(Kind::Feed, crate::now_ms(), took, fetched.is_ok());
    let result = match fetched {
        Ok(feed) => store
            .apply_feed(channel_id, &feed, crate::now_ms())
            .map(|r| (r.new, r.known)),
        Err(e) => {
            let _ = store.note_refresh_error(channel_id, &e);
            Err(e)
        }
    };
    ChannelRefresh {
        channel_id: channel_id.to_string(),
        took,
        result,
    }
}

pub fn refresh_enabled(store: &Store) -> Result<Vec<ChannelRefresh>, String> {
    let started_ms = crate::now_ms();
    let started = Instant::now();
    let agent = agent(&store.deadline(Kind::Feed)?);
    let ids: Vec<String> = store
        .channels()?
        .into_iter()
        .filter(|c| c.enabled)
        .map(|c| c.id)
        .collect();
    let span = crate::span::Span::start(format!("refresh of {} channels", ids.len()));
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
    let new: usize = out.iter().filter_map(|r| r.result.as_ref().ok()).map(|(n, _)| n).sum();
    let failed = out.iter().filter(|r| r.result.is_err()).count();
    span.ok(&format!("{new} new tracks, {failed} feeds failed"));
    Ok(out)
}

pub fn next_refresh(store: &Store) -> Result<crate::refresh::RefreshPlan, String> {
    let last = store.last_refresh()?.map(|(_, took)| took);
    Ok(crate::refresh::plan(&store.enabled_feed_windows()?, last))
}
