use std::path::PathBuf;
use std::time::Instant;

use serde_json::json;

use crate::application::sync::{
    clean_label, connection_ended_state, coordinator_view, create_vault_in_state,
    device_is_removed, disable_needs_leave, forget_sync_in_state, local_payload_bytes,
    local_status_in_state, needs_new_key, prepare_key_change_in_state, refuse_self_removal,
    reset_vault_in_state, sync_status_in_state, upgrade_device_key_in_state,
    verify_master_password, SyncStore, KEY_CHANGE_PENDING,
};
use crate::application::sync_pairing::{
    cancel_pairing, cancelled, clean_join_label, pairing_code_in_state, reset_cancellation,
    take_shown_code, verify_master_password_now_in_state,
};
use crate::application::sync_recovery::{
    list_conflict_backups_in_state, restore_conflict_backup_in_state,
};
use crate::application::tests::{Effect, FakeEffects};
use crate::network::test_server::{Reply, TestServer};
use crate::release::{ReleasePresence, PRESENCE_REQUIRED};
use crate::sync::client::SyncClient;
use crate::sync::conflict_backup::{self, Side};
use crate::sync::identity::{DeviceIdentity, IdentityFiles};
use crate::sync::key_change::PreparedKeyChange;
use crate::sync::pairing::ApproverIdentity;
use crate::sync::state::SyncState;
use crate::test_support::{block_on, grant, granted_presence, pairing_state_guard, TestVault};
use crate::vault::{random_id, ServiceConnectionFile, SERVICE_CONNECTION_FORMAT_VERSION};

const PASSWORD: &str = "fictional master password";
const WRONG_PASSWORD: &str = "fictional wrong password";
const VAULT: &str = "fictionalVault00000001";
const DEVICE: &str = "fictionalDevice00001";

struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("sesame-sync-application-{}", random_id()));
        std::fs::create_dir_all(&path).expect("scratch directory");
        Self { path }
    }

    fn store(&self) -> SyncStore {
        SyncStore::new(self.path.clone())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn locked_vault() -> TestVault {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    *vault.state.session.lock().expect("session lock") = None;
    vault
}

fn saved_state(store: &SyncStore) -> SyncState {
    store
        .load_state()
        .expect("stored state")
        .expect("a stored state")
}

fn state_json(epoch: u64, revision: u64, device_state: &str, activated: u64) -> serde_json::Value {
    json!({
        "vaultId": VAULT,
        "vaultEpoch": epoch,
        "currentRevision": revision,
        "deviceState": device_state,
        "activatedEpoch": activated,
    })
}

#[test]
fn a_locked_vault_reports_its_synced_state_without_reading_the_payload() {
    let vault = locked_vault();
    let scratch = Scratch::new();
    let store = scratch.store();
    let state = SyncState::new(VAULT, DEVICE);
    store.save_state(&state).expect("saved state");

    let view = local_status_in_state(&vault.state, &store).expect("local status");

    assert_eq!(view.state, "approved");
    assert_eq!(view.revision, 0);
    assert!(!view.unsynced);
}

#[test]
fn unsynced_changes_are_reported_only_while_the_vault_is_unlocked() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    let mut state = SyncState::new(VAULT, DEVICE);
    let (digest_source, _) = {
        let session = vault.state.session.lock().expect("session lock");
        local_payload_bytes(session.as_ref().expect("unlocked")).expect("payload")
    };
    state.payload_digest = crate::sync::state::payload_digest(&digest_source);
    store.save_state(&state).expect("saved state");

    assert!(
        !local_status_in_state(&vault.state, &store)
            .expect("local status")
            .unsynced
    );

    vault.seed(|payload| payload.vault_name = "Fictional vault edited here".into());
    assert!(
        local_status_in_state(&vault.state, &store)
            .expect("local status")
            .unsynced
    );

    *vault.state.session.lock().expect("session lock") = None;
    assert!(
        !local_status_in_state(&vault.state, &store)
            .expect("local status")
            .unsynced
    );
}

#[test]
fn a_pending_join_is_accepted_for_joining_but_never_for_syncing() {
    let scratch = Scratch::new();
    let store = scratch.store();
    let mut state = SyncState::new(VAULT, DEVICE);
    state.pending_join = Some(ApproverIdentity {
        device_id: "fictionalApprover0001".into(),
        signing_key: "fictional-signing-key".into(),
        vault_id: VAULT.into(),
        head_digest: "fictional-head-digest".into(),
    });
    store.save_state(&state).expect("saved state");

    assert_eq!(
        store
            .load_state()
            .map(|_| ())
            .expect_err("a pending join is not a completed sync state"),
        "Finish joining this vault before syncing. Open Sync and try Join again."
    );
    assert_eq!(store.load_join_state().expect("join state"), Some(state));
}

#[test]
fn the_removed_and_needs_new_key_rules_match_the_reported_device_state() {
    assert!(!needs_new_key("approved", true, false));
    assert!(needs_new_key("approved", false, false));
    assert!(needs_new_key("approved", true, true));
    assert!(!needs_new_key("removed", false, true));

    assert!(device_is_removed(false, "approved"));
    assert!(device_is_removed(true, "removed"));
    assert!(!device_is_removed(true, "approved"));
}

#[test]
fn the_force_flag_is_the_only_way_to_forget_without_leaving() {
    assert!(disable_needs_leave(true, false));
    assert!(!disable_needs_leave(true, true));
    assert!(!disable_needs_leave(false, false));
    assert!(!disable_needs_leave(false, true));
}

