use sesame_core::profile_lock::{ProfileLock, ProfileLockError, PROFILE_IN_USE, RESTART_WAIT};
use tauri::{App, AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

pub(crate) struct ProfileAccess(#[allow(dead_code)] Option<ProfileLock>);

fn decide(
    acquired: Result<ProfileLock, ProfileLockError>,
) -> Result<ProfileAccess, ProfileLockError> {
    match acquired {
        Ok(lock) => Ok(ProfileAccess(Some(lock))),
        Err(ProfileLockError::Unavailable | ProfileLockError::Unsupported) => {
            Ok(ProfileAccess(None))
        }
        Err(ProfileLockError::InUse) => Err(ProfileLockError::InUse),
    }
}

pub(crate) fn claim(app: &App) -> bool {
    let acquired = crate::vault::storage::vault_path(app.handle())
        .ok()
        .and_then(|path| path.parent().map(std::path::Path::to_path_buf))
        .filter(|directory| sesame_core::create_private_dir(directory).is_ok())
        .map_or(Err(ProfileLockError::Unavailable), |directory| {
            ProfileLock::acquire_within(&directory, RESTART_WAIT)
        });
    match decide(acquired) {
        Ok(access) => app.manage(access),
        Err(_) => {
            let handle = app.handle().clone();
            app.dialog()
                .message(PROFILE_IN_USE)
                .title("Sesame")
                .kind(MessageDialogKind::Error)
                .show(move |_| handle.exit(1));
            false
        }
    }
}

pub(crate) fn is_claimed(app: &AppHandle) -> bool {
    app.try_state::<ProfileAccess>().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_profile_in_use_stops_the_app() {
        for missing in [ProfileLockError::Unavailable, ProfileLockError::Unsupported] {
            assert!(matches!(decide(Err(missing)), Ok(ProfileAccess(None))));
        }
        assert!(matches!(
            decide(Err(ProfileLockError::InUse)),
            Err(ProfileLockError::InUse)
        ));
    }
}
