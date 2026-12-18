use std::time::{Duration, Instant};

use tunebench_core::mode::Mode;
use tunebench_core::now_ms;
use tunebench_core::preload::Resolver;
use tunebench_core::preload::{Preloader, YtDlp};
use tunebench_core::probe::{Verdict, vet_reopen};
use tunebench_core::redact::redact_urls;
use tunebench_core::store::Store;
use tunebench_core::timing::{Deadline, Kind};
use tunebench_core::ytdlp::{self, Resolved};

use crate::cli::Target;
use crate::player::{Player, PlayerEvent};

fn resolve_vetted(
    store: &Store,
    target: &Target,
    mode: Mode,
    from: Duration,
    mut attempt: u32,
) -> Result<(Resolved, Duration, u32), String> {
    let at_ms = from.as_millis() as i64;
    let limit = store.deadline(Kind::Resolve)?.limit;
    loop {
        let (resolved, took) = resolve_target(store, target, mode)?;
        match vet_reopen(&resolved, attempt, at_ms, limit) {
            Verdict::Open => return Ok((resolved, took, attempt)),
            Verdict::ResolveAgain {
                attempt: next,
                line,
            } => {
                println!("{line}");
                attempt = next;
            }
            Verdict::GiveUp(cause) => return Err(cause),
        }
    }
}

fn resolve_target(
    store: &Store,
    target: &Target,
    mode: Mode,
) -> Result<(Resolved, Duration), String> {
    match target {
        Target::Url(url) => Ok((ytdlp::direct(url, mode.is_video()), Duration::ZERO)),
        Target::Id(id) => {
            let run = tunebench_core::preload::PlatformResolver::default().resolve(
                id,
                mode,
                &store.deadline(Kind::Resolve)?,
            );
            store.record_timing(Kind::Resolve, now_ms(), run.took, run.result.is_ok())?;
            let resolved = run.result.map_err(|e| format!("resolve: {e}"))?;
            Ok((resolved, run.took))
        }
    }
}

pub fn poll_tick() -> Duration {
    lumina_video_core::packet_audio::NULL_OUTPUT_PERIOD
}

pub struct Started {
    pub player: Player,
    pub resolved: Resolved,
    pub opened: Instant,
    pub attempts: u32,
}

pub fn start(
    store: &Store,
    target: &Target,
    from: Duration,
    tick: Duration,
) -> Result<Started, String> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        let (resolved, took, probed) = resolve_vetted(store, target, Mode::Audio, from, attempt)?;
        attempt = probed;
        println!(
            "resolve {attempt}: {} ms, {} {} {} Hz {} ch, {} s",
            took.as_millis(),
            resolved.container.as_deref().unwrap_or("?"),
            resolved.codec.as_deref().unwrap_or("?"),
            resolved
                .sample_rate
                .map(|x| x.to_string())
                .unwrap_or("?".into()),
            resolved
                .channels
                .map(|x| x.to_string())
                .unwrap_or("?".into()),
            resolved
                .duration
                .map(|d| d.as_secs().to_string())
                .unwrap_or("?".into()),
        );
        let deadline = store.deadline(Kind::FirstSound)?;
        let opened = Instant::now();
        let mut player = Player::open(&resolved.url, from, 100)?;
        match wait_first_sound(&mut player, &deadline, opened, tick) {
            Ok(after) => {
                store.record_timing(Kind::FirstSound, now_ms(), after, true)?;
                return Ok(Started {
                    player,
                    resolved,
                    opened,
                    attempts: attempt,
                });
            }
            Err(e) => {
                store.record_timing(Kind::FirstSound, now_ms(), opened.elapsed(), false)?;
                let e = redact_urls(&e);
                if ytdlp::link_gave_out(&e) && ytdlp::reopen_attempt(attempt, 0, 0).is_some() {
                    println!(
                        "{}",
                        ytdlp::reopen_line(
                            &resolved.video_id,
                            attempt + 1,
                            from.as_millis() as i64,
                            &e,
                            Some(ytdlp::url_host(&resolved.url))
                        )
                    );
                    continue;
                }
                return Err(format!("no sound after {attempt} attempts: {e}"));
            }
        }
    }
}