#[test]
fn a_device_cannot_remove_itself_through_the_remove_path() {
    assert_eq!(
        refuse_self_removal("fictionalDevice00001", "fictionalDevice00001"),
        Err("Turn Sesame Sync off on this device instead of removing it.".to_string())
    );
    assert!(refuse_self_removal("fictionalOtherDevice01", "fictionalDevice00001").is_ok());
}

#[test]
fn a_locked_vault_cannot_prepare_a_key_change() {
    let vault = locked_vault();
    let scratch = Scratch::new();
    let store = scratch.store();
    store
        .save_state(&SyncState::new(VAULT, DEVICE))
        .expect("saved state");
    let prepared = PreparedKeyChange::default();

    assert_eq!(
        prepare_key_change_in_state(&vault.state, &store, &prepared, PASSWORD)
            .map(|_| ())
            .expect_err("a locked vault cannot start a key change"),
        "Unlock Sesame before changing the vault key."
    );
    assert!(!prepared.is_staged());
}

#[test]
fn a_wrong_password_or_missing_state_never_stages_a_new_vault_key() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    let prepared = PreparedKeyChange::default();

    assert_eq!(
        prepare_key_change_in_state(&vault.state, &store, &prepared, PASSWORD)
            .map(|_| ())
            .expect_err("a device without sync state cannot start a key change"),
        "Set up Sesame Sync on this device first."
    );
    assert!(!prepared.is_staged());

    store
        .save_state(&SyncState::new(VAULT, DEVICE))
        .expect("saved state");
    assert_eq!(
        prepare_key_change_in_state(&vault.state, &store, &prepared, WRONG_PASSWORD)
            .map(|_| ())
            .expect_err("a wrong master password cannot start a key change"),
        "That master password is not correct."
    );
    assert!(!prepared.is_staged());
    assert_eq!(saved_state(&store), SyncState::new(VAULT, DEVICE));
}

#[test]
fn a_pending_key_change_stops_preparation_and_upgrading() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    store
        .save_state(&SyncState::new(VAULT, DEVICE))
        .expect("saved state");
    std::fs::write(store.journal_path(), b"fictional pending journal").expect("journal");

    let prepared = PreparedKeyChange::default();
    assert_eq!(
        prepare_key_change_in_state(&vault.state, &store, &prepared, PASSWORD)
            .map(|_| ())
            .expect_err("a pending key change stops preparation"),
        KEY_CHANGE_PENDING
    );
    assert!(!prepared.is_staged());

    let client = SyncClient::for_tests("http://127.0.0.1:1", "fictional-token", "unused");
    assert_eq!(
        block_on(upgrade_device_key_in_state(&vault.state, &store, &client))
            .expect_err("a pending key change stops an upgrade"),
        KEY_CHANGE_PENDING
    );
    assert_eq!(saved_state(&store), SyncState::new(VAULT, DEVICE));
}

#[test]
fn a_correct_password_stages_one_new_key_without_touching_the_saved_state() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    store
        .save_state(&SyncState::new(VAULT, DEVICE))
        .expect("saved state");
    let prepared = PreparedKeyChange::default();
    let before = saved_state(&store);

    let result =
        prepare_key_change_in_state(&vault.state, &store, &prepared, PASSWORD).expect("prepared");

    assert!(prepared.is_staged());
    assert!(!result.recovery_kit.is_empty());
    let (key, _) = prepared.take(Instant::now()).expect("the staged key");
    assert_ne!(*key, [0u8; 32]);
    assert_eq!(saved_state(&store), before);
}

#[test]
fn a_wrong_password_is_refused_before_a_rekey_or_join_can_start() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let session = vault.state.session.lock().expect("session lock");
    let unlocked = session.as_ref().expect("unlocked");
    assert_eq!(
        verify_master_password(unlocked, WRONG_PASSWORD),
        Err("That master password is not correct.".to_string())
    );
    assert!(verify_master_password(unlocked, PASSWORD).is_ok());
}

#[test]
fn already_enrolled_devices_never_contact_the_service_to_create_another_vault() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    store
        .save_state(&SyncState::new(VAULT, DEVICE))
        .expect("saved state");
    let before = saved_state(&store);
    let client = SyncClient::for_tests("http://127.0.0.1:1", "fictional-token", "unused");

    assert_eq!(
        block_on(create_vault_in_state(
            &vault.state,
            &store,
            &client,
            "Fictional laptop"
        ))
        .map(|_| ())
        .expect_err("an enrolled device cannot create a vault"),
        "Sesame Sync is already set up on this device."
    );
    assert_eq!(saved_state(&store), before);
}

#[test]
fn a_locked_vault_does_not_create_a_synced_vault_and_leaves_the_service_untouched() {
    let vault = locked_vault();
    let scratch = Scratch::new();
    let store = scratch.store();
    let server = TestServer::start(|request| {
        assert_eq!(request.path, "/v1/sync/state");
        Reply::json(404, &json!({"error":{"code":"sync_vault_not_found"}}))
    });
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");

    assert_eq!(
        block_on(create_vault_in_state(
            &vault.state,
            &store,
            &client,
            "Fictional laptop"
        ))
        .map(|_| ())
        .expect_err("a locked vault cannot create a synced vault"),
        "Unlock Sesame before setting up Sync."
    );
    assert!(store.load_state().expect("state").is_none());
    assert!(server.requests().is_empty());
}

