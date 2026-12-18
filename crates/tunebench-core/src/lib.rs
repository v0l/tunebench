pub mod config;
pub mod feed;
pub mod import;
pub mod logvolume;
pub mod migrations;
pub mod mode;
#[cfg(not(target_os = "android"))]
pub mod native_resolver;
pub mod net;
pub mod paths;
pub mod preload;
pub mod progress;
pub mod redact;
pub mod refresh;
pub mod span;
pub mod store;
pub mod timing;
pub mod ytdlp;

pub use store::{Channel, Context, NowPlaying, Store, Track};

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
