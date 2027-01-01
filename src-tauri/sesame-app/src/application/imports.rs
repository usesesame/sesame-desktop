use std::collections::{HashMap, HashSet};

use crate::application::file_choices::{resolve_path, FilePurpose, FileSelectionState};
use crate::application::passkey_keys::can_sign;
use crate::vault::backup::save_import;
use crate::vault::imports::{
    parse_import_entries, parse_keepass_database, read_import_file, read_keepass_database,
    validate_import_entries, ImportedDocument, ParsedImport,
};
use crate::vault::pending_import::{take_matching, PendingImport};
use crate::vault::snapshot::{
    duplicate_key, entries_by_duplicate_key, entry_contents_match, folder_name, folder_name_for,
    is_duplicate_key_eligible, should_skip_exact_duplicate,
};
use crate::vault::storage::{ensure_folder_named, materialize_entry_folder};
use crate::vault::{
    Card, DocumentMetadata, Identity, ImportPreview, ImportPreviewResult, ImportResult, SecureNote,
    SshKey, TaggedItem, VaultEntry, VaultPayload, VaultResult, VaultState,
};

/// Same global ID namespace as editor, history, and trash mutations.
fn insert_imported_items(
    payload: &mut VaultPayload,
    mut entries: Vec<VaultEntry>,
    secure_notes: Vec<SecureNote>,
    cards: Vec<Card>,
    identities: Vec<Identity>,
    ssh_keys: Vec<SshKey>,
    documents: Vec<ImportedDocument>,
) -> VaultResult<()> {
    for entry in &mut entries {
        materialize_entry_folder(payload, entry)?;
    }
    for entry in entries {
        payload.insert_active_item(&mut TaggedItem::Login(entry))?;
    }
    for note in secure_notes {
        payload.insert_active_item(&mut TaggedItem::SecureNote(note))?;
    }
    for card in cards {
        payload.insert_active_item(&mut TaggedItem::Card(card))?;
    }
    for identity in identities {
        payload.insert_active_item(&mut TaggedItem::Identity(identity))?;
    }
    for key in ssh_keys {
        payload.insert_active_item(&mut TaggedItem::SshKey(key))?;
    }
    for ImportedDocument {
        folder,
        mut document,
    } in documents
    {
        document.folder_id = ensure_folder_named(payload, &folder)?;
        payload.insert_active_item(&mut TaggedItem::Document(document))?;
    }
    Ok(())
}

fn holds_same_files(saved: &DocumentMetadata, imported: &DocumentMetadata) -> bool {
    saved.title == imported.title
        && saved.attachments.len() == imported.attachments.len()
        && saved
            .attachments
            .iter()
            .zip(&imported.attachments)
            .all(|(saved, imported)| {
                saved.filename == imported.filename && saved.data == imported.data
            })
}

struct SavedLogins<'a> {
    payload: &'a VaultPayload,
    by_title: HashMap<&'a str, Vec<&'a VaultEntry>>,
}

impl<'a> SavedLogins<'a> {
    fn of(payload: &'a VaultPayload) -> Self {
        let mut by_title: HashMap<_, Vec<_>> = HashMap::new();
        for saved in &payload.entries {
            by_title
                .entry(saved.title.as_str())
                .or_default()
                .push(saved);
        }
        Self { payload, by_title }
    }

    fn hold_exact_copy(&self, imported: &VaultEntry) -> bool {
        self.by_title
            .get(imported.title.as_str())
            .is_some_and(|logins| {
                logins.iter().any(|saved| {
                    entry_contents_match(saved, imported)
                        && folder_name_for(self.payload, saved)
                            .eq_ignore_ascii_case(&imported.folder)
                        && imported.tags.iter().all(|tag| saved.tags.contains(tag))
                })
            })
    }
}