fn wait_first_sound(
    player: &mut Player,
    deadline: &Deadline,
    opened: Instant,
    tick: Duration,
) -> Result<Duration, String> {
    loop {
        for ev in player.poll() {
            match ev {
                PlayerEvent::FirstSound { after } => return Ok(after),
                PlayerEvent::Failed(e) => return Err(e),
                _ => {}
            }
        }
        if deadline.limit.is_some_and(|l| opened.elapsed() > l) {
            return Err(format!(
                "nothing played in {} ms (deadline {})",
                opened.elapsed().as_millis(),
                deadline.describe()
            ));
        }
        std::thread::sleep(tick);
    }
}

type Opened = (
    Player,
    Resolved,
    Instant,
    Option<Duration>,
    Option<Duration>,
);

fn open_mode(
    store: &Store,
    target: &Target,
    mode: Mode,
    from: Duration,
    tick: Duration,
) -> Result<Opened, String> {
    let (resolved, took, _) = resolve_vetted(store, target, mode, from, 1)?;
    println!(
        "resolve ({}): {} ms, picture {}, {} {}",
        if mode.is_video() {
            "video"
        } else {
            "audio only"
        },
        took.as_millis(),
        resolved.picture,
        resolved.container.as_deref().unwrap_or("?"),
        resolved.codec.as_deref().unwrap_or("?"),
    );
    let opened = Instant::now();
    let mut player = match mode {
        Mode::Video { height } if resolved.picture => {
            Player::open_video(&resolved.url, from, 100, height)?
        }
        _ => Player::open(&resolved.url, from, 100)?,
    };
    let wait_picture = player.has_video();
    let limit = store.deadline(Kind::first_sound(wait_picture))?;
    let (mut sound, mut picture) = (None, None);
    while sound.is_none() || (wait_picture && picture.is_none()) {
        for ev in player.poll() {
            match ev {
                PlayerEvent::FirstSound { after } => sound = Some(after),
                PlayerEvent::FirstPicture { after } => picture = Some(after),
                PlayerEvent::Failed(e) => return Err(redact_urls(&e)),
                _ => {}
            }
        }
        if limit.limit.is_some_and(|l| opened.elapsed() > l) {
            return Err(format!(
                "nothing played in {} ms (deadline {})",
                opened.elapsed().as_millis(),
                limit.describe()
            ));
        }
        std::thread::sleep(tick);
    }
    if let Some(s) = sound {
        store.record_timing(Kind::first_sound(wait_picture), now_ms(), s, true)?;
    }
    Ok((player, resolved, opened, sound, picture))
}

fn describe_open(label: &str, player: &Player, sound: Option<Duration>, picture: Option<Duration>) {
    let rd = player.reading();
    println!(
        "{label}: first sound {} ms, first picture {} ms, picture {}, variant height {}",
        sound
            .map(|d| d.as_millis().to_string())
            .unwrap_or("none".into()),
        picture
            .map(|d| d.as_millis().to_string())
            .unwrap_or("none".into()),
        rd.picture_size
            .map(|(w, h)| format!("{w}x{h}"))
            .unwrap_or("none".into()),
        rd.variant_height
            .map(|h| h.to_string())
            .unwrap_or("?".into()),
    );
}

