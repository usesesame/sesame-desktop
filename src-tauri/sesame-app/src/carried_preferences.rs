use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use crate::vault::storage::atomic_replace;
use crate::vault::VaultResult;

pub const CARRIED_PREFERENCES_FILE: &str = "desktop-preferences.json";
pub const AUTO_LOCK_MINUTES: [u32; 4] = [1, 5, 15, 30];
pub const CLIPBOARD_CLEAR_SECONDS: [u32; 3] = [10, 30, 60];
pub const LIST_WIDTH: std::ops::RangeInclusive<u32> = 300..=460;
const DEFAULT_SHORTCUT: &str = "Ctrl+Alt+S";
const MAX_SHORTCUT_BYTES: usize = 64;
const MAX_HOME_SECTIONS: usize = 24;
const MAX_SECTION_BYTES: usize = 24;
const MAX_FILE_BYTES: u64 = 16 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ThemePreference {
    #[default]
    Auto,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SortPreference {
    #[default]
    Name,
    Recent,
    Updated,
    Weakest,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CarriedPreferences {
    pub theme: ThemePreference,
    pub auto_lock_minutes: u32,
    pub clipboard_clear_seconds: u32,
    pub keep_in_tray: bool,
    pub update_checks: bool,
    pub site_icons: bool,
    pub sort_mode: SortPreference,
    pub quick_access_shortcut: String,
    pub list_width: u32,
    pub home_sections: Vec<String>,
    pub sync_notice_seen: bool,
    pub onboarding_dismissed: bool,
    pub recovery_verified: bool,
}

impl Default for CarriedPreferences {
    fn default() -> Self {
        Self {
            theme: ThemePreference::Auto,
            auto_lock_minutes: 5,
            clipboard_clear_seconds: 30,
            keep_in_tray: true,
            update_checks: true,
            site_icons: false,
            sort_mode: SortPreference::Name,
            quick_access_shortcut: DEFAULT_SHORTCUT.into(),
            list_width: 340,
            home_sections: Vec::new(),
            sync_notice_seen: false,
            onboarding_dismissed: false,
            recovery_verified: false,
        }
    }
}

impl CarriedPreferences {
    pub fn from_untrusted(value: &Value) -> Self {
        let fallback = Self::default();
        let number = |name: &str| {
            value
                .get(name)
                .and_then(Value::as_u64)
                .and_then(|number| u32::try_from(number).ok())
        };
        let flag = |name: &str, fallback: bool| {
            value.get(name).and_then(Value::as_bool).unwrap_or(fallback)
        };
        Self {
            theme: match value.get("theme").and_then(Value::as_str) {
                Some("light") => ThemePreference::Light,
                Some("dark") => ThemePreference::Dark,
                _ => ThemePreference::Auto,
            },
            auto_lock_minutes: number("autoLockMinutes")
                .filter(|minutes| AUTO_LOCK_MINUTES.contains(minutes))
                .unwrap_or(fallback.auto_lock_minutes),
            clipboard_clear_seconds: number("clipboardClearSeconds")
                .filter(|seconds| CLIPBOARD_CLEAR_SECONDS.contains(seconds))
                .unwrap_or(fallback.clipboard_clear_seconds),
            keep_in_tray: flag("keepInTray", fallback.keep_in_tray),
            update_checks: flag("updateChecks", fallback.update_checks),
            site_icons: flag("siteIcons", fallback.site_icons),
            sort_mode: match value.get("sortMode").and_then(Value::as_str) {
                Some("recent") => SortPreference::Recent,
                Some("updated") => SortPreference::Updated,
                Some("weakest") => SortPreference::Weakest,
                _ => SortPreference::Name,
            },
            quick_access_shortcut: value
                .get("quickAccessShortcut")
                .and_then(Value::as_str)
                .filter(|text| {
                    (1..=MAX_SHORTCUT_BYTES).contains(&text.len())
                        && text.bytes().all(|byte| byte.is_ascii_graphic())
                })
                .map_or(fallback.quick_access_shortcut, str::to_owned),
            list_width: number("listWidth")
                .filter(|width| LIST_WIDTH.contains(width))
                .unwrap_or(fallback.list_width),
            home_sections: value
                .get("homeSections")
                .and_then(Value::as_array)
                .map(|sections| {
                    sections
                        .iter()
                        .take(MAX_HOME_SECTIONS)
                        .filter_map(Value::as_str)
                        .filter(|section| {
                            (1..=MAX_SECTION_BYTES).contains(&section.len())
                                && section
                                    .bytes()
                                    .all(|byte| byte.is_ascii_lowercase() || byte == b'-')
                        })
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            sync_notice_seen: flag("syncNoticeSeen", fallback.sync_notice_seen),
            onboarding_dismissed: flag("onboardingDismissed", fallback.onboarding_dismissed),
            recovery_verified: flag("recoveryVerified", fallback.recovery_verified),
        }
    }

    pub fn read_at(path: &Path) -> Option<Self> {
        if !path.symlink_metadata().is_ok_and(|entry| entry.is_file()) {
            return None;
        }
        let bytes = crate::vault::util::read_file_with_limit(path, MAX_FILE_BYTES).ok()?;
        let value: Value = serde_json::from_slice(&bytes).ok()?;
        value.is_object().then(|| Self::from_untrusted(&value))
    }

    pub fn write_at(&self, path: &Path) -> VaultResult<()> {
        let bytes = serde_json::to_vec(self)
            .map_err(|_| "Sesame could not save your preferences.".to_string())?;
        atomic_replace(path, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("sesame-carried-{}", crate::vault::random_id()));
            std::fs::create_dir_all(&path).expect("scratch directory");
            Self(path)
        }

        fn file(&self) -> PathBuf {
            self.0.join(CARRIED_PREFERENCES_FILE)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn chosen() -> CarriedPreferences {
        CarriedPreferences {
            theme: ThemePreference::Dark,
            auto_lock_minutes: 1,
            clipboard_clear_seconds: 10,
            keep_in_tray: false,
            update_checks: false,
            site_icons: true,
            sort_mode: SortPreference::Weakest,
            quick_access_shortcut: "Ctrl+Shift+Space".into(),
            list_width: 412,
            home_sections: vec!["recent".into(), "-folders".into()],
            sync_notice_seen: true,
            onboarding_dismissed: true,
            recovery_verified: true,
        }
    }

    #[test]
    fn every_choice_survives_the_file() {
        let scratch = Scratch::new();
        chosen().write_at(&scratch.file()).expect("saved");
        assert_eq!(CarriedPreferences::read_at(&scratch.file()), Some(chosen()));
    }

    #[test]
    fn one_bad_value_falls_back_alone() {
        let good = serde_json::to_value(chosen()).expect("json");
        for name in good.as_object().expect("object").keys() {
            for bad in [json!(null), json!([]), json!("\u{0}nonsense"), json!(-1)] {
                let mut value = good.clone();
                value[name] = bad.clone();
                let mut expected = good.clone();
                expected[name] = serde_json::to_value(CarriedPreferences::default())
                    .expect("defaults")[name]
                    .clone();
                assert_eq!(
                    serde_json::to_value(CarriedPreferences::from_untrusted(&value)).expect("json"),
                    expected,
                    "{name} set to {bad}"
                );
            }
        }
    }

    #[test]
    fn a_file_cannot_switch_off_locking_or_clipboard_clearing() {
        for number in [0_u64, 2, 31, 61, 3600, u64::MAX] {
            let read = CarriedPreferences::from_untrusted(&json!({
                "autoLockMinutes": number,
                "clipboardClearSeconds": number,
                "listWidth": number,
            }));
            assert_eq!(read, CarriedPreferences::default(), "{number}");
        }
    }

    #[test]
    fn only_short_plain_names_reach_the_home_page() {
        let read = CarriedPreferences::from_untrusted(&json!({
            "homeSections": ["recent", "", 7, null, "Folders", "a b", "../health", "-types", "x".repeat(25)],
        }));
        assert_eq!(read.home_sections, ["recent", "-types"]);
        let many = CarriedPreferences::from_untrusted(&json!({
            "homeSections": vec!["recent"; 4000],
        }));
        assert_eq!(many.home_sections.len(), MAX_HOME_SECTIONS);
    }

    #[test]
    fn a_home_page_arranged_for_every_window_size_is_kept_whole() {
        let mut words: Vec<String> = ["-favourites", "-health", "-recent", "-folders", "-types"]
            .map(str::to_owned)
            .into();
        for width in ["slim", "mid", "wide"] {
            for section in ["favourites", "health", "recent", "folders", "types"] {
                words.push(format!("{width}-{section}-amy"));
            }
        }
        let read = CarriedPreferences::from_untrusted(&json!({ "homeSections": words }));
        assert_eq!(read.home_sections, words);
        let scratch = Scratch::new();
        read.write_at(&scratch.file()).expect("write");
        assert_eq!(CarriedPreferences::read_at(&scratch.file()), Some(read));
    }

    #[test]
    fn unusable_files_are_ignored_and_unknown_keys_are_allowed() {
        let scratch = Scratch::new();
        assert_eq!(CarriedPreferences::read_at(&scratch.file()), None);
        for bytes in [&b""[..], b"{", b"[]", b"\"dark\"", &[b' '; 20_000][..]] {
            std::fs::write(scratch.file(), bytes).expect("file");
            assert_eq!(CarriedPreferences::read_at(&scratch.file()), None);
        }
        std::fs::write(scratch.file(), br#"{"theme":"light","later":{"a":1}}"#).expect("file");
        assert_eq!(
            CarriedPreferences::read_at(&scratch.file()).map(|read| read.theme),
            Some(ThemePreference::Light)
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_is_ignored_and_never_written_through() {
        let scratch = Scratch::new();
        let target = scratch.0.join("target");
        std::fs::write(&target, br#"{"theme":"dark"}"#).expect("target");
        std::os::unix::fs::symlink(&target, scratch.file()).expect("link");
        assert_eq!(CarriedPreferences::read_at(&scratch.file()), None);
        chosen().write_at(&scratch.file()).expect("saved");
        assert_eq!(
            std::fs::read(&target).expect("target"),
            br#"{"theme":"dark"}"#
        );
    }
}