pub fn preview_import_in_state(
    state: &VaultState,
    selection: &FileSelectionState,
    token: Option<&str>,
    path: Option<&str>,
    source: &str,
) -> VaultResult<ImportPreviewResult> {
    require_unlocked(state)?;
    let path = resolve_path(selection, token, path, FilePurpose::ImportSource, true)?;
    let content = read_import_file(&path)?;
    let parsed = parse_import_entries(&content, source)?;
    drop(content);
    hold_import(state, parsed)
}

pub fn preview_keepass_import_in_state(
    state: &VaultState,
    selection: &FileSelectionState,
    token: &str,
    password: &str,
) -> VaultResult<ImportPreviewResult> {
    require_unlocked(state)?;
    let path = resolve_path(
        selection,
        Some(token),
        None,
        FilePurpose::ImportSource,
        true,
    )?;
    let parsed = parse_keepass_database(&read_keepass_database(&path)?, password)?;
    hold_import(state, parsed)
}

/// Comes first: a locked renderer must not use this as a file-format oracle.
fn require_unlocked(state: &VaultState) -> VaultResult<()> {
    let unlocked = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?
        .is_some();
    if !unlocked {
        return Err("Unlock your vault before importing.".into());
    }
    Ok(())
}

pub(super) fn hold_import(
    state: &VaultState,
    mut parsed: ParsedImport,
) -> VaultResult<ImportPreviewResult> {
    let missing_urls = parsed
        .entries
        .iter()
        .filter(|entry| entry.url.is_empty())
        .count();
    let no_totp = parsed
        .entries
        .iter()
        .filter(|entry| entry.totp.as_deref().unwrap_or_default().is_empty())
        .count()
        - parsed.codes_kept_hidden;
    let issues = validate_import_entries(&mut parsed.entries);
    for entry in &mut parsed.entries {
        let read = entry.passkeys.len();
        entry.passkeys.retain(can_sign);
        parsed.passkeys_not_imported += read - entry.passkeys.len();
    }
    let preserved_legacy_fields: usize = parsed
        .entries
        .iter()
        .map(|entry| entry.custom_fields.len() + entry.legacy_fields.len())
        .sum::<usize>()
        + parsed
            .secure_notes
            .iter()
            .map(|note| note.legacy_fields.len())
            .sum::<usize>()
        + parsed
            .cards
            .iter()
            .map(|card| card.legacy_fields.len())
            .sum::<usize>()
        + parsed
            .identities
            .iter()
            .map(|identity| identity.legacy_fields.len())
            .sum::<usize>();
    parsed.fidelity.logins.malformed += issues.invalid_urls + issues.invalid_totp;
    // Re-lock: the vault may have locked during the parse.
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session
        .as_ref()
        .ok_or("Unlock your vault before importing.")?;
    let payload = session.open_payload()?;
    let existing_by_key = entries_by_duplicate_key(&payload.entries);
    let saved_without_account: HashSet<_> = payload
        .entries
        .iter()
        .filter(|saved| !is_duplicate_key_eligible(saved))
        .map(|saved| saved.title.as_str())
        .collect();
    let mut seen_import_keys = HashSet::new();
    let mut already_saved = 0;
    let mut duplicate_entries = 0;
    for entry in &parsed.entries {
        if is_duplicate_key_eligible(entry) {
            let key = duplicate_key(entry);
            if existing_by_key.contains_key(&key) {
                already_saved += 1;
            }
            if !seen_import_keys.insert(key) {
                duplicate_entries += 1;
            }
        } else if parsed.from_keepass && saved_without_account.contains(entry.title.as_str()) {
            already_saved += 1;
        }
    }
    let saved_documents: HashSet<_> = payload
        .documents
        .iter()
        .map(|saved| saved.title.as_str())
        .collect();
    let documents_already_saved = parsed
        .documents
        .iter()
        .filter(|imported| saved_documents.contains(imported.document.title.as_str()))
        .count();
    let preview = ImportPreview {
        total_entries: parsed.entries.len(),
        already_saved,
        duplicate_entries,
        missing_urls,
        invalid_urls: issues.invalid_urls,
        no_totp,
        invalid_totp: issues.invalid_totp,
        preserved_legacy_fields,
        secure_notes: parsed.secure_notes.len(),
        cards: parsed.cards.len(),
        identities: parsed.identities.len(),
        ssh_keys: parsed.ssh_keys.len(),
        documents: parsed.documents.len(),
        documents_already_saved,
        parts_not_imported: parsed.parts_not_imported,
        passkeys_not_imported: parsed.passkeys_not_imported,
        references_not_followed: parsed.references_not_followed,
        codes_kept_hidden: parsed.codes_kept_hidden,
        intentionally_omitted_items: parsed.intentionally_omitted_items,
        accounting: parsed.accounting.clone(),
        fidelity: parsed.fidelity.clone(),
    };
    let pending = PendingImport::new(parsed);
    let import_id = pending.id.clone();
    *state
        .pending_import
        .lock()
        .map_err(|_| "Sesame could not hold this import.".to_string())? = Some(pending);
    Ok(ImportPreviewResult { import_id, preview })
}

