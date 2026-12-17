<img src="assets/icon.svg" width="64" alt="">

# tunebench

Plays the latest uploads of the YouTube channels you subscribe to as one queue, oldest unheard first. Each track is marked listened once, when you move past it. One like button collects the tracks you like into a Liked list you can play, unlike and export.

There is no login, no cookies and no account API. You import your subscriptions once from a file, uploads come from each channel's public feed, and `yt-dlp` resolves the stream. Nothing is downloaded or stored.

Part of the [bench suite](https://github.com/v0l/bench-suite). Built on [lumina-video](https://github.com/v0l/lumina-video) for playback and [glass_bench](https://github.com/v0l/glass_bench) for the UI.

![tunebench](docs/screenshot.png)

The phone layout:

<img src="docs/screenshot-phone.png" width="240" alt="tunebench at phone width">

## Install

Download a package from the [releases page](https://github.com/v0l/tunebench/releases): a `.deb` or tarball for Linux (x86_64 and arm64, Ubuntu 24.04 or newer) or the signed APK for Android. macOS (`.dmg`) and Windows (`.msi`) packages are built by the same workflow but only appear once lumina-video builds on those systems.

tunebench needs [`yt-dlp`](https://github.com/yt-dlp/yt-dlp) on your `PATH`. The `.deb` depends on it. On macOS and Windows install it yourself.

The Linux packages are built on Ubuntu 24.04 and link FFmpeg 6 (`libavcodec60`) as shared libraries. The `.deb` pulls them in. The tarball needs the same FFmpeg 6 libraries installed, so on a system with a different FFmpeg major version build from source instead.

macOS builds are ad hoc signed and not notarised, so Gatekeeper asks you to allow the app the first time.

## Use

```
tunebench import subscriptions.csv
tunebench refresh
tunebench
```

`import` reads a JSON list of channels, the Google Takeout `subscriptions.csv`, or an OPML file. Settings has the channel list with a search box and a switch per channel, plus Import, Refresh, Audio output, volume and Appearance.

| Key | Action |
|---|---|
| Space | play or pause |
| N or Right | next, marks the track heard |
| P or Left | previous |
| L | like |
| K | open Liked |
| U | unlike the chosen liked track |
| E | export the Liked list |
| Up, Down, Enter | move the list cursor, play the chosen row |
| Q | back to the queue |
| O | back to the playing track |
| S | settings |
| T | cycle the theme: cinema, flat, neon, daylight, compact |
| V | switch between video and audio only |
| M | mute |
| `-` and `=` | volume down and up |
| `,` and `.` | seek back and forward |

The video is shown by default. V or the Settings switch plays audio only, which starts faster and uses less bandwidth.

## Build

```
cargo build --release
cargo test --workspace
```

FFmpeg development libraries are needed to build (`libavcodec-dev` and friends on Debian and Ubuntu, `brew install ffmpeg pkg-config` on macOS, `vcpkg install ffmpeg:x64-windows` on Windows), plus ALSA headers on Linux. CI builds on Linux, macOS and Windows.

Android: `packaging/android/build.sh` builds the APK with `cargo-ndk` and no Gradle. `RELEASE=1` plus the `KEYSTORE`, `KEYSTORE_PASS`, `KEY_PASS` and `KEY_ALIAS` variables sign it.

## Data

One SQLite file, `tunebench.db`, in `$XDG_CONFIG_HOME/tunebench` (or `~/.config/tunebench`). Set `TUNEBENCH_CONFIG_DIR` to use another folder. Tests and `cargo run` never open your real one unless `TUNEBENCH_ALLOW_REAL_CONFIG=1` is set.

Settings live in that database and it is the source of truth. `tunebench config get|set|export|import` reads and changes them without the window, and `config get` lists every key with its meaning. A file called `tunebench.toml.seed` in the data folder, in the `key = "value"` form that `config export` prints, is read once into an empty store on first start and then left alone.

## Headless commands

Every feature can be checked without a window:

```
tunebench check subscriptions.csv      import into a temporary store, refresh, resolve one track
tunebench play check <video id>        play to a null sink, report first sound and the clock
tunebench play video <video id>        the same with the picture, in either mode
tunebench play next <id> <id>          time the advance from one track to the next
tunebench db check                     integrity check and what the store holds
tunebench log tail                     the last lines of the log
tunebench --script <steps>             drive the window and write screenshots
```

`tunebench --help` lists them all.

## Logs

The log is in `logs/` in the data folder (`tunebench log path`) and is copied to the console. Set the level with `TUNEBENCH_LOG=debug` for one run or `tunebench log level debug` to keep it, per module if you like (`info,lumina_video_core=debug`). Rotation is derived from the log itself at each start, and `tunebench log stats` prints the reading. Tokens, URLs and channel names are redacted.

## Releasing

A release is a pushed `v*` tag. CI builds every package and publishes them with `SHA256SUMS`.

1. Bump `version` in `Cargo.toml`, add `## [x.y.z] - YYYY-MM-DD` to `CHANGELOG.md`, run `cargo check --workspace --locked`, commit.
2. Dry run: start the Release workflow by hand with the tag as input. It builds everything and publishes nothing.
3. `git tag vX.Y.Z && git push origin vX.Y.Z`.

The Android job needs the secrets `SIGNING_KEYSTORE_BASE64`, `SIGNING_STORE_PASSWORD`, `SIGNING_KEY_PASSWORD` and `SIGNING_KEY_ALIAS`. A tag build with them missing fails on purpose.

`scripts/check-pins.sh` checks that lumina-video, glass_bench and hwmedia each come from one pinned revision. `scripts/make-icons.py` regenerates the `.ico`, `.icns` and Linux icon from the same artwork as `assets/icon.svg`.

## Licence

GPL-3.0-or-later. tunebench resolves streams with the GPL-3.0 crate [rustypipe](https://crates.io/crates/rustypipe), so the whole program is GPL.
