use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sesame_app::carried_preferences::{CarriedPreferences, CARRIED_PREFERENCES_FILE};
use tauri::{AppHandle, Manager, State};
use zeroize::Zeroizing;

use crate::release::ReleasePresence;
use crate::vault::{VaultResult, VaultState};

pub const DESKTOP_SETTINGS_FILE: &str = "desktop-settings.json";
const MAX_SETTINGS_BYTES: u64 = 16 * 1024;
static SETTINGS_FILE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct DesktopSettings {
    pub website_icons_enabled: bool,
    pub screen_capture_allowed: bool,
    pub require_password_for_secrets: bool,
}

pub fn settings_path(app: &AppHandle) -> VaultResult<PathBuf> {
    let mut path = app
        .path()
        .app_local_data_dir()
        .map_err(|_| "Sesame could not locate its local data folder.".to_string())?;
    path.push(DESKTOP_SETTINGS_FILE);
    Ok(path)
}

pub fn read_settings_at(path: &Path) -> Option<DesktopSettings> {
    let bytes = crate::vault::util::read_file_with_limit(path, MAX_SETTINGS_BYTES).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn write_settings_at(path: &Path, settings: &DesktopSettings) -> VaultResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|_| "Sesame could not prepare its local data folder.".to_string())?;
    }
    let bytes = serde_json::to_vec(settings)
        .map_err(|_| "Sesame could not save the desktop setting.".to_string())?;
    crate::vault::storage::atomic_replace(path, &bytes)
}

fn load_settings_for_update(path: &Path) -> DesktopSettings {
    read_settings_at(path).unwrap_or_else(|| DesktopSettings {
        require_password_for_secrets: require_password_for_secrets_at(path),
        ..DesktopSettings::default()
    })
}

fn update_settings_at(path: &Path, mutate: impl FnOnce(&mut DesktopSettings)) -> VaultResult<()> {
    update_settings_at_with_hook(path, mutate, || {})
}

fn update_settings_at_with_hook(
    path: &Path,
    mutate: impl FnOnce(&mut DesktopSettings),
    before_write: impl FnOnce(),
) -> VaultResult<()> {
    let _guard = SETTINGS_FILE_LOCK
        .lock()
        .map_err(|_| "Sesame could not save the desktop setting.".to_string())?;
    let mut settings = load_settings_for_update(path);
    mutate(&mut settings);
    before_write();
    write_settings_at(path, &settings)
}

pub fn website_icons_enabled_at(path: &Path) -> bool {
    read_settings_at(path).is_some_and(|settings| settings.website_icons_enabled)
}

pub fn screen_capture_allowed_at(path: &Path) -> bool {
    read_settings_at(path).is_some_and(|settings| settings.screen_capture_allowed)
}

pub fn require_password_for_secrets_at(path: &Path) -> bool {
    match crate::vault::util::read_file_with_limit(path, MAX_SETTINGS_BYTES) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => true,
        Ok(bytes) => serde_json::from_slice::<DesktopSettings>(&bytes)
            .ok()
            .is_none_or(|settings| settings.require_password_for_secrets),
    }
}

pub(crate) fn load_presence_settings(app: &AppHandle) {
    let strict = settings_path(app)
        .map(|path| require_password_for_secrets_at(&path))
        .unwrap_or(true);
    app.state::<ReleasePresence>()
        .set_strict_secret_presence(strict);
}

pub fn set_screen_capture_allowed_at(path: &Path, allowed: bool) -> VaultResult<()> {
    update_settings_at(path, |settings| {
        settings.screen_capture_allowed = allowed;
    })
}

