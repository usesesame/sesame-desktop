use crate::application::file_choices::{FilePurpose, FileSelectionState};
use crate::application::imports::{
    commit_import_in_state, hold_import, preview_keepass_import_in_state,
};
use crate::application::passkey_keys::sign;
use crate::release::{ReleasePresence, PRESENCE_REQUIRED};
use crate::test_support::{granted_presence, TestVault};
use crate::vault::backup::{KEPT_REVISIONS_PER_LABEL, VAULT_FILE_DAMAGED};
use crate::vault::imports::{parse_import_entries, ImportedDocument, ParsedImport};
use crate::vault::pending_import::PendingImport;
use crate::vault::{
    random_id, Attachment, DocumentMetadata, ImportPreviewResult, ImportResult, VaultEntry,
};
use sesame_core::VAULT_SIZE_LIMIT_MESSAGE;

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
    hold_file_in(vault, "Work", contents)
}

fn hold_file_in(vault: &TestVault, folder: &str, contents: &[u8]) -> String {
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
            folder: folder.to_string(),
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

    let id = hold_file_in(&vault, "Boats", b"Fictional map");
    assert_eq!(commit(&vault, &id).imported_documents, 1);
}

#[test]
fn a_database_login_with_a_new_tag_or_another_folder_is_added_separately() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let first = preview(&vault);
    assert_eq!(commit(&vault, &first.import_id).imported_entries, 5);
    vault.seed(|payload| {
        for entry in &mut payload.entries {
            match entry.title.as_str() {
                "Harbor" => entry.tags.clear(),
                "Steam" => entry.folder_id = None,
                "Quay" => entry.tags.push("added in Sesame".to_string()),
                _ => {}
            }
        }
    });

    let second = preview(&vault);
    let result = commit(&vault, &second.import_id);
    assert_eq!(result.imported_entries, 2);
    assert_eq!(result.imported_documents, 0);

    let third = preview(&vault);
    let result = commit(&vault, &third.import_id);
    assert_eq!(result.imported_entries, 0);
    assert_eq!(result.imported_documents, 0);

    vault.seed(|payload| {
        let folder = payload.folders[0].id.clone();
        for entry in &mut payload.entries {
            if entry.title == "Harbor" {
                entry.folder_id = Some(folder.clone());
            }
        }
        for document in &mut payload.documents {
            document.folder_id = Some(folder.clone());
        }
    });
    let fourth = preview(&vault);
    let result = commit(&vault, &fourth.import_id);
    assert_eq!(result.imported_entries, 1);
    assert_eq!(result.imported_documents, 2);
}

fn saved_backups(vault: &TestVault) -> Vec<(String, Vec<u8>)> {
    let folder = vault.path().with_file_name("backups");
    let mut backups: Vec<_> = std::fs::read_dir(folder)
        .expect("backup folder")
        .map(|entry| {
            let entry = entry.expect("backup");
            let contents = std::fs::read(entry.path()).expect("backup contents");
            (entry.file_name().to_string_lossy().into_owned(), contents)
        })
        .collect();
    backups.sort();
    backups
}

#[test]
fn a_refused_import_leaves_the_vault_and_every_backup_alone() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    for number in 0..KEPT_REVISIONS_PER_LABEL {
        let id = hold_file(&vault, format!("Fictional map {number}").as_bytes());
        commit(&vault, &id);
    }
    let backups = saved_backups(&vault);
    assert_eq!(backups.len(), KEPT_REVISIONS_PER_LABEL);
    let saved = std::fs::read(vault.path()).expect("vault file");

    let id = hold_file(&vault, &vec![7; 49 * 1024 * 1024]);
    let presence = granted_presence(&vault);
    let refusal = commit_import_in_state(&vault.state, &presence, &id, true).err();
    assert_eq!(refusal.as_deref(), Some(VAULT_SIZE_LIMIT_MESSAGE));
    assert!(std::fs::read(vault.path()).expect("vault file") == saved);
    assert!(saved_backups(&vault) == backups);

    let id = hold_file(&vault, b"A small map");
    assert_eq!(commit(&vault, &id).imported_documents, 1);
    assert_eq!(saved_backups(&vault).len(), KEPT_REVISIONS_PER_LABEL);
}

#[test]
fn a_damaged_vault_file_stops_an_import_before_any_backup_changes() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    for number in 0..KEPT_REVISIONS_PER_LABEL {
        let id = hold_file(&vault, format!("Fictional map {number}").as_bytes());
        commit(&vault, &id);
    }
    let backups = saved_backups(&vault);
    for damaged in [&b""[..], b"{\"half\":"] {
        std::fs::write(vault.path(), damaged).expect("damaged vault file");
        let id = hold_file(&vault, b"Another map");
        let presence = granted_presence(&vault);
        let refusal = commit_import_in_state(&vault.state, &presence, &id, true).err();
        assert_eq!(refusal.as_deref(), Some(VAULT_FILE_DAMAGED));
        assert!(std::fs::read(vault.path()).expect("vault file") == damaged);
        assert!(saved_backups(&vault) == backups);
    }

    vault.seed(|payload| payload.entries[0].title = "Changed in Sesame".to_string());
    let saved = std::fs::read(vault.path()).expect("vault file");
    let id = hold_file(&vault, b"Another map");
    let result = commit(&vault, &id);
    let name = result.revision_backup_name.expect("backup");
    assert!(saved_backups(&vault).contains(&(name, saved)));
}

