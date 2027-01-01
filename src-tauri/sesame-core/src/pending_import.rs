//! Parsed-but-uncommitted imports.
//! Entries stay in Rust; the interface only receives counts and an opaque id, and the entries are wiped on commit, cancel, expiry, or lock.

use std::time::{Duration, Instant};

use zeroize::Zeroize;

use crate::imports::{ImportedDocument, ParsedImport};
use crate::secret_fields::SecretSlots;
use crate::types::{Card, Identity, SecureNote, SshKey, VaultEntry};
use crate::util::random_id;
use crate::VaultResult;

pub const PENDING_IMPORT_TIMEOUT: Duration = Duration::from_secs(10 * 60);

pub struct PendingImport {
    pub id: String,
    pub entries: Vec<VaultEntry>,
    pub secure_notes: Vec<SecureNote>,
    pub cards: Vec<Card>,
    pub identities: Vec<Identity>,
    pub ssh_keys: Vec<SshKey>,
    pub documents: Vec<ImportedDocument>,
    pub keepass_database: bool,
    created: Instant,
}

impl PendingImport {
    pub fn new(parsed: ParsedImport) -> Self {
        Self::new_at(parsed, Instant::now())
    }

    fn new_at(parsed: ParsedImport, created: Instant) -> Self {
        Self {
            id: random_id(),
            entries: parsed.entries,
            secure_notes: parsed.secure_notes,
            cards: parsed.cards,
            identities: parsed.identities,
            ssh_keys: parsed.ssh_keys,
            documents: parsed.documents,
            keepass_database: parsed.keepass_database,
            created,
        }
    }

    fn expired_at(&self, now: Instant) -> bool {
        // Valid strictly before the boundary: exact-boundary expiry is deterministic in tests.
        now.saturating_duration_since(self.created) >= PENDING_IMPORT_TIMEOUT
    }

    pub fn holds_secrets(&mut self) -> bool {
        let mut found = false;
        {
            let mut note = |_: &str, value: &mut String| found |= !value.is_empty();
            self.entries
                .iter_mut()
                .for_each(|item| item.visit_secrets(&mut note));
            self.secure_notes
                .iter_mut()
                .for_each(|item| item.visit_secrets(&mut note));
            self.cards
                .iter_mut()
                .for_each(|item| item.visit_secrets(&mut note));
            self.identities
                .iter_mut()
                .for_each(|item| item.visit_secrets(&mut note));
            self.ssh_keys
                .iter_mut()
                .for_each(|item| item.visit_secrets(&mut note));
        }
        found
            || !self.documents.is_empty()
            || self.entries.iter().any(|entry| {
                entry.totp.as_deref().is_some_and(|totp| !totp.is_empty())
                    || entry.backup_codes.iter().any(|code| !code.is_empty())
            })
    }

    /// Moves everything out so the drop guard has nothing left to wipe.
    #[allow(clippy::type_complexity)]
    pub fn into_parts(
        mut self,
    ) -> (
        Vec<VaultEntry>,
        Vec<SecureNote>,
        Vec<Card>,
        Vec<Identity>,
        Vec<SshKey>,
        Vec<ImportedDocument>,
    ) {
        (
            std::mem::take(&mut self.entries),
            std::mem::take(&mut self.secure_notes),
            std::mem::take(&mut self.cards),
            std::mem::take(&mut self.identities),
            std::mem::take(&mut self.ssh_keys),
            std::mem::take(&mut self.documents),
        )
    }
}

impl Drop for PendingImport {
    fn drop(&mut self) {
        for entry in &mut self.entries {
            entry.zeroize();
        }
        for note in &mut self.secure_notes {
            note.zeroize();
        }
        for card in &mut self.cards {
            card.zeroize();
        }
        for identity in &mut self.identities {
            identity.zeroize();
        }
        for key in &mut self.ssh_keys {
            key.zeroize();
        }
        for imported in &mut self.documents {
            imported.document.zeroize();
        }
    }
}

/// A stale identifier can never commit secrets the user has moved on from.
pub fn take_matching(
    slot: &mut Option<PendingImport>,
    import_id: &str,
) -> VaultResult<PendingImport> {
    take_matching_at(slot, import_id, Instant::now())
}