pub fn play_video(
    target: &Target,
    audio_only: bool,
    area: Option<u32>,
    seconds: u64,
    switch: bool,
) -> Result<(), String> {
    Player::set_null_output(true);
    let store = Store::open_default()?;
    let tick = poll_tick();
    let video = !audio_only;
    let mode = Mode::for_setting(video, area);
    let (mut player, _, _, sound, picture) = open_mode(&store, target, mode, Duration::ZERO, tick)?;
    describe_open(
        if video { "video" } else { "audio only" },
        &player,
        sound,
        picture,
    );
    let listen = Duration::from_secs(seconds);
    let mut last_report = Duration::ZERO;
    while player.position() < listen {
        for ev in player.poll() {
            match ev {
                PlayerEvent::Failed(e) => return Err(redact_urls(&e)),
                PlayerEvent::Ended => {
                    println!(
                        "ended at {} ms of a {} s listen",
                        player.position().as_millis(),
                        seconds
                    );
                    return Ok(());
                }
                _ => {}
            }
        }
        if player.position() >= last_report + Duration::from_secs(2) {
            last_report = player.position();
            let rd = player.reading();
            println!(
                "  at {} ms: frames {}, decoded_to_end {}, underruns {}",
                rd.position.as_millis(),
                rd.frames_shown,
                player.decoded_to_end(),
                rd.underruns
            );
        }
        std::thread::sleep(tick);
    }
    let rd = player.reading();
    println!(
        "played to {} ms: {} picture frames, {} underruns",
        rd.position.as_millis(),
        rd.frames_shown,
        rd.underruns
    );
    if switch {
        let at = player.position();
        let other = Mode::for_setting(!video, area);
        drop(player);
        let gap = Instant::now();
        let (mut player, _, _, sound, picture) = open_mode(&store, target, other, at, tick)?;
        println!(
            "switch gap: {} ms until sound again (resume at {} ms)",
            gap.elapsed().as_millis(),
            at.as_millis()
        );
        describe_open(
            if !video { "video" } else { "audio only" },
            &player,
            sound,
            picture,
        );
        let until = at + Duration::from_secs(3);
        while player.position() < until {
            player.poll();
            std::thread::sleep(tick);
        }
        println!(
            "after the switch position {} ms",
            player.position().as_millis()
        );
    }
    Ok(())
}

pub fn play_next(first: &str, next: &str, seconds: u64, preload: bool) -> Result<(), String> {
    Player::set_null_output(true);
    let store = Store::open_default()?;
    let tick = poll_tick();
    let resolve_deadline = store.deadline(Kind::Resolve)?;
    let Started { mut player, .. } =
        start(&store, &Target::Id(first.to_string()), Duration::ZERO, tick)?;
    let mut preloader = Preloader::new(YtDlp);
    if preload {
        preloader.want(Some(next));
    }
    let listen = Duration::from_secs(seconds);
    while player.position() < listen {
        player.poll();
        preloader.poll(&resolve_deadline);
        std::thread::sleep(tick);
    }
    println!(
        "preload ready at the end of track 1: {}",
        preloader.ready_id() == Some(next)
    );
    drop(player);
    let advanced = Instant::now();
    let (rx, hit) = preloader.acquire(next, &resolve_deadline, now_ms());
    let run = rx.recv().map_err(|e| e.to_string())?;
    let resolve_wait = advanced.elapsed();
    let resolved = run.result.map_err(|e| format!("resolve: {e}"))?;
    println!(
        "next track: preloaded {hit}, resolve took {} ms, waited {} ms for it, {} {}",
        run.took.as_millis(),
        resolve_wait.as_millis(),
        resolved.container.as_deref().unwrap_or("?"),
        resolved.codec.as_deref().unwrap_or("?"),
    );
    let opened = Instant::now();
    let mut player = Player::open(&resolved.url, Duration::ZERO, 100)?;
    let open_to_sound = wait_first_sound(
        &mut player,
        &store.deadline(Kind::FirstSound)?,
        opened,
        tick,
    )
    .map_err(|e| redact_urls(&e))?;
    println!(
        "next track first sound: {} ms after advance ({} ms resolve wait + {} ms open to sound)",
        advanced.elapsed().as_millis(),
        resolve_wait.as_millis(),
        open_to_sound.as_millis()
    );
    Ok(())
}

