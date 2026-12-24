use super::RecordKind;
use latticeui::secret::Secret;
use std::collections::BTreeMap;

pub struct ItemField {
    pub key: &'static str,
    pub label: &'static str,
    pub limit: usize,
    pub hidden: bool,
}

const fn field(key: &'static str, label: &'static str, limit: usize, hidden: bool) -> ItemField {
    ItemField {
        key,
        label,
        limit,
        hidden,
    }
}

impl RecordKind {
    pub fn fields(self) -> &'static [ItemField] {
        match self {
            Self::Card => {
                const FIELDS: &[ItemField] = &[
                    field("cardholder_name", "Cardholder name", 256, false),
                    field("number", "Card number", 32, true),
                    field("expiry_month", "Expiry month", 8, false),
                    field("expiry_year", "Expiry year", 8, false),
                    field("security_code", "Security code", 4, true),
                    field("brand", "Network", 64, false),
                    field("notes", "Notes", 4000, false),
                    field("tags", "Tags", 500, false),
                ];
                FIELDS
            }
            Self::Identity => {
                const FIELDS: &[ItemField] = &[
                    field("full_name", "Full name", 256, false),
                    field("email", "Email", 320, false),
                    field("phone", "Phone", 64, false),
                    field("address_line1", "Address line 1", 256, false),
                    field("address_line2", "Address line 2", 256, false),
                    field("city", "City", 128, false),
                    field("region", "Region", 128, false),
                    field("postal_code", "Postal code", 32, false),
                    field("country", "Country", 128, false),
                    field("tags", "Tags", 500, false),
                ];
                FIELDS
            }
            Self::Wifi => {
                const FIELDS: &[ItemField] = &[
                    field("ssid", "Network name (SSID)", 64, false),
                    field("password", "Password", 256, true),
                    field("security_type", "Security type", 32, false),
                    field("notes", "Notes", 4000, false),
                    field("tags", "Tags", 500, false),
                ];
                FIELDS
            }
            Self::SshKey => {
                const FIELDS: &[ItemField] = &[
                    field("key_type", "Key type", 32, false),
                    field("private_key", "Private key", 16000, true),
                    field("public_key", "Public key", 4000, false),
                    field("passphrase", "Passphrase", 256, true),
                    field("notes", "Notes", 4000, false),
                    field("tags", "Tags", 500, false),
                ];
                FIELDS
            }
            Self::SoftwareLicense => {
                const FIELDS: &[ItemField] = &[
                    field("product_name", "Product", 256, false),
                    field("license_key", "Licence key", 512, true),
                    field("purchased_from", "Purchased from", 256, false),
                    field("purchase_date", "Purchase date", 32, false),
                    field("notes", "Notes", 4000, false),
                    field("tags", "Tags", 500, false),
                ];
                FIELDS
            }
            Self::Document => {
                const FIELDS: &[ItemField] = &[
                    field("document_type", "Document type", 64, false),
                    field("document_number", "Document number", 128, true),
                    field("issuing_authority", "Issuing authority", 256, false),
                    field("issue_date", "Issue date", 32, false),
                    field("expiry_date", "Expiry date", 32, false),
                    field("notes", "Notes", 4000, false),
                    field("tags", "Tags", 500, false),
                ];
                FIELDS
            }
            Self::CustomRecord => {
                const FIELDS: &[ItemField] = &[
                    field("notes", "Notes", 4000, false),
                    field("tags", "Tags", 500, false),
                ];
                FIELDS
            }
            _ => &[],
        }
    }
}

#[derive(Clone, Default)]
pub struct ItemDraft {
    pub clear: std::collections::BTreeSet<&'static str>,
    pub values: BTreeMap<&'static str, Secret>,
    pub custom: Vec<ExtraField>,
}

#[derive(Clone, Default)]
pub struct ExtraField {
    pub kept_from: Option<usize>,
    pub set_aside: Option<usize>,
    pub label: String,
    pub value: Secret,
    pub hidden: bool,
    pub date: bool,
}

impl ItemDraft {
    pub fn value(&self, key: &str) -> &str {
        self.values.get(key).map(|s| s.expose()).unwrap_or_default()
    }

    pub fn validate(&self, kind: RecordKind) -> Result<(), &'static str> {
        if self.clear.iter().any(|key| {
            !kind.fields().iter().any(|f| f.key == *key && f.hidden) || !self.value(key).is_empty()
        }) || kind.fields().is_empty()
            || self.values.iter().any(|(key, v)| {
                !kind
                    .fields()
                    .iter()
                    .any(|f| f.key == *key && v.expose().chars().count() <= f.limit)
            })
        {
            return Err("Check the fields for this item.");
        }
        if kind == RecordKind::CustomRecord {
            let limits = &sesame_core::custom_fields::RECORD_FIELDS;
            if self.custom.is_empty() || self.custom.len() > limits.max_fields {
                return Err("Add between 1 and 50 fields.");
            }
            if self.custom.iter().any(|f| {
                f.label.trim().is_empty()
                    || f.label.chars().count() > 160
                    || f.value.expose().chars().count() > limits.max_value_chars
                    || (f.date && f.hidden)
                    || (f.kept_from.is_some() && !f.hidden)
            }) {
                return Err("Give each field a name and use up to 4,000 characters for its value.");
            }
        } else if !self.custom.is_empty() {
            return Err("Check the fields for this item.");
        }
        Ok(())
    }
}