pub fn cancel_import_in_state(state: &VaultState) -> VaultResult<()> {
    state.discard_pending_import();
    Ok(())
}

pub fn commit_import_in_state(
    state: &VaultState,
    presence: &crate::release::ReleasePresence,
    import_id: &str,
    skip_exact_duplicates: bool,
) -> VaultResult<ImportResult> {
    // Session lock first: taking the pending lock first could deadlock against restore or deletion.
    let mut session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session
        .as_mut()
        .ok_or("Unlock your vault before importing.")?;
    let (from_keepass, parts) = {
        let mut slot = state
            .pending_import
            .lock()
            .map_err(|_| "Sesame could not read this import.".to_string())?;
        let holds_secrets = slot
            .as_mut()
            .is_some_and(|pending| pending.id == import_id.trim() && pending.holds_secrets());
        if holds_secrets {
            presence.require(state.session_epoch())?;
        }
        let pending = take_matching(&mut slot, import_id.trim())?;
        (pending.from_keepass, pending.into_parts())
    };
    let (imported, secure_notes, cards, identities, ssh_keys, mut documents) = parts;
    let payload = session.open_payload()?;
    let existing_by_key = entries_by_duplicate_key(&payload.entries);
    let saved_logins = SavedLogins::of(&payload);
    let mut skipped_exact_duplicates = 0;
    let entries = if skip_exact_duplicates {
        imported
            .into_iter()
            .filter(|entry| {
                let skip = if from_keepass {
                    saved_logins.hold_exact_copy(entry)
                } else {
                    should_skip_exact_duplicate(entry, &existing_by_key)
                };
                if skip {
                    skipped_exact_duplicates += 1;
                }
                !skip
            })
            .collect::<Vec<_>>()
    } else {
        imported
    };
    if skip_exact_duplicates {
        documents.retain(|imported| {
            let saved = payload.documents.iter().any(|saved| {
                holds_same_files(saved, &imported.document)
                    && folder_name(&payload, saved.folder_id.as_deref())
                        .eq_ignore_ascii_case(&imported.folder)
            });
            skipped_exact_duplicates += usize::from(saved);
            !saved
        });
    }
    let imported_entries = entries.len();
    let imported_secure_notes = secure_notes.len();
    let imported_cards = cards.len();
    let imported_identities = identities.len();
    let imported_ssh_keys = ssh_keys.len();
    let imported_documents = documents.len();
    // No duplicate-key model for notes, cards, identities, and SSH keys: every one is kept.
    let mut next_payload = payload.clone();
    insert_imported_items(
        &mut next_payload,
        entries,
        secure_notes,
        cards,
        identities,
        ssh_keys,
        documents,
    )?;
    let revision_backup_name = save_import(session, next_payload)?;
    state.advance_session_epoch();
    Ok(ImportResult {
        snapshot: session.snapshot(),
        imported_secure_notes,
        imported_cards,
        imported_identities,
        imported_ssh_keys,
        imported_documents,
        imported_entries,
        skipped_exact_duplicates,
        revision_backup_name,
    })
}
