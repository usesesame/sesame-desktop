use std::path::PathBuf;

use sesame_app::carried_preferences::{CarriedPreferences, CARRIED_PREFERENCES_FILE};
pub use sesame_app::desktop_settings::*;
use tauri::{AppHandle, Manager, State};
use zeroize::Zeroizing;

use crate::release::ReleasePresence;
use crate::vault::{VaultResult, VaultState};

pub fn settings_path(app: &AppHandle) -> VaultResult<PathBuf> {
    let mut path = app
        .path()
        .app_local_data_dir()
        .map_err(|_| "Sesame could not locate its local data folder.".to_string())?;
    path.push(DESKTOP_SETTINGS_FILE);
    Ok(path)
}

pub(crate) fn load_presence_settings(app: &AppHandle) {
    let strict = settings_path(app)
        .map(|path| require_password_for_secrets_at(&path))
        .unwrap_or(true);
    app.state::<ReleasePresence>()
        .set_strict_secret_presence(strict);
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
        save_carried_preferences_at(&path, &CarriedPreferences::from_untrusted(&preferences))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