#[test]
fn a_vault_too_large_to_sync_is_refused_before_the_service_vault_exists() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    vault.seed(|payload| payload.entries[0].notes = Some("n".repeat(11 * 1024 * 1024)));
    let scratch = Scratch::new();
    let store = scratch.store();
    let server = TestServer::start(|request| {
        assert_eq!(request.path, "/v1/sync/state");
        Reply::json(404, &json!({"error":{"code":"sync_vault_not_found"}}))
    });
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");

    let refusal = block_on(create_vault_in_state(
        &vault.state,
        &store,
        &client,
        "Fictional laptop",
    ))
    .map(|_| ())
    .expect_err("an oversized vault cannot turn Sync on");

    let limit = crate::sync::canonical::MAX_CIPHERTEXT_BYTES;
    let sizes: Vec<u64> = refusal
        .strip_prefix(crate::application::sync::TOO_LARGE_PREFIX)
        .expect("the size refusal")
        .splitn(3, ':')
        .take(2)
        .map(|value| value.parse().expect("a size"))
        .collect();
    assert!(sizes[0] > limit);
    assert_eq!(sizes[1], limit);
    assert!(store.load_state().expect("state").is_none());
    assert!(!store.identity_present());
    assert!(server.requests().is_empty());
}

#[test]
fn a_successful_create_stores_the_first_device_and_reports_the_enrolled_status() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    let server = TestServer::start(|request| match request.path.as_str() {
        "/v1/sync/state" => Reply::json(404, &json!({"error":{"code":"sync_vault_not_found"}})),
        "/v1/sync/vault" => Reply::bytes(204, Vec::new()),
        other => panic!("unexpected route {other}"),
    });
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");

    let view = block_on(create_vault_in_state(
        &vault.state,
        &store,
        &client,
        "Fictional laptop",
    ))
    .expect("created");

    assert!(view.enrolled);
    assert_eq!(view.state, "approved");
    assert_eq!(view.vault_epoch, 1);
    let saved = saved_state(&store);
    assert_eq!(saved.entries.len(), 1);
    assert_eq!(saved.activated_epoch, 1);
    assert_eq!(
        saved.device_id,
        store
            .this_identity(&vault.state)
            .expect("identity")
            .device_id
    );
    assert_eq!(
        server
            .requests()
            .iter()
            .filter(|request| request.path == "/v1/sync/vault")
            .count(),
        1
    );
}

fn setup_server(
    created: std::sync::Arc<std::sync::Mutex<Option<serde_json::Value>>>,
    lose_the_answer: bool,
) -> TestServer {
    TestServer::start(move |request| {
        let mut created = created.lock().expect("created");
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/v1/sync/state") => match created.as_ref() {
                None => Reply::json(404, &json!({"error":{"code":"sync_vault_not_found"}})),
                Some(entry) => Reply::json(
                    200,
                    &json!({
                        "vaultId": entry["vaultId"],
                        "vaultEpoch": 1,
                        "currentRevision": 0,
                        "deviceState": "approved",
                        "activatedEpoch": 1,
                    }),
                ),
            },
            ("POST", "/v1/sync/vault") => {
                let body: serde_json::Value =
                    serde_json::from_slice(&request.body).expect("create body");
                *created = Some(body["entry"].clone());
                if lose_the_answer {
                    Reply::disconnect()
                } else {
                    Reply::bytes(204, Vec::new())
                }
            }
            ("GET", "/v1/sync/device-list?after=0") => Reply::json(
                200,
                &json!({"entries": [created.clone().expect("a vault")]}),
            ),
            (method, path) => panic!("unexpected request {method} {path}"),
        }
    })
}

fn creations(server: &TestServer) -> usize {
    server
        .requests()
        .iter()
        .filter(|request| request.path == "/v1/sync/vault")
        .count()
}

#[test]
fn a_setup_whose_answer_was_lost_finishes_on_the_next_try_without_a_second_vault() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    let created = std::sync::Arc::new(std::sync::Mutex::new(None));
    let server = setup_server(created.clone(), true);
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");

    assert!(block_on(create_vault_in_state(
        &vault.state,
        &store,
        &client,
        "Fictional laptop"
    ))
    .is_err());
    assert!(created.lock().expect("created").is_some());
    assert!(store.load_state().expect("state").is_none());

    let view = block_on(create_vault_in_state(
        &vault.state,
        &store,
        &client,
        "Fictional laptop",
    ))
    .expect("the second try finishes the setup");

    assert_eq!(view.state, "approved");
    assert_eq!(creations(&server), 1);
    let saved = saved_state(&store);
    let identity = store.this_identity(&vault.state).expect("identity");
    assert_eq!(saved.device_id, identity.device_id);
    assert_eq!(saved.activated_epoch, 1);
    assert_eq!(
        serde_json::to_value(&saved.entries).expect("entries"),
        json!([created.lock().expect("created").clone().expect("entry")])
    );
    identity
        .require_pinned(&saved.list().expect("list"))
        .expect("the keys are pinned to the created list");
}