pub fn reopen_at(
    store: &Store,
    target: &Target,
    resolved: &Resolved,
    attempt: u32,
    from: Duration,
    at: Duration,
    cause: &str,
) -> Result<Option<(Player, Resolved, u32)>, String> {
    let Some(next) = ytdlp::reopen_attempt(attempt, from.as_millis() as i64, at.as_millis() as i64)
    else {
        return Ok(None);
    };
    println!(
        "{}",
        ytdlp::reopen_line(
            &resolved.video_id,
            next,
            at.as_millis() as i64,
            cause,
            Some(ytdlp::url_host(&resolved.url))
        )
    );
    let (fresh, _, next) = resolve_vetted(store, target, Mode::Audio, at, next)?;
    let player = Player::open(&fresh.url, at, 100)?;
    Ok(Some((player, fresh, next)))
}

pub fn play_check(target: &Target, seconds: Option<u64>, from: Option<u64>) -> Result<(), String> {
    Player::set_null_output(true);
    let store = Store::open_default()?;
    let tick = poll_tick();
    let from = Duration::from_secs(from.unwrap_or(0));
    println!(
        "first sound deadline: {}",
        store.deadline(Kind::FirstSound)?.describe()
    );
    let clicked = Instant::now();
    let Started {
        mut player,
        mut resolved,
        opened,
        attempts,
    } = start(&store, target, from, tick)?;
    let mut reopens = attempts;
    let mut segment_from = from;
    println!(
        "first sound: {} ms after open, {} ms after resolve start, {attempts} attempt(s)",
        player.first_sound().unwrap_or_default().as_millis(),
        clicked.elapsed().as_millis()
    );
    let listen = match (seconds, resolved.duration) {
        (Some(s), _) => from + Duration::from_secs(s),
        (None, Some(d)) => d,
        (None, None) => return Err("no --seconds and yt-dlp gave no duration".into()),
    };
    let mut samples: Vec<(Duration, Duration)> = Vec::new();
    let mut ended = false;
    let mut next_print = Duration::ZERO;
    let mut pause_report: Option<String> = None;
    let mut before_pause = 0;
    let halfway = from + listen.saturating_sub(from) / 2;
    while !ended {
        for ev in player.poll() {
            match ev {
                PlayerEvent::Position(p) => {
                    let wall = opened.elapsed();
                    samples.push((wall, p));
                    if wall >= next_print {
                        let rd = player.reading();
                        println!(
                            "clock: wall {:>6} ms  position {:>6} ms  played {} frames  peak {:.2}",
                            wall.as_millis(),
                            p.as_millis(),
                            rd.samples_played,
                            rd.peak
                        );
                        next_print = wall + Duration::from_secs(1);
                    }
                }
                PlayerEvent::Ended => ended = true,
                PlayerEvent::Failed(e) => {
                    let e = redact_urls(&e);
                    let at = samples
                        .last()
                        .map(|(_, p)| *p)
                        .unwrap_or_default()
                        .max(segment_from);
                    if !ytdlp::link_gave_out(&e) {
                        return Err(e);
                    }
                    match reopen_at(&store, target, &resolved, reopens, segment_from, at, &e)? {
                        Some((p, r, n)) => {
                            player = p;
                            resolved = r;
                            reopens = n;
                            segment_from = at;
                            break;
                        }
                        None => return Err(e),
                    }
                }
                PlayerEvent::FirstSound { .. } | PlayerEvent::FirstPicture { .. } => {}
            }
        }
        let at = samples.last().map(|(_, p)| *p).unwrap_or_default();
        if seconds.is_some() && at >= listen {
            break;
        }
        if pause_report.is_none() && at >= halfway {
            before_pause = samples.len();
            pause_report = Some(pause_hold(&mut player, Duration::from_secs(1)));
        }
        std::thread::sleep(tick);
    }
    if let Some(line) = &pause_report {
        println!("{line}");
    }
    let rd = player.reading();
    println!(
        "decoder: {} {} Hz {} ch, output {}, underruns {}",
        rd.codec.as_deref().unwrap_or("?"),
        rd.source_rate,
        rd.source_channels,
        rd.output.as_deref().unwrap_or("?"),
        rd.underruns
    );
    let steady = if before_pause > 1 {
        &samples[..before_pause]
    } else {
        &samples[..]
    };
    let verdict = clock_verdict(steady);
    let after = clock_verdict(&samples[before_pause.min(samples.len())..]);
    println!("{}", verdict.line);
    if before_pause > 0 {
        println!("after resume {}", after.line);
    }
    if let Some((_, p)) = samples.first() {
        println!(
            "start: first position {} ms, asked for {} ms",
            p.as_millis(),
            from.as_millis()
        );
    }
    println!(
        "ended: {ended}{}",
        samples
            .last()
            .map(|(_, p)| format!(" at {} ms of {} ms", p.as_millis(), listen.as_millis()))
            .unwrap_or_default()
    );
    if !verdict.advancing || (before_pause > 0 && !after.advancing) {
        return Err("the playback clock did not advance".into());
    }
    Ok(())
}

