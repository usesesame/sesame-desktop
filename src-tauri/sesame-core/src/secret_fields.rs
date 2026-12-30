use zeroize::Zeroizing;

use crate::types::{
    Card, CardInput, CustomFieldEntry, CustomRecord, CustomRecordInput, DocumentMetadata,
    DocumentMetadataInput, Identity, IdentityInput, LegacyField, SecureNote, SecureNoteInput,
    SoftwareLicense, SoftwareLicenseInput, SshKey, SshKeyInput, TaggedItem, VaultEntry,
    WifiNetwork, WifiNetworkInput,
};

pub trait SecretSlots {
    fn visit_secrets(&mut self, visit: &mut dyn FnMut(&str, &mut String));

    fn clear_bulk_data(&mut self) {}

    fn keep_secrets(&mut self, existing: &Self, kept: &[String])
    where
        Self: Sized + Clone,
    {
        let carried: Vec<(String, Zeroizing<String>)> = kept
            .iter()
            .filter_map(|key| secret_value(existing, key).map(|value| (key.clone(), value)))
            .collect();
        self.visit_secrets(&mut |slot, value| {
            if !value.is_empty() {
                return;
            }
            if let Some((_, previous)) = carried.iter().find(|(key, _)| key == slot) {
                *value = previous.to_string();
            }
        });
    }
}

pub trait KeptSecrets {
    fn kept_secrets(&self) -> Vec<String> {
        Vec::new()
    }
}

pub fn redacted_custom_fields(fields: &[CustomFieldEntry]) -> (Vec<CustomFieldEntry>, Vec<String>) {
    let mut redacted = fields.to_vec();
    let mut present = Vec::new();
    visit_custom_fields(&mut redacted, &mut |key, value| {
        if !value.trim().is_empty() {
            present.push(key.to_string());
        }
        zeroize::Zeroize::zeroize(value);
    });
    (redacted, present)
}

fn visit_legacy(fields: &mut [LegacyField], visit: &mut dyn FnMut(&str, &mut String)) {
    for (index, field) in fields.iter_mut().enumerate() {
        if field.secret {
            visit(&format!("legacy:{index}"), &mut field.value);
        }
    }
}

fn visit_custom_fields(fields: &mut [CustomFieldEntry], visit: &mut dyn FnMut(&str, &mut String)) {
    for (index, field) in fields.iter_mut().enumerate() {
        if field.kind == "secret" {
            visit(&format!("field:{index}"), &mut field.value);
        }
    }
}

macro_rules! kept_secrets_from_field {
    ($($input:ty),* $(,)?) => {
        $(impl KeptSecrets for $input {
            fn kept_secrets(&self) -> Vec<String> {
                self.kept_secrets.clone()
            }
        })*
    };
}

kept_secrets_from_field!(
    CardInput,
    WifiNetworkInput,
    SshKeyInput,
    SoftwareLicenseInput,
    DocumentMetadataInput,
    CustomRecordInput,
    SecureNoteInput,
);

impl KeptSecrets for IdentityInput {}

impl SecretSlots for VaultEntry {
    fn visit_secrets(&mut self, visit: &mut dyn FnMut(&str, &mut String)) {
        visit("password", &mut self.password);
        visit_legacy(&mut self.legacy_fields, visit);
        visit_custom_fields(&mut self.custom_fields, visit);
    }

    fn clear_bulk_data(&mut self) {
        for passkey in &mut self.passkeys {
            zeroize::Zeroize::zeroize(&mut passkey.private_key);
        }
    }
}

impl SecretSlots for Identity {
    fn visit_secrets(&mut self, visit: &mut dyn FnMut(&str, &mut String)) {
        visit_legacy(&mut self.legacy_fields, visit);
    }
}

impl SecretSlots for SecureNote {
    fn visit_secrets(&mut self, visit: &mut dyn FnMut(&str, &mut String)) {
        if self.locked {
            visit("content", &mut self.content);
        }
        visit_legacy(&mut self.legacy_fields, visit);
    }
}

impl SecretSlots for Card {
    fn visit_secrets(&mut self, visit: &mut dyn FnMut(&str, &mut String)) {
        visit("number", &mut self.number);
        visit("securityCode", &mut self.security_code);
        visit_legacy(&mut self.legacy_fields, visit);
    }
}

impl SecretSlots for WifiNetwork {
    fn visit_secrets(&mut self, visit: &mut dyn FnMut(&str, &mut String)) {
        visit("password", &mut self.password);
    }
}

impl SecretSlots for SshKey {
    fn visit_secrets(&mut self, visit: &mut dyn FnMut(&str, &mut String)) {
        visit("privateKey", &mut self.private_key);
        visit("passphrase", &mut self.passphrase);
    }
}