#[test]
fn a_vault_this_device_did_not_create_is_never_taken_over_by_setup() {
    let stranger_vault = TestVault::with_login("fictional-other", "https://contoso.example");
    let stranger_scratch = Scratch::new();
    let created = std::sync::Arc::new(std::sync::Mutex::new(None));
    let server = setup_server(created.clone(), false);
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");
    block_on(create_vault_in_state(
        &stranger_vault.state,
        &stranger_scratch.store(),
        &client,
        "Fictional other laptop",
    ))
    .expect("another device set Sync up");

    let fresh = TestVault::with_login("fictional-login", "https://northwind.example");
    let fresh_scratch = Scratch::new();
    let fresh_store = fresh_scratch.store();
    assert_eq!(
        block_on(create_vault_in_state(
            &fresh.state,
            &fresh_store,
            &client,
            "Fictional laptop"
        ))
        .map(|_| ())
        .expect_err("a device with no keys must join"),
        crate::application::sync::ACCOUNT_HAS_A_VAULT
    );
    assert!(!fresh_store.identity_present());
    assert!(fresh_store.load_state().expect("state").is_none());

    let interrupted = TestVault::with_login("fictional-login", "https://northwind.example");
    let interrupted_scratch = Scratch::new();
    let interrupted_store = interrupted_scratch.store();
    let refusing = TestServer::start(|request| match request.path.as_str() {
        "/v1/sync/state" => Reply::json(404, &json!({"error":{"code":"sync_vault_not_found"}})),
        _ => Reply::json(503, &json!({"error":{"code":"sync_unavailable"}})),
    });
    let refused = SyncClient::for_tests(&refusing.base(), "fictional-token", "unused");
    assert!(block_on(create_vault_in_state(
        &interrupted.state,
        &interrupted_store,
        &refused,
        "Fictional laptop"
    ))
    .is_err());
    assert!(interrupted_store.identity_present());

    assert_eq!(
        block_on(create_vault_in_state(
            &interrupted.state,
            &interrupted_store,
            &client,
            "Fictional laptop"
        ))
        .map(|_| ())
        .expect_err("keys pinned to another list must join"),
        crate::application::sync::ACCOUNT_HAS_A_VAULT
    );
    assert!(interrupted_store.load_state().expect("state").is_none());
    assert_eq!(creations(&server), 1);
}

#[test]
fn turning_sync_off_forgets_the_device_keys_last_so_a_cut_reset_can_be_tried_again() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    let created = std::sync::Arc::new(std::sync::Mutex::new(None));
    let server = setup_server(created, false);
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");
    block_on(create_vault_in_state(
        &vault.state,
        &store,
        &client,
        "Fictional laptop",
    ))
    .expect("set up");
    let state_path = store.state_path();
    std::fs::remove_file(&state_path).expect("state file");
    std::fs::create_dir_all(state_path.join("fictional-blocker")).expect("blocked state path");

    assert!(store.forget_everything().is_err());
    assert!(
        store.identity_present(),
        "the keys stay until the rest is gone"
    );

    std::fs::remove_dir_all(&state_path).expect("unblocked");
    store.forget_everything().expect("the second try finishes");
    assert!(!store.identity_present());
}

#[test]
fn a_reset_signed_with_older_keys_forgets_sync_on_this_device_after_the_service_accepts() {
    let scratch = Scratch::new();
    let store = scratch.store();
    let identity = DeviceIdentity::generate().expect("identity");
    identity
        .save(&store.identity_path())
        .expect("saved identity");
    store
        .save_state(&SyncState::new(VAULT, DEVICE))
        .expect("saved state");
    store
        .save_upgrade(&sesame_core::UpgradeDigests {
            before: vec!["fictional-before".into()],
            after: "fictional-after".into(),
        })
        .expect("saved upgrade");
    let server = TestServer::start(|request| match request.path.as_str() {
        "/v1/sync/state" => Reply::json(200, &state_json(1, 0, "approved", 1)),
        "/v1/sync/reset" => Reply::bytes(204, Vec::new()),
        other => panic!("unexpected route {other}"),
    });
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    assert!(store.older_keys());
    assert!(block_on(reset_vault_in_state(
        &vault.state,
        &store,
        "fictional wrong password",
        connect_to(server.base()),
    ))
    .is_err());
    assert!(
        server.requests().is_empty(),
        "a wrong password reaches no server"
    );
    assert!(store.identity_present());

    block_on(reset_vault_in_state(
        &vault.state,
        &store,
        PASSWORD,
        connect_to(server.base()),
    ))
    .expect("reset");

    assert!(server
        .requests()
        .iter()
        .any(|request| request.path == "/v1/sync/reset"));
    assert!(store.load_state().expect("state").is_none());
    assert!(!store.upgrade_path().exists());
    assert!(!store.identity_present(), "the older keys are gone");
}

#[test]
fn a_reset_for_a_vault_the_service_no_longer_has_still_forgets_sync_here() {
    let scratch = Scratch::new();
    let store = scratch.store();
    DeviceIdentity::generate()
        .expect("identity")
        .save(&store.identity_path())
        .expect("saved identity");
    store
        .save_state(&SyncState::new(VAULT, DEVICE))
        .expect("saved state");
    let server = TestServer::start(|request| match request.path.as_str() {
        "/v1/sync/state" => Reply::json(404, &json!({"error":{"code":"sync_not_found"}})),
        other => panic!("unexpected route {other}"),
    });
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");

    block_on(reset_vault_in_state(
        &vault.state,
        &store,
        PASSWORD,
        connect_to(server.base()),
    ))
    .expect("reset");

    assert!(!store.identity_present());
    assert!(store.load_state().expect("state").is_none());
}

