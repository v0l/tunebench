mod checks;
mod cli;
mod play_check;
mod player;

use cli::Cmd;

fn main() -> std::process::ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn"))
        .target(env_logger::Target::Stderr)
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = match cli::parse(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}\n{}", cli::USAGE);
            return std::process::ExitCode::from(2);
        }
    };
    let result = match cmd {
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
            video_id,
            seconds,
            from,
        } => play_check::play_check(&video_id, seconds, from),
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tunebench: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