impl SecretSlots for SoftwareLicense {
    fn visit_secrets(&mut self, visit: &mut dyn FnMut(&str, &mut String)) {
        visit("licenseKey", &mut self.license_key);
    }
}

impl SecretSlots for DocumentMetadata {
    fn visit_secrets(&mut self, visit: &mut dyn FnMut(&str, &mut String)) {
        visit("documentNumber", &mut self.document_number);
    }

    fn clear_bulk_data(&mut self) {
        for attachment in &mut self.attachments {
            zeroize::Zeroize::zeroize(&mut attachment.data);
        }
    }
}

impl SecretSlots for CustomRecord {
    fn visit_secrets(&mut self, visit: &mut dyn FnMut(&str, &mut String)) {
        visit_custom_fields(&mut self.fields, visit);
    }

    fn keep_secrets(&mut self, existing: &Self, kept: &[String]) {
        crate::custom_fields::keep_field_secrets(&mut self.fields, &existing.fields, kept);
    }
}

impl SecretSlots for TaggedItem {
    fn visit_secrets(&mut self, visit: &mut dyn FnMut(&str, &mut String)) {
        match self {
            TaggedItem::Login(item) => item.visit_secrets(visit),
            TaggedItem::Identity(item) => item.visit_secrets(visit),
            TaggedItem::SecureNote(item) => item.visit_secrets(visit),
            TaggedItem::Card(item) => item.visit_secrets(visit),
            TaggedItem::WifiNetwork(item) => item.visit_secrets(visit),
            TaggedItem::SshKey(item) => item.visit_secrets(visit),
            TaggedItem::SoftwareLicense(item) => item.visit_secrets(visit),
            TaggedItem::Document(item) => item.visit_secrets(visit),
            TaggedItem::CustomRecord(item) => item.visit_secrets(visit),
        }
    }

    fn clear_bulk_data(&mut self) {
        match self {
            TaggedItem::Login(item) => item.clear_bulk_data(),
            TaggedItem::Document(item) => item.clear_bulk_data(),
            _ => {}
        }
    }
}

pub fn secret_keys<T: SecretSlots + Clone>(item: &T) -> Vec<String> {
    let mut copy = item.clone();
    let mut keys = Vec::new();
    copy.visit_secrets(&mut |key, _| keys.push(key.to_string()));
    keys
}

pub fn secret_value<T: SecretSlots + Clone>(item: &T, key: &str) -> Option<Zeroizing<String>> {
    let mut copy = item.clone();
    let mut found = None;
    copy.visit_secrets(&mut |slot, value| {
        if slot == key {
            found = Some(Zeroizing::new(std::mem::take(value)));
        }
    });
    found
}

pub fn has_secret<T: SecretSlots + Clone>(item: &T) -> bool {
    let mut copy = item.clone();
    let mut any = false;
    copy.visit_secrets(&mut |_, value| any |= !value.trim().is_empty());
    any
}

