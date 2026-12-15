#![cfg(feature = "test-support")]
use sesame_app::application::browser_fill::{login_match, NormalizedOrigin, OriginMatchKind};
use sesame_app::application::file_choices::{FilePurpose, FileSelectionState};
use sesame_app::application::imports::{commit_import_in_state, preview_import_in_state};
use sesame_app::application::logins::{
    duplicate_groups_in_state, mark_login_recovery_not_applicable_in_state,
    merge_duplicate_logins_in_state,
};
use sesame_app::test_support::login_input;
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

#[test]
fn legacy_invalid_addresses_are_for_repair_only_and_valid_extras_survive() {
    use sesame_core::{
        imports::{entry_from_input, validate_import_entries},
        snapshot::login_card_for,
        types::VaultEntry,
    };
    for bad in ["https://ba\tnk.example", "https://user@site.test"] {
        let mut entry = VaultEntry::default();
        entry.url = bad.into();
        entry.urls = vec![bad.into(), "https://other.test".into()];
        let card = login_card_for(&[], &entry);
        assert!(card.url.is_empty());
        assert_eq!(card.site, "No website saved");
        assert_eq!(card.editor_addresses.as_ref().expect("repair")[0], bad);
        assert_eq!(
            validate_import_entries(std::slice::from_mut(&mut entry)).invalid_urls,
            1
        );
        assert_eq!(entry.urls, ["https://other.test"]);
        assert!(entry.url.is_empty());
    }
    for primary in ["", "https://site.test"] {
        for repeated in [false, true] {
            let mut entry = VaultEntry::default();
            entry.url = primary.into();
            if repeated {
                entry.urls.push(primary.into());
            }
            entry.urls.push("https://other.test".into());
            let card = login_card_for(&[], &entry);
            let mut editor = login_input(None, &card.url, "");
            editor.urls = card.urls[1..].to_vec();
            assert!(entry_from_input(editor)
                .expect("round trip")
                .urls
                .contains(&"https://other.test".into()));
        }
    }
}

#[test]
fn canonical_limits_apply_to_both_primary_and_extra_addresses() {
    use sesame_core::imports::entry_from_input;
    for count in [300, 350] {
        let address = format!("https://example.test/{}", "é".repeat(count));
        for primary in [false, true] {
            let mut input = login_input(None, if primary { &address } else { "" }, "");
            if !primary {
                input.urls.push(address.clone());
            }
            let result = entry_from_input(input);
            if count == 350 {
                assert!(result.is_err());
                continue;
            }
            let stored = result.expect("within limit");
            let mut edited = login_input(None, &stored.url, "");
            edited.urls = stored.urls.clone();
            assert!(entry_from_input(edited).is_ok());
        }
    }
}

#[test]
fn an_invalid_extra_is_not_a_missing_origin() {
    use sesame_core::{
        storage::merged_duplicate_payload,
        types::{VaultEntry, VaultPayload},
    };
    let mut payload = VaultPayload::default();
    for id in ["a", "b"] {
        let mut item = VaultEntry::default();
        item.id = id.into();
        item.username = "example".into();
        payload.entries.push(item);
    }
    payload.entries[0].urls.push("https://[".into());
    assert!(
        merged_duplicate_payload(&payload, "a", &["b".into()], &MergeChoices::default()).is_err()
    );
}

#[test]
fn bitwarden_never_promotes_an_extra_to_the_exact_origin() {
    use sesame_core::imports::{parse_import_entries, validate_import_entries};
    let other = "https://other.example";
    let origin = NormalizedOrigin::from_request(other).expect("origin");
    for first in [
        format!("https://first.example/{}", "é".repeat(350)),
        "https://[".into(),
        "https://user@first.example".into(),
    ] {
        let export = serde_json::json!({"items":[{"type":1,"name":"Fictional","login":{
            "username":"fictional-user","password":"fictional","uris":[{"uri":first},{"uri":other}]
        }}]});
        let mut parsed =
            parse_import_entries(&export.to_string(), "bitwarden-json").expect("import");
        let preview = validate_import_entries(&mut parsed.entries);
        assert_eq!(preview.invalid_urls, 1);
        let entry = &parsed.entries[0];
        assert!(entry.url.is_empty());
        assert_eq!(entry.urls, [other]);
        assert!(login_match(entry, &origin, true).is_none());
    }
}

#[test]
fn marking_recovery_preserves_legacy_addresses_and_other_fields() {
    for (primary, extra) in [
        ("https://[", "https://other.test"),
        ("https://example.test", "https://bad host"),
    ] {
        let vault = TestVault::with_login("example", primary);
        vault.seed(|payload| {
            let login = &mut payload.entries[0];
            login.urls = vec![primary.into(), extra.into()];
            login.recovery_email = Some("fictional@example.test".into());
            login.recovery_phone = Some("fictional phone".into());
            login.backup_codes = vec!["fictional code".into()];
            login.notes = Some("fictional notes".into());
        });
        let before = vault.stored_login("example");
        mark_login_recovery_not_applicable_in_state(&vault.state, "example")
            .expect("mark recovery");
        vault.reopen();
        let after = vault.stored_login("example");
        assert!(after.recovery_not_applicable);
        assert!(after.recovery_email.is_none());
        assert!(after.recovery_phone.is_none());
        assert!(after.backup_codes.is_empty());
        assert_eq!(after.url, before.url);
        assert_eq!(after.urls, before.urls);
        assert_eq!(after.password, before.password);
        assert_eq!(after.password_updated_at, before.password_updated_at);
        assert_eq!(after.notes, before.notes);
        assert_eq!(after.revision, before.revision + 1);
    }
}

#[test]
fn recovery_requires_an_existing_login_in_an_unlocked_vault() {
    let vault = TestVault::with_login("example", "https://[");
    assert!(mark_login_recovery_not_applicable_in_state(&vault.state, "missing").is_err());
    vault.state.lock_for_lifecycle().expect("lock");
    assert!(mark_login_recovery_not_applicable_in_state(&vault.state, "example").is_err());
    vault.reopen();
    let saved = vault.stored_login("example");
    assert!(!saved.recovery_not_applicable);
    assert_eq!(saved.revision, 7);
}

#[test]
fn a_nested_url_does_not_make_a_raw_legacy_address_eligible_for_fill() {
    let raw = "example.test/login?next=https://other.test";
    assert!(NormalizedOrigin::from_saved_url(raw).is_none());
    let saved = sesame_core::imports::entry_from_input(login_input(None, raw, "")).expect("save");
    assert_eq!(saved.url, format!("https://{raw}"));
    assert_eq!(
        NormalizedOrigin::from_saved_url(&saved.url),
        NormalizedOrigin::from_request("https://example.test")
    );
}
