use crate::application::file_choices::{FilePurpose, FileSelectionState};
use crate::application::imports::{commit_import_in_state, preview_keepass_import_in_state};
use crate::application::passkey_keys::sign;
use crate::release::{ReleasePresence, PRESENCE_REQUIRED};
use crate::test_support::{granted_presence, TestVault};
use crate::vault::imports::{ImportedDocument, ParsedImport};
use crate::vault::pending_import::PendingImport;
use crate::vault::{random_id, Attachment, DocumentMetadata, ImportPreviewResult, ImportResult};

const DATABASE: &[u8] =
    include_bytes!("../../../sesame-core/tests/fixtures/imports/keepassxc-2.7.6/everything.kdbx");

fn preview(vault: &TestVault) -> ImportPreviewResult {
    let file = std::env::temp_dir().join(format!("sesame-keepass-{}.kdbx", random_id()));
    std::fs::write(&file, DATABASE).expect("database file");
    let selection = FileSelectionState::default();
    let token = selection
        .issue(FilePurpose::ImportSource, file.clone())
        .expect("issued token");
    let preview =
        preview_keepass_import_in_state(&vault.state, &selection, &token, "open sesame demo");
    std::fs::remove_file(file).expect("removed database file");
    preview.expect("import preview")
}

fn commit(vault: &TestVault, id: &str) -> ImportResult {
    commit_import_in_state(&vault.state, &granted_presence(vault), id, true).expect("committed")
}

fn hold_file(vault: &TestVault, contents: &[u8]) -> String {
    let mut document = DocumentMetadata::default();
    document.id = random_id();
    document.title = "Steam files".to_string();
    document.attachments = vec![Attachment {
        id: random_id(),
        filename: "map.txt".to_string(),
        content_type: "application/octet-stream".to_string(),
        size: contents.len() as u64,
        data: contents.to_vec(),
    }];
    let pending = PendingImport::new(ParsedImport {
        documents: vec![ImportedDocument {
            folder: "Work".to_string(),
            document,
        }],
        ..ParsedImport::default()
    });
    let id = pending.id.clone();
    *vault.state.pending_import.lock().expect("pending import") = Some(pending);
    id
}

#[test]
fn only_passkeys_that_sesame_can_use_are_imported() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let preview = preview(&vault);
    assert_eq!(preview.preview.passkeys_not_imported, 1);

    let result = commit(&vault, &preview.import_id);
    let id_of = |title: &str| {
        let entries = &result.snapshot.entries;
        let entry = entries.iter().find(|entry| entry.title == title);
        entry.expect("imported login").id.clone()
    };
    let harbor = vault.stored_login(&id_of("Harbor"));
    let [passkey] = harbor.passkeys.as_slice() else {
        panic!("one passkey");
    };
    assert!(sign(passkey, b"fictional sign-in", true).is_some());
    assert!(vault.stored_login(&id_of("Quay")).passkeys.is_empty());
}

#[test]
fn a_login_saved_earlier_without_its_passkey_is_not_skipped() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let first = preview(&vault);
    assert_eq!(commit(&vault, &first.import_id).imported_entries, 5);
    vault.seed(|payload| {
        for entry in &mut payload.entries {
            entry.passkeys.clear();
        }
    });

    let second = preview(&vault);
    let result = commit(&vault, &second.import_id);
    assert_eq!(result.imported_entries, 1);
    assert_eq!(result.imported_documents, 0);

    let third = preview(&vault);
    assert_eq!(commit(&vault, &third.import_id).imported_entries, 0);
}

#[test]
fn imported_files_share_the_folder_of_their_login_and_come_in_once() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let logins = preview(&vault);
    let folder = commit(&vault, &logins.import_id)
        .snapshot
        .entries
        .iter()
        .find(|entry| entry.title == "Steam")
        .and_then(|entry| entry.folder_id.clone());
    assert!(folder.is_some());

    let id = hold_file(&vault, b"Fictional map");
    let result = commit(&vault, &id);
    assert_eq!(result.imported_documents, 1);
    vault.seed(|payload| {
        let saved = payload
            .documents
            .iter()
            .find(|saved| saved.title == "Steam files");
        assert_eq!(saved.expect("imported document").folder_id, folder);
    });

    let id = hold_file(&vault, b"Fictional map");
    let result = commit(&vault, &id);
    assert_eq!(result.imported_documents, 0);
    assert_eq!(result.skipped_exact_duplicates, 1);

    let id = hold_file(&vault, b"A newer map");
    assert_eq!(commit(&vault, &id).imported_documents, 1);
}

#[test]
fn importing_a_file_needs_a_current_check() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let id = hold_file(&vault, b"Fictional map");
    assert_eq!(
        commit_import_in_state(&vault.state, &ReleasePresence::default(), &id, true).err(),
        Some(PRESENCE_REQUIRED.to_string())
    );
}