#[test]
fn a_refused_reset_leaves_the_stored_sync_state_unchanged() {
    let scratch = Scratch::new();
    let store = scratch.store();
    let identity = DeviceIdentity::generate().expect("identity");
    identity
        .save(&store.identity_path())
        .expect("saved identity");
    let before = SyncState::new(VAULT, DEVICE);
    store.save_state(&before).expect("saved state");
    let server = TestServer::start(|request| match request.path.as_str() {
        "/v1/sync/state" => Reply::json(200, &state_json(1, 0, "approved", 1)),
        "/v1/sync/reset" => Reply::json(500, &json!({"error":{"code":"sync_failed"}})),
        other => panic!("unexpected route {other}"),
    });
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");

    assert!(block_on(reset_vault_in_state(
        &vault.state,
        &store,
        PASSWORD,
        connect_to(server.base())
    ))
    .is_err());
    assert_eq!(saved_state(&store), before);
}

fn enrolled_store(scratch: &Scratch) -> (SyncStore, SyncState) {
    let store = scratch.store();
    DeviceIdentity::generate()
        .expect("identity")
        .save(&store.identity_path())
        .expect("saved identity");
    let state = SyncState::new(VAULT, DEVICE);
    store.save_state(&state).expect("saved state");
    (store, state)
}

fn connect_to(base: String) -> impl FnOnce() -> std::future::Ready<Result<SyncClient, String>> {
    move || {
        std::future::ready(Ok(SyncClient::for_tests(
            &base,
            "fictional-token",
            "unused",
        )))
    }
}

fn silent_server() -> TestServer {
    TestServer::start(|request| panic!("nothing may reach the service: {}", request.path))
}

#[test]
fn a_reset_with_a_wrong_or_empty_master_password_sends_nothing_and_keeps_sync() {
    let scratch = Scratch::new();
    let (store, before) = enrolled_store(&scratch);
    let server = silent_server();
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");

    for password in [WRONG_PASSWORD, ""] {
        assert!(
            block_on(reset_vault_in_state(
                &vault.state,
                &store,
                password,
                connect_to(server.base())
            ))
            .is_err(),
            "{password:?}"
        );
    }

    assert!(server.requests().is_empty());
    assert_eq!(saved_state(&store), before);
    assert!(store.identity_present());
}

#[test]
fn a_reset_while_locked_sends_nothing_and_keeps_sync() {
    let scratch = Scratch::new();
    let (store, before) = enrolled_store(&scratch);
    let server = silent_server();
    let vault = locked_vault();

    assert!(block_on(reset_vault_in_state(
        &vault.state,
        &store,
        PASSWORD,
        connect_to(server.base())
    ))
    .is_err());

    assert!(server.requests().is_empty());
    assert_eq!(saved_state(&store), before);
}

#[test]
fn turning_sync_off_without_leaving_needs_the_master_password_and_an_unlocked_vault() {
    let scratch = Scratch::new();
    let (store, before) = enrolled_store(&scratch);
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let locked = locked_vault();

    for password in [WRONG_PASSWORD, ""] {
        assert!(forget_sync_in_state(&vault.state, &store, password).is_err());
    }
    assert!(forget_sync_in_state(&locked.state, &store, PASSWORD).is_err());
    assert_eq!(saved_state(&store), before);
    assert!(store.identity_present());

    forget_sync_in_state(&vault.state, &store, PASSWORD).expect("turned off");
    assert!(store.load_state().expect("state").is_none());
    assert!(!store.identity_present());
}

fn write_backup(vault: &TestVault, store: &SyncStore, revision: u64) -> String {
    let session = vault.state.session.lock().expect("session lock");
    let unlocked = session.as_ref().expect("unlocked");
    let mut payload = unlocked.open_payload().expect("payload").clone();
    payload.vault_name = "Fictional vault from a recovery copy".into();
    payload.revision = revision;
    let bytes = serde_json::to_vec(&payload).expect("payload bytes");
    let written = conflict_backup::write_verified(
        &store.backup_dir(),
        unlocked,
        Side::ThisDevice,
        i64::try_from(revision).expect("revision"),
        &bytes,
        "1700000000",
    )
    .expect("written backup");
    written
        .file_name()
        .expect("file name")
        .to_string_lossy()
        .into_owned()
}

#[test]
fn a_locked_vault_cannot_list_or_restore_recovery_copies() {
    let vault = locked_vault();
    let scratch = Scratch::new();
    let store = scratch.store();
    store
        .save_state(&SyncState::new(VAULT, DEVICE))
        .expect("saved state");
    let before = saved_state(&store);
    let effects = FakeEffects::new(PathBuf::new());

    assert_eq!(
        list_conflict_backups_in_state(&vault.state, &store)
            .expect_err("a locked vault cannot list copies"),
        "Unlock Sesame to see your recovery copies."
    );
    assert_eq!(
        restore_conflict_backup_in_state(
            &vault.state,
            &ReleasePresence::default(),
            &store,
            &effects,
            "1700000000-this-device-1-x.sesame"
        )
        .map(|_| ())
        .expect_err("a locked vault cannot restore a copy"),
        "Unlock Sesame before restoring a recovery copy."
    );
    assert_eq!(saved_state(&store), before);
    assert!(effects.calls().is_empty());
}

