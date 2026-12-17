use std::path::{Path, PathBuf};

pub const CONFIG_DIR_VAR: &str = "TUNEBENCH_CONFIG_DIR";
pub const REFUSE_VAR: &str = "TUNEBENCH_REFUSE_REAL_CONFIG";
pub const ALLOW_VAR: &str = "TUNEBENCH_ALLOW_REAL_CONFIG";
pub const APP_DIR: &str = "tunebench";

pub fn refusing_real_config() -> bool {
    cfg!(test)
        || std::env::var(REFUSE_VAR).is_ok_and(|v| !v.is_empty() && v != "0")
        || (std::env::var_os("CARGO_MANIFEST_DIR").is_some()
            && std::env::var_os(ALLOW_VAR).is_none())
}

pub fn resolve(env: &dyn Fn(&str) -> Option<String>, refuse_real: bool) -> Result<PathBuf, String> {
    if let Some(d) = env(CONFIG_DIR_VAR).filter(|d| !d.is_empty()) {
        return Ok(PathBuf::from(d));
    }
    if refuse_real {
        return Err(format!(
            "refusing to open the real tunebench config directory under test: set {CONFIG_DIR_VAR} to a temporary directory (or {ALLOW_VAR}=1 for a deliberate cargo run on your own config)"
        ));
    }
    env("XDG_CONFIG_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| env("HOME").map(|h| Path::new(&h).join(".config")))
        .map(|base| base.join(APP_DIR))
        .ok_or_else(|| {
            format!("no config directory: set {CONFIG_DIR_VAR}, XDG_CONFIG_HOME or HOME")
        })
}

pub fn config_dir() -> PathBuf {
    match resolve(&|k| std::env::var(k).ok(), refusing_real_config()) {
        Ok(dir) => dir,
        Err(e) => {
            log::warn!("{e}");
            sandbox_dir()
        }
    }
}

pub fn sandbox_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let dir =
            std::env::temp_dir().join(format!("tunebench-test-config-{}", std::process::id()));
        if let Err(e) = std::fs::create_dir_all(&dir) {
            panic!(
                "cannot create the test config directory {}: {e}",
                dir.display()
            );
        }
        dir
    })
    .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn an_app_files_dir_alone_is_enough_with_no_home_and_no_xdg() {
        let env = env_of(&[(CONFIG_DIR_VAR, "/data/user/0/io.v0l.tunebench/files")]);
        for refuse in [true, false] {
            assert_eq!(
                resolve(&env, refuse).unwrap(),
                PathBuf::from("/data/user/0/io.v0l.tunebench/files")
            );
        }
    }

    #[test]
    fn the_home_directory_is_refused_when_guarded() {
        let env = env_of(&[("HOME", "/tmp/h"), ("XDG_CONFIG_HOME", "/tmp/x")]);
        let err = resolve(&env, true).unwrap_err();
        assert!(err.contains("refusing"), "{err}");
    }

    #[test]
    fn an_explicit_directory_wins_when_guarded() {
        let env = env_of(&[(CONFIG_DIR_VAR, "/tmp/c"), ("HOME", "/tmp/h")]);
        assert_eq!(resolve(&env, true).unwrap(), PathBuf::from("/tmp/c"));
    }

    #[test]
    fn unguarded_falls_back_to_xdg_then_home() {
        let env = env_of(&[("HOME", "/tmp/h"), ("XDG_CONFIG_HOME", "/tmp/x")]);
        assert_eq!(
            resolve(&env, false).unwrap(),
            PathBuf::from("/tmp/x/tunebench")
        );
        let env = env_of(&[("HOME", "/tmp/h")]);
        assert_eq!(
            resolve(&env, false).unwrap(),
            PathBuf::from("/tmp/h/.config/tunebench")
        );
        assert!(resolve(&env_of(&[]), false).is_err());
    }

    #[test]
    fn the_test_process_never_gets_the_real_directory() {
        assert!(refusing_real_config());
        let dir = config_dir();
        assert!(dir.starts_with(std::env::temp_dir()), "{}", dir.display());
    }
}
