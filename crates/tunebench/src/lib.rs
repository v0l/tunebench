#[cfg(target_os = "android")]
pub mod android;
mod checks;
mod cli;
mod commands;
mod logging;
mod opener;
#[cfg(not(target_os = "android"))]
mod picture;
#[cfg(not(target_os = "android"))]
mod play_check;
pub mod playback;
#[cfg(not(target_os = "android"))]
pub mod player;
#[cfg(target_os = "android")]
#[path = "player_android.rs"]
mod player;
mod sound;
mod window;

use std::process::ExitCode;

use cli::Cmd;
use flexi_logger::Duplicate;
use tunebench_core::Store;
use tunebench_core::config::{self, Key};

fn console_level(cmd: &Cmd) -> Duplicate {
    match cmd {
        Cmd::Window { .. } => Duplicate::Info,
        _ => Duplicate::Warn,
    }
}

fn describe(cmd: &Cmd) -> &'static str {
    match cmd {
        Cmd::Version => "version",
        Cmd::Help => "help",
        Cmd::Check { .. } => "check",
        Cmd::DbCheck => "db check",
        Cmd::PlayCheck { .. } => "play check",
        Cmd::PlayNext { .. } => "play next",
        Cmd::PlayVideo { .. } => "play video",
        Cmd::Import { .. } => "import",
        Cmd::Refresh => "refresh",
        Cmd::Window { script: None } => "window",
        Cmd::Window { script: Some(_) } => "window with a script",
        Cmd::LogPath => "log path",
        Cmd::LogTail { .. } => "log tail",
        Cmd::LogExport { .. } => "log export",
        Cmd::LogLevel { .. } => "log level",
        Cmd::ConfigGet { .. } => "config get",
        Cmd::ConfigSet { .. } => "config set",
        Cmd::ConfigExport => "config export",
        Cmd::ConfigImport { .. } => "config import",
        Cmd::LogCanary { .. } => "log canary",
        Cmd::LogStats => "log stats",
    }
}

fn logs_session(cmd: &Cmd) -> bool {
    !matches!(
        cmd,
        Cmd::Version
            | Cmd::Help
            | Cmd::LogPath
            | Cmd::LogTail { .. }
            | Cmd::LogExport { .. }
            | Cmd::LogStats
    )
}

#[cfg(not(target_os = "android"))]
use play_check as play_cmds;
#[cfg(target_os = "android")]
mod play_cmds {
    use crate::player::OFF;

    pub fn play_check(
        _: &crate::cli::Target,
        _: Option<u64>,
        _: Option<u64>,
    ) -> Result<(), String> {
        Err(OFF.into())
    }

    pub fn play_video(
        _: &crate::cli::Target,
        _: bool,
        _: Option<u32>,
        _: u64,
        _: bool,
    ) -> Result<(), String> {
        Err(OFF.into())
    }

    pub fn play_next(_: &str, _: &str, _: u64, _: bool) -> Result<(), String> {
        Err(OFF.into())
    }
}

fn run(cmd: Cmd) -> Result<(), String> {
    let dir = tunebench_core::paths::config_dir();
    config::register_volume_range(player::volume_range());
    let store = match cmd {
        Cmd::Version | Cmd::Help | Cmd::Check { .. } => None,
        _ => Some(Store::open_default()?),
    };
    let stored_level = store
        .as_ref()
        .and_then(|s| config::get(s, Key::LogLevel).ok());
    let stored_keep = store
        .as_ref()
        .and_then(|s| config::get(s, Key::LogKeepFiles).ok())
        .and_then(|v| v.parse().ok());
    let rotation = if logs_session(&cmd) {
        Some(logging::start(
            &dir,
            stored_level,
            stored_keep,
            console_level(&cmd),
        )?)
    } else {
        None
    };
    if let Some(s) = store.as_ref() {
        if let Err(e) = logging::redactor().hide_channels_of(s) {
            log::warn!("cannot read channel names to hide from the log: {e}");
        }
        if let Some(n) = config::seed_once(s, &dir)? {
            log::info!("{n} settings seeded once from {}", config::SEED_FILE);
        }
        if logs_session(&cmd) {
            logging::startup_block(&dir, s, describe(&cmd));
        }
    }
    if let Some(r) = &rotation {
        log::info!("log rotation: {}", r.describe());
    }
    match cmd {
        Cmd::Version => {
            println!("tunebench {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Cmd::Help => {
            println!("{}", cli::USAGE);
            Ok(())
        }
        Cmd::Check { subscriptions, all } => checks::check(&subscriptions, all),
        Cmd::DbCheck => checks::db_check(),
        Cmd::PlayCheck {
            target,
            seconds,
            from,
        } => play_cmds::play_check(&target, seconds, from),
        Cmd::PlayVideo {
            target,
            audio_only,
            area,
            seconds,
            switch,
        } => play_cmds::play_video(&target, audio_only, area, seconds, switch),
        Cmd::PlayNext {
            first,
            next,
            seconds,
            preload,
        } => play_cmds::play_next(&first, &next, seconds, preload),
        Cmd::Import { file } => checks::import_file(&file),
        Cmd::Refresh => checks::refresh(),
        Cmd::Window { script } => {
            drop(store);
            logging::audio_devices();
            script
                .as_deref()
                .map(window::parse_script)
                .unwrap_or(Ok(Vec::new()))
                .and_then(window::run)
        }
        Cmd::LogPath => commands::log_path(&dir),
        Cmd::LogTail { lines } => commands::log_tail(&dir, lines),
        Cmd::LogExport { to } => commands::log_export(&dir, &to),
        Cmd::LogLevel { spec } => commands::log_level(need(&store)?, spec.as_deref()),
        Cmd::ConfigGet { key } => commands::config_get(need(&store)?, key.as_deref()),
        Cmd::ConfigSet { key, value } => commands::config_set(need(&store)?, &key, &value),
        Cmd::ConfigExport => commands::config_export(need(&store)?),
        Cmd::ConfigImport { file } => commands::config_import(need(&store)?, &file),
        Cmd::LogCanary { secret, url } => commands::log_canary(&secret, &url),
        Cmd::LogStats => commands::log_stats(&dir, need(&store)?),
    }
}

fn need(store: &Option<Store>) -> Result<&Store, String> {
    store.as_ref().ok_or_else(|| "no store open".to_string())
}

pub fn run_cli(args: Vec<String>) -> ExitCode {
    let cmd = match cli::parse(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}\n{}", cli::USAGE);
            return ExitCode::from(2);
        }
    };
    let what = describe(&cmd);
    let result = run(cmd);
    let code = match &result {
        Ok(()) => {
            log::info!("{what}: finished");
            ExitCode::SUCCESS
        }
        Err(e) => {
            log::error!("{what} failed: {e}");
            eprintln!("tunebench: {}", logging::redactor().redact(e));
            ExitCode::FAILURE
        }
    };
    logging::flush();
    code
}
