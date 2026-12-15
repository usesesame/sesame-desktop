#![cfg(feature = "test-support")]
use sesame_app::application::browser_fill::{login_match, NormalizedOrigin, OriginMatchKind};
use sesame_app::application::file_choices::{FilePurpose, FileSelectionState};
use sesame_app::application::imports::{commit_import_in_state, preview_import_in_state};
use sesame_app::application::logins::{duplicate_groups_in_state, merge_duplicate_logins_in_state};
use sesame_app::test_support::{grant, granted_presence, TestVault};
use sesame_app::vault::{MergeChoices, MergeDuplicateLoginsRequest};

const HOSTILE_URL: &str = r"https://evil.example\@bank.example";

#[test]
fn an_imported_address_cannot_receive_another_sites_password() {
    let vault = TestVault::with_login("real-bank-login", "https://bank.example");
    let real = vault.stored_login("real-bank-login");
    assert_eq!(real.password, "fictional-stored-secret");

    let import_dir =
        std::env::temp_dir().join(format!("sesame-address-{}", sesame_app::vault::random_id()));
    std::fs::create_dir_all(&import_dir).expect("import folder");
    let import_path = import_dir.join("fictional-team-logins.csv");
    std::fs::write(
        &import_path,
        format!("name,url,username,password\nNorth Wind,{HOSTILE_URL},fictional-user,\n"),
    )
    .expect("import file");

    let selection = FileSelectionState::default();
    let token = selection
        .issue(FilePurpose::ImportSource, import_path.clone())
        .expect("file choice");
    let presence = granted_presence(&vault);
    let preview =
        preview_import_in_state(&vault.state, &selection, Some(&token), None, "chrome-csv")
            .expect("preview");
    assert_eq!(preview.preview.invalid_urls, 0);
    let imported = commit_import_in_state(&vault.state, &presence, &preview.import_id, true)
        .expect("import committed");
    assert_eq!(imported.imported_entries, 1);
    let _ = std::fs::remove_dir_all(&import_dir);

    let shown = imported
        .snapshot
        .entries
        .iter()
        .find(|entry| entry.title == "North Wind")
        .expect("imported summary");
    assert_eq!(shown.site, "evil.example");
    let stored = vault.stored_login(&shown.id);
    assert_eq!(stored.url, "https://evil.example/@bank.example");
    assert_eq!(
        sesame_core::snapshot::login_card_for(&[], &stored).site,
        shown.site
    );
    assert!(duplicate_groups_in_state(&vault.state)
        .expect("groups")
        .is_empty());
    let evil = NormalizedOrigin::from_request("https://evil.example").expect("origin");
    let bank = NormalizedOrigin::from_request("https://bank.example").expect("origin");
    assert!(matches!(
        login_match(&stored, &evil, false),
        Some((OriginMatchKind::Exact, _))
    ));
    assert!(login_match(&stored, &bank, false).is_none());
    grant(&vault, &presence);
    assert!(merge_duplicate_logins_in_state(
        &vault.state,
        &presence,
        MergeDuplicateLoginsRequest {
            keep_id: shown.id.clone(),
            remove_ids: vec![real.id.clone()],
            choices: MergeChoices::default()
        }
    )
    .is_err());
    assert!(vault.stored_login(&shown.id).password.is_empty());
    assert_eq!(vault.stored_login(&real.id).password, real.password);
}

#[test]
fn the_editor_canonicalizes_every_address_and_can_repair_a_legacy_address() {
    use sesame_app::application::logins::save_login_in_state;
    use sesame_app::test_support::login_input;
    let vault = TestVault::with_login("example", "https://[");
    let presence = granted_presence(&vault);
    let mut input = login_input(Some("example"), HOSTILE_URL, "");
    input.urls.push("https://bad host".into());
    assert!(save_login_in_state(&vault.state, &presence, input).is_err());
    let old = vault.stored_login("example");
    assert_eq!(old.url, "https://[");
    assert_eq!(sesame_core::snapshot::duplicate_key(&old), ":");
    assert!(NormalizedOrigin::from_saved_url(&old.url).is_none());
    let mut input = login_input(Some("example"), HOSTILE_URL, "");
    input.urls.push("https://bаnk.example".into());
    save_login_in_state(&vault.state, &presence, input).expect("repair");
    let saved = vault.stored_login("example");
    assert_eq!(saved.url, "https://evil.example/@bank.example");
    assert!(saved.urls[1].starts_with("https://xn--"));
    assert_ne!(
        sesame_core::util::domain_from_url(&saved.urls[1]),
        "bank.example"
    );
}

#[test]
fn a_merge_never_moves_a_password_between_origins() {
    use sesame_core::{
        storage::merged_duplicate_payload,
        types::{VaultEntry, VaultPayload},
    };
    let mut a = VaultEntry::default();
    a.id = "a".into();
    a.url = "https://example.test".into();
    a.password = "fictional".into();
    let mut b = a.clone();
    b.id = "b".into();
    b.password.clear();
    let mut payload = VaultPayload::default();
    payload.entries = vec![a, b];
    for other in [
        "http://example.test",
        "https://example.test:444",
        "https://www.example.test",
        "https://[",
    ] {
        payload.entries[1].url = other.into();
        for (keep, remove) in [("a", "b"), ("b", "a")] {
            assert!(merged_duplicate_payload(
                &payload,
                keep,
                &[remove.into()],
                &MergeChoices::default()
            )
            .is_err());
        }
    }
    payload.entries[1].url = "https://example.test:443/login".into();
    payload.entries[1]
        .urls
        .push("https://elsewhere.test".into());
    assert!(
        merged_duplicate_payload(&payload, "b", &["a".into()], &MergeChoices::default()).is_err()
    );
    payload.entries[1].urls.clear();
    let merged = merged_duplicate_payload(&payload, "b", &["a".into()], &MergeChoices::default())
        .expect("same origin");
    assert_eq!(merged.entries[0].password, "fictional");
}
