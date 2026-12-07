use tauri::State;
use zeroize::Zeroizing;

use crate::application::release::check_secret_read_presence;
use crate::release::ReleasePresence;
use crate::vault::{VaultResult, VaultState};

pub(crate) use crate::application::release::{
    require_release_presence, require_secret_read_presence_in_session,
};

#[tauri::command(async)]
pub fn grant_presence(
    secret: String,
    state: State<'_, VaultState>,
    presence: State<'_, ReleasePresence>,
) -> VaultResult<()> {
    let secret = Zeroizing::new(secret);
    presence.grant_with_password_in(&state, &secret)
}

#[tauri::command]
pub fn check_release_presence(
    state: State<'_, VaultState>,
    presence: State<'_, ReleasePresence>,
) -> VaultResult<()> {
    check_secret_read_presence(&state, &presence)
}
