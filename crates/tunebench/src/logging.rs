use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use flexi_logger::filter::{LogLineFilter, LogLineWriter};
use flexi_logger::{
    Cleanup, Criterion, DeferredNow, Duplicate, FileSpec, LogSpecification, Logger, LoggerHandle,
    Naming, WriteMode,
};
use tunebench_core::logvolume::{BURST_WINDOW, Volume, volume};
use tunebench_core::redact::Redactor;

pub const LEVEL_VAR: &str = "TUNEBENCH_LOG";
pub const LOG_DIR: &str = "logs";
pub const BASENAME: &str = "tunebench";
pub const SUFFIX: &str = "log";

static HANDLE: OnceLock<LoggerHandle> = OnceLock::new();
static REDACTOR: OnceLock<Redactor> = OnceLock::new();

pub const MINUTES_PER_HOUR: u64 = 60;
pub const MINUTES_PER_DAY: f64 = 1440.0;

#[derive(Debug, Clone, PartialEq)]
pub struct RotationPlan {
    pub rotate_at: Option<u64>,
    pub keep: Option<usize>,
    pub derived_keep: Option<usize>,
    pub measured: Option<Volume>,
}

impl RotationPlan {
    pub fn describe(&self) -> String {
        match (&self.measured, self.rotate_at) {
            (Some(v), Some(at)) => format!(
                "rotate at {at} bytes (an hour at the largest measured minute, {} bytes), keep {} old files ({}; one day of use at the measured {:.1} lines per minute of {:.0} bytes); measured {} lines over {} s in {} sessions",
                v.largest_minute_bytes,
                self.keep.map(|k| k.to_string()).unwrap_or("all".into()),
                if self.keep == self.derived_keep {
                    "derived"
                } else {
                    "set by log_keep_files"
                },
                v.lines_per_minute,
                v.bytes_per_line,
                v.lines,
                v.span.as_secs(),
                v.sessions
            ),
            _ => format!(
                "not rotated yet: the kept log spans {} s, under the one minute window the burst is measured over",
                self.measured
                    .as_ref()
                    .map(|v| v.span.as_secs())
                    .unwrap_or(0)
            ),
        }
    }
}

pub fn plan_from(measured: Option<Volume>, stored_keep: Option<usize>) -> RotationPlan {
    let rotate_at = measured
        .as_ref()
        .filter(|v| v.span >= BURST_WINDOW)
        .map(|v| v.largest_minute_bytes as u64 * MINUTES_PER_HOUR)
        .filter(|b| *b > 0);
    let derived_keep = match (&measured, rotate_at) {
        (Some(v), Some(at)) => {
            let per_day = v.lines_per_minute * v.bytes_per_line * MINUTES_PER_DAY;
            Some((per_day / at as f64).ceil().max(1.0) as usize)
        }
        _ => None,
    };
    RotationPlan {
        rotate_at,
        keep: stored_keep.or(derived_keep),
        derived_keep,
        measured,
    }
}

pub fn measure(config_dir: &Path) -> Option<Volume> {
    let text: String = files(config_dir)
        .iter()
        .filter_map(|f| std::fs::read_to_string(f).ok())
        .collect();
    volume(&text)
}

pub fn plan(config_dir: &Path, stored_keep: Option<usize>) -> RotationPlan {
    plan_from(measure(config_dir), stored_keep)
}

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
        .unwrap_or_else(|| {
            tunebench_core::config::Key::LogLevel
                .default_value()
                .to_string()
        })
}

pub fn start(
    config_dir: &Path,
    stored_level: Option<String>,
    stored_keep: Option<usize>,
    console: Duplicate,
) -> Result<RotationPlan, String> {
    let spec = spec_from(std::env::var(LEVEL_VAR).ok(), stored_level);
    let spec = LogSpecification::parse(&spec)
        .or_else(|_| LogSpecification::parse(tunebench_core::config::Key::LogLevel.default_value()))
        .map_err(|e| e.to_string())?;
    let rotation = plan(config_dir, stored_keep);
    let logger = Logger::with(spec).log_to_file(
        FileSpec::default()
            .directory(dir(config_dir))
            .basename(BASENAME)
            .suffix(SUFFIX)
            .suppress_timestamp(),
    );
    let logger = match (rotation.rotate_at, rotation.keep) {
        (Some(at), Some(keep)) => logger.rotate(
            Criterion::Size(at),
            Naming::Numbers,
            Cleanup::KeepLogFiles(keep),
        ),
        _ => logger.rotate(Criterion::Size(u64::MAX), Naming::Numbers, Cleanup::Never),
    };
    let handle = logger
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
    Ok(rotation)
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
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_string();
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
        let v =
            tunebench_core::config::get(store, k).unwrap_or_else(|e| format!("unreadable: {e}"));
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
}

pub fn audio_devices() {
    let chosen = crate::sound::preferred_output();
    let devices = crate::sound::output_devices();
    log::info!(
        "audio output: {} ({} devices listed{})",
        chosen.as_deref().unwrap_or("system default"),
        devices.len(),
        if crate::sound::null_output() {
            ", null sink on"
        } else {
            ""
        }
    );
    for d in devices {
        log::debug!("audio device {} ({})", d.name, d.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rotation_size_is_an_hour_at_the_largest_minute_and_the_kept_count_holds_a_day() {
        assert_eq!(plan_from(None, None).rotate_at, None);
        assert_eq!(plan_from(None, Some(3)).keep, Some(3));
        let text = "[2026-12-16 13:00:00.000000 +00:00] INFO a starting: window\n\
[2026-12-16 13:00:30.000000 +00:00] INFO b\n\
[2026-12-16 13:05:00.000000 +00:00] INFO c\n\
[2026-12-16 13:06:00.000000 +00:00] INFO d starting: refresh\n";
        let v = volume(text).unwrap();
        let p = plan_from(Some(v.clone()), None);
        let at = v.largest_minute_bytes as u64 * MINUTES_PER_HOUR;
        assert_eq!(p.rotate_at, Some(at));
        let per_day = v.lines_per_minute * v.bytes_per_line * MINUTES_PER_DAY;
        assert_eq!(p.derived_keep, Some((per_day / at as f64).ceil() as usize));
        assert_eq!(p.keep, p.derived_keep);
        assert_eq!(plan_from(Some(v), Some(9)).keep, Some(9));
    }

    #[test]
    fn the_level_comes_from_the_environment_then_the_store_then_the_default() {
        assert_eq!(
            spec_from(Some("debug".into()), Some("warn".into())),
            "debug"
        );
        assert_eq!(spec_from(Some(" ".into()), Some("warn".into())), "warn");
        assert_eq!(spec_from(None, None), "info");
    }
}