fn take_matching_at(
    slot: &mut Option<PendingImport>,
    import_id: &str,
    now: Instant,
) -> VaultResult<PendingImport> {
    let Some(pending) = slot.take() else {
        return Err("That import is no longer pending. Choose the export file again.".into());
    };
    if pending.id != import_id {
        return Err("That import is no longer pending. Choose the export file again.".into());
    }
    if pending.expired_at(now) {
        return Err(
            "That import expired before it was added. Choose the export file again.".into(),
        );
    }
    Ok(pending)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{CustomFieldEntry, LegacyField};

    fn holds(fill: impl FnOnce(&mut ParsedImport)) -> bool {
        let mut parsed = ParsedImport::default();
        fill(&mut parsed);
        PendingImport::new(parsed).holds_secrets()
    }

    fn legacy_secret() -> Vec<LegacyField> {
        vec![LegacyField {
            label: "Fictional legacy".to_string(),
            value: "fictional-hidden".to_string(),
            secret: true,
        }]
    }

    #[test]
    fn a_secret_of_only_spaces_still_counts() {
        assert!(holds(|parsed| {
            let mut entry = VaultEntry::default();
            entry.password = "   ".into();
            parsed.entries.push(entry);
        }));
        assert!(holds(|parsed| {
            let mut entry = VaultEntry::default();
            entry.totp = Some(" ".into());
            parsed.entries.push(entry);
        }));
        assert!(holds(|parsed| {
            let mut entry = VaultEntry::default();
            entry.backup_codes = vec!["  ".into()];
            parsed.entries.push(entry);
        }));
        assert!(!holds(|parsed| {
            let mut entry = VaultEntry::default();
            entry.backup_codes = vec![String::new()];
            parsed.entries.push(entry);
        }));
    }

    #[test]
    fn every_secret_slot_of_an_imported_item_counts() {
        assert!(!holds(|_| {}));
        assert!(holds(|parsed| {
            let mut entry = VaultEntry::default();
            entry.password = "fictional-secret".into();
            parsed.entries.push(entry);
        }));
        assert!(holds(|parsed| {
            let mut entry = VaultEntry::default();
            entry.totp = Some("JBSWY3DPEHPK3PXP".into());
            parsed.entries.push(entry);
        }));
        assert!(holds(|parsed| {
            let mut entry = VaultEntry::default();
            entry.backup_codes = vec!["fictional-code".into()];
            parsed.entries.push(entry);
        }));
        assert!(holds(|parsed| {
            let mut entry = VaultEntry::default();
            entry.custom_fields = vec![CustomFieldEntry {
                label: "Fictional".into(),
                value: "fictional-hidden".into(),
                kind: "secret".into(),
            }];
            parsed.entries.push(entry);
        }));
        assert!(holds(|parsed| {
            let mut card = Card::default();
            card.number = "4000000000000002".into();
            parsed.cards.push(card);
        }));
        assert!(holds(|parsed| {
            let mut key = SshKey::default();
            key.private_key = "fictional-key".into();
            parsed.ssh_keys.push(key);
        }));
        assert!(holds(|parsed| {
            let mut identity = Identity::default();
            identity.legacy_fields = legacy_secret();
            parsed.identities.push(identity);
        }));
        assert!(holds(|parsed| {
            let mut note = SecureNote::default();
            note.legacy_fields = legacy_secret();
            parsed.secure_notes.push(note);
        }));
    }

    #[test]
    fn visible_fields_alone_do_not_count() {
        assert!(!holds(|parsed| {
            let mut entry = VaultEntry::default();
            entry.title = "Fictional login".into();
            entry.username = "fictional-user".into();
            entry.notes = Some("fictional notes".into());
            parsed.entries.push(entry);
            let mut note = SecureNote::default();
            note.content = "fictional unlocked note".into();
            parsed.secure_notes.push(note);
            let mut card = Card::default();
            card.cardholder_name = "Fictional Person".into();
            parsed.cards.push(card);
        }));
    }
}