#[test]
fn a_login_with_only_a_password_comes_in_once_and_no_guess_is_confirmed() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let hold = |password: &str| {
        let mut entry = VaultEntry::default();
        entry.id = random_id();
        entry.title = "Garage door".to_string();
        entry.password = password.to_string();
        let parsed = ParsedImport {
            entries: vec![entry],
            from_keepass: true,
            ..ParsedImport::default()
        };
        hold_import(&vault.state, parsed).expect("import preview")
    };
    let first = hold("fictional-secret");
    assert_eq!(first.preview.already_saved, 0);
    assert_eq!(commit(&vault, &first.import_id).imported_entries, 1);

    let wrong_guess = hold("fictional-guess");
    assert_eq!(wrong_guess.preview.already_saved, 1);
    let second = hold("fictional-secret");
    assert_eq!(second.preview.already_saved, 1);
    let result = commit(&vault, &second.import_id);
    assert_eq!(result.imported_entries, 0);
    assert_eq!(result.skipped_exact_duplicates, 1);
}

#[test]
fn a_keepass_csv_is_compared_like_the_database() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let hold = |harbor_group: &str| {
        let csv = format!(
            "Group,Title,Username,Password,URL\n{harbor_group},Harbor,alex,fictional-one,https://harbor.example\nRoot,Garage door,,fictional-two,\n"
        );
        let parsed = parse_import_entries(&csv, "keepass-csv").expect("KeePass CSV");
        hold_import(&vault.state, parsed).expect("import preview")
    };
    let first = hold("Root/Boats");
    assert_eq!(commit(&vault, &first.import_id).imported_entries, 2);

    let same = hold("Root/Boats");
    assert_eq!(same.preview.already_saved, 2);
    assert_eq!(commit(&vault, &same.import_id).imported_entries, 0);

    let moved = hold("Root/Harbour");
    assert_eq!(commit(&vault, &moved.import_id).imported_entries, 1);
}

#[test]
fn documents_that_outlived_their_logins_are_announced_as_already_saved() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let first = preview(&vault);
    assert_eq!(first.preview.documents_already_saved, 0);
    commit(&vault, &first.import_id);
    vault.seed(|payload| payload.entries.clear());

    let second = preview(&vault);
    assert_eq!(second.preview.already_saved, 0);
    assert_eq!(second.preview.documents_already_saved, 2);
    let result = commit(&vault, &second.import_id);
    assert_eq!((result.imported_entries, result.imported_documents), (5, 0));

    vault.seed(|payload| {
        for file in payload
            .documents
            .iter_mut()
            .flat_map(|document| &mut document.attachments)
        {
            file.data = b"fictional other contents".to_vec();
            file.size = file.data.len() as u64;
        }
    });
    let changed = preview(&vault);
    assert_eq!(changed.preview.documents_already_saved, 2);
    assert_eq!(commit(&vault, &changed.import_id).imported_documents, 2);
}

#[test]
fn the_preview_names_the_codes_that_are_saved_as_hidden_fields() {
    let csv = include_str!("../../../sesame-core/tests/fixtures/imports/keepassxc-2.7.6.csv");
    for from_csv in [false, true] {
        let vault = TestVault::with_login("fictional-login", "https://northwind.example");
        let held = if from_csv {
            let parsed = parse_import_entries(csv, "keepass-csv").expect("KeePass CSV");
            hold_import(&vault.state, parsed).expect("import preview")
        } else {
            preview(&vault)
        };
        commit(&vault, &held.import_id);

        let guard = vault.state.session.lock().expect("session");
        let payload = guard
            .as_ref()
            .expect("unlocked")
            .open_payload()
            .expect("payload");
        let without_code: Vec<_> = payload
            .entries
            .iter()
            .filter(|saved| saved.id != "fictional-login" && saved.totp.is_none())
            .collect();
        let hidden: Vec<_> = without_code
            .iter()
            .filter(|saved| {
                saved
                    .custom_fields
                    .iter()
                    .any(|field| field.label.starts_with("TOTP") && field.kind == "secret")
            })
            .map(|saved| saved.title.as_str())
            .collect();
        assert_eq!(hidden, ["Steam"]);
        assert_eq!(held.preview.codes_kept_hidden, hidden.len());
        assert_eq!(held.preview.no_totp, without_code.len() - hidden.len());
    }
}

#[test]
fn a_vault_file_with_the_same_contents_in_another_layout_still_takes_an_import() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let saved = std::fs::read(vault.path()).expect("vault file");
    let contents: serde_json::Value = serde_json::from_slice(&saved).expect("vault json");
    let other_layout = serde_json::to_vec_pretty(&contents).expect("other layout");
    std::fs::write(vault.path(), &other_layout).expect("rewritten vault file");

    let id = hold_file(&vault, b"Fictional map");
    assert_eq!(commit(&vault, &id).imported_documents, 1);
    assert!(saved_backups(&vault)[0].1 == other_layout);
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
