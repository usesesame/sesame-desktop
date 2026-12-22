use super::{
    check_note_length, check_tag_lengths, normalised_tags, record_title, MAX_RECORD_NOTE_CHARS,
};
use crate::vault::util::{random_id, unix_timestamp};
use crate::vault::VaultResult;
use sesame_core::custom_fields::{normalised_fields, RECORD_FIELDS};
use sesame_core::{
    Card, CardInput, CustomRecord, CustomRecordInput, DocumentMetadata, DocumentMetadataInput,
    Identity, IdentityInput, SoftwareLicense, SoftwareLicenseInput, SshKey, SshKeyInput,
    WifiNetwork, WifiNetworkInput,
};

pub fn card_from_input(input: CardInput) -> VaultResult<Card> {
    let title = record_title(
        &input.title,
        "Give this card a name so you can find it again.",
        "That card name is too long.",
    )?;
    for (value, limit, message) in [
        (
            &input.cardholder_name,
            256,
            "The cardholder name is too long.",
        ),
        (&input.number, 32, "That card number is too long."),
        (&input.expiry_month, 8, "That expiry month is too long."),
        (&input.expiry_year, 8, "That expiry year is too long."),
        (&input.security_code, 8, "That security code is too long."),
        (&input.brand, 64, "The card network is too long."),
    ] {
        if value.chars().count() > limit {
            return Err(message.into());
        }
    }
    check_note_length(&input.notes, MAX_RECORD_NOTE_CHARS)?;
    check_tag_lengths(&input.tags)?;
    let now = unix_timestamp();
    Ok(Card {
        id: input
            .id
            .and_then(crate::vault::util::non_empty)
            .unwrap_or_else(random_id),
        title: title.to_string(),
        cardholder_name: input.cardholder_name.trim().to_string(),
        number: input.number.trim().to_string(),
        expiry_month: input.expiry_month.trim().to_string(),
        expiry_year: input.expiry_year.trim().to_string(),
        security_code: input.security_code.trim().to_string(),
        brand: input.brand.trim().to_string(),
        notes: input.notes.trim().to_string(),
        tags: normalised_tags(input.tags),
        legacy_fields: Vec::new(),
        folder_id: None,
        favourite: false,
        last_used_at: None,
        created_at: now,
        updated_at: now,
        revision: 1,
    })
}

pub fn identity_from_input(input: IdentityInput) -> VaultResult<Identity> {
    let label = record_title(
        &input.label,
        "Give this identity a name so you can find it again.",
        "That identity name is too long.",
    )?;
    for (value, limit, message) in [
        (&input.full_name, 256, "The name is too long."),
        (&input.email, 320, "The email is too long."),
        (&input.phone, 64, "The phone number is too long."),
        (&input.address_line1, 256, "The address is too long."),
        (&input.address_line2, 256, "The address is too long."),
        (&input.city, 128, "The city is too long."),
        (&input.region, 128, "The region is too long."),
        (&input.postal_code, 32, "The postal code is too long."),
        (&input.country, 128, "The country is too long."),
    ] {
        if value.chars().count() > limit {
            return Err(message.into());
        }
    }
    check_tag_lengths(&input.tags)?;
    let now = unix_timestamp();
    Ok(Identity {
        id: input
            .id
            .and_then(crate::vault::util::non_empty)
            .unwrap_or_else(random_id),
        label: label.to_string(),
        full_name: input.full_name.trim().to_string(),
        email: input.email.trim().to_string(),
        phone: input.phone.trim().to_string(),
        address_line1: input.address_line1.trim().to_string(),
        address_line2: input.address_line2.trim().to_string(),
        city: input.city.trim().to_string(),
        region: input.region.trim().to_string(),
        postal_code: input.postal_code.trim().to_string(),
        country: input.country.trim().to_string(),
        tags: normalised_tags(input.tags),
        legacy_fields: Vec::new(),
        folder_id: None,
        favourite: false,
        last_used_at: None,
        created_at: now,
        updated_at: now,
        revision: 1,
    })
}

pub fn wifi_network_from_input(input: WifiNetworkInput) -> VaultResult<WifiNetwork> {
    let title = record_title(
        &input.title,
        "Give this network a name so you can find it again.",
        "That network name is too long.",
    )?;
    for (value, limit, message) in [
        (&input.ssid, 64, "That network's SSID is too long."),
        (&input.password, 256, "That network password is too long."),
        (&input.security_type, 32, "That security type is too long."),
    ] {
        if value.chars().count() > limit {
            return Err(message.into());
        }
    }
    check_note_length(&input.notes, MAX_RECORD_NOTE_CHARS)?;
    check_tag_lengths(&input.tags)?;
    let now = unix_timestamp();
    Ok(WifiNetwork {
        id: input
            .id
            .and_then(crate::vault::util::non_empty)
            .unwrap_or_else(random_id),
        title: title.to_string(),
        ssid: input.ssid.trim().to_string(),
        password: input.password.trim().to_string(),
        security_type: input.security_type.trim().to_string(),
        notes: input.notes.trim().to_string(),
        tags: normalised_tags(input.tags),
        folder_id: None,
        favourite: false,
        last_used_at: None,
        created_at: now,
        updated_at: now,
        revision: 1,
    })
}

