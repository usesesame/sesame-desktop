use std::sync::{Arc, Barrier};
use std::time::Duration;

use super::history::restore_history_version_in_state;
use super::logins::{
    merge_comparison_in_state, merge_duplicate_logins_in_state, reveal_login_secret_in_state,
    save_login_in_state,
};
use crate::release::{ReleasePresence, PRESENCE_REQUIRED, SECRET_BURST_SHORT_LIMIT};
use crate::test_support::{grant, granted_presence, login_input, TestVault};
use crate::vault::{
    CustomFieldEntry, LoginInput, MergeChoices, MergeDuplicateLoginsRequest, VaultState,
};

const STORED: &str = "fictional-stored-secret";
const TOTP: &str = "JBSWY3DPEHPK3PXP";

fn vault() -> TestVault {
    TestVault::with_login("fictional-login", "https://northwind.example")
}

fn strict() -> ReleasePresence {
    let presence = ReleasePresence::default();
    presence.set_strict_secret_presence(true);
    presence
}

fn edit() -> LoginInput {
    login_input(Some("fictional-login"), "https://northwind.example", "")
}

fn secret_field(value: &str) -> CustomFieldEntry {
    CustomFieldEntry {
        label: "Fictional secret field".to_string(),
        value: value.to_string(),
        kind: "secret".to_string(),
    }
}

fn bytes(vault: &TestVault) -> Vec<u8> {
    std::fs::read(vault.path()).expect("vault bytes")
}

fn refused(vault: &TestVault, presence: &ReleasePresence, input: LoginInput) -> String {
    let before = bytes(vault);
    let epoch = vault.state.session_epoch();
    let error = save_login_in_state(&vault.state, presence, input)
        .err()
        .expect("save refused");
    assert_eq!(bytes(vault), before);
    assert_eq!(vault.state.session_epoch(), epoch);
    error
}

fn inputs_that_supply_a_secret() -> Vec<(&'static str, LoginInput)> {
    vec![
        (
            "new login with a password",
            login_input(None, "https://elsewhere.example", "fictional-chosen-secret"),
        ),
        ("changed password", {
            let mut input = edit();
            input.password = "fictional-chosen-secret".to_string();
            input
        }),
        ("2FA secret", {
            let mut input = edit();
            input.totp = Some(TOTP.to_string());
            input
        }),
        ("backup codes", {
            let mut input = edit();
            input.backup_codes = vec!["FICT-0001".to_string()];
            input
        }),
        ("custom secret field", {
            let mut input = edit();
            input.custom_fields = Some(vec![secret_field("fictional-chosen-secret")]);
            input
        }),
        ("new login with a custom secret field", {
            let mut input = login_input(None, "https://elsewhere.example", "");
            input.custom_fields = Some(vec![secret_field("fictional-chosen-secret")]);
            input
        }),
    ]
}

#[test]
fn strict_mode_with_no_grant_refuses_every_save_that_supplies_a_secret() {
    let vault = vault();
    let presence = strict();
    for (name, input) in inputs_that_supply_a_secret() {
        assert_eq!(
            refused(&vault, &presence, input),
            PRESENCE_REQUIRED,
            "{name}"
        );
    }
    assert_eq!(vault.stored_login("fictional-login").password, STORED);
}

#[test]
fn sending_the_stored_password_back_gets_the_same_refusal_as_a_new_one() {
    let vault = vault();
    let presence = strict();
    let mut same = edit();
    same.password = STORED.to_string();
    let mut other = edit();
    other.password = "fictional-other-secret".to_string();
    let same = refused(&vault, &presence, same);
    let other = refused(&vault, &presence, other);
    assert_eq!(same, other);
    assert_eq!(same, PRESENCE_REQUIRED);
}

#[test]
fn an_edit_that_keeps_every_secret_needs_no_grant() {
    let vault = vault();
    vault.seed(|payload| {
        let entry = payload
            .entries
            .iter_mut()
            .find(|entry| entry.id == "fictional-login")
            .expect("login");
        entry.totp = Some(TOTP.to_string());
        entry.backup_codes = vec!["FICT-0001".to_string()];
        entry.custom_fields = vec![
            CustomFieldEntry {
                label: "Fictional plain".to_string(),
                value: "visible".to_string(),
                kind: "text".to_string(),
            },
            secret_field("fictional-field-secret"),
        ];
    });
    let presence = strict();
    let mut input = edit();
    input.title = "Northwind renamed".to_string();
    input.url = "https://northwind-renamed.example".to_string();
    input.username = "fictional-renamed-user".to_string();
    input.notes = "fictional notes the card already shows".to_string();
    input.keep_backup_codes = true;
    input.custom_fields = Some(vec![
        secret_field(""),
        CustomFieldEntry {
            label: "Fictional plain".to_string(),
            value: "visible".to_string(),
            kind: "text".to_string(),
        },
    ]);
    input.kept_secrets = Some(vec!["field:0<-1".to_string()]);

    save_login_in_state(&vault.state, &presence, input).expect("kept every secret");

    let stored = vault.stored_login("fictional-login");
    assert_eq!(stored.title, "Northwind renamed");
    assert_eq!(stored.password, STORED);
    assert_eq!(stored.totp.as_deref(), Some(TOTP));
    assert_eq!(stored.backup_codes, vec!["FICT-0001".to_string()]);
    assert_eq!(stored.custom_fields[0].value, "fictional-field-secret");
}