#[test]
fn an_unsafe_recovery_copy_name_is_refused_before_any_file_is_read() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    store
        .save_state(&SyncState::new(VAULT, DEVICE))
        .expect("saved state");
    let before = saved_state(&store);
    let effects = FakeEffects::new(PathBuf::new());

    for name in [
        "",
        "../outside.sesame",
        "folder/inside.sesame",
        "folder\\inside.sesame",
        "drive:inside.sesame",
        "..hidden.sesame",
        "missing.txt",
    ] {
        assert_eq!(
            restore_conflict_backup_in_state(
                &vault.state,
                &ReleasePresence::default(),
                &store,
                &effects,
                name
            )
            .map(|_| ())
            .expect_err(name),
            "That recovery copy could not be found.",
            "{name}"
        );
    }
    assert_eq!(saved_state(&store), before);
    assert!(effects.calls().is_empty());
}

#[test]
fn a_verified_recovery_copy_is_written_back_and_invalidates_the_sync_digest() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    let mut synced = SyncState::new(VAULT, DEVICE);
    synced.payload_digest = "fictional-digest".into();
    store.save_state(&synced).expect("saved state");
    let name = write_backup(&vault, &store, 42);
    let epoch = vault.state.session_epoch();
    let effects = FakeEffects::new(PathBuf::new());

    let result = restore_conflict_backup_in_state(
        &vault.state,
        &granted_presence(&vault),
        &store,
        &effects,
        &name,
    )
    .expect("restored");

    assert_eq!(result.revision, 42);
    assert_eq!(result.vault_epoch, 0);
    assert_eq!(result.entry_count, 1);
    let session = vault.state.session.lock().expect("session lock");
    let payload = session
        .as_ref()
        .expect("unlocked")
        .open_payload()
        .expect("payload");
    assert_eq!(payload.vault_name, "Fictional vault from a recovery copy");
    assert!(
        payload.revision > 42,
        "the restored payload keeps its own revision bump"
    );
    drop(session);
    assert_eq!(vault.state.session_epoch(), epoch + 1);
    assert_eq!(saved_state(&store).payload_digest, "");
    assert_eq!(
        effects.calls(),
        vec![
            Effect::CancelBreachScan,
            Effect::EmitBreachScanFinished,
            Effect::CancelPendingApprovals
        ]
    );
    let listed = list_conflict_backups_in_state(&vault.state, &store).expect("listed");
    assert_eq!(listed.len(), 2, "the previous vault is kept as a copy");
}

fn recovery_copy_names(store: &SyncStore) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(store.backup_dir())
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn restoring_a_recovery_copy_checks_under_the_session_lock_and_a_lock_while_it_waits_writes_nothing(
) {
    for lock in [false, true] {
        let vault = TestVault::with_login("fictional-login", "https://northwind.example");
        let scratch = Scratch::new();
        let store = scratch.store();
        let mut synced = SyncState::new(VAULT, DEVICE);
        synced.payload_digest = "fictional-digest".into();
        store.save_state(&synced).expect("saved state");
        let name = write_backup(&vault, &store, 42);
        let effects = FakeEffects::new(PathBuf::new());
        let presence = granted_presence(&vault);
        let bytes = std::fs::read(vault.path()).expect("vault bytes");
        let copies = recovery_copy_names(&store);

        let result =
            super::erase_gate_tests::run_while_another_holds_the_session(&vault, lock, || {
                restore_conflict_backup_in_state(&vault.state, &presence, &store, &effects, &name)
                    .map(|_| ())
            });

        if lock {
            assert!(result.is_err());
            assert_ne!(result, Err(PRESENCE_REQUIRED.to_string()));
        } else {
            assert_eq!(result, Err(PRESENCE_REQUIRED.to_string()));
        }
        assert_eq!(std::fs::read(vault.path()).expect("vault bytes"), bytes);
        assert_eq!(recovery_copy_names(&store), copies);
    }
}

#[test]
fn restoring_a_recovery_copy_needs_a_current_master_password_check() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    let mut synced = SyncState::new(VAULT, DEVICE);
    synced.payload_digest = "fictional-digest".into();
    store.save_state(&synced).expect("saved state");
    let name = write_backup(&vault, &store, 42);
    let effects = FakeEffects::new(PathBuf::new());
    let strict = ReleasePresence::default();
    strict.set_strict_secret_presence(true);
    let stale = ReleasePresence::default();
    grant(&vault, &stale);
    vault.state.lock_for_lifecycle().expect("locked");
    vault.reopen();
    let expired = ReleasePresence::default();
    expired.grant_until(
        vault.state.session_epoch(),
        std::time::Instant::now() - std::time::Duration::from_secs(1),
    );

    for presence in [ReleasePresence::default(), strict, stale, expired] {
        let bytes = std::fs::read(vault.path()).expect("vault bytes");
        let copies = recovery_copy_names(&store);
        let epoch = vault.state.session_epoch();
        assert_eq!(
            restore_conflict_backup_in_state(&vault.state, &presence, &store, &effects, &name)
                .map(|_| ())
                .err(),
            Some(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(std::fs::read(vault.path()).expect("vault bytes"), bytes);
        assert_eq!(recovery_copy_names(&store), copies);
        assert_eq!(saved_state(&store).payload_digest, "fictional-digest");
        assert_eq!(vault.state.session_epoch(), epoch);
    }
    assert!(effects.calls().is_empty());

    let presence = granted_presence(&vault);
    restore_conflict_backup_in_state(&vault.state, &presence, &store, &effects, &name)
        .expect("restored once");
    assert_eq!(
        restore_conflict_backup_in_state(&vault.state, &presence, &store, &effects, &name)
            .map(|_| ())
            .err(),
        Some(PRESENCE_REQUIRED.to_string()),
        "the restore advanced the epoch, so the next one asks again"
    );
}

#[test]
fn a_damaged_recovery_copy_leaves_the_vault_and_the_sync_state_untouched() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    let mut synced = SyncState::new(VAULT, DEVICE);
    synced.payload_digest = "fictional-digest".into();
    store.save_state(&synced).expect("saved state");
    let directory = store.backup_dir();
    std::fs::create_dir_all(&directory).expect("backup directory");
    std::fs::write(
        directory.join("1700000000-this-device-7-damaged.sesame"),
        b"damaged",
    )
    .expect("damaged copy");
    let before = saved_state(&store);
    let session = vault.state.session.lock().expect("session lock");
    let before_payload = session
        .as_ref()
        .expect("unlocked")
        .open_payload()
        .expect("payload")
        .clone();
    drop(session);
    let effects = FakeEffects::new(PathBuf::new());

    assert!(restore_conflict_backup_in_state(
        &vault.state,
        &granted_presence(&vault),
        &store,
        &effects,
        "1700000000-this-device-7-damaged.sesame"
    )
    .is_err());
    assert_eq!(saved_state(&store), before);
    let session = vault.state.session.lock().expect("session lock");
    let payload = session
        .as_ref()
        .expect("unlocked")
        .open_payload()
        .expect("payload");
    assert_eq!(payload.vault_name, before_payload.vault_name);
    assert_eq!(payload.revision, before_payload.revision);
    assert!(effects.calls().is_empty());
}

