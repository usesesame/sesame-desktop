use crate::application::record_writes::{self, save_record_in_state, SavedRecord};
use crate::release::ReleasePresence;
use crate::vault::types::{
    CardInput, CustomRecordInput, DocumentMetadataInput, IdentityInput, SecureNoteInput,
    SoftwareLicenseInput, SshKeyInput, WifiNetworkInput,
};
use crate::vault::{VaultResult, VaultState};

pub fn save_card_in_state(
    input: CardInput,
    state: &VaultState,
    presence: &ReleasePresence,
) -> VaultResult<SavedRecord> {
    save_record_in_state(
        input,
        state,
        presence,
        "Unlock your vault before saving a card.",
        record_writes::card_from_input,
        Some(|item, existing| item.legacy_fields = existing.legacy_fields.clone()),
    )
}

pub fn save_identity_in_state(
    input: IdentityInput,
    state: &VaultState,
    presence: &ReleasePresence,
) -> VaultResult<SavedRecord> {
    save_record_in_state(
        input,
        state,
        presence,
        "Unlock your vault before saving an identity.",
        record_writes::identity_from_input,
        Some(|item, existing| item.legacy_fields = existing.legacy_fields.clone()),
    )
}

pub fn save_secure_note_in_state(
    input: SecureNoteInput,
    state: &VaultState,
    presence: &ReleasePresence,
) -> VaultResult<SavedRecord> {
    save_record_in_state(
        input,
        state,
        presence,
        "Unlock your vault before saving a note.",
        record_writes::secure_note_from_input,
        Some(|item, existing| {
            item.legacy_fields = existing.legacy_fields.clone();
            item.locked |= existing.locked;
        }),
    )
}

pub fn save_wifi_network_in_state(
    input: WifiNetworkInput,
    state: &VaultState,
    presence: &ReleasePresence,
) -> VaultResult<SavedRecord> {
    save_record_in_state(
        input,
        state,
        presence,
        "Unlock your vault before saving a network.",
        record_writes::wifi_network_from_input,
        None,
    )
}

pub fn save_ssh_key_in_state(
    input: SshKeyInput,
    state: &VaultState,
    presence: &ReleasePresence,
) -> VaultResult<SavedRecord> {
    save_record_in_state(
        input,
        state,
        presence,
        "Unlock your vault before saving a key.",
        record_writes::ssh_key_from_input,
        None,
    )
}

pub fn save_software_license_in_state(
    input: SoftwareLicenseInput,
    state: &VaultState,
    presence: &ReleasePresence,
) -> VaultResult<SavedRecord> {
    save_record_in_state(
        input,
        state,
        presence,
        "Unlock your vault before saving a licence.",
        record_writes::software_license_from_input,
        None,
    )
}

pub fn save_document_in_state(
    input: DocumentMetadataInput,
    state: &VaultState,
    presence: &ReleasePresence,
) -> VaultResult<SavedRecord> {
    save_record_in_state(
        input,
        state,
        presence,
        "Unlock your vault before saving a document.",
        record_writes::document_from_input,
        Some(|item, existing| item.attachments = existing.attachments.clone()),
    )
}

pub fn save_custom_record_in_state(
    input: CustomRecordInput,
    state: &VaultState,
    presence: &ReleasePresence,
) -> VaultResult<SavedRecord> {
    save_record_in_state(
        input,
        state,
        presence,
        "Unlock your vault before saving a record.",
        record_writes::custom_record_from_input,
        None,
    )
}