#[test]
fn clearing_a_2fa_secret_or_backup_codes_supplies_nothing() {
    let vault = vault();
    vault.seed(|payload| {
        let entry = payload
            .entries
            .iter_mut()
            .find(|entry| entry.id == "fictional-login")
            .expect("login");
        entry.totp = Some(TOTP.to_string());
        entry.backup_codes = vec!["FICT-0001".to_string()];
    });
    let presence = strict();
    let mut input = edit();
    input.totp = Some(String::new());
    input.keep_backup_codes = false;
    input.recovery_not_applicable = true;
    save_login_in_state(&vault.state, &presence, input).expect("cleared");
    let stored = vault.stored_login("fictional-login");
    assert_eq!(stored.totp, None);
    assert!(stored.backup_codes.is_empty());
    assert_eq!(stored.password, STORED);
}

#[test]
fn a_strict_grant_covers_one_save_that_supplies_a_secret() {
    let vault = vault();
    let presence = strict();
    grant(&vault, &presence);
    let mut first = edit();
    first.password = "fictional-first-change".to_string();
    save_login_in_state(&vault.state, &presence, first).expect("granted save");
    let mut second = edit();
    second.password = "fictional-second-change".to_string();
    assert_eq!(refused(&vault, &presence, second), PRESENCE_REQUIRED);
    assert_eq!(
        vault.stored_login("fictional-login").password,
        "fictional-first-change"
    );
}

#[test]
fn everyday_saves_that_supply_a_secret_share_the_read_budget() {
    let vault = vault();
    let presence = ReleasePresence::default();
    reveal_login_secret_in_state(&vault.state, &presence, "fictional-login").expect("one read");
    for index in 1..SECRET_BURST_SHORT_LIMIT {
        let mut input = edit();
        input.password = format!("fictional-change-{index}");
        save_login_in_state(&vault.state, &presence, input).expect("within the budget");
    }
    let mut over = edit();
    over.password = "fictional-over-budget".to_string();
    assert_eq!(refused(&vault, &presence, over), PRESENCE_REQUIRED);
    let mut kept = edit();
    kept.title = "Northwind kept".to_string();
    save_login_in_state(&vault.state, &presence, kept).expect("keeping secrets is not a read");

    grant(&vault, &presence);
    let mut after = edit();
    after.password = "fictional-after-password".to_string();
    save_login_in_state(&vault.state, &presence, after).expect("budget reset by the password");
}

#[test]
fn the_merge_comparison_probe_recovers_nothing_in_strict_mode() {
    let vault = vault();
    vault.seed(|payload| {
        payload
            .entries
            .iter_mut()
            .find(|entry| entry.id == "fictional-login")
            .expect("login")
            .password = "4821".to_string();
    });
    let presence = strict();
    let mut probe = login_input(None, "https://probe.example", "");
    probe.title = "Probe".to_string();
    let probe = save_login_in_state(&vault.state, &presence, probe)
        .expect("a login with no secret saves")
        .id;
    for guess in ["0000", "4821"] {
        let mut input = login_input(Some(&probe), "https://probe.example", guess);
        input.title = "Probe".to_string();
        assert_eq!(refused(&vault, &presence, input), PRESENCE_REQUIRED);
    }
    let comparison =
        merge_comparison_in_state(&vault.state, vec!["fictional-login".into(), probe.clone()])
            .expect("comparison");
    let password = comparison
        .fields
        .iter()
        .find(|field| field.field == "password")
        .expect("password row");
    assert!(password.differs);
    assert!(vault.stored_login(&probe).password.is_empty());
}

#[test]
fn strict_mode_with_no_grant_cannot_make_the_reuse_flag_reflect_a_chosen_password() {
    let vault = vault();
    let presence = strict();
    let reused = |state: &VaultState| {
        let session = state.session.lock().expect("session lock");
        session
            .as_ref()
            .expect("session")
            .snapshot()
            .entries
            .iter()
            .any(|entry| entry.issue_kinds.contains(&"reused-password"))
    };
    assert!(!reused(&vault.state));
    for input in [login_input(None, "https://copy.example", STORED), {
        let mut input = edit();
        input.password = STORED.to_string();
        input
    }] {
        assert_eq!(refused(&vault, &presence, input), PRESENCE_REQUIRED);
        assert!(!reused(&vault.state));
    }
}

