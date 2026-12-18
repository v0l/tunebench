use std::path::Path;

const OPEN_CALLS: [&str; 2] = ["Player::open(", "Player::open_video("];

const THROUGH_THE_REOPEN_DECISION: [(&str, usize); 2] = [("play_check.rs", 5), ("playback.rs", 2)];

const LOCAL_FILE_CALLS: [(&str, usize, &str); 1] = [(
    "window.rs",
    1,
    "a clip the test generates with ffmpeg in a temp dir, never an http url, so no signed url can refuse it",
)];

fn count_in(file: &str) -> usize {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(file);
    let text = std::fs::read_to_string(path).unwrap();
    OPEN_CALLS.iter().map(|c| text.matches(c).count()).sum()
}

fn source_files() -> Vec<String> {
    std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".rs") && !n.starts_with("player"))
        .collect()
}

#[test]
fn every_player_open_goes_through_the_reopen_decision_or_is_a_named_local_file() {
    let mut unknown = Vec::new();
    for file in source_files() {
        let found = count_in(&file);
        let allowed = THROUGH_THE_REOPEN_DECISION
            .iter()
            .find(|(f, _)| *f == file)
            .map(|(_, n)| *n)
            .or_else(|| {
                LOCAL_FILE_CALLS
                    .iter()
                    .find(|(f, _, _)| *f == file)
                    .map(|(_, n, _)| *n)
            })
            .unwrap_or(0);
        if found != allowed {
            unknown.push(format!(
                "{file}: {found} open calls, {allowed} accounted for"
            ));
        }
    }
    assert!(unknown.is_empty(), "{unknown:?}");
}

#[test]
fn a_file_that_opens_through_the_reopen_decision_calls_the_vetting_function() {
    for (file, _) in THROUGH_THE_REOPEN_DECISION {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(file);
        let text = std::fs::read_to_string(path).unwrap();
        assert!(
            text.contains("vet_reopen(") || text.contains("resolve_vetted("),
            "{file}"
        );
    }
}
