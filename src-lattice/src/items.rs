use crate::host::HostCore;
use sesame_app::application::record_writes::{self, save_record_in_state};
use sesame_core::{TaggedItem, VaultResult};
use sesame_native_ui::backend::{Failure, ItemDraft, ItemPayload, RecordKind, StoredField};

impl HostCore {
    pub(crate) fn create_item(
        &self,
        kind: RecordKind,
        title: String,
        fields: ItemDraft,
    ) -> Result<(), Failure> {
        let value = |key: &str| fields.value(key).to_owned();
        let mut seen = std::collections::HashSet::new();
        let tags = fields
            .value("tags")
            .split(',')
            .map(|tag| tag.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}'))
            .filter(|tag| !tag.is_empty() && seen.insert(tag.to_lowercase()))
            .map(str::to_owned)
            .collect();
        match kind {
            RecordKind::Card => save_record_in_state(
                sesame_core::CardInput {
                    id: None,
                    title,
                    notes: value("notes"),
                    kept_secrets: Vec::new(),
                    cardholder_name: value("cardholder_name"),
                    number: value("number"),
                    expiry_month: value("expiry_month"),
                    expiry_year: value("expiry_year"),
                    security_code: value("security_code"),
                    brand: value("brand"),
                    tags,
                },
                &self.state,
                &self.presence,
                "Unlock your vault to save an item.",
                record_writes::card_from_input,
                None,
            ),
            RecordKind::Identity => save_record_in_state(
                sesame_core::IdentityInput {
                    id: None,
                    label: title,
                    full_name: value("full_name"),
                    email: value("email"),
                    phone: value("phone"),
                    address_line1: value("address_line1"),
                    address_line2: value("address_line2"),
                    city: value("city"),
                    region: value("region"),
                    postal_code: value("postal_code"),
                    country: value("country"),
                    tags,
                },
                &self.state,
                &self.presence,
                "Unlock your vault to save an item.",
                record_writes::identity_from_input,
                None,
            ),
            RecordKind::Wifi => save_record_in_state(
                sesame_core::WifiNetworkInput {
                    id: None,
                    title,
                    notes: value("notes"),
                    kept_secrets: Vec::new(),
                    ssid: value("ssid"),
                    password: value("password"),
                    security_type: value("security_type"),
                    tags,
                },
                &self.state,
                &self.presence,
                "Unlock your vault to save an item.",
                record_writes::wifi_network_from_input,
                None,
            ),
            RecordKind::SshKey => save_record_in_state(
                sesame_core::SshKeyInput {
                    id: None,
                    title,
                    notes: value("notes"),
                    kept_secrets: Vec::new(),
                    key_type: value("key_type"),
                    private_key: value("private_key"),
                    public_key: value("public_key"),
                    passphrase: value("passphrase"),
                    tags,
                },
                &self.state,
                &self.presence,
                "Unlock your vault to save an item.",
                record_writes::ssh_key_from_input,
                None,
            ),
            RecordKind::SoftwareLicense => save_record_in_state(
                sesame_core::SoftwareLicenseInput {
                    id: None,
                    title,
                    notes: value("notes"),
                    kept_secrets: Vec::new(),
                    product_name: value("product_name"),
                    license_key: value("license_key"),
                    purchased_from: value("purchased_from"),
                    purchase_date: value("purchase_date"),
                    tags,
                },
                &self.state,
                &self.presence,
                "Unlock your vault to save an item.",
                record_writes::software_license_from_input,
                None,
            ),
            RecordKind::Document => save_record_in_state(
                sesame_core::DocumentMetadataInput {
                    id: None,
                    title,
                    notes: value("notes"),
                    kept_secrets: Vec::new(),
                    document_type: value("document_type"),
                    document_number: value("document_number"),
                    issuing_authority: value("issuing_authority"),
                    issue_date: value("issue_date"),
                    expiry_date: value("expiry_date"),
                    tags,
                },
                &self.state,
                &self.presence,
                "Unlock your vault to save an item.",
                record_writes::document_from_input,
                None,
            ),
            RecordKind::CustomRecord => save_record_in_state(
                sesame_core::CustomRecordInput {
                    id: None,
                    title,
                    notes: value("notes"),
                    kept_secrets: Vec::new(),
                    fields: fields
                        .custom
                        .iter()
                        .map(|field| sesame_core::CustomFieldEntry {
                            label: field.label.clone(),
                            value: field.value.expose().to_owned(),
                            kind: if field.hidden {
                                "secret"
                            } else if field.date {
                                "date"
                            } else {
                                "text"
                            }
                            .into(),
                        })
                        .collect(),
                    tags,
                },
                &self.state,
                &self.presence,
                "Unlock your vault to save an item.",
                record_writes::custom_record_from_input,
                None,
            ),
            _ => return Err(Failure::Unsupported),
        }
        .map(|_| ())
        .map_err(|_| Failure::Storage)
    }
}
pub fn item_details(item: &TaggedItem) -> VaultResult<ItemPayload> {
    let mut fields = Vec::new();
    let mut add = |label: &str, value: &str, slot: Option<String>| {
        if !value.is_empty() {
            fields.push(StoredField {
                label: label.to_owned(),
                value: if slot.is_some() {
                    String::new()
                } else {
                    value.to_owned()
                },
                slot,
            });
        }
    };
    let kind = match item {
        TaggedItem::Card(entry) => {
            add("Cardholder name", &entry.cardholder_name, None);
            add("Card number", &entry.number, Some("number".into()));
            add("Expiry month", &entry.expiry_month, None);
            add("Expiry year", &entry.expiry_year, None);
            add(
                "Security code",
                &entry.security_code,
                Some("securityCode".into()),
            );
            add("Network", &entry.brand, None);
            add("Notes", &entry.notes, None);
            RecordKind::Card
        }
        TaggedItem::Identity(entry) => {
            add("Full name", &entry.full_name, None);
            add("Email", &entry.email, None);
            add("Phone", &entry.phone, None);
            add("Address line 1", &entry.address_line1, None);
            add("Address line 2", &entry.address_line2, None);
            add("City", &entry.city, None);
            add("Region", &entry.region, None);
            add("Postal code", &entry.postal_code, None);
            add("Country", &entry.country, None);
            RecordKind::Identity
        }
        TaggedItem::WifiNetwork(entry) => {
            add("Network name (SSID)", &entry.ssid, None);
            add("Password", &entry.password, Some("password".into()));
            add("Security type", &entry.security_type, None);
            add("Notes", &entry.notes, None);
            RecordKind::Wifi
        }
        TaggedItem::SshKey(entry) => {
            add("Key type", &entry.key_type, None);
            add("Private key", &entry.private_key, Some("privateKey".into()));
            add("Public key", &entry.public_key, None);
            add("Passphrase", &entry.passphrase, Some("passphrase".into()));
            add("Notes", &entry.notes, None);
            RecordKind::SshKey
        }
        TaggedItem::SoftwareLicense(entry) => {
            add("Product", &entry.product_name, None);
            add("Licence key", &entry.license_key, Some("licenseKey".into()));
            add("Purchased from", &entry.purchased_from, None);
            add("Purchase date", &entry.purchase_date, None);
            add("Notes", &entry.notes, None);
            RecordKind::SoftwareLicense
        }
        TaggedItem::Document(entry) => {
            add("Document type", &entry.document_type, None);
            add(
                "Document number",
                &entry.document_number,
                Some("documentNumber".into()),
            );
            add("Issuing authority", &entry.issuing_authority, None);
            add("Issue date", &entry.issue_date, None);
            add("Expiry date", &entry.expiry_date, None);
            add("Notes", &entry.notes, None);
            RecordKind::Document
        }
        TaggedItem::CustomRecord(entry) => {
            for (i, field) in entry.fields.iter().enumerate() {
                add(
                    &field.label,
                    &field.value,
                    (field.kind == "secret").then(|| format!("field:{i}")),
                );
            }
            add("Notes", &entry.notes, None);
            RecordKind::CustomRecord
        }
        _ => return Err("Choose a supported item.".into()),
    };
    Ok(ItemPayload::Stored { kind, fields })
}

impl HostCore {
    pub(crate) fn reveal_stored_field(
        &self,
        id: &str,
        index: usize,
    ) -> VaultResult<zeroize::Zeroizing<String>> {
        let (kind, slot) = {
            let guard = self
                .state
                .session
                .lock()
                .map_err(|_| "Vault unavailable.")?;
            let session = guard.as_ref().ok_or("Unlock your vault first.")?;
            let item = session.open_item(id)?;
            let ItemPayload::Stored { fields, .. } = item_details(&item)? else {
                return Err("Choose a saved item.".into());
            };
            let slot = fields
                .get(index)
                .and_then(|field| field.slot.clone())
                .ok_or("Choose a hidden field.")?;
            (item.kind(), slot)
        };
        sesame_app::application::reveal::reveal_item_field_in_state(
            &self.state,
            &self.presence,
            id,
            kind,
            &slot,
        )
    }
}
