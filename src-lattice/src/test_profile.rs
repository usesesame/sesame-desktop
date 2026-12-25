use sesame_app::vault::random_id;

pub(crate) fn fictional_password() -> String {
    (0..32)
        .map(|_| random_id())
        .find(|value| sesame_core::password_analysis::check_new_master_password(value).is_ok())
        .expect("generate a valid fictional password")
}

pub(crate) struct TempDataDir(pub(crate) std::path::PathBuf);

impl TempDataDir {
    pub(crate) fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!("sesame-{label}-{}", random_id()));
        #[cfg_attr(windows, allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&path).unwrap();
        Self(path)
    }

    pub(crate) fn asking_for_password(self) -> Self {
        std::fs::write(
            self.0
                .join(sesame_app::desktop_settings::DESKTOP_SETTINGS_FILE),
            br#"{"requirePasswordForSecrets":true}"#,
        )
        .unwrap();
        self
    }
}

impl Drop for TempDataDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn run_in_test_wallet() -> bool {
    run_in_test_wallet_with(&[], &[])
}

#[cfg(target_os = "linux")]
pub(crate) fn run_in_test_wallet_with(keep: &[&str], arguments: &[&str]) -> bool {
    if std::env::var_os("SESAME_TEST_WALLET_CHILD").is_some() {
        return false;
    }
    let dir = TempDataDir::new("wallet");
    let status = std::process::Command::new("dbus-run-session")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &dir.0)
        .env("XDG_RUNTIME_DIR", &dir.0)
        .env("SESAME_TEST_WALLET_CHILD", "1")
        .envs(
            keep.iter()
                .filter_map(|name| Some((*name, std::env::var_os(name)?))),
        )
        .args(["--", "sh", "-ec", r#"
            printf 'fictional test wallet' | gnome-keyring-daemon --unlock --components=secrets >/dev/null
            exec "$@"
        "#, "wallet"])
        .arg(std::env::current_exe().unwrap())
        .arg("--exact")
        .arg(std::thread::current().name().unwrap())
        .args(arguments)
        .status()
        .unwrap();
    assert!(status.success());
    true
}
