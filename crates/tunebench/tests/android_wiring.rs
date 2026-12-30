const ACTIVITY: &str =
    include_str!("../../../packaging/android/app/src/main/java/io/v0l/tunebench/MainActivity.kt");
const GRADLE: &str = include_str!("../../../packaging/android/app/build.gradle.kts");
const ENTRY: &str = include_str!("../src/android.rs");
const PLAYERS: [(&str, &str); 2] = [
    ("player.rs", include_str!("../src/player.rs")),
    (
        "player_android.rs",
        include_str!("../src/player_android.rs"),
    ),
];

#[test]
fn the_video_bridge_loads_the_library_the_app_ships_before_it_starts() {
    let library = env!("CARGO_PKG_NAME");
    assert!(ACTIVITY.contains(&format!("System.loadLibrary(\"{library}\")")));
    let named = ACTIVITY.find(&format!("LuminaVideo.nativeLibrary = \"{library}\""));
    let started = ACTIVITY.find("LuminaVideo.init(");
    assert!(named.is_some() && named < started);
}

#[test]
fn android_initialises_the_certificate_verifier_and_ships_its_java_half() {
    assert!(ENTRY.contains("rustls_platform_verifier::android::init_with_env"));
    assert!(GRADLE.contains("org.rustls:rustls-platform-verifier:"));
    assert!(GRADLE.contains("lockedVersion(\"rustls-platform-verifier-android\")"));
}

#[test]
fn every_player_takes_frames_so_its_position_moves() {
    for (name, source) in PLAYERS {
        assert!(source.contains("poll_new_frame()"), "{name}");
    }
}

#[test]
fn the_android_player_ends_on_the_end_of_stream_the_core_reports() {
    assert!(PLAYERS[1].1.contains("if self.core.is_eos()"));
}