fn pause_hold(player: &mut Player, hold: Duration) -> String {
    let before = player.position();
    player.set_paused(true);
    std::thread::sleep(hold);
    let held = player.position();
    player.set_paused(false);
    format!(
        "pause: clock moved {} ms while paused for {} ms (output latency allowance {} ms)",
        held.saturating_sub(before).as_millis(),
        hold.as_millis(),
        player.clock_tolerance().as_millis()
    )
}

pub struct ClockVerdict {
    pub advancing: bool,
    pub line: String,
}

pub fn clock_verdict(samples: &[(Duration, Duration)]) -> ClockVerdict {
    let (Some(first), Some(last)) = (samples.first(), samples.last()) else {
        return ClockVerdict {
            advancing: false,
            line: "clock: no position after the first sound".into(),
        };
    };
    let monotonic = samples.windows(2).all(|w| w[1].1 >= w[0].1);
    let wall = last.0.saturating_sub(first.0);
    let media = last.1.saturating_sub(first.1);
    let rate = if wall.is_zero() {
        0.0
    } else {
        media.as_secs_f64() / wall.as_secs_f64()
    };
    ClockVerdict {
        advancing: monotonic && media > Duration::ZERO,
        line: format!(
            "clock: {} ms of media over {} ms of wall time (rate {rate:.3}), monotonic {monotonic}, {} readings",
            media.as_millis(),
            wall.as_millis(),
            samples.len()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    #[test]
    fn a_clock_that_moves_forward_passes() {
        let v = clock_verdict(&[(ms(0), ms(0)), (ms(500), ms(490)), (ms(1000), ms(1000))]);
        assert!(v.advancing, "{}", v.line);
        assert!(v.line.contains("rate 1.000"), "{}", v.line);
    }

    #[test]
    fn a_stuck_or_backward_clock_fails() {
        assert!(!clock_verdict(&[(ms(0), ms(5)), (ms(900), ms(5))]).advancing);
        assert!(!clock_verdict(&[(ms(0), ms(50)), (ms(900), ms(40))]).advancing);
        assert!(!clock_verdict(&[]).advancing);
    }

    #[test]
    fn stream_urls_are_cut_to_their_host_in_messages() {
        let e = "Open failed: Failed to open https://rr2.example.invalid/videoplayback?ip=1.2.3.4&sig=x: Server returned 403";
        let r = redact_urls(e);
        assert_eq!(
            r,
            "Open failed: Failed to open https://rr2.example.invalid/...: Server returned 403"
        );
        assert!(ytdlp::open_was_refused(&r));
    }
}