pub fn set_require_password_for_secrets_at(
    path: &Path,
    enabled: bool,
    master_password: Option<&str>,
    state: &VaultState,
    presence: &ReleasePresence,
) -> VaultResult<()> {
    let persist = || {
        update_settings_at(path, |settings| {
            settings.require_password_for_secrets = enabled;
        })
    };
    if enabled {
        let session = state
            .session
            .lock()
            .map_err(|_| "Sesame could not read the vault session.".to_string())?;
        if session.is_none() {
            return Err("Unlock your vault before changing this setting.".into());
        }
        persist()?;
        presence.set_strict_secret_presence(true);
        return Ok(());
    }
    let secret = master_password
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "Enter your master password to turn this off.".to_string())?;
    presence.verify_password_and_commit_in(state, secret, || {
        persist()?;
        presence.set_strict_secret_presence(false);
        Ok(())
    })
}

#[tauri::command]
pub fn get_require_password_for_secrets(presence: State<'_, ReleasePresence>) -> bool {
    presence.strict_secret_presence()
}

#[tauri::command]
pub async fn set_require_password_for_secrets(
    app: AppHandle,
    enabled: bool,
    master_password: Option<String>,
) -> VaultResult<()> {
    let master_password = master_password.map(Zeroizing::new);
    crate::commands::off_window_thread(app, move |app| {
        let path = settings_path(app)?;
        set_require_password_for_secrets_at(
            &path,
            enabled,
            master_password.as_deref().map(String::as_str),
            &app.state::<VaultState>(),
            &app.state::<ReleasePresence>(),
        )
    })
    .await
}

pub fn require_website_icons_enabled(path: &Path) -> VaultResult<()> {
    if website_icons_enabled_at(path) {
        Ok(())
    } else {
        Err("Website icons are turned off in Sesame settings.".to_string())
    }
}

#[tauri::command]
pub fn get_website_icons_enabled(app: AppHandle) -> VaultResult<Option<bool>> {
    Ok(read_settings_at(&settings_path(&app)?).map(|settings| settings.website_icons_enabled))
}

#[tauri::command]
pub fn get_screen_capture_allowed(app: AppHandle) -> VaultResult<bool> {
    Ok(screen_capture_allowed_at(&settings_path(&app)?))
}

#[tauri::command]
pub fn set_screen_capture_allowed(app: AppHandle, allowed: bool) -> VaultResult<()> {
    let path = settings_path(&app)?;
    change_screen_capture(
        screen_capture_allowed_at(&path),
        allowed,
        |value| crate::desktop_shell::apply_capture_policy(&app, value),
        || set_screen_capture_allowed_at(&path, allowed),
    )
}

fn change_screen_capture(
    previous: bool,
    requested: bool,
    apply: impl Fn(bool) -> VaultResult<()>,
    persist: impl FnOnce() -> VaultResult<()>,
) -> VaultResult<()> {
    if let Err(error) = apply(requested) {
        let _ = apply(previous);
        return Err(error);
    }
    if let Err(error) = persist() {
        let _ = apply(previous);
        return Err(error);
    }
    Ok(())
}

pub fn set_website_icons_enabled_at(
    path: &Path,
    enabled: bool,
    state: &VaultState,
    presence: &ReleasePresence,
) -> VaultResult<()> {
    if enabled {
        crate::commands::require_release_presence(state, presence)?;
    }
    update_settings_at(path, |settings| {
        settings.website_icons_enabled = enabled;
    })
}

#[tauri::command]
pub fn set_website_icons_enabled(
    app: AppHandle,
    enabled: bool,
    state: State<'_, VaultState>,
    presence: State<'_, ReleasePresence>,
) -> VaultResult<()> {
    set_website_icons_enabled_at(&settings_path(&app)?, enabled, &state, &presence)
}