pub fn ssh_key_from_input(input: SshKeyInput) -> VaultResult<SshKey> {
    let title = record_title(
        &input.title,
        "Give this key a name so you can find it again.",
        "That key name is too long.",
    )?;
    for (value, limit, message) in [
        (&input.key_type, 32, "That key type is too long."),
        (&input.private_key, 16_000, "That private key is too long."),
        (&input.public_key, 4_000, "That public key is too long."),
        (&input.passphrase, 256, "That passphrase is too long."),
    ] {
        if value.chars().count() > limit {
            return Err(message.into());
        }
    }
    check_note_length(&input.notes, MAX_RECORD_NOTE_CHARS)?;
    check_tag_lengths(&input.tags)?;
    let now = unix_timestamp();
    Ok(SshKey {
        id: input
            .id
            .and_then(crate::vault::util::non_empty)
            .unwrap_or_else(random_id),
        title: title.to_string(),
        key_type: input.key_type.trim().to_string(),
        private_key: input.private_key.trim().to_string(),
        public_key: input.public_key.trim().to_string(),
        passphrase: input.passphrase.trim().to_string(),
        notes: input.notes.trim().to_string(),
        tags: normalised_tags(input.tags),
        folder_id: None,
        favourite: false,
        last_used_at: None,
        created_at: now,
        updated_at: now,
        revision: 1,
    })
}

pub fn software_license_from_input(input: SoftwareLicenseInput) -> VaultResult<SoftwareLicense> {
    let title = record_title(
        &input.title,
        "Give this licence a name so you can find it again.",
        "That licence name is too long.",
    )?;
    for (value, limit, message) in [
        (&input.license_key, 512, "That licence key is too long."),
        (&input.product_name, 256, "That product name is too long."),
        (&input.purchased_from, 256, "That seller name is too long."),
        (&input.purchase_date, 32, "That purchase date is too long."),
    ] {
        if value.chars().count() > limit {
            return Err(message.into());
        }
    }
    check_note_length(&input.notes, MAX_RECORD_NOTE_CHARS)?;
    check_tag_lengths(&input.tags)?;
    let now = unix_timestamp();
    Ok(SoftwareLicense {
        id: input
            .id
            .and_then(crate::vault::util::non_empty)
            .unwrap_or_else(random_id),
        title: title.to_string(),
        license_key: input.license_key.trim().to_string(),
        product_name: input.product_name.trim().to_string(),
        purchased_from: input.purchased_from.trim().to_string(),
        purchase_date: input.purchase_date.trim().to_string(),
        notes: input.notes.trim().to_string(),
        tags: normalised_tags(input.tags),
        folder_id: None,
        favourite: false,
        last_used_at: None,
        created_at: now,
        updated_at: now,
        revision: 1,
    })
}

pub fn document_from_input(input: DocumentMetadataInput) -> VaultResult<DocumentMetadata> {
    let title = record_title(
        &input.title,
        "Give this document a name so you can find it again.",
        "That document name is too long.",
    )?;
    for (value, limit, message) in [
        (&input.document_type, 64, "That document type is too long."),
        (
            &input.document_number,
            128,
            "That document number is too long.",
        ),
        (
            &input.issuing_authority,
            256,
            "That issuing authority is too long.",
        ),
        (&input.issue_date, 32, "That issue date is too long."),
        (&input.expiry_date, 32, "That expiry date is too long."),
    ] {
        if value.chars().count() > limit {
            return Err(message.into());
        }
    }
    check_note_length(&input.notes, MAX_RECORD_NOTE_CHARS)?;
    check_tag_lengths(&input.tags)?;
    let now = unix_timestamp();
    Ok(DocumentMetadata {
        id: input
            .id
            .and_then(crate::vault::util::non_empty)
            .unwrap_or_else(random_id),
        title: title.to_string(),
        document_type: input.document_type.trim().to_string(),
        document_number: input.document_number.trim().to_string(),
        issuing_authority: input.issuing_authority.trim().to_string(),
        issue_date: input.issue_date.trim().to_string(),
        expiry_date: input.expiry_date.trim().to_string(),
        notes: input.notes.trim().to_string(),
        tags: normalised_tags(input.tags),
        folder_id: None,
        favourite: false,
        last_used_at: None,
        created_at: now,
        updated_at: now,
        revision: 1,
        attachments: Vec::new(),
    })
}

pub fn custom_record_from_input(input: CustomRecordInput) -> VaultResult<CustomRecord> {
    let title = record_title(
        &input.title,
        "Give this record a name so you can find it again.",
        "That record name is too long.",
    )?;
    if input.fields.len() > RECORD_FIELDS.max_fields {
        return Err("That record has too many fields.".into());
    }
    check_note_length(&input.notes, MAX_RECORD_NOTE_CHARS)?;
    check_tag_lengths(&input.tags)?;
    let fields = normalised_fields(input.fields, &RECORD_FIELDS)?;
    let now = unix_timestamp();
    Ok(CustomRecord {
        id: input
            .id
            .and_then(crate::vault::util::non_empty)
            .unwrap_or_else(random_id),
        title: title.to_string(),
        fields,
        notes: input.notes.trim().to_string(),
        tags: normalised_tags(input.tags),
        folder_id: None,
        favourite: false,
        last_used_at: None,
        created_at: now,
        updated_at: now,
        revision: 1,
    })
}
