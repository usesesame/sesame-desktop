use crate::host::HostCore;
use sesame_app::application::record_writes::{self, save_record_in_state};
use sesame_core::{TaggedItem, VaultResult};
use sesame_native_ui::backend::{Failure, ItemDraft, ItemPayload, RecordKind, StoredField};

impl HostCore {
    pub(crate) fn save_item(
        &self,
        id: Option<String>,
        kind: RecordKind,
        title: String,
        fields: ItemDraft,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        let mut kept_secrets = Vec::new();
        let mut saved_tags = None;
        if let Some(target) = id.as_deref() {
            if target.is_empty() || target.trim() != target {
                return Err(Failure::Conflict);
            }
            let guard = self.state.session.lock().map_err(|_| Failure::Storage)?;
            let session = guard.as_ref().ok_or(Failure::Denied)?;
            let item = session.open_item(target).map_err(|_| Failure::Conflict)?;
            let ItemPayload::Stored {
                kind: original,
                fields: previous,
                ..
            } = item_details(&item).map_err(|_| Failure::Conflict)?
            else {
                return Err(Failure::Unsupported);
            };
            if original != kind || item.id() != target {
                return Err(Failure::Conflict);
            }
            let tags = item.metadata().item_tags();
            if fields.value("tags") == tags.join(", ") {
                saved_tags = Some(tags.to_vec());
            }
            for field in &previous {
                if let (Some(key), Some(slot)) = (field.key, &field.slot)
                    && !fields.clear.contains(key)
                    && fields.value(key).trim().is_empty()
                {
                    kept_secrets.push(slot.clone());
                }
            }
            let mut used = std::collections::HashSet::new();
            for (index, field) in fields.custom.iter().enumerate() {
                if let Some(source) = field.kept_from {
                    let slot = format!("field:{source}");
                    if !field.hidden
                        || !used.insert(source)
                        || !previous
                            .iter()
                            .any(|f| f.key.is_none() && f.slot.as_ref() == Some(&slot))
                    {
                        return Err(Failure::Conflict);
                    }
                    if field.value.expose().trim().is_empty() {
                        kept_secrets.push(format!("field:{index}<-{source}"));
                    }
                }
            }
        } else if !fields.clear.is_empty() || fields.custom.iter().any(|f| f.kept_from.is_some()) {
            return Err(Failure::Conflict);
        }
        let value = |key: &str| fields.value(key).to_owned();
        let mut seen = std::collections::HashSet::new();
        let tags = saved_tags.unwrap_or_else(|| {
            fields
                .value("tags")
                .split(',')
                .map(|tag| tag.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}'))
                .filter(|tag| !tag.is_empty() && seen.insert(tag.to_lowercase()))
                .map(str::to_owned)
                .collect()
        });
        if !live() {
            return Err(Failure::Conflict);
        }
        match kind {
            RecordKind::Card => save_record_in_state(
                sesame_core::CardInput {
                    id,
                    title,
                    notes: value("notes"),
                    kept_secrets,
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
                Some(|item, existing| item.legacy_fields.clone_from(&existing.legacy_fields)),
            ),
            RecordKind::Identity => save_record_in_state(
                sesame_core::IdentityInput {
                    id,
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
                Some(|item, existing| item.legacy_fields.clone_from(&existing.legacy_fields)),
            ),
            RecordKind::Wifi => save_record_in_state(
                sesame_core::WifiNetworkInput {
                    id,
                    title,
                    notes: value("notes"),
                    kept_secrets,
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
                    id,
                    title,
                    notes: value("notes"),
                    kept_secrets,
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
                    id,
                    title,
                    notes: value("notes"),
                    kept_secrets,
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
                    id,
                    title,
                    notes: value("notes"),
                    kept_secrets,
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
                Some(|item, existing| item.attachments.clone_from(&existing.attachments)),
            ),
            RecordKind::CustomRecord => save_record_in_state(
                sesame_core::CustomRecordInput {
                    id,
                    title,
                    notes: value("notes"),
                    kept_secrets,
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
        .map_err(crate::services::refused)
    }
}
pub fn item_details(item: &TaggedItem) -> VaultResult<ItemPayload> {
    let mut fields = Vec::new();
    let mut add =
        |key: Option<&'static str>, label: &str, value: &str, slot: Option<String>, date| {
            if key.is_none() || !value.is_empty() {
                fields.push(StoredField {
                    key,
                    date,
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
            add(
                Some("cardholder_name"),
                "Cardholder name",
                &entry.cardholder_name,
                None,
                false,
            );
            add(
                Some("number"),
                "Card number",
                &entry.number,
                Some("number".into()),
                false,
            );
            add(
                Some("expiry_month"),
                "Expiry month",
                &entry.expiry_month,
                None,
                false,
            );
            add(
                Some("expiry_year"),
                "Expiry year",
                &entry.expiry_year,
                None,
                false,
            );
            add(
                Some("security_code"),
                "Security code",
                &entry.security_code,
                Some("securityCode".into()),
                false,
            );
            add(Some("brand"), "Network", &entry.brand, None, false);
            add(Some("notes"), "Notes", &entry.notes, None, false);
            RecordKind::Card
        }
        TaggedItem::Identity(entry) => {
            add(
                Some("full_name"),
                "Full name",
                &entry.full_name,
                None,
                false,
            );
            add(Some("email"), "Email", &entry.email, None, false);
            add(Some("phone"), "Phone", &entry.phone, None, false);
            add(
                Some("address_line1"),
                "Address line 1",
                &entry.address_line1,
                None,
                false,
            );
            add(
                Some("address_line2"),
                "Address line 2",
                &entry.address_line2,
                None,
                false,
            );
            add(Some("city"), "City", &entry.city, None, false);
            add(Some("region"), "Region", &entry.region, None, false);
            add(
                Some("postal_code"),
                "Postal code",
                &entry.postal_code,
                None,
                false,
            );
            add(Some("country"), "Country", &entry.country, None, false);
            RecordKind::Identity
        }
        TaggedItem::WifiNetwork(entry) => {
            add(
                Some("ssid"),
                "Network name (SSID)",
                &entry.ssid,
                None,
                false,
            );
            add(
                Some("password"),
                "Password",
                &entry.password,
                Some("password".into()),
                false,
            );
            add(
                Some("security_type"),
                "Security type",
                &entry.security_type,
                None,
                false,
            );
            add(Some("notes"), "Notes", &entry.notes, None, false);
            RecordKind::Wifi
        }
        TaggedItem::SshKey(entry) => {
            add(Some("key_type"), "Key type", &entry.key_type, None, false);
            add(
                Some("private_key"),
                "Private key",
                &entry.private_key,
                Some("privateKey".into()),
                false,
            );
            add(
                Some("public_key"),
                "Public key",
                &entry.public_key,
                None,
                false,
            );
            add(
                Some("passphrase"),
                "Passphrase",
                &entry.passphrase,
                Some("passphrase".into()),
                false,
            );
            add(Some("notes"), "Notes", &entry.notes, None, false);
            RecordKind::SshKey
        }
        TaggedItem::SoftwareLicense(entry) => {
            add(
                Some("product_name"),
                "Product",
                &entry.product_name,
                None,
                false,
            );
            add(
                Some("license_key"),
                "Licence key",
                &entry.license_key,
                Some("licenseKey".into()),
                false,
            );
            add(
                Some("purchased_from"),
                "Purchased from",
                &entry.purchased_from,
                None,
                false,
            );
            add(
                Some("purchase_date"),
                "Purchase date",
                &entry.purchase_date,
                None,
                false,
            );
            add(Some("notes"), "Notes", &entry.notes, None, false);
            RecordKind::SoftwareLicense
        }
        TaggedItem::Document(entry) => {
            add(
                Some("document_type"),
                "Document type",
                &entry.document_type,
                None,
                false,
            );
            add(
                Some("document_number"),
                "Document number",
                &entry.document_number,
                Some("documentNumber".into()),
                false,
            );
            add(
                Some("issuing_authority"),
                "Issuing authority",
                &entry.issuing_authority,
                None,
                false,
            );
            add(
                Some("issue_date"),
                "Issue date",
                &entry.issue_date,
                None,
                false,
            );
            add(
                Some("expiry_date"),
                "Expiry date",
                &entry.expiry_date,
                None,
                false,
            );
            add(Some("notes"), "Notes", &entry.notes, None, false);
            RecordKind::Document
        }
        TaggedItem::CustomRecord(entry) => {
            for (i, field) in entry.fields.iter().enumerate() {
                add(
                    None,
                    &field.label,
                    &field.value,
                    (field.kind == "secret").then(|| format!("field:{i}")),
                    field.kind == "date",
                );
            }
            add(Some("notes"), "Notes", &entry.notes, None, false);
            RecordKind::CustomRecord
        }
        _ => return Err("Choose a supported item.".into()),
    };
    let attachments = if let TaggedItem::Document(doc) = item {
        doc.attachments
            .iter()
            .map(|file| sesame_native_ui::backend::AttachmentMeta {
                id: file.id.clone(),
                file_name: file.filename.clone(),
                size_bytes: file.size,
                mime: file.content_type.clone(),
            })
            .collect()
    } else {
        Vec::new()
    };
    Ok(ItemPayload::Stored {
        attachments,
        id: item.id().to_owned(),
        kind,
        fields,
    })
}

impl HostCore {
    pub(crate) fn reveal_stored_field(
        &self,
        id: &str,
        index: usize,
        entry: sesame_core::release_record::EntryKind,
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
        sesame_app::application::reveal::release_item_field_in_state(
            &self.state,
            &self.presence,
            entry,
            id,
            kind,
            &slot,
        )
    }
}
