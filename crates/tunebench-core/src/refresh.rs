use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshPlan {
    pub interval: Option<Duration>,
    pub merged_median_gap: Option<Duration>,
    pub shortest_window: Option<Duration>,
    pub last_run: Option<Duration>,
    pub uploads_seen: usize,
}

fn median(mut v: Vec<i64>) -> Option<i64> {
    if v.is_empty() {
        return None;
    }
    v.sort_unstable();
    Some(v[v.len() / 2])
}

fn ms(d: i64) -> Duration {
    Duration::from_millis(d.max(0) as u64)
}

pub fn plan(windows: &[Vec<i64>], last_run_ms: Option<i64>) -> RefreshPlan {
    let complete_since = windows
        .iter()
        .filter_map(|w| w.iter().min().copied())
        .max()
        .unwrap_or(i64::MIN);
    let mut all: Vec<i64> = windows.iter().flatten().copied().collect();
    all.sort_unstable();
    let gaps: Vec<i64> = all
        .windows(2)
        .filter(|w| w[0] >= complete_since)
        .map(|w| w[1] - w[0])
        .filter(|g| *g > 0)
        .collect();
    let merged_median_gap = median(gaps).map(ms);
    let shortest_window = windows
        .iter()
        .filter(|w| w.len() >= 2)
        .map(|w| w.iter().max().unwrap_or(&0) - w.iter().min().unwrap_or(&0))
        .filter(|s| *s > 0)
        .min()
        .map(ms);
    let last_run = last_run_ms.map(ms);
    let interval = match (merged_median_gap, shortest_window) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
    .map(|i| last_run.map_or(i, |r| i.max(r)));
    RefreshPlan {
        interval,
        merged_median_gap,
        shortest_window,
        last_run,
        uploads_seen: all.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 3_600_000;

    #[test]
    fn the_interval_follows_the_merged_upload_rate() {
        let a: Vec<i64> = (0..15).map(|i| i * 24 * H).collect();
        let b: Vec<i64> = (0..15).map(|i| i * 24 * H + 12 * H).collect();
        let p = plan(&[a, b], Some(2_000));
        assert_eq!(p.merged_median_gap, Some(ms(12 * H)));
        assert_eq!(p.interval, Some(ms(12 * H)));
        assert_eq!(p.uploads_seen, 30);
    }

    #[test]
    fn a_busy_channel_is_polled_before_its_window_rolls_over() {
        let slow: Vec<i64> = (0..15).map(|i| i * 100 * H).collect();
        let busy: Vec<i64> = (0..15).map(|i| i * H / 10).collect();
        let p = plan(&[slow, busy.clone()], None);
        let span = busy.iter().max().unwrap() - busy.iter().min().unwrap();
        assert_eq!(p.shortest_window, Some(ms(span)));
        assert!(p.interval.unwrap() <= ms(span));
    }

    #[test]
    fn the_interval_never_drops_below_one_refresh_run() {
        let a: Vec<i64> = (0..15).map(|i| i * 10).collect();
        let p = plan(&[a], Some(5_000));
        assert_eq!(p.interval, Some(ms(5_000)));
    }

    #[test]
    fn gaps_before_every_feed_is_complete_are_ignored() {
        let sparse: Vec<i64> = (0..15).map(|i| i * 100 * 24 * H).collect();
        let start = 1400 * 24 * H;
        let busy: Vec<i64> = (0..15).map(|i| start + i * H).collect();
        let p = plan(&[sparse, busy], None);
        assert_eq!(p.merged_median_gap, Some(ms(H)));
    }

    #[test]
    fn no_data_means_no_interval_yet() {
        assert_eq!(plan(&[], None).interval, None);
        assert_eq!(plan(&[vec![5]], Some(9)).interval, None);
    }
}