#[test]
fn the_listing_skips_copies_this_key_cannot_open() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    let name = write_backup(&vault, &store, 9);
    std::fs::write(
        store
            .backup_dir()
            .join("1700000001-this-device-8-foreign.sesame"),
        b"foreign",
    )
    .expect("foreign copy");

    let listed = list_conflict_backups_in_state(&vault.state, &store).expect("listed");

    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, name);
    assert_eq!(listed[0].side, "this-device");
    assert_eq!(listed[0].revision, 9);
    assert_eq!(listed[0].entry_count, 1);
    assert_eq!(listed[0].created_at, "1700000000");
}

#[test]
fn a_shown_pairing_code_is_given_out_once_and_a_cancel_clears_it() {
    let _pairing = pairing_state_guard();
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let show = || pairing_code_in_state(&vault.state, PASSWORD);
    let first = show().expect("a code");
    assert_eq!(first.expires_in_seconds, 600);
    let second = show().expect("a replacement");
    assert_eq!(*take_shown_code().expect("shown").code, second.code);
    assert!(take_shown_code().is_err());

    show().expect("a code before cancel");
    cancel_pairing().expect("cancelled");
    let gone = take_shown_code().err().expect("a cancelled code is gone");
    let refused = cancelled();
    reset_cancellation();

    assert_eq!(gone, "Show a pairing code on this device first.");
    assert_eq!(refused, Err("Pairing was cancelled.".to_string()));
    let fourth = show().expect("a new code after cancel");
    assert!(cancelled().is_ok());
    assert_eq!(*take_shown_code().expect("shown").code, fourth.code);
}

#[test]
fn an_eventually_expired_service_connection_is_reported_as_expired_or_revoked() {
    let mut connection = ServiceConnectionFile {
        format_version: SERVICE_CONNECTION_FORMAT_VERSION,
        api_base_url: "https://api.example.test".into(),
        protected_token: "x".into(),
        device_id: "d".into(),
        device_name: "n".into(),
        expires_at: Some(1_000),
        custom_server: None,
    };
    assert_eq!(connection_ended_state(&connection, 1_000), "expired");
    assert_eq!(connection_ended_state(&connection, 2_000), "expired");
    assert_eq!(connection_ended_state(&connection, 999), "revoked");
    connection.expires_at = None;
    assert_eq!(
        connection_ended_state(&connection, 5_000_000_000),
        "revoked"
    );
}

#[test]
fn a_second_service_connection_is_refused_before_pairing_starts() {
    assert_eq!(
        crate::application::sync::require_no_service_connection(true)
            .expect_err("a connected desktop cannot pair again"),
        "This desktop is already connected. Disconnect it before pairing with another server."
    );
    assert!(crate::application::sync::require_no_service_connection(false).is_ok());
}

#[test]
fn a_device_label_is_trimmed_and_bounded() {
    assert_eq!(
        clean_label("  Fictional laptop  ").expect("trimmed"),
        "Fictional laptop"
    );
    assert_eq!(
        clean_label("   ").expect_err("an empty label is refused"),
        "Give this device a name of 1 to 64 characters."
    );
    let longest = "x".repeat(crate::sync::engine::MAX_LABEL_CHARS);
    assert!(clean_label(&longest).is_ok());
    assert!(clean_label(&format!("{longest}x")).is_err());

    assert_eq!(
        clean_join_label("  Fictional phone  ").expect("trimmed"),
        "Fictional phone"
    );
    assert_eq!(
        clean_join_label("").expect_err("an empty label is refused"),
        "Give this device a short name."
    );
    assert!(clean_join_label(&"x".repeat(crate::sync::pairing::MAX_FIELD_BYTES + 1)).is_err());
}

