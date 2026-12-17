# tunebench

A desktop app that plays the latest uploads of the YouTube channels you follow as one audio queue, oldest unheard first. Each track is marked listened once, when you move past it, and one like button collects the tracks you like into a Liked list.

No login: import your subscriptions once (a JSON list of channels, the Takeout `subscriptions.csv`, or an OPML file). Uploads come from each channel's public feed and audio is resolved with `yt-dlp`.

## Build

```
cargo build --release
cargo nextest run --workspace
```

Needs `yt-dlp` on `PATH` and FFmpeg libraries for playback.

## Use

```
tunebench import subscriptions.csv
tunebench refresh
tunebench
```

Keys: Space play or pause, N or Right next (marks the track heard), P or Left previous, L like, Up and Down move the list cursor, Enter play the chosen row, Q queue, K liked, U unlike the chosen liked track, E export the Liked list to `liked.txt` beside the database, S settings, T next theme, Esc back, comma and full stop seek, minus and equals volume, M mute. `tunebench --help` lists the headless checks.

Settings has the channel list with a search box and a switch per channel, Import (reads the file last given to `tunebench import`, or `subscriptions.json`, `.csv` or `.opml` in the data folder), Refresh now, mark everything older than a date as heard, retry unavailable tracks, the audio output, and Appearance with the theme picker (cinema, flat, neon, daylight or compact; compact shrinks rows, padding and rounding, not just colours). The chosen theme survives restarts and is stored as `theme`. The wait between refreshes follows the measured upload rate; with no uploads seen yet it is `refresh_interval_minutes` (default 15, the feeds' own `Cache-Control: max-age`), and the length of the last refresh only keeps a slow one from overlapping. A store with no channels switched on never refreshes: it says so and waits for an import or a switch.

## Data

One SQLite file, `tunebench.db`, in `$XDG_CONFIG_HOME/tunebench` (or `~/.config/tunebench`). Set `TUNEBENCH_CONFIG_DIR` to use another directory. Tests and `cargo run` never open the real one unless `TUNEBENCH_ALLOW_REAL_CONFIG=1` is set.

Settings live in that database and it is the source of truth. `tunebench config get|set|export|import` reads and changes them without the window; `config get` lists every key with its meaning. A file named `tunebench.toml.seed` in the data folder, in the `key = "value"` form that `config export` prints, is read once into an empty store on first start and then left alone; the app never writes it and never needs it.

## Logs

The log is in `logs/` in the data folder (`tunebench log path`) and is copied to the console (info and up for the window, warnings and up for commands). Rotation is derived from the log itself at each start (`tunebench log stats` prints the reading): a file rotates at one hour of the largest one minute burst measured in the kept files, and the number of rotated files kept is enough for one day at the measured lines per minute and bytes per line. The `log_keep_files` setting overrides the count; empty means the measured value. Until the kept log spans one minute nothing rotates. Set the level with `TUNEBENCH_LOG=debug` for one run or `tunebench log level debug` to keep it; both take per module specs like `info,lumina_video_core=debug`. `tunebench log tail [N]` and `tunebench log export <file>` read it back. Each run starts with the version, revision, platform, paths, settings, audio output and the rotation reading; a refresh that found new uploads or failed a feed logs its duration at INFO, a refresh with nothing to do logs it at DEBUG, as does the next refresh time; a crash logs its cause and a backtrace. Stream links are cut to their host and channel ids, names and handles are replaced by `[hidden]` before anything is written (`tests/logging.rs` sends a canary through every route).

The file part is [flexi_logger](https://crates.io/crates/flexi_logger) behind the `log` facade (lumina's `tracing` events reach it through tracing's `log` feature). Compared when picking, December 2026:

| crate | licence | last release | fits | adds |
|---|---|---|---|---|
| flexi_logger 0.32 | MIT or Apache 2.0 | 2026-12 | `log` facade, size rotation with cleanup, runtime level change, a line filter used for redaction, Linux, macOS, Windows, Android | jiff, thiserror with default features off |
| log4rs 1.4 | MIT or Apache 2.0 | 2025-09 | `log` facade and size rotation, configured through a builder tree, no runtime spec parse, last release over a year old | anyhow, arc-swap, derive_more, fnv, thiserror and more |
| tracing-appender 0.2 | MIT | 2026-12 | rotates by time only (minutely to daily), not by size, and needs `tracing-subscriber` with the app moved off `log` | crossbeam-channel, time, tracing-subscriber |

## Upload age

Every upload age goes through `waited` in `crates/tunebench-ui/src/screen.rs`. Under one calendar year it reads `this hour`, `N h ago` or `N days ago`. Older than one calendar year (compared with chrono's month arithmetic, so leap days count right) it shows the full date, `12 Mar 2024`, because `Mar 2024` alone does not say which day it was published. On the phone the date leads the second line so a long channel name is cut before it. chrono (MIT or Apache 2.0) was already in the workspace.

## Licence

MIT
