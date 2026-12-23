//! Saved identities: the person behind several accounts, kept once so signup forms are not retyped.

use crate::application::record_writes::identity_from_input;
use crate::commands::record_commands::impl_record_commands;
use crate::vault::types::{DeleteIdentityResult, Identity, IdentityInput, SaveIdentityResult};

impl_record_commands! {
    item: Identity,
    input: IdentityInput,
    variant: Identity,
    save_result: SaveIdentityResult,
    delete_result: DeleteIdentityResult,
    from_input: identity_from_input,
    get_fn: get_identity,
    save_fn: save_identity,
    save_in_state_fn: save_identity_in_state,
    delete_fn: delete_identity,
    missing_noun: "identity",
    save_unlock_msg: "Unlock your vault before saving an identity.",
    delete_unlock_msg: "Unlock your vault before deleting an identity.",
    delete_empty_msg: "Choose a saved identity to delete.",
    extra_carry: |item, existing| item.legacy_fields = existing.legacy_fields.clone(),
}
