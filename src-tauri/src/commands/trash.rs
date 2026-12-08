//! Reading, restoring and purging deleted items.
//! Deleting happens through each item type's own command, moving the record into trash atomically.

use tauri::State;

use crate::application::history::{
    delete_trashed_item_in_state, empty_trash_in_state, preview_trashed_item_in_state,
    restore_trashed_item_in_state,
};
use crate::release::ReleasePresence;
use crate::vault::types::{ItemPreview, RestoreTrashedItemResult, VaultSnapshot};
use crate::vault::{VaultResult, VaultState};

/// Non-secret preview of one deleted item before confirming a restore.
#[tauri::command]
pub fn preview_trashed_item(id: String, state: State<'_, VaultState>) -> VaultResult<ItemPreview> {
    preview_trashed_item_in_state(&state, &id)
}

#[tauri::command]
pub fn restore_trashed_item(
    id: String,
    state: State<'_, VaultState>,
) -> VaultResult<RestoreTrashedItemResult> {
    restore_trashed_item_in_state(&state, &id)
}

#[tauri::command]
pub fn delete_trashed_item(
    id: String,
    deleted_at: u64,
    state: State<'_, VaultState>,
    presence: State<'_, ReleasePresence>,
) -> VaultResult<VaultSnapshot> {
    delete_trashed_item_in_state(&state, &presence, &id, deleted_at)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShownTrashEntry {
    id: String,
    deleted_at: u64,
}

#[tauri::command]
pub fn empty_trash(
    entries: Vec<ShownTrashEntry>,
    state: State<'_, VaultState>,
    presence: State<'_, ReleasePresence>,
) -> VaultResult<VaultSnapshot> {
    let shown: Vec<(String, u64)> = entries
        .into_iter()
        .map(|entry| (entry.id, entry.deleted_at))
        .collect();
    empty_trash_in_state(&state, &presence, &shown)
}
