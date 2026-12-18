use std::time::Instant;

use tunebench_core::config::Key;
use tunebench_core::net;
use tunebench_core::preload::Resolver;
use tunebench_core::store::Store;
use tunebench_core::timing::Kind;
use tunebench_core::{import, now_ms, ytdlp};

pub fn check(subscriptions: &std::path::Path, all: bool) -> Result<(), String> {
    let dir = tempdir()?;
    let out = check_in(&dir, subscriptions, all);
    let _ = std::fs::remove_dir_all(&dir);
    out
}

fn check_in(
    dir: &std::path::Path,
    subscriptions: &std::path::Path,
    all: bool,
) -> Result<(), String> {
    let text = std::fs::read_to_string(subscriptions)
        .map_err(|e| format!("cannot read {}: {e}", subscriptions.display()))?;
    let format = import::detect(&text);
    let channels = import::import(&text)?;
    println!("import: {} channels ({format:?})", channels.len());
    let store = Store::open(&dir.join(tunebench_core::store::DB_FILE))?;
    store.import_channels(&channels, now_ms())?;
    match ytdlp::version() {
        Ok(v) => println!("yt-dlp: {} {v}", ytdlp::program()),
        Err(e) => println!("yt-dlp: {e}"),
    }
    let targets: Vec<String> = if all {
        channels.iter().map(|c| c.id.clone()).collect()
    } else {
        channels.iter().take(1).map(|c| c.id.clone()).collect()
    };
    let agent = net::agent(&store.deadline(Kind::Feed)?);
    let started = Instant::now();
    let mut failed = 0;
    for (n, id) in targets.iter().enumerate() {
        let r = net::refresh_channel(&store, &agent, id);
        match &r.result {
            Ok((new, known)) => println!(
                "feed {}/{}: {new} new, {known} known, {} ms",
                n + 1,
                targets.len(),
                r.took.as_millis()
            ),
            Err(e) => {
                failed += 1;
                println!(
                    "feed {}/{}: failed after {} ms: {e}",
                    n + 1,
                    targets.len(),
                    r.took.as_millis()
                )
            }
        }
    }
    store.record_refresh(
        now_ms(),
        started.elapsed().as_millis() as i64,
        targets.len(),
    )?;
    let plan = net::next_refresh(&store)?;
    println!(
        "refresh: {} channels in {} ms, {failed} failed",
        targets.len(),
        started.elapsed().as_millis()
    );
    println!(
        "refresh plan: {} uploads seen, merged median gap {}, shortest feed window {}, last run {} -> interval {}",
        plan.uploads_seen,
        fmt_dur(plan.merged_median_gap),
        fmt_dur(plan.shortest_window),
        fmt_dur(plan.last_run),
        fmt_dur(plan.interval)
    );
    let queue = store.queue()?;
    println!("queue: {} unheard tracks", queue.len());
    if let Some(t) = queue.first() {
        println!(
            "oldest: {} published {}",
            t.video_id,
            chrono_date(t.published_ms)
        );
    }
    let deadline = store.deadline(Kind::Resolve)?;
    println!("resolve deadline: {}", deadline.describe());
    let Some(t) = queue.first() else {
        return Err("no track to resolve: every feed was empty or failed".into());
    };
    let run = tunebench_core::preload::PlatformResolver::default().resolve(
        &t.video_id,
        tunebench_core::mode::Mode::Audio,
        &deadline,
    );
    store.record_timing(Kind::Resolve, now_ms(), run.took, run.result.is_ok())?;
    match run.result {
        Ok(r) => {
            println!(
                "resolve: {} in {} ms: {} {} {} kbps {} Hz {} ch, {} s, url host {}, expires in {}",
                r.video_id,
                run.took.as_millis(),
                r.container.as_deref().unwrap_or("?"),
                r.codec.as_deref().unwrap_or("?"),
                r.bitrate_kbps
                    .map(|b| format!("{b:.0}"))
                    .unwrap_or("?".into()),
                r.sample_rate.map(|b| b.to_string()).unwrap_or("?".into()),
                r.channels.map(|b| b.to_string()).unwrap_or("?".into()),
                r.duration
                    .map(|d| d.as_secs().to_string())
                    .unwrap_or("?".into()),
                host(&r.url),
                r.expires_ms
                    .map(|e| fmt_dur(Some(std::time::Duration::from_millis(
                        (e - now_ms()).max(0) as u64
                    ))))
                    .unwrap_or("?".into()),
            );
            Ok(())
        }
        Err(e) => {
            if e.marks_unavailable() {
                store.mark_unavailable(&t.video_id, &e.to_string(), now_ms())?;
                println!(
                    "resolve: {} unavailable after {} ms: {e} (skipped, not listened)",
                    t.video_id,
                    run.took.as_millis()
                );
                Ok(())
            } else {
                Err(format!(
                    "resolve {} failed after {} ms: {e}",
                    t.video_id,
                    run.took.as_millis()
                ))
            }
        }
    }
}

