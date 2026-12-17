use std::io::Write;
use std::path::Path;

use tunebench_core::Store;
use tunebench_core::config::{self, Key};

use crate::logging;
use tunebench_core::logvolume::BURST_WINDOW;

pub fn log_path(dir: &Path) -> Result<(), String> {
    println!("folder: {}", logging::dir(dir).display());
    println!("current: {}", logging::current_file(dir).display());
    for f in logging::files(dir) {
        let size = std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0);
        println!("file: {} ({size} bytes)", f.display());
    }
    Ok(())
}

pub fn tail_of(text: &str, lines: usize) -> Vec<&str> {
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].to_vec()
}

pub fn log_tail(dir: &Path, lines: usize) -> Result<(), String> {
    logging::flush();
    let file = logging::current_file(dir);
    let text = std::fs::read_to_string(&file)
        .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let mut out = std::io::stdout().lock();
    for l in tail_of(&text, lines) {
        writeln!(out, "{l}").map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn log_export(dir: &Path, to: &Path) -> Result<(), String> {
    logging::flush();
    let mut text = String::new();
    let files = logging::files(dir);
    for f in &files {
        text.push_str(
            &std::fs::read_to_string(f).map_err(|e| format!("cannot read {}: {e}", f.display()))?,
        );
    }
    tunebench_ui::app::write_atomically(to, &text)?;
    println!(
        "wrote {} lines from {} files to {}",
        text.lines().count(),
        files.len(),
        to.display()
    );
    Ok(())
}

pub fn log_level(store: &Store, spec: Option<&str>) -> Result<(), String> {
    match spec {
        Some(s) => {
            config::set(store, Key::LogLevel, s)?;
            logging::set_level(s)?;
            println!(
                "log level: {s} (stored; {} overrides it when set)",
                logging::LEVEL_VAR
            );
        }
        None => {
            let stored = config::get(store, Key::LogLevel)?;
            let env = std::env::var(logging::LEVEL_VAR).ok();
            println!("stored: {stored}");
            println!(
                "{}: {}",
                logging::LEVEL_VAR,
                env.as_deref().unwrap_or("not set")
            );
            println!("in use: {}", logging::spec_from(env, Some(stored)));
        }
    }
    Ok(())
}

pub fn config_get(store: &Store, key: Option<&str>) -> Result<(), String> {
    match key {
        Some(k) => println!("{}", config::get(store, Key::parse(k)?)?),
        None => {
            for k in config::ALL {
                println!(
                    "{} = {:?}  ({})",
                    k.name(),
                    config::get(store, k)?,
                    k.about()
                );
            }
        }
    }
    Ok(())
}

pub fn config_set(store: &Store, key: &str, value: &str) -> Result<(), String> {
    let k = Key::parse(key)?;
    config::set(store, k, value)?;
    log::info!("setting {} changed from the command line", k.name());
    println!("{} = {:?}", k.name(), config::get(store, k)?);
    Ok(())
}

pub fn config_export(store: &Store) -> Result<(), String> {
    print!("{}", config::export(store)?);
    Ok(())
}

pub fn config_import(store: &Store, file: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let n = config::import(store, &text)?;
    log::info!("{n} settings imported from the command line");
    println!("imported {n} settings");
    Ok(())
}

pub fn log_stats(dir: &Path, store: &Store) -> Result<(), String> {
    logging::flush();
    let stored = config::get(store, Key::LogKeepFiles)?.parse().ok();
    let plan = logging::plan(dir, stored);
    let Some(v) = plan.measured.as_ref() else {
        println!("no log lines yet in {}", logging::dir(dir).display());
        return Ok(());
    };
    println!("lines: {}", v.lines);
    println!("bytes: {}", v.bytes);
    println!("span: {} s in {} sessions", v.span.as_secs(), v.sessions);
    println!("bytes per line: {:.0}", v.bytes_per_line);
    println!("lines per minute: {:.1}", v.lines_per_minute);
    println!("largest one minute burst: {} bytes", v.largest_minute_bytes);
    println!("largest session: {} bytes", v.largest_session_bytes);
    println!(
        "rotate at: {}",
        plan.rotate_at
            .map(|b| format!("{b} bytes"))
            .unwrap_or_else(|| format!(
                "not yet, the kept log spans {} s, under {} s",
                v.span.as_secs(),
                BURST_WINDOW.as_secs()
            ))
    );
    println!(
        "keep files: {} (derived {}, {} {})",
        plan.keep.map(|k| k.to_string()).unwrap_or("all".into()),
        plan.derived_keep
            .map(|k| k.to_string())
            .unwrap_or("none yet".into()),
        Key::LogKeepFiles.name(),
        stored
            .map(|k: usize| k.to_string())
            .unwrap_or("not set".into())
    );
    Ok(())
}

pub fn log_canary(secret: &str, url: &str) -> Result<(), String> {
    let routes = ["info", "warn", "error", "span", "chain", "tracing", "panic"];
    log::info!("canary info: channel {secret} at {url}");
    log::warn!("canary warn: channel {secret} at {url}");
    log::error!("canary error: channel {secret} at {url}");
    tunebench_core::span::Span::start(format!("canary span {secret}"))
        .fail(&format!("open {url} refused"));
    let inner = std::io::Error::other(format!("{url} for {secret}"));
    let outer = std::io::Error::new(std::io::ErrorKind::NotFound, inner);
    log::error!("canary chain: {}", logging::error_chain(&outer));
    log_through_tracing(secret, url);
    let (s, u) = (secret.to_string(), url.to_string());
    let _ = std::thread::spawn(move || panic!("canary panic: channel {s} at {u}")).join();
    logging::flush();
    println!("canary sent through {}", routes.join(", "));
    Ok(())
}

fn log_through_tracing(secret: &str, url: &str) {
    tracing::warn!("canary tracing: channel {secret} at {url}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_keeps_the_last_lines() {
        assert_eq!(tail_of("a\nb\nc\n", 2), ["b", "c"]);
        assert_eq!(tail_of("a\n", 5), ["a"]);
    }
}