#[test]
fn a_locked_vault_cannot_join_and_never_checks_the_password() {
    let vault = locked_vault();
    assert_eq!(
        verify_master_password_now_in_state(&vault.state, PASSWORD)
            .expect_err("a locked vault cannot join"),
        "Unlock Sesame before joining a synced vault."
    );
}

#[test]
fn the_coordinator_view_reports_the_halt_without_the_service() {
    use crate::sync::coordinator::{Halt, Phase, Status};

    let status = Status {
        phase: Phase::Halted(Halt::Conflict { server_revision: 7 }),
        pending: true,
        last_success_revision: None,
        consecutive_failures: 3,
        downloads_applied: 2,
        trouble: None,
    };
    let view = coordinator_view(&status);

    assert_eq!(view.phase, "halted");
    assert_eq!(view.halt, "conflict");
    assert_eq!(view.conflict_revision, 7);
    assert!(view.pending);
    assert_eq!(view.last_success_revision, 0);
    assert_eq!(view.consecutive_failures, 3);
    assert_eq!(view.downloads_applied, 2);
    assert_eq!(view.retry_after_seconds, 0);
}

#[test]
fn history_the_service_no_longer_keeps_is_its_own_halt_in_the_coordinator_view() {
    use crate::sync::coordinator::{Halt, Phase, Status};

    let view = coordinator_view(&Status {
        phase: Phase::Halted(Halt::HistoryNotKept),
        pending: false,
        last_success_revision: Some(4),
        consecutive_failures: 0,
        downloads_applied: 0,
        trouble: None,
    });

    assert_eq!(view.phase, "halted");
    assert_eq!(view.halt, "history_not_kept");
}

#[test]
fn the_coordinator_view_carries_the_wait_and_the_sizes_the_panel_shows() {
    use crate::sync::coordinator::{Halt, Phase, Status};

    let waiting = coordinator_view(&Status {
        phase: Phase::Waiting {
            retry_after_secs: 5,
        },
        ..Status::default()
    });
    assert_eq!(waiting.phase, "busy");
    assert_eq!(waiting.halt, "");
    assert_eq!(waiting.retry_after_seconds, 5);

    let too_large = coordinator_view(&Status {
        phase: Phase::Halted(Halt::TooLarge {
            vault_bytes: 12_000_000,
            limit_bytes: 10_485_760,
        }),
        ..Status::default()
    });
    assert_eq!(too_large.phase, "halted");
    assert_eq!(too_large.halt, "too_large");
    assert_eq!(too_large.vault_bytes, 12_000_000);
    assert_eq!(too_large.limit_bytes, 10_485_760);
    assert_eq!(too_large.retry_after_seconds, 0);

    let link = coordinator_view(&Status {
        phase: Phase::Halted(Halt::LinkEnded),
        ..Status::default()
    });
    assert_eq!(link.halt, "link_ended");
    assert_eq!(link.vault_bytes, 0);
}

#[test]
fn a_reset_service_vault_is_reported_without_touching_the_local_vault() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    let local = SyncState::new(VAULT, DEVICE);
    store.save_state(&local).expect("saved state");
    let server = TestServer::start(|request| {
        assert_eq!(request.path, "/v1/sync/state");
        Reply::json(404, &json!({"error":{"code":"sync_vault_not_found"}}))
    });
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");

    let view = block_on(sync_status_in_state(
        &vault.state,
        &store,
        Some(local.clone()),
        true,
        &client,
    ))
    .expect("status");

    assert_eq!(view.state, "no_vault");
    assert!(view.enrolled);
    assert_eq!(
        view.alarm.as_deref(),
        Some(
            "The service no longer has this vault. It was reset and your local vault is untouched."
        )
    );
    assert_eq!(saved_state(&store), local);
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn a_pending_join_is_reported_as_joining_before_history_is_read() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    let mut local = SyncState::new(VAULT, DEVICE);
    local.pending_join = Some(ApproverIdentity {
        device_id: "fictionalApprover0001".into(),
        signing_key: "fictional-signing-key".into(),
        vault_id: VAULT.into(),
        head_digest: "fictional-head-digest".into(),
    });
    store.save_state(&local).expect("saved state");
    let server = TestServer::start(|request| {
        assert_eq!(request.path, "/v1/sync/state");
        Reply::json(200, &state_json(4, 0, "approved", 4))
    });
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");

    let view = block_on(sync_status_in_state(
        &vault.state,
        &store,
        Some(local),
        true,
        &client,
    ))
    .expect("status");

    assert_eq!(view.state, "joining");
    assert!(!view.enrolled);
    assert_eq!(view.vault_epoch, 4);
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn turning_sync_on_while_a_payment_is_due_names_the_payment_and_not_downloads() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    let server = TestServer::start(|request| match request.path.as_str() {
        "/v1/sync/state" => Reply::json(404, &json!({"error":{"code":"sync_vault_not_found"}})),
        "/v1/sync/vault" => Reply::json(402, &json!({"error":{"code":"sync_payment_due"}})),
        other => panic!("unexpected route {other}"),
    });
    let client = SyncClient::hosted_for_tests(&server.base(), "fictional-token", "unused");
    let error = block_on(create_vault_in_state(
        &vault.state,
        &store,
        &client,
        "Fictional laptop",
    ))
    .map(|_| ())
    .expect_err("a payment due stops the create");
    assert_eq!(error, sesame_sync::wire::PAYMENT_DUE_CREATE);
    assert!(!error.contains("download"));
    assert!(error.contains("Sync plan page"));
    assert!(store.load_state().expect("state").is_none());
}
