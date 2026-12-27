use crate::host::HostCore;
use sesame_app::carried_preferences::{
    AUTO_LOCK_MINUTES, CARRIED_PREFERENCES_FILE, CLIPBOARD_CLEAR_SECONDS, CarriedPreferences,
    SortPreference, ThemePreference,
};
use sesame_native_ui::backend::Failure;
use sesame_native_ui::remembered::{Remembered, Theme};
use std::path::Path;

pub(crate) fn load(dir: &Path) -> CarriedPreferences {
    CarriedPreferences::read_at(&dir.join(CARRIED_PREFERENCES_FILE)).unwrap_or_default()
}

const SORTS: [SortPreference; 4] = [
    SortPreference::Name,
    SortPreference::Recent,
    SortPreference::Updated,
    SortPreference::Weakest,
];

impl HostCore {
    pub(crate) fn preferences(&self) -> CarriedPreferences {
        self.preferences
            .lock()
            .map(|value| value.clone())
            .unwrap_or_default()
    }

    pub(crate) fn change_preferences(
        &self,
        change: impl FnOnce(&mut CarriedPreferences),
    ) -> Result<(), Failure> {
        let mut current = self.preferences.lock().map_err(|_| Failure::Storage)?;
        let mut next = current.clone();
        change(&mut next);
        if next == *current {
            return Ok(());
        }
        next.write_at(&self.paths().data_dir().join(CARRIED_PREFERENCES_FILE))
            .map_err(|_| Failure::Storage)?;
        *current = next;
        Ok(())
    }

    pub(crate) fn timeouts(&self) -> (u32, u32) {
        let saved = self.preferences();
        (saved.auto_lock_minutes, saved.clipboard_clear_seconds)
    }

    pub(crate) fn save_timeouts(&self, (minutes, seconds): (u32, u32)) -> Result<(), Failure> {
        if !AUTO_LOCK_MINUTES.contains(&minutes) || !CLIPBOARD_CLEAR_SECONDS.contains(&seconds) {
            return Err(Failure::Conflict);
        }
        self.change_preferences(|next| {
            next.auto_lock_minutes = minutes;
            next.clipboard_clear_seconds = seconds;
        })?;
        self.cli.set_clear_after_seconds(u64::from(seconds));
        Ok(())
    }

    pub fn remembered(&self) -> Remembered {
        let saved = self.preferences();
        Remembered {
            theme: match saved.theme {
                ThemePreference::Auto => Theme::System,
                ThemePreference::Light => Theme::Light,
                ThemePreference::Dark => Theme::Dark,
            },
            sort: SORTS
                .iter()
                .position(|mode| *mode == saved.sort_mode)
                .unwrap_or_default(),
            keep_in_tray: saved.keep_in_tray,
            shortcut: saved.quick_access_shortcut,
            list_width: saved.list_width,
            home: saved.home_sections,
        }
    }

    pub fn remember(&self, choice: &Remembered) {
        let _ = self.change_preferences(|next| {
            next.theme = match choice.theme {
                Theme::System => ThemePreference::Auto,
                Theme::Light => ThemePreference::Light,
                Theme::Dark => ThemePreference::Dark,
            };
            next.sort_mode = SORTS.get(choice.sort).copied().unwrap_or_default();
            next.keep_in_tray = choice.keep_in_tray;
            next.quick_access_shortcut.clone_from(&choice.shortcut);
            next.list_width = choice.list_width;
            next.home_sections.clone_from(&choice.home);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;
    use crate::tests::test_profile::TempDataDir;

    fn written_by_the_current_app(folder: &TempDataDir) {
        std::fs::write(
            folder.0.join(CARRIED_PREFERENCES_FILE),
            br#"{"theme":"dark","autoLockMinutes":1,"clipboardClearSeconds":10,
                "keepInTray":false,"updateChecks":false,"siteIcons":true,"sortMode":"weakest",
                "quickAccessShortcut":"Ctrl+Shift+Space","listWidth":412,"syncNoticeSeen":true,
                "onboardingDismissed":true,"recoveryVerified":true}"#,
        )
        .unwrap();
    }

    #[test]
    fn choices_from_the_current_app_are_used_and_the_rest_are_kept() {
        let folder = TempDataDir::new("carried");
        written_by_the_current_app(&folder);
        let core = HostCore::new(AppPaths::from_data_dir(folder.0.clone()));
        assert_eq!(core.timeouts(), (1, 10));
        let mut choice = core.remembered();
        assert_eq!(
            choice,
            Remembered {
                theme: Theme::Dark,
                sort: 3,
                keep_in_tray: false,
                shortcut: "Ctrl+Shift+Space".into(),
                list_width: 412,
                home: Vec::new(),
            }
        );
        choice.theme = Theme::System;
        choice.sort = 1;
        choice.home = vec!["recent".into(), "-folders".into()];
        core.remember(&choice);
        core.save_timeouts((30, 60)).unwrap();

        let reopened = HostCore::new(AppPaths::from_data_dir(folder.0.clone()));
        assert_eq!(reopened.remembered(), choice);
        assert_eq!(reopened.timeouts(), (30, 60));
        let saved = reopened.preferences();
        assert_eq!(saved.list_width, 412);
        assert!(!saved.update_checks && saved.site_icons);
        assert!(saved.sync_notice_seen && saved.onboarding_dismissed && saved.recovery_verified);
    }

    #[test]
    fn settings_cannot_disable_lock_or_clipboard_expiry() {
        let folder = TempDataDir::new("timeouts");
        let core = HostCore::new(AppPaths::from_data_dir(folder.0.clone()));
        let default = core.timeouts();
        for value in [(0, 0), (5, 0), (0, 30), (60, 60), (30, 120)] {
            assert!(core.save_timeouts(value).is_err());
            assert_eq!(core.timeouts(), default);
        }
        assert!(!folder.0.join(CARRIED_PREFERENCES_FILE).exists());
    }

    #[test]
    fn a_failed_save_keeps_the_working_choice() {
        let folder = TempDataDir::new("blocked-preferences");
        let core = HostCore::new(AppPaths::from_data_dir(folder.0.clone()));
        std::fs::create_dir(folder.0.join(CARRIED_PREFERENCES_FILE)).unwrap();
        assert!(core.save_timeouts((30, 60)).is_err());
        assert_eq!(core.timeouts(), (5, 30));
    }
}
