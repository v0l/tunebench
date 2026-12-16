use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use flexi_logger::filter::{LogLineFilter, LogLineWriter};
use flexi_logger::{
    Cleanup, Criterion, DeferredNow, Duplicate, FileSpec, LogSpecification, Logger, LoggerHandle,
    Naming, WriteMode,
};
use tunebench_core::redact::Redactor;

pub const LEVEL_VAR: &str = "TUNEBENCH_LOG";
pub const LOG_DIR: &str = "logs";
pub const BASENAME: &str = "tunebench";
pub const SUFFIX: &str = "log";
pub const ROTATE_AT_BYTES: u64 = 4 * 1024 * 1024;
pub const KEEP_FILES: usize = 5;

static HANDLE: OnceLock<LoggerHandle> = OnceLock::new();
static REDACTOR: OnceLock<Redactor> = OnceLock::new();

pub fn redactor() -> &'static Redactor {
    REDACTOR.get_or_init(Redactor::new)
}

pub fn dir(config_dir: &Path) -> PathBuf {
    config_dir.join(LOG_DIR)
}

pub fn current_file(config_dir: &Path) -> PathBuf {
    dir(config_dir).join(format!("{BASENAME}_rCURRENT.{SUFFIX}"))
}

pub fn files(config_dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir(config_dir))
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == SUFFIX))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|p| {
        let current = p == &current_file(config_dir);
        (current, p.clone())
    });
    v
}

struct Redacting;

impl LogLineFilter for Redacting {
    fn write(
        &self,
        now: &mut DeferredNow,
        record: &log::Record,
        out: &dyn LogLineWriter,
    ) -> std::io::Result<()> {
        let text = redactor().redact(&record.args().to_string());
        out.write(
            now,
            &log::Record::builder()
                .args(format_args!("{text}"))
                .level(record.level())
                .target(record.target())
                .module_path(record.module_path())
                .file(record.file())
                .line(record.line())
                .build(),
        )
    }
}

pub fn spec_from(env: Option<String>, stored: Option<String>) -> String {
    env.filter(|s| !s.trim().is_empty())
        .or(stored.filter(|s| !s.trim().is_empty()))
        .unwrap_or_else(|| tunebench_core::config::Key::LogLevel.default_value().to_string())
}

pub fn start(config_dir: &Path, stored_level: Option<String>, console: Duplicate) -> Result<(), String> {
    let spec = spec_from(std::env::var(LEVEL_VAR).ok(), stored_level);
    let spec = LogSpecification::parse(&spec)
        .or_else(|_| LogSpecification::parse(tunebench_core::config::Key::LogLevel.default_value()))
        .map_err(|e| e.to_string())?;
    let handle = Logger::with(spec)
        .log_to_file(
            FileSpec::default()
                .directory(dir(config_dir))
                .basename(BASENAME)
                .suffix(SUFFIX)
                .suppress_timestamp(),
        )
        .rotate(
            Criterion::Size(ROTATE_AT_BYTES),
            Naming::Numbers,
            Cleanup::KeepLogFiles(KEEP_FILES),
        )
        .append()
        .format_for_files(flexi_logger::detailed_format)
        .format_for_stderr(flexi_logger::default_format)
        .duplicate_to_stderr(console)
        .write_mode(WriteMode::BufferAndFlush)
        .filter(Box::new(Redacting))
        .start()
        .map_err(|e| format!("cannot start the log in {}: {e}", dir(config_dir).display()))?;
    let _ = HANDLE.set(handle);
    install_panic_hook();
    Ok(())
}

pub fn set_level(spec: &str) -> Result<(), String> {
    tunebench_core::config::level_ok(spec)?;
    if let Some(h) = HANDLE.get() {
        h.parse_new_spec(spec).map_err(|e| e.to_string())?;
    }
    log::info!("log level now {spec}");
    Ok(())
}

pub fn flush() {
    if let Some(h) = HANDLE.get() {
        h.flush();
    }
}

fn install_panic_hook() {
    std::panic::set_hook(Box::new(move |info| {
        let where_ = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let cause = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let bt = std::backtrace::Backtrace::force_capture();
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        log::error!("crash in thread {thread:?} at {where_}: {cause}\n{bt}");
        flush();
        eprintln!(
            "tunebench crashed in thread {thread:?} at {where_}: {}; the backtrace is in the log",
            redactor().redact(&cause)
        );
    }));
}

pub fn error_chain(e: &dyn std::error::Error) -> String {
    let mut s = e.to_string();
    let mut cur = e.source();
    while let Some(c) = cur {
        s.push_str(": ");
        s.push_str(&c.to_string());
        cur = c.source();
    }
    s
}

pub fn startup_block(config_dir: &Path, store: &tunebench_core::Store, cmd: &str) {
    log::info!(
        "tunebench {} revision {} starting: {cmd}",
        env!("CARGO_PKG_VERSION"),
        env!("TUNEBENCH_REVISION")
    );
    log::info!(
        "platform {} {}, pid {}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        std::process::id()
    );
    log::info!("data folder {}", config_dir.display());
    log::info!("store {}", store.path().display());
    log::info!("log folder {}", dir(config_dir).display());
    for k in tunebench_core::config::ALL {
        let v = tunebench_core::config::get(store, k).unwrap_or_else(|e| format!("unreadable: {e}"));
        let shown = if k == tunebench_core::config::Key::ImportPath && !v.is_empty() {
            Path::new(&v)
                .file_name()
                .map(|f| format!(".../{}", f.to_string_lossy()))
                .unwrap_or_default()
        } else {
            v
        };
        log::info!("setting {} = {shown:?}", k.name());
    }
    match store.report() {
        Ok(r) => log::info!(
            "store schema {} of {}, {} channels ({} on), {} tracks ({} unheard, {} liked)",
            r.schema,
            r.latest,
            r.channels,
            r.enabled,
            r.tracks,
            r.unheard,
            r.liked
        ),
        Err(e) => log::error!("store report failed: {e}"),
    }
    log::info!(
        "yt-dlp {}: {}",
        tunebench_core::ytdlp::program(),
        tunebench_core::ytdlp::version().unwrap_or_else(|e| format!("not usable: {e}"))
    );
}

pub fn audio_devices() {
    let chosen = lumina_video_core::audio_output::preferred_output();
    let devices = lumina_video_core::audio_output::output_devices();
    log::info!(
        "audio output: {} ({} devices listed{})",
        chosen.as_deref().unwrap_or("system default"),
        devices.len(),
        if lumina_video_core::audio_output::null_output() { ", null sink on" } else { "" }
    );
    for d in devices {
        log::debug!("audio device {} ({})", d.name, d.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_level_comes_from_the_environment_then_the_store_then_the_default() {
        assert_eq!(spec_from(Some("debug".into()), Some("warn".into())), "debug");
        assert_eq!(spec_from(Some(" ".into()), Some("warn".into())), "warn");
        assert_eq!(spec_from(None, None), "info");
    }
}
