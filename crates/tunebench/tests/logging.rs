use std::path::Path;
use std::process::Command;

const SECRET_ID: &str = "UCcanaryCANARYcanary0001";
const SECRET_NAME: &str = "Canary Secret Channel";
const SIGNED: &str =
    "https://rr9---sn-canary.googlevideo.com/videoplayback?expire=1&sig=CANARYSIGNATURE";

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_tunebench"))
}

fn in_dir(c: &mut Command, dir: &Path) {
    c.env("TUNEBENCH_CONFIG_DIR", dir)
        .env("TUNEBENCH_LOG", "debug")
        .env("RUST_BACKTRACE", "0");
}

fn log_text(dir: &Path) -> String {
    let mut text = String::new();
    for e in std::fs::read_dir(dir.join("logs")).unwrap() {
        text.push_str(&std::fs::read_to_string(e.unwrap().path()).unwrap());
    }
    text
}

#[test]
fn a_channel_and_a_signed_url_sent_through_every_log_route_never_reach_the_log() {
    let d = tempfile::tempdir().unwrap();
    let subs = d.path().join("subs.json");
    std::fs::write(
        &subs,
        format!(r#"[{{"id":"{SECRET_ID}","title":"{SECRET_NAME}"}}]"#),
    )
    .unwrap();
    let mut c = bin();
    in_dir(&mut c, d.path());
    let out = c.args(["import", subs.to_str().unwrap()]).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut c = bin();
    in_dir(&mut c, d.path());
    let out = c
        .args([
            "log",
            "canary",
            &format!("{SECRET_ID} {SECRET_NAME}"),
            SIGNED,
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let log = log_text(d.path());
    for route in [
        "canary info",
        "canary warn",
        "canary error",
        "canary span",
        "canary chain",
        "canary tracing",
        "crash in thread",
    ] {
        assert!(
            log.contains(route),
            "route {route} did not reach the log:\n{log}"
        );
    }
    for secret in [SECRET_ID, SECRET_NAME, "CANARYSIGNATURE", "videoplayback"] {
        assert!(
            !log.contains(secret),
            "{secret} leaked into the log:\n{log}"
        );
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    for secret in [SECRET_ID, SECRET_NAME, "CANARYSIGNATURE"] {
        assert!(
            !stderr.contains(secret),
            "{secret} leaked to the console:\n{stderr}"
        );
    }
    assert!(
        log.contains("stack backtrace") || log.contains("backtrace"),
        "{log}"
    );
}

#[test]
fn unknown_arguments_print_usage_exit_2_and_never_open_a_window() {
    let d = tempfile::tempdir().unwrap();
    for args in [
        vec!["--frobnicate"],
        vec!["log"],
        vec!["config", "wipe"],
        vec!["play"],
    ] {
        let mut c = bin();
        in_dir(&mut c, d.path());
        c.env_remove("WAYLAND_DISPLAY").env_remove("DISPLAY");
        let out = c.args(&args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("usage:"),
            "{args:?}"
        );
    }
}

#[test]
fn the_log_commands_and_config_commands_work_without_a_window() {
    let d = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let mut c = bin();
        in_dir(&mut c, d.path());
        c.env_remove("TUNEBENCH_LOG");
        let out = c.args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    };
    assert!(run(&["config", "set", "player.volume", "35"]).contains("player.volume = \"35\""));
    assert_eq!(run(&["config", "get", "player.volume"]).trim(), "35");
    let exported = run(&["config", "export"]);
    assert!(exported.contains("player.volume = \"35\""), "{exported}");
    let file = d.path().join("settings.txt");
    std::fs::write(&file, exported.replace("\"35\"", "\"60\"")).unwrap();
    assert!(run(&["config", "import", file.to_str().unwrap()]).contains("imported"));
    assert_eq!(run(&["config", "get", "player.volume"]).trim(), "60");
    assert!(run(&["log", "level", "debug"]).contains("debug"));
    assert!(run(&["log", "level"]).contains("stored: debug"));
    let path = run(&["log", "path"]);
    assert!(path.contains("tunebench_rCURRENT.log"), "{path}");
    let tail = run(&["log", "tail", "200"]);
    assert!(tail.contains("tunebench 0.1.0 revision "), "{tail}");
    assert!(!tail.contains("revision unknown"), "{tail}");
    assert!(tail.contains("setting player.volume"), "{tail}");
    let to = d.path().join("all.log");
    assert!(run(&["log", "export", to.to_str().unwrap()]).contains("wrote"));
    assert!(
        std::fs::read_to_string(&to)
            .unwrap()
            .contains("config set: finished")
    );
    let mut c = bin();
    in_dir(&mut c, d.path());
    let out = c.args(["config", "set", "loudness", "3"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown setting loudness"));
    let mut c = bin();
    in_dir(&mut c, d.path());
    let out = c
        .args(["config", "set", "player.volume", "101"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("from 0 to 100"), "{err}");
}

#[test]
fn a_window_run_on_an_empty_store_keeps_its_log_to_the_startup_block_and_one_no_channels_line() {
    let d = tempfile::tempdir().unwrap();
    let mut c = bin();
    in_dir(&mut c, d.path());
    c.env("VK_ICD_FILENAMES", "/usr/share/vulkan/icd.d/lvp_icd.json");
    c.env("__EGL_VENDOR_LIBRARY_FILENAMES", "/nonexistent");
    c.env_remove("WAYLAND_DISPLAY").env_remove("DISPLAY");
    let script = "wait:1200, quit";
    let out = c.args(["--script", script]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if !out.status.success() {
        assert!(
            stderr.contains("no display"),
            "the window run failed for another reason: {stderr}"
        );
    }
    let log = log_text(d.path());
    let info: Vec<&str> = log.lines().filter(|l| l.contains("] INFO ")).collect();
    if log.lines().any(|l| l.contains("gpu adapter")) {
        assert!(
            info.iter().any(|l| l.contains("No channels yet")),
            "the log never said there are no channels:\n{log}"
        );
    }
    assert!(
        !log.lines().any(|l| l.contains("refresh of")),
        "an empty store ran a refresh:\n{log}"
    );
    assert!(
        !info.iter().any(|l| l.contains("next refresh in")),
        "the schedule was logged at INFO:\n{log}"
    );
}