pub fn redact<T: SecretSlots>(item: &mut T) -> Vec<String> {
    item.clear_bulk_data();
    let mut present = Vec::new();
    item.visit_secrets(&mut |key, value| {
        if !value.trim().is_empty() {
            present.push(key.to_string());
        }
        zeroize::Zeroize::zeroize(value);
    });
    present
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANARY: &str = "fictional-secret-canary";

    fn card() -> Card {
        let mut card = Card::default();
        card.id = "card-a".to_string();
        card.title = "Fictional card".to_string();
        card.number = format!("{CANARY}-number");
        card.security_code = format!("{CANARY}-code");
        card.brand = "Fictional brand".to_string();
        card.legacy_fields = vec![
            LegacyField {
                label: "Old PIN".to_string(),
                value: format!("{CANARY}-legacy"),
                secret: true,
            },
            LegacyField {
                label: "Old note".to_string(),
                value: "fictional visible value".to_string(),
                secret: false,
            },
        ];
        card
    }

    #[test]
    fn redacting_a_document_drops_attachment_bytes_and_keeps_their_details() {
        let mut document = DocumentMetadata::default();
        document.document_number = format!("{CANARY}-number");
        document.attachments = vec![crate::types::Attachment {
            id: "attachment-a".to_string(),
            filename: "fictional-scan.png".to_string(),
            content_type: "image/png".to_string(),
            size: 24,
            data: format!("{CANARY}-scan").into_bytes(),
        }];
        let mut tagged = TaggedItem::Document(document.clone());

        assert_eq!(redact(&mut document), vec!["documentNumber"]);
        assert!(document.attachments[0].data.is_empty());
        assert_eq!(document.attachments[0].filename, "fictional-scan.png");
        assert_eq!(document.attachments[0].size, 24);

        redact(&mut tagged);
        assert!(matches!(
            &tagged,
            TaggedItem::Document(tagged) if tagged.attachments[0].data.is_empty()
        ));
    }

    #[test]
    fn a_card_names_every_secret_slot_including_secret_legacy_fields() {
        assert_eq!(
            secret_keys(&card()),
            vec!["number", "securityCode", "legacy:0"]
        );
    }

    #[test]
    fn redacting_blanks_each_secret_and_keeps_everything_else() {
        let mut item = card();

        let present = redact(&mut item);

        assert_eq!(present, vec!["number", "securityCode", "legacy:0"]);
        assert!(item.number.is_empty());
        assert!(item.security_code.is_empty());
        assert!(item.legacy_fields[0].value.is_empty());
        assert_eq!(item.legacy_fields[1].value, "fictional visible value");
        assert_eq!(item.brand, "Fictional brand");
        assert!(!serde_json::to_string(&item)
            .expect("serialized card")
            .contains(CANARY));
    }

    #[test]
    fn an_empty_secret_is_not_reported_as_present() {
        let mut item = card();
        item.security_code.clear();

        assert_eq!(redact(&mut item), vec!["number", "legacy:0"]);
    }

    #[test]
    fn a_secret_value_is_read_by_key_without_touching_the_item() {
        let item = card();

        assert_eq!(
            secret_value(&item, "securityCode")
                .as_deref()
                .map(String::as_str),
            Some(format!("{CANARY}-code").as_str())
        );
        assert!(secret_value(&item, "brand").is_none());
        assert_eq!(item.security_code, format!("{CANARY}-code"));
    }

    #[test]
    fn only_secret_kind_custom_fields_are_slots() {
        use crate::types::CustomFieldEntry;
        let mut record = CustomRecord::default();
        record.fields = vec![
            CustomFieldEntry {
                label: "Visible".to_string(),
                value: "fictional visible".to_string(),
                kind: "text".to_string(),
            },
            CustomFieldEntry {
                label: "Hidden".to_string(),
                value: format!("{CANARY}-custom"),
                kind: "secret".to_string(),
            },
        ];

        assert_eq!(secret_keys(&record), vec!["field:1"]);
        assert_eq!(redact(&mut record), vec!["field:1"]);
        assert_eq!(record.fields[0].value, "fictional visible");
        assert!(record.fields[1].value.is_empty());
    }

    #[test]
    fn every_item_kind_redacts_to_a_form_without_the_canary() {
        let mut login = VaultEntry::default();
        login.password = format!("{CANARY}-login");
        let mut wifi = WifiNetwork::default();
        wifi.password = format!("{CANARY}-wifi");
        let mut ssh = SshKey::default();
        ssh.private_key = format!("{CANARY}-private");
        ssh.passphrase = format!("{CANARY}-passphrase");
        let mut license = SoftwareLicense::default();
        license.license_key = format!("{CANARY}-license");
        let mut document = DocumentMetadata::default();
        document.document_number = format!("{CANARY}-document");
        let mut custom = CustomRecord::default();
        custom.fields = vec![crate::types::CustomFieldEntry {
            label: "Hidden".to_string(),
            value: format!("{CANARY}-custom"),
            kind: "secret".to_string(),
        }];
        let mut identity = Identity::default();
        identity.legacy_fields = vec![LegacyField {
            label: "Old".to_string(),
            value: format!("{CANARY}-identity"),
            secret: true,
        }];
        let mut note = SecureNote::default();
        note.legacy_fields = vec![LegacyField {
            label: "Old".to_string(),
            value: format!("{CANARY}-note"),
            secret: true,
        }];

        let mut items = vec![
            TaggedItem::Login(login),
            TaggedItem::Identity(identity),
            TaggedItem::SecureNote(note),
            TaggedItem::Card(card()),
            TaggedItem::WifiNetwork(wifi),
            TaggedItem::SshKey(ssh),
            TaggedItem::SoftwareLicense(license),
            TaggedItem::Document(document),
            TaggedItem::CustomRecord(custom),
        ];
        for item in &mut items {
            assert!(has_secret(item));
            assert!(!redact(item).is_empty());
            assert!(!has_secret(item));
            assert!(!serde_json::to_string(item)
                .expect("serialized item")
                .contains(CANARY));
        }
    }

    fn note(locked: bool) -> SecureNote {
        let mut note = SecureNote::default();
        note.id = "note-a".to_string();
        note.title = "Fictional note".to_string();
        note.content = format!("{CANARY}-note-body");
        note.locked = locked;
        note
    }

    #[test]
    fn an_unlocked_note_has_no_secret_slot_and_keeps_its_body_visible() {
        let mut open = note(false);
        assert!(secret_keys(&open).is_empty());
        assert!(redact(&mut open).is_empty());
        assert_eq!(open.content, format!("{CANARY}-note-body"));
    }

    #[test]
    fn a_locked_note_names_its_body_as_a_secret_and_redaction_blanks_it() {
        let mut locked = note(true);
        assert_eq!(secret_keys(&locked), vec!["content"]);
        assert_eq!(redact(&mut locked), vec!["content"]);
        assert!(locked.content.is_empty());
        assert!(!serde_json::to_string(&locked)
            .expect("serialized note")
            .contains(CANARY));
    }

    #[test]
    fn a_locked_note_releases_its_body_by_slot_name_only() {
        let locked = TaggedItem::SecureNote(note(true));
        let value = secret_value(&locked, "content").expect("body slot");
        assert_eq!(value.as_str(), format!("{CANARY}-note-body"));
        assert!(secret_value(&TaggedItem::SecureNote(note(false)), "content").is_none());
    }

    #[test]
    fn a_locked_note_keeps_its_stored_body_when_the_save_lists_it_as_kept() {
        let existing = note(true);
        let mut next = note(true);
        next.content = String::new();

        next.keep_secrets(&existing, &["content".to_string()]);

        assert_eq!(next.content, format!("{CANARY}-note-body"));
    }

    #[test]
    fn a_locked_note_loses_its_body_when_the_save_does_not_list_it_as_kept() {
        let existing = note(true);
        let mut next = note(true);
        next.content = String::new();

        next.keep_secrets(&existing, &[]);

        assert!(next.content.is_empty());
    }

    #[test]
    fn the_lock_is_written_only_when_it_is_on() {
        let open = serde_json::to_value(note(false)).expect("open note");
        let locked = serde_json::to_value(note(true)).expect("locked note");
        assert!(open.get("locked").is_none());
        assert_eq!(locked.get("locked"), Some(&serde_json::Value::Bool(true)));
        let reread: SecureNote = serde_json::from_value(open).expect("note without the flag");
        assert!(!reread.locked);
    }

    #[test]
    fn a_blank_secret_keeps_the_stored_value_only_when_it_is_listed_as_kept() {
        let existing = card();
        let mut next = Card::default();
        next.id = "card-a".to_string();

        next.keep_secrets(&existing, &["number".to_string()]);

        assert_eq!(next.number, format!("{CANARY}-number"));
        assert!(next.security_code.is_empty());
    }

    #[test]
    fn a_typed_secret_wins_over_a_kept_one() {
        let existing = card();
        let mut next = Card::default();
        next.number = "fictional-new-number".to_string();

        next.keep_secrets(&existing, &["number".to_string()]);

        assert_eq!(next.number, "fictional-new-number");
    }

    #[test]
    fn an_unknown_or_plain_key_keeps_nothing() {
        let existing = card();
        let mut next = Card::default();

        next.keep_secrets(&existing, &["brand".to_string(), "missing".to_string()]);

        assert!(next.brand.is_empty());
        assert!(next.number.is_empty());
    }

    #[test]
    fn a_custom_secret_follows_its_row_to_a_new_position() {
        use crate::types::CustomFieldEntry;
        let entry = |label: &str, value: &str, kind: &str| CustomFieldEntry {
            label: label.to_string(),
            value: value.to_string(),
            kind: kind.to_string(),
        };
        let mut existing = CustomRecord::default();
        existing.fields = vec![
            entry("Hidden", &format!("{CANARY}-custom"), "secret"),
            entry("Plain", "fictional plain", "text"),
        ];
        let mut next = CustomRecord::default();
        next.fields = vec![
            entry("Plain", "fictional plain", "text"),
            entry("Hidden", "", "secret"),
        ];

        next.keep_secrets(&existing, &["field:1<-0".to_string()]);

        assert_eq!(next.fields[1].value, format!("{CANARY}-custom"));
        assert_eq!(next.fields[0].value, "fictional plain");
    }

    #[test]
    fn a_custom_key_that_points_at_a_plain_row_or_a_typed_value_keeps_nothing() {
        use crate::types::CustomFieldEntry;
        let entry = |value: &str, kind: &str| CustomFieldEntry {
            label: "Row".to_string(),
            value: value.to_string(),
            kind: kind.to_string(),
        };
        let mut existing = CustomRecord::default();
        existing.fields = vec![
            entry("fictional plain", "text"),
            entry(&format!("{CANARY}-custom"), "secret"),
        ];
        let mut next = CustomRecord::default();
        next.fields = vec![entry("", "secret"), entry("fictional typed", "secret")];

        next.keep_secrets(
            &existing,
            &[
                "field:0<-0".to_string(),
                "field:1<-1".to_string(),
                "field:x".to_string(),
            ],
        );

        assert!(next.fields[0].value.is_empty());
        assert_eq!(next.fields[1].value, "fictional typed");
    }
}