#[tauri::command]
pub async fn save_desktop_preferences(
    app: AppHandle,
    preferences: serde_json::Value,
) -> VaultResult<()> {
    crate::commands::off_window_thread(app, move |app| {
        let path = settings_path(app)?.with_file_name(CARRIED_PREFERENCES_FILE);
        let _guard = SETTINGS_FILE_LOCK
            .lock()
            .map_err(|_| "Sesame could not save your preferences.".to_string())?;
        CarriedPreferences::from_untrusted(&preferences).write_at(&path)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{random_id, UnlockedVault};
    use sesame_core::api::create_vault;

    fn test_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sesame-desktop-settings-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("test directory");
        dir.join(DESKTOP_SETTINGS_FILE)
    }

    fn presence_granted_state() -> (VaultState, ReleasePresence) {
        let (opened, _) =
            create_vault("fictional master password", "Fictional vault").expect("created vault");
        let path = std::env::temp_dir().join(format!("sesame-desktop-settings-{}", random_id()));
        let session = UnlockedVault::from_opened(path, &opened).expect("unlocked vault");
        let state = VaultState::default();
        let presence = ReleasePresence::default();
        presence
            .grant_with_password(&session, state.session_epoch(), "fictional master password")
            .expect("granted presence");
        (state, presence)
    }

    #[test]
    fn a_missing_settings_file_keeps_website_icons_off() {
        let path = test_path("missing");
        assert!(!website_icons_enabled_at(&path));
        assert!(require_website_icons_enabled(&path).is_err());
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn the_website_icon_preference_survives_a_round_trip() {
        let path = test_path("round-trip");
        write_settings_at(
            &path,
            &DesktopSettings {
                website_icons_enabled: true,
                ..DesktopSettings::default()
            },
        )
        .expect("enable setting");
        assert!(website_icons_enabled_at(&path));
        assert!(require_website_icons_enabled(&path).is_ok());
        write_settings_at(
            &path,
            &DesktopSettings {
                website_icons_enabled: false,
                ..DesktopSettings::default()
            },
        )
        .expect("disable setting");
        assert!(!website_icons_enabled_at(&path));
        assert!(require_website_icons_enabled(&path).is_err());
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn unreadable_settings_do_not_enable_website_icons() {
        let path = test_path("unreadable");
        fs::write(&path, b"not a settings file").expect("write settings");
        assert!(!website_icons_enabled_at(&path));
        assert!(require_website_icons_enabled(&path).is_err());
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn an_oversized_settings_file_does_not_enable_website_icons() {
        let path = test_path("oversized");
        fs::write(&path, vec![b' '; (MAX_SETTINGS_BYTES + 1) as usize]).expect("write settings");
        assert!(!website_icons_enabled_at(&path));
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn enabling_website_icons_requires_presence() {
        let path = test_path("presence-enable");
        let state = VaultState::default();
        let presence = ReleasePresence::default();
        assert_eq!(
            set_website_icons_enabled_at(&path, true, &state, &presence),
            Err("presenceRequired".to_string())
        );
        assert!(!website_icons_enabled_at(&path));
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn disabling_website_icons_does_not_require_presence() {
        let path = test_path("presence-disable");
        write_settings_at(
            &path,
            &DesktopSettings {
                website_icons_enabled: true,
                ..DesktopSettings::default()
            },
        )
        .expect("enable setting");
        assert!(set_website_icons_enabled_at(
            &path,
            false,
            &VaultState::default(),
            &ReleasePresence::default()
        )
        .is_ok());
        assert!(!website_icons_enabled_at(&path));
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn screen_capture_stays_blocked_without_a_settings_file() {
        let path = test_path("capture-missing");
        assert!(!screen_capture_allowed_at(&path));
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn a_settings_file_from_an_earlier_release_keeps_screen_capture_blocked() {
        let path = test_path("capture-earlier-release");
        fs::write(&path, br#"{"websiteIconsEnabled":true}"#).expect("write settings");
        assert!(website_icons_enabled_at(&path));
        assert!(!screen_capture_allowed_at(&path));
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn the_screen_capture_choice_survives_a_round_trip_and_keeps_other_settings() {
        let path = test_path("capture-round-trip");
        write_settings_at(
            &path,
            &DesktopSettings {
                website_icons_enabled: true,
                ..DesktopSettings::default()
            },
        )
        .expect("enable icons");
        set_screen_capture_allowed_at(&path, true).expect("allow capture");
        assert!(screen_capture_allowed_at(&path));
        assert!(website_icons_enabled_at(&path));
        set_screen_capture_allowed_at(&path, false).expect("block capture");
        assert!(!screen_capture_allowed_at(&path));
        assert!(website_icons_enabled_at(&path));
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn turning_website_icons_off_keeps_the_screen_capture_choice() {
        let path = test_path("capture-icons-off");
        set_screen_capture_allowed_at(&path, true).expect("allow capture");
        assert!(set_website_icons_enabled_at(
            &path,
            false,
            &VaultState::default(),
            &ReleasePresence::default()
        )
        .is_ok());
        assert!(screen_capture_allowed_at(&path));
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn unreadable_or_oversized_settings_keep_screen_capture_blocked() {
        let path = test_path("capture-unreadable");
        fs::write(&path, b"not a settings file").expect("write settings");
        assert!(!screen_capture_allowed_at(&path));
        fs::write(&path, vec![b' '; (MAX_SETTINGS_BYTES + 1) as usize]).expect("write settings");
        assert!(!screen_capture_allowed_at(&path));
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn a_presence_grant_allows_enabling_website_icons() {
        let path = test_path("presence-granted");
        let (state, presence) = presence_granted_state();
        assert!(set_website_icons_enabled_at(&path, true, &state, &presence).is_ok());
        assert!(website_icons_enabled_at(&path));
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn a_refused_window_change_keeps_the_stored_choice_and_restores_the_windows() {
        let applied = std::cell::RefCell::new(Vec::new());
        let persisted = std::cell::Cell::new(false);
        let result = change_screen_capture(
            false,
            true,
            |value| {
                applied.borrow_mut().push(value);
                if value {
                    Err("refused".to_string())
                } else {
                    Ok(())
                }
            },
            || {
                persisted.set(true);
                Ok(())
            },
        );
        assert_eq!(result, Err("refused".to_string()));
        assert_eq!(*applied.borrow(), vec![true, false]);
        assert!(!persisted.get());
    }

    #[test]
    fn a_failed_save_puts_the_windows_back_to_the_previous_choice() {
        let applied = std::cell::RefCell::new(Vec::new());
        let result = change_screen_capture(
            false,
            true,
            |value| {
                applied.borrow_mut().push(value);
                Ok(())
            },
            || Err("could not save".to_string()),
        );
        assert_eq!(result, Err("could not save".to_string()));
        assert_eq!(*applied.borrow(), vec![true, false]);
    }

    #[test]
    fn an_accepted_change_is_applied_once_and_saved() {
        let applied = std::cell::RefCell::new(Vec::new());
        let persisted = std::cell::Cell::new(false);
        let result = change_screen_capture(
            true,
            false,
            |value| {
                applied.borrow_mut().push(value);
                Ok(())
            },
            || {
                persisted.set(true);
                Ok(())
            },
        );
        assert_eq!(result, Ok(()));
        assert_eq!(*applied.borrow(), vec![false]);
        assert!(persisted.get());
    }

    fn unlocked_vault_state() -> (VaultState, ReleasePresence) {
        let (opened, _) =
            create_vault("fictional master password", "Fictional vault").expect("created vault");
        let path = std::env::temp_dir().join(format!("sesame-strict-settings-{}", random_id()));
        let session = UnlockedVault::from_opened(path, &opened).expect("unlocked vault");
        let state = VaultState::default();
        let mut slot = state.session.lock().expect("session lock");
        state.install_session(&mut slot, session);
        drop(slot);
        (state, ReleasePresence::default())
    }

    #[test]
    fn strict_presence_defaults_off_for_missing_or_earlier_release_files() {
        let path = test_path("strict-default");
        assert!(!require_password_for_secrets_at(&path));
        fs::write(&path, br#"{"websiteIconsEnabled":true}"#).expect("write settings");
        assert!(!require_password_for_secrets_at(&path));
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn corrupt_or_oversized_settings_fail_closed_to_strict_presence() {
        let path = test_path("strict-corrupt");
        fs::write(&path, b"not valid json").expect("write corrupt");
        assert!(require_password_for_secrets_at(&path));

        set_screen_capture_allowed_at(&path, true).expect("update sibling setting");
        assert!(require_password_for_secrets_at(&path));
        assert!(screen_capture_allowed_at(&path));

        fs::write(&path, vec![b' '; (MAX_SETTINGS_BYTES + 1) as usize]).expect("write oversized");
        assert!(require_password_for_secrets_at(&path));
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn enabling_strict_presence_revokes_active_grant_and_requires_unlocked_vault() {
        let path = test_path("strict-enable");
        let locked = VaultState::default();
        let locked_presence = ReleasePresence::default();
        assert!(
            set_require_password_for_secrets_at(&path, true, None, &locked, &locked_presence)
                .is_err()
        );
        assert!(!locked_presence.strict_secret_presence());

        let (state, presence) = unlocked_vault_state();
        presence.grant_after_unlock(state.session_epoch());
        assert!(presence.require(state.session_epoch()).is_ok());

        set_require_password_for_secrets_at(&path, true, None, &state, &presence)
            .expect("enabled strict mode");
        assert!(presence.strict_secret_presence());
        assert!(require_password_for_secrets_at(&path));
        assert_eq!(
            presence.require(state.session_epoch()),
            Err(crate::release::PRESENCE_REQUIRED.to_string())
        );
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn disabling_strict_presence_always_requires_valid_master_password() {
        let path = test_path("strict-disable");
        let (state, presence) = unlocked_vault_state();
        set_require_password_for_secrets_at(&path, true, None, &state, &presence)
            .expect("enabled strict mode");

        presence
            .grant_with_password_in(&state, "fictional master password")
            .expect("existing 120s grant");

        assert!(
            set_require_password_for_secrets_at(&path, false, None, &state, &presence).is_err()
        );
        assert!(
            set_require_password_for_secrets_at(&path, false, Some(""), &state, &presence).is_err()
        );
        assert!(set_require_password_for_secrets_at(
            &path,
            false,
            Some("fictional wrong password"),
            &state,
            &presence
        )
        .is_err());
        assert!(presence.strict_secret_presence());
        assert!(require_password_for_secrets_at(&path));

        set_require_password_for_secrets_at(
            &path,
            false,
            Some("fictional master password"),
            &state,
            &presence,
        )
        .expect("disabled strict mode");
        assert!(!presence.strict_secret_presence());
        assert!(!require_password_for_secrets_at(&path));

        set_require_password_for_secrets_at(&path, true, None, &state, &presence)
            .expect("re-enabled");
        state.lock_for_lifecycle().expect("locked");
        assert!(set_require_password_for_secrets_at(
            &path,
            false,
            Some("fictional master password"),
            &state,
            &presence
        )
        .is_err());
        assert!(presence.strict_secret_presence());
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn failed_strict_persistence_keeps_in_memory_state_unchanged() {
        let dir =
            std::env::temp_dir().join(format!("sesame-strict-persist-fail-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let (state, presence) = unlocked_vault_state();
        assert!(set_require_password_for_secrets_at(&dir, true, None, &state, &presence).is_err());
        assert!(!presence.strict_secret_presence());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn strict_presence_round_trip_preserves_other_desktop_settings() {
        let path = test_path("strict-siblings");
        let (state, presence) = unlocked_vault_state();
        write_settings_at(
            &path,
            &DesktopSettings {
                website_icons_enabled: true,
                screen_capture_allowed: true,
                require_password_for_secrets: false,
            },
        )
        .expect("seed siblings");

        set_require_password_for_secrets_at(&path, true, None, &state, &presence).expect("on");
        assert!(website_icons_enabled_at(&path));
        assert!(screen_capture_allowed_at(&path));
        assert!(require_password_for_secrets_at(&path));

        set_require_password_for_secrets_at(
            &path,
            false,
            Some("fictional master password"),
            &state,
            &presence,
        )
        .expect("off");
        assert!(website_icons_enabled_at(&path));
        assert!(screen_capture_allowed_at(&path));
        assert!(!require_password_for_secrets_at(&path));
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn failed_strict_disable_persistence_keeps_in_memory_strict_mode_enabled() {
        let dir = std::env::temp_dir().join(format!(
            "sesame-strict-disable-persist-fail-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        let (state, presence) = unlocked_vault_state();
        presence.set_strict_secret_presence(true);

        assert!(set_require_password_for_secrets_at(
            &dir,
            false,
            Some("fictional master password"),
            &state,
            &presence
        )
        .is_err());
        assert!(presence.strict_secret_presence());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn wrong_passwords_when_disabling_strict_mode_share_presence_cooldown() {
        let path = test_path("strict-disable-cooldown");
        let (state, presence) = unlocked_vault_state();
        set_require_password_for_secrets_at(&path, true, None, &state, &presence)
            .expect("enabled strict mode");

        for _ in 0..3 {
            let err = set_require_password_for_secrets_at(
                &path,
                false,
                Some("fictional wrong password"),
                &state,
                &presence,
            )
            .expect_err("wrong password fails");
            assert!(err.contains("does not open this vault"));
        }

        let disable_cooldown = set_require_password_for_secrets_at(
            &path,
            false,
            Some("fictional master password"),
            &state,
            &presence,
        )
        .expect_err("disable must hit cooldown");
        assert!(disable_cooldown.contains("Too many attempts"));

        let grant_cooldown = presence
            .grant_with_password_in(&state, "fictional master password")
            .expect_err("grant_presence must share cooldown");
        assert!(grant_cooldown.contains("Too many attempts"));
        assert!(presence.strict_secret_presence());
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }

    #[test]
    fn truncated_wrong_type_or_directory_settings_fail_closed_to_strict_mode() {
        let empty = test_path("strict-empty");
        fs::write(&empty, b"").expect("empty file");
        assert!(require_password_for_secrets_at(&empty));
        let _ = fs::remove_dir_all(empty.parent().expect("parent"));

        let wrong_type = test_path("strict-wrong-type");
        fs::write(&wrong_type, br#"{"requirePasswordForSecrets":"yes"}"#).expect("wrong type");
        assert!(require_password_for_secrets_at(&wrong_type));
        let _ = fs::remove_dir_all(wrong_type.parent().expect("parent"));

        let dir =
            std::env::temp_dir().join(format!("sesame-strict-dir-path-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        assert!(require_password_for_secrets_at(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_sibling_writes_do_not_clobber_strict_presence_on_disk() {
        let path = test_path("strict-concurrent-siblings");
        write_settings_at(&path, &DesktopSettings::default()).expect("seed file");

        let entered = std::sync::Arc::new(std::sync::Barrier::new(2));
        let entered_worker = std::sync::Arc::clone(&entered);
        let path_worker = path.clone();

        let worker = std::thread::spawn(move || {
            update_settings_at_with_hook(
                &path_worker,
                |settings| settings.require_password_for_secrets = true,
                || {
                    entered_worker.wait();
                    std::thread::sleep(std::time::Duration::from_millis(30));
                },
            )
            .expect("strict update");
        });

        entered.wait();
        set_screen_capture_allowed_at(&path, true).expect("sibling screen capture update");
        worker.join().expect("worker joined");

        assert!(require_password_for_secrets_at(&path));
        assert!(screen_capture_allowed_at(&path));
        let _ = fs::remove_dir_all(path.parent().expect("settings parent"));
    }
}