pub fn import_file(file: &std::path::Path) -> Result<(), String> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let channels = import::import(&text)?;
    let store = Store::open_default()?;
    let r = store.import_channels(&channels, now_ms())?;
    if let Ok(full) = std::fs::canonicalize(file) {
        store.set_setting(Key::ImportPath.name(), &full.to_string_lossy())?;
    }
    println!(
        "imported {} channels into {}: {} new, {} already known",
        channels.len(),
        store.path().display(),
        r.added,
        r.known
    );
    Ok(())
}

pub fn refresh() -> Result<(), String> {
    let store = Store::open_default()?;
    let started = Instant::now();
    let run = net::refresh_enabled(&store)?;
    println!(
        "refreshed {} channels in {} ms: {} new tracks, {} failed, {} unheard",
        run.channels,
        started.elapsed().as_millis(),
        run.new,
        run.failed,
        store.report()?.unheard
    );
    let wait = net::wait(&store, run.feed)?;
    println!("next refresh in {}", fmt_dur(Some(wait.waited())));
    Ok(())
}

pub fn db_check() -> Result<(), String> {
    let store = Store::open_default()?;
    let r = store.report()?;
    println!("store: {}", r.path.display());
    println!("schema: {} of {}", r.schema, r.latest);
    println!("integrity: {}", r.integrity);
    println!("channels: {} ({} enabled)", r.channels, r.enabled);
    println!(
        "tracks: {} ({} unheard, {} listened, {} liked, {} unavailable)",
        r.tracks, r.unheard, r.listened, r.liked, r.unavailable
    );
    if let Some(np) = store.now_playing()? {
        println!(
            "current: {} at {} s ({:?})",
            np.track.video_id,
            np.position_ms / 1000,
            np.context
        );
    }
    for k in Kind::ALL {
        println!("{} deadline: {}", k.key(), store.deadline(k)?.describe());
    }
    if r.integrity != "ok" {
        return Err("integrity check failed".into());
    }
    Ok(())
}

fn tempdir() -> Result<std::path::PathBuf, String> {
    let dir = std::env::temp_dir().join(format!("tunebench-check-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    Ok(dir)
}

fn host(url: &str) -> &str {
    url.split("://")
        .nth(1)
        .and_then(|r| r.split('/').next())
        .unwrap_or("?")
}

pub fn fmt_dur(d: Option<std::time::Duration>) -> String {
    let Some(d) = d else { return "unknown".into() };
    let s = d.as_secs();
    if s >= 86_400 {
        format!("{:.1} d", s as f64 / 86_400.0)
    } else if s >= 3_600 {
        format!("{:.1} h", s as f64 / 3_600.0)
    } else if s >= 60 {
        format!("{:.1} min", s as f64 / 60.0)
    } else {
        format!("{} ms", d.as_millis())
    }
}

fn chrono_date(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_else(|| ms.to_string())
}
