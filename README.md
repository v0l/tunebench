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

Keys: Space play or pause, N or Right next (marks the track heard), P or Left previous, L like, Up and Down move the list cursor, Enter play the chosen row, Q queue, K liked, Esc back, comma and full stop seek, minus and equals volume. `tunebench --help` lists the headless checks.

## Data

One SQLite file, `tunebench.db`, in `$XDG_CONFIG_HOME/tunebench` (or `~/.config/tunebench`). Set `TUNEBENCH_CONFIG_DIR` to use another directory. Tests and `cargo run` never open the real one unless `TUNEBENCH_ALLOW_REAL_CONFIG=1` is set.

## Licence

MIT