fn password_findings(state: &VaultState) -> String {
    let session = state.session.lock().expect("session lock");
    let snapshot = session.as_ref().expect("session").snapshot();
    let entry = snapshot
        .entries
        .iter()
        .find(|entry| entry.id == "fictional-login")
        .expect("login");
    format!(
        "{:?} {:?} {}",
        entry.issue_kinds,
        entry
            .password_issues
            .iter()
            .map(|issue| issue.kind)
            .collect::<Vec<_>>(),
        entry.password_score
    )
}

#[test]
fn renaming_a_login_cannot_reveal_words_of_its_stored_password() {
    let vault = vault();
    let presence = strict();
    let before = password_findings(&vault.state);
    for guess in [
        "fictional",
        "stored",
        "secret",
        "Fictional Stored Secret",
        "zzzz",
    ] {
        let mut input = edit();
        input.title = guess.to_string();
        input.username = format!("{}@example.com", guess.replace(' ', ""));
        input.url = format!("https://{}.example", guess.replace(' ', "-").to_lowercase());
        save_login_in_state(&vault.state, &presence, input).expect("rename needs no grant");
        assert_eq!(password_findings(&vault.state), before, "{guess}");
    }
}

#[test]
fn restoring_history_and_merging_skip_the_save_check() {
    let vault = vault();
    let presence = ReleasePresence::default();
    let twin = save_login_in_state(
        &vault.state,
        &presence,
        login_input(None, "https://northwind.example", "fictional-twin-secret"),
    )
    .expect("twin")
    .id;
    let mut changed = edit();
    changed.password = "fictional-changed-secret".to_string();
    save_login_in_state(&vault.state, &presence, changed).expect("changed");
    let strict = strict();
    assert!(strict.require(vault.state.session_epoch()).is_err());

    let version = {
        let session = vault.state.session.lock().expect("session lock");
        session
            .as_ref()
            .expect("session")
            .open_payload()
            .expect("payload")
            .history
            .iter()
            .rev()
            .find(|entry| entry.item.id() == "fictional-login")
            .expect("history version")
            .id
            .clone()
    };
    restore_history_version_in_state(&vault.state, &version).expect("restored");
    assert_eq!(vault.stored_login("fictional-login").password, STORED);

    merge_duplicate_logins_in_state(
        &vault.state,
        &granted_presence(&vault),
        MergeDuplicateLoginsRequest {
            keep_id: "fictional-login".to_string(),
            remove_ids: vec![twin],
            choices: MergeChoices::default(),
        },
    )
    .expect("merged");
}

#[test]
fn one_strict_grant_covers_one_of_two_racing_saves() {
    let vault = Arc::new(vault());
    let presence = Arc::new(strict());
    grant(&vault, &presence);
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|index| {
            let vault = Arc::clone(&vault);
            let presence = Arc::clone(&presence);
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                let mut input = edit();
                input.password = format!("fictional-race-{index}");
                barrier.wait();
                save_login_in_state(&vault.state, &presence, input).map(|_| ())
            })
        })
        .collect();
    let results: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().expect("joined"))
        .collect();
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert!(results
        .iter()
        .any(|result| result.as_ref().err() == Some(&PRESENCE_REQUIRED.to_string())));
}

#[test]
fn the_check_runs_under_the_session_lock_so_a_write_or_lock_in_between_refuses() {
    for lock in [false, true] {
        let vault = vault();
        let presence = strict();
        grant(&vault, &presence);
        let before = bytes(&vault);
        let started = std::sync::atomic::AtomicBool::new(false);
        let result = std::thread::scope(|scope| {
            let mut guard = vault.state.session.lock().expect("session lock");
            let save = scope.spawn(|| {
                let mut input = edit();
                input.password = "fictional-raced-secret".to_string();
                started.store(true, std::sync::atomic::Ordering::SeqCst);
                save_login_in_state(&vault.state, &presence, input).map(|_| ())
            });
            while !started.load(std::sync::atomic::Ordering::SeqCst) {
                std::thread::yield_now();
            }
            std::thread::sleep(Duration::from_millis(200));
            if lock {
                *guard = None;
            } else {
                vault.state.advance_session_epoch();
            }
            drop(guard);
            save.join().expect("joined")
        });
        let expected = if lock {
            "Unlock your vault before saving a login."
        } else {
            PRESENCE_REQUIRED
        };
        assert_eq!(result.err().as_deref(), Some(expected));
        assert_eq!(bytes(&vault), before);
    }
}

#[test]
fn the_gate_answers_before_any_check_that_reads_the_stored_login() {
    let vault = vault();
    let presence = strict();
    let mut input = edit();
    input.password = "fictional-chosen-secret".to_string();
    input.custom_fields = Some(
        (0..201)
            .map(|index| CustomFieldEntry {
                label: format!("Fictional field {index}"),
                value: format!("visible {index}"),
                kind: "text".to_string(),
            })
            .collect(),
    );
    assert_eq!(refused(&vault, &presence, input), PRESENCE_REQUIRED);
}
