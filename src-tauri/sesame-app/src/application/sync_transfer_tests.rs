use std::path::PathBuf;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};

use crate::application::sync::prepare_recovery;
use crate::application::sync::{local_payload_bytes, present, SyncStore};
use crate::application::sync_adopt::{adopt_with, digest_after_commit, finish_adoption_in_state};
use crate::application::sync_transfer::{
    apply_remote_payload, classify_transfer_failure, confirm_unchanged, download_vault_in_state,
    every_member_has_the_newer_key, leave_vault_in_state, reconcile_key_change,
    reconcile_pending_upload_in_state, refused_before_commit, resolve_conflict_in_state,
    survivor_packages, take_new_key_in_state, upload_vault_in_state, KeyChange,
};
use crate::application::tests::{Effect, FakeEffects};
use crate::network::test_server::{Recorded, Reply, TestServer};
use crate::sync::client::{SyncClient, SyncError};
use crate::sync::devicelist::{DeviceList, DeviceListEntry};
use crate::sync::engine::{
    add_entry, build_header, create_entry, key_entry, plan_header, remove_entry, rotate_entry,
    seal_label, NewDevice,
};
use crate::sync::header::Header;
use crate::sync::identity::{DeviceIdentity, IdentityFiles};
use crate::sync::key_change::fictional_recovery;
use crate::sync::rekey_journal::{self, Journal, JournalFiles};
use crate::sync::request::{KeyPackageV3, Receipt};
use crate::sync::state::{payload_digest, PendingUpload, StateNames, SyncState};
use crate::test_support::{block_on, TestVault};
use crate::vault::crypto::decrypt_bytes;
use crate::vault::{random_id, UnlockedVault, RECOVERY_WRAP_AAD};
use sesame_core::api::create_vault;

const PASSWORD: &str = "fictional master password";
const VAULT: &str = "vaultAAAAAAAAAAAA01";
const DEVICE: &str = "fictionalDevice00001";
const ACCEPTED_AT: &str = "2026-01-01T00:00:00Z";
const ACCEPTED_UNIX: u64 = 1_767_225_600;
const WRONG_PASSWORD: &str = "fictional wrong password";

struct Scratch {
    path: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("sesame-transfer-{}", random_id()));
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

fn vault_id_of_test_vault(vault: &TestVault) -> String {
    let session = vault.state.session.lock().expect("session lock");
    session
        .as_ref()
        .expect("unlocked")
        .open_payload()
        .expect("payload")
        .vault_id
        .clone()
        .expect("vault id")
}

fn state_json(
    vault_id: &str,
    epoch: u64,
    revision: u64,
    device_state: &str,
    activated: u64,
) -> Value {
    json!({
        "vaultId": vault_id,
        "vaultEpoch": epoch,
        "currentRevision": revision,
        "deviceState": device_state,
        "activatedEpoch": activated,
    })
}

fn labels(vault_id: &str, devices: &[&DeviceIdentity]) -> Vec<DeviceListEntry> {
    labels_sealed_with(&[9u8; 32], vault_id, devices)
}

fn labels_sealed_with(
    label_key: &[u8; 32],
    vault_id: &str,
    devices: &[&DeviceIdentity],
) -> Vec<DeviceListEntry> {
    let mut entries = vec![create_entry(
        devices[0],
        vault_id,
        &seal_label(
            label_key,
            vault_id,
            &devices[0].device_id,
            "Fictional laptop",
        )
        .expect("label"),
    )];
    let mut list = DeviceList::verify(&entries).expect("list");
    for device in &devices[1..] {
        let entry = add_entry(
            devices[0],
            &list,
            &NewDevice {
                device_id: &device.device_id,
                signing_key: &URL_SAFE_NO_PAD.encode(device.signing_public_key()),
                package_key: &URL_SAFE_NO_PAD.encode(device.package_public_key()),
            },
            &seal_label(label_key, vault_id, &device.device_id, "Fictional desktop")
                .expect("label"),
            0,
        )
        .expect("add");
        list.extend(&entry).expect("extend");
        entries.push(entry);
    }
    entries
}

struct ServedRemote {
    header: Header,
    header_json: Value,
    ciphertext: String,
    instance_key: String,
}

fn served_remote(
    identity: &DeviceIdentity,
    list: &DeviceList,
    encryption_key: &[u8; 32],
) -> ServedRemote {
    let plan = plan_header(&identity.device_id, list, None).expect("plan");
    let aad = plan.aad();
    let plaintext = b"fictional payload from another device";
    let blob =
        crate::vault::crypto::encrypt_bytes(encryption_key, plaintext, &aad).expect("encrypted");
    let nonce = URL_SAFE_NO_PAD.decode(&blob.nonce).expect("nonce");
    let ciphertext = URL_SAFE_NO_PAD
        .decode(&blob.ciphertext)
        .expect("ciphertext");
    let header = build_header(identity, &plan, &nonce, &ciphertext);
    let signing = SigningKey::from_bytes(&[7u8; 32]);
    let receipt = Receipt {
        vault_id: &header.vault_id,
        revision: header.revision,
        header_digest: &header.digest(),
        vault_epoch: header.vault_epoch,
        accepted_at: ACCEPTED_UNIX,
    };
    let signature = signing.sign(&receipt.signing_payload());
    let mut header_json = serde_json::to_value(&header).expect("header json");
    header_json["digest"] = json!(header.digest());
    header_json["receipt"] = json!(URL_SAFE_NO_PAD.encode(signature.to_bytes()));
    header_json["acceptedAt"] = json!(ACCEPTED_AT);
    ServedRemote {
        header,
        header_json,
        ciphertext: blob.ciphertext,
        instance_key: URL_SAFE_NO_PAD.encode(signing.verifying_key().as_bytes()),
    }
}

fn no_identity() -> PathBuf {
    std::env::temp_dir().join(format!("sesame-no-sync-identity-{}.sesame", random_id()))
}

fn checkpoint_not_found() -> Reply {
    Reply::json(404, &json!({"error":{"code":"sync_not_found"}}))
}

#[test]
fn an_upload_on_a_locked_vault_sends_nothing_and_keeps_the_sync_state() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    *vault.state.session.lock().expect("session lock") = None;
    let scratch = Scratch::new();
    let store = scratch.store();
    let identity = DeviceIdentity::generate().expect("identity");
    identity
        .save(&store.identity_path())
        .expect("saved identity");
    let entries = labels(VAULT, &[&identity]);
    let mut state = SyncState::new(VAULT, &identity.device_id);
    state.entries = entries;
    state.activated_epoch = 1;
    store.save_state(&state).expect("saved state");
    let server = TestServer::start(|request: &Recorded| match request.path.as_str() {
        "/v1/sync/checkpoints" => checkpoint_not_found(),
        "/v1/sync/state" => Reply::json(200, &state_json(VAULT, 1, 0, "approved", 1)),
        path if path.starts_with("/v1/sync/device-list") => {
            Reply::json(200, &json!({"entries": []}))
        }
        other => panic!("unexpected route {other}"),
    });
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");

    assert_eq!(
        block_on(upload_vault_in_state(&vault.state, &store, &client))
            .expect_err("a locked vault cannot upload"),
        crate::sync::failure::SyncFailure::locked()
    );
    assert_eq!(store.load_state().expect("state"), Some(state));
    assert!(server.requests().is_empty(), "a locked vault sends nothing");
}

fn size_refusal(message: &str) -> (u64, u64) {
    let sizes: Vec<u64> = message
        .strip_prefix(crate::application::sync::TOO_LARGE_PREFIX)
        .expect("a size refusal")
        .splitn(3, ':')
        .take(2)
        .map(|value| value.parse().expect("a size"))
        .collect();
    (sizes[0], sizes[1])
}

fn upload_against(
    vault: &TestVault,
    snapshot: Reply,
) -> (
    Result<(), crate::sync::failure::SyncFailure>,
    TestServer,
    SyncState,
    SyncStore,
    Scratch,
) {
    let vault_id = vault_id_of_test_vault(vault);
    let scratch = Scratch::new();
    let store = scratch.store();
    let identity = DeviceIdentity::generate().expect("identity");
    identity
        .save(&store.identity_path())
        .expect("saved identity");
    let mut state = SyncState::new(&vault_id, &identity.device_id);
    state.entries = labels(&vault_id, &[&identity]);
    state.activated_epoch = 1;
    store.save_state(&state).expect("saved state");
    crate::test_support::seal_sync_keys(vault, &store);
    let server = TestServer::start(move |request: &Recorded| match request.path.as_str() {
        "/v1/sync/checkpoints" => checkpoint_not_found(),
        "/v1/sync/state" => Reply::json(200, &state_json(&vault_id, 1, 0, "approved", 1)),
        path if path.starts_with("/v1/sync/device-list") => {
            Reply::json(200, &json!({"entries": []}))
        }
        "/v1/sync/snapshots" => snapshot.clone(),
        other => panic!("unexpected route {other}"),
    });
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");
    let result = block_on(upload_vault_in_state(&vault.state, &store, &client)).map(|_| ());
    (result, server, state, store, scratch)
}

#[test]
fn a_vault_over_the_sync_limit_uploads_nothing_and_names_its_size() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    vault.seed(|payload| payload.entries[0].notes = Some("n".repeat(11 * 1024 * 1024)));
    let (result, server, state, store, _scratch) =
        upload_against(&vault, Reply::json(500, &json!({})));

    let refusal = result.expect_err("an oversized vault cannot upload");
    let (vault_bytes, limit_bytes) = size_refusal(&String::from(refusal.clone()));
    assert!(vault_bytes > limit_bytes);
    assert_eq!(limit_bytes, crate::sync::canonical::MAX_CIPHERTEXT_BYTES);
    assert!(!server
        .paths()
        .iter()
        .any(|path| path == "/v1/sync/snapshots"));
    assert_eq!(store.load_state().expect("state"), Some(state));
    assert_eq!(
        classify_transfer_failure(&refusal),
        crate::sync::coordinator::Outcome::Halt(crate::sync::coordinator::Halt::TooLarge {
            vault_bytes,
            limit_bytes
        })
    );
}

#[test]
fn a_size_the_service_refuses_halts_with_this_vault_size() {
    for (code, expected_limit) in [
        (
            "sync_too_large",
            crate::sync::canonical::MAX_CIPHERTEXT_BYTES,
        ),
        ("sync_storage_limit_reached", 0),
    ] {
        let vault = TestVault::with_login("fictional-login", "https://northwind.example");
        let (result, _server, _state, _store, _scratch) =
            upload_against(&vault, Reply::json(413, &json!({"error":{"code":code}})));

        let refusal = result.expect_err("the service refused the size");
        let (vault_bytes, limit_bytes) = size_refusal(&String::from(refusal.clone()));
        assert!(vault_bytes > 0, "{code}");
        assert!(
            vault_bytes < crate::sync::canonical::MAX_CIPHERTEXT_BYTES,
            "{code}"
        );
        assert_eq!(limit_bytes, expected_limit, "{code}");
    }
}

#[test]
fn an_upload_whose_answer_never_came_is_not_called_unreachable_and_keeps_the_pending_record() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let (result, server, _state, store, _scratch) = upload_against(&vault, Reply::disconnect());

    let refusal = result.expect_err("no answer came back");
    assert_eq!(
        refusal,
        crate::sync::failure::SyncFailure::Service(SyncError::NoAnswer)
    );
    let text = String::from(refusal);
    assert!(text.starts_with("sync_no_answer:"), "{text}");
    assert!(text.contains("may have taken"), "{text}");
    assert!(!text.contains("could not reach"), "{text}");
    assert_eq!(
        server
            .paths()
            .iter()
            .filter(|path| path.as_str() == "/v1/sync/snapshots")
            .count(),
        1
    );
    assert!(store
        .load_state()
        .expect("state")
        .expect("saved")
        .pending_upload
        .is_some());
}

#[test]
fn a_service_that_cannot_be_reached_before_the_upload_is_still_unreachable() {
    let closed = crate::network::test_server::closed_port_base();
    let client = SyncClient::for_tests(&closed, "fictional-token", "unused");
    assert_eq!(
        block_on(client.state()).map(|_| ()),
        Err(SyncError::Unreachable)
    );
    let silent = TestServer::start(|_| Reply::disconnect());
    let reader = SyncClient::for_tests(&silent.base(), "fictional-token", "unused");
    assert_eq!(
        block_on(reader.state()).map(|_| ()),
        Err(SyncError::Unreachable)
    );
}

#[test]
fn a_busy_service_during_an_upload_is_reported_as_busy_and_keeps_the_pending_record() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let (result, server, _state, store, _scratch) = upload_against(
        &vault,
        Reply::json(503, &json!({"error":{"code":"sync_unavailable"}}))
            .with_header("Retry-After", "9"),
    );

    let refusal = result.expect_err("a busy service did not take the upload");
    assert_eq!(
        classify_transfer_failure(&refusal),
        crate::sync::coordinator::Outcome::Busy {
            retry_after_secs: 9
        }
    );
    assert_eq!(
        server
            .paths()
            .iter()
            .filter(|path| path.as_str() == "/v1/sync/snapshots")
            .count(),
        1,
        "a busy answer is not retried inside the same run"
    );
    assert!(store
        .load_state()
        .expect("state")
        .expect("saved")
        .pending_upload
        .is_some());
}

#[test]
fn a_lost_upload_answer_is_settled_from_the_service_head_instead_of_a_conflict() {
    let scratch = Scratch::new();
    let store = scratch.store();
    let identity = DeviceIdentity::generate().expect("identity");
    identity
        .save(&store.identity_path())
        .expect("saved identity");
    let entries = labels(VAULT, &[&identity]);
    let list = DeviceList::verify(&entries).expect("list");
    let remote = served_remote(&identity, &list, &[42u8; 32]);
    let mut state = SyncState::new(VAULT, &identity.device_id);
    state.entries = entries;
    state.activated_epoch = 1;
    state.pending_upload = Some(PendingUpload {
        header: remote.header.clone(),
        payload_digest: "fictional-digest".into(),
    });
    store.save_state(&state).expect("saved state");
    let server = TestServer::start({
        let header_json = remote.header_json.clone();
        move |request: &Recorded| match request.path.as_str() {
            "/v1/sync/checkpoints" => checkpoint_not_found(),
            "/v1/sync/state" => Reply::json(200, &state_json(VAULT, 1, 1, "approved", 1)),
            path if path.starts_with("/v1/sync/device-list") => {
                Reply::json(200, &json!({"entries": []}))
            }
            path if path.starts_with("/v1/sync/headers") => {
                Reply::json(200, &json!({"headers": [header_json.clone()]}))
            }
            other => panic!("unexpected route {other}"),
        }
    });
    let client = SyncClient::for_tests(&server.base(), "fictional-token", &remote.instance_key);

    let next = block_on(reconcile_pending_upload_in_state(
        &store,
        &client,
        state.clone(),
    ))
    .expect("the lost answer is settled");

    assert!(next.pending_upload.is_none());
    assert_eq!(next.head, Some(remote.header));
    assert_eq!(next.payload_digest, "fictional-digest");
    assert!(next.receipt.is_some());
    assert_eq!(store.load_state().expect("state"), Some(next));
}

#[test]
fn a_download_whose_payload_does_not_decrypt_leaves_the_vault_file_unchanged() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let vault_id = vault_id_of_test_vault(&vault);
    let scratch = Scratch::new();
    let store = scratch.store();
    let identity = DeviceIdentity::generate().expect("identity");
    identity
        .save(&store.identity_path())
        .expect("saved identity");
    let entries = labels(&vault_id, &[&identity]);
    let list = DeviceList::verify(&entries).expect("list");
    let remote = served_remote(&identity, &list, &[42u8; 32]);
    let mut state = SyncState::new(&vault_id, &identity.device_id);
    state.entries = entries;
    state.activated_epoch = 1;
    let (digest_source, _) = {
        let session = vault.state.session.lock().expect("session lock");
        local_payload_bytes(session.as_ref().expect("unlocked")).expect("payload")
    };
    state.payload_digest = payload_digest(&digest_source);
    store.save_state(&state).expect("saved state");
    crate::test_support::seal_sync_keys(&vault, &store);
    let before = std::fs::read(vault.path()).expect("vault bytes");
    let server = TestServer::start({
        let header_json = remote.header_json.clone();
        let ciphertext = remote.ciphertext.clone();
        move |request: &Recorded| match request.path.as_str() {
            "/v1/sync/checkpoints" => checkpoint_not_found(),
            "/v1/sync/state" => Reply::json(200, &state_json(&vault_id, 1, 1, "approved", 1)),
            path if path.starts_with("/v1/sync/device-list") => {
                Reply::json(200, &json!({"entries": []}))
            }
            path if path.starts_with("/v1/sync/headers") => {
                Reply::json(200, &json!({"headers": [header_json.clone()]}))
            }
            "/v1/sync/snapshot" => Reply::json(
                200,
                &json!({
                    "header": header_json.clone(),
                    "acceptedAt": ACCEPTED_AT,
                    "ciphertext": ciphertext.clone(),
                }),
            ),
            other => panic!("unexpected route {other}"),
        }
    });
    let client = SyncClient::for_tests(&server.base(), "fictional-token", &remote.instance_key);
    let effects = FakeEffects::new(PathBuf::new());

    assert_eq!(
        block_on(download_vault_in_state(
            &vault.state,
            &store,
            &client,
            &effects,
        ))
        .expect_err("the payload must not decrypt"),
        crate::sync::failure::SyncFailure::Local(
            "The vault data could not be authenticated. Restore a known-good encrypted backup."
                .into()
        )
    );
    assert_eq!(
        std::fs::read(vault.path()).expect("vault bytes"),
        before,
        "a failed decryption must not touch the vault file"
    );
    assert_eq!(store.load_state().expect("state"), Some(state));
    assert!(effects.calls().is_empty());
    assert!(
        !store.backup_dir().exists(),
        "a snapshot that does not decrypt writes no recovery copy"
    );
}

struct StatusFixture {
    vault: TestVault,
    _scratch: Scratch,
    store: SyncStore,
    identity: DeviceIdentity,
    other: DeviceIdentity,
    state: SyncState,
    vault_id: String,
}

fn status_fixture() -> StatusFixture {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let vault_id = vault_id_of_test_vault(&vault);
    let scratch = Scratch::new();
    let store = scratch.store();
    let identity = DeviceIdentity::generate().expect("identity");
    let other = DeviceIdentity::generate().expect("other identity");
    identity
        .save(&store.identity_path())
        .expect("saved identity");
    let mut state = SyncState::new(&vault_id, &identity.device_id);
    state.entries = labels(&vault_id, &[&identity, &other]);
    state.activated_epoch = 1;
    store.save_state(&state).expect("saved state");
    crate::test_support::seal_sync_keys(&vault, &store);
    StatusFixture {
        vault,
        _scratch: scratch,
        store,
        identity,
        other,
        state,
        vault_id,
    }
}

fn status_against(
    fixture: &StatusFixture,
    route: impl Fn(&str) -> Option<Reply> + Send + Sync + 'static,
) -> crate::application::sync::SyncStatusView {
    try_status_against(fixture, route).expect("status")
}

fn try_status_against(
    fixture: &StatusFixture,
    route: impl Fn(&str) -> Option<Reply> + Send + Sync + 'static,
) -> Result<crate::application::sync::SyncStatusView, String> {
    let vault_id = fixture.vault_id.clone();
    let server = TestServer::start(move |request: &Recorded| {
        if let Some(reply) = route(request.path.as_str()) {
            return reply;
        }
        match request.path.as_str() {
            "/v1/sync/checkpoints" => checkpoint_not_found(),
            "/v1/sync/state" => Reply::json(200, &state_json(&vault_id, 1, 0, "approved", 1)),
            path if path.starts_with("/v1/sync/device-list") => {
                Reply::json(200, &json!({"entries": []}))
            }
            other => panic!("unexpected route {other}"),
        }
    });
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");
    block_on(crate::application::sync::sync_status_in_state(
        &fixture.vault.state,
        &fixture.store,
        Some(fixture.state.clone()),
        true,
        &client,
    ))
}

#[test]
fn a_server_error_while_refreshing_is_its_own_message_and_never_the_fork_alarm() {
    let fixture = status_fixture();

    let message = try_status_against(&fixture, |path| {
        path.starts_with("/v1/sync/device-list").then(|| {
            Reply::json(
                503,
                &json!({"error":{"code":"sync_unavailable","message":"busy"}}),
            )
        })
    })
    .expect_err("a refresh that fails is reported as its own error");

    assert!(
        message.starts_with(crate::sync::failure::BUSY_PREFIX),
        "{message}"
    );
    assert!(!message.starts_with("sync_fork:"), "{message}");
}

#[test]
fn a_device_list_that_breaks_the_chain_still_raises_the_fork_alarm() {
    let fixture = status_fixture();
    let stranger = DeviceIdentity::generate().expect("stranger");
    let list = DeviceList::verify(&fixture.state.entries).expect("list");
    let newcomer = DeviceIdentity::generate().expect("newcomer");
    let forged = add_entry(
        &stranger,
        &list,
        &NewDevice {
            device_id: &newcomer.device_id,
            signing_key: &URL_SAFE_NO_PAD.encode(newcomer.signing_public_key()),
            package_key: &URL_SAFE_NO_PAD.encode(newcomer.package_public_key()),
        },
        &seal_label(
            &[9u8; 32],
            &fixture.vault_id,
            &newcomer.device_id,
            "Fictional phone",
        )
        .expect("label"),
        0,
    )
    .expect("entry");
    let served = serde_json::to_value(&forged).expect("entry json");

    let view = status_against(&fixture, move |path| {
        path.starts_with("/v1/sync/device-list")
            .then(|| Reply::json(200, &json!({"entries": [served.clone()]})))
    });

    let alarm = view.alarm.expect("the fork alarm");
    assert!(alarm.contains("disagree about the device list"), "{alarm}");
    assert_eq!(view.refresh_error, None);
}

#[test]
fn peer_history_stops_at_the_verified_head_so_a_later_honest_version_is_not_a_fork() {
    let at = |revision: u64| Header {
        version: 3,
        vault_id: "fictional-vault".into(),
        device_id: "fictional-device".into(),
        revision,
        vault_epoch: 1,
        device_list_index: 1,
        device_list_digest: String::new(),
        previous_digest: String::new(),
        ciphertext_digest: String::new(),
        ciphertext_length: 0,
        nonce: String::new(),
        signature: String::new(),
    };

    let kept = crate::application::sync::headers_through_head([at(1), at(2), at(3)], Some(&at(2)));

    assert_eq!(kept, vec![at(1), at(2)]);
    assert!(crate::application::sync::headers_through_head([at(1)], None).is_empty());
}

#[test]
fn a_checkpoint_that_does_not_verify_is_reported_and_never_the_fork_alarm() {
    let fixture = status_fixture();
    let list = DeviceList::verify(&fixture.state.entries).expect("list");
    let mut checkpoint =
        fixture
            .other
            .sign_checkpoint(crate::sync::checkpoint::Checkpoint::observe(
                &list,
                None,
                &fixture.other.device_id,
                crate::application::sync::unix_now(),
            ));
    checkpoint.observed_at -= 1;
    let served = serde_json::to_value(&checkpoint).expect("checkpoint json");
    let _ = &fixture.identity;

    let view = status_against(&fixture, move |path| {
        (path == "/v1/sync/checkpoints")
            .then(|| Reply::json(200, &json!({"checkpoints": [served.clone()]})))
    });

    assert_eq!(view.alarm, None);
    assert_eq!(view.refresh_error, None);
    assert_eq!(view.invalid_checkpoints, 1);
    assert_eq!(view.confirmed_at, None);
}

#[test]
fn history_the_service_no_longer_keeps_has_its_own_message_and_halt() {
    use crate::sync::canonical::ProofError;
    use crate::sync::coordinator::{Halt, Outcome};

    let failure = crate::sync::failure::SyncFailure::from_proof(ProofError::history_not_kept(
        "fictional detail",
    ));
    assert_eq!(
        String::from(failure.clone()),
        crate::application::sync::HISTORY_NOT_KEPT
    );
    assert!(!matches!(
        failure,
        crate::sync::failure::SyncFailure::Fork(_)
    ));
    assert_eq!(
        classify_transfer_failure(&failure),
        Outcome::Halt(Halt::HistoryNotKept)
    );
    let fork =
        crate::sync::failure::SyncFailure::from_proof(ProofError::history("fictional detail"));
    assert_eq!(classify_transfer_failure(&fork), Outcome::Halt(Halt::Fork));
}

#[test]
fn a_resolution_whose_local_vault_changed_is_refused_and_writes_nothing() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    let state = SyncState::new(VAULT, DEVICE);
    store.save_state(&state).expect("saved state");
    let captured = {
        let session = vault.state.session.lock().expect("session lock");
        let unlocked = session.as_ref().expect("unlocked");
        let (bytes, _) = local_payload_bytes(unlocked).expect("payload");
        payload_digest(&bytes)
    };
    vault.seed(|payload| payload.vault_name = "Fictional vault edited after the capture".into());
    let before = std::fs::read(vault.path()).expect("vault bytes");
    let session = vault.state.session.lock().expect("session lock");
    let unlocked = session.as_ref().expect("unlocked");

    assert_eq!(
        confirm_unchanged(unlocked, &captured).expect_err("a changed vault is refused"),
        "This vault changed while you were deciding. Open Sesame Sync and resolve the difference again."
    );
    drop(session);

    assert_eq!(std::fs::read(vault.path()).expect("vault bytes"), before);
    assert_eq!(store.load_state().expect("state"), Some(state));
}

#[test]
fn a_take_new_key_resumes_from_an_interrupted_journal() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let vault_id = vault_id_of_test_vault(&vault);
    let scratch = Scratch::new();
    let store = scratch.store();
    let acting = DeviceIdentity::generate().expect("identity");
    let other = DeviceIdentity::generate().expect("identity");
    let entries = labels(&vault_id, &[&acting, &other]);
    let mut committed = DeviceList::verify(&entries[..1]).expect("list");
    committed.extend(&entries[1]).expect("extend");
    let rotation = rotate_entry(&acting, &committed).expect("rotation");
    let mut with_rotation = committed.clone();
    with_rotation.extend(&rotation).expect("extend");
    let mut committed_entries = entries.clone();
    committed_entries.push(rotation.clone());
    let journal_path = store.journal_path();
    let mut journal = Journal::new(
        &rotation,
        committed.head_digest(),
        &[4u8; 32],
        fictional_recovery(),
        1,
    );
    {
        let session = vault.state.session.lock().expect("session lock");
        store
            .save_journal_for(session.as_ref().expect("unlocked"), &journal)
            .expect("saved journal");
    }
    let mut local = SyncState::new(&vault_id, &acting.device_id);
    local.entries = entries;
    local.activated_epoch = 1;
    store.save_state(&local).expect("saved state");
    let refreshed = crate::application::sync::Refreshed {
        server: crate::sync::client::StateView {
            vault_id: vault_id.clone(),
            vault_epoch: rotation.epoch_after,
            current_revision: 0,
            device_state: "approved".into(),
            activated_epoch: 1,
        },
        update: crate::sync::engine::VerifiedUpdate {
            entries: committed_entries,
            list: with_rotation.clone(),
            head: None,
            receipt: None,
            signers_after_head: Vec::new(),
        },
        confirmed_at: None,
        peer_checks_skipped: false,
        invalid_checkpoints: 0,
    };
    let effects = FakeEffects::new(PathBuf::new());
    assert!(matches!(
        reconcile_key_change(&vault.state, &store, &with_rotation, 1),
        Ok(KeyChange::Adopt(_))
    ));
    let old_key = {
        let session = vault.state.session.lock().expect("session lock");
        session
            .as_ref()
            .expect("unlocked")
            .expose_vault_key(|key| Ok(*key))
            .expect("key")
    };

    let result = block_on(
        crate::application::sync_transfer::adopt_journal_key_in_state(
            &vault.state,
            &store,
            &effects,
            local.clone(),
            refreshed,
            &mut journal,
            PASSWORD,
        ),
    )
    .expect("the saved key is adopted");

    assert!(result.recovery_kit.is_empty());
    let new_key = {
        let session = vault.state.session.lock().expect("session lock");
        session
            .as_ref()
            .expect("unlocked")
            .expose_vault_key(|key| Ok(*key))
            .expect("key")
    };
    assert_ne!(new_key, old_key);
    assert_eq!(new_key, [4u8; 32]);
    assert!(!rekey_journal::is_pending(&journal_path));
    let saved = store.load_state().expect("state").expect("saved state");
    assert_eq!(saved.activated_epoch, rotation.epoch_after);
    assert_eq!(
        effects.calls(),
        vec![Effect::ClearPinThrottle, Effect::CancelPendingApprovals]
    );
}

#[test]
fn a_device_cannot_remove_itself() {
    let scratch = Scratch::new();
    let store = scratch.store();
    let identity = DeviceIdentity::generate().expect("identity");
    identity
        .save(&store.identity_path())
        .expect("saved identity");
    let server = TestServer::start(|_| panic!("a self removal must not reach the service"));
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    crate::test_support::seal_sync_keys(&vault, &store);
    let stored = store.this_identity(&vault.state).expect("identity");

    assert_eq!(
        crate::application::sync::refuse_self_removal(&stored.device_id, &identity.device_id)
            .expect_err("a device cannot remove itself"),
        "Turn Sesame Sync off on this device instead of removing it."
    );
    assert!(server.requests().is_empty());
}

#[test]
fn leaving_a_vault_that_the_service_refuses_keeps_the_local_sync_state() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let vault_id = vault_id_of_test_vault(&vault);
    let scratch = Scratch::new();
    let store = scratch.store();
    let acting = DeviceIdentity::generate().expect("identity");
    let other = DeviceIdentity::generate().expect("identity");
    acting.save(&store.identity_path()).expect("saved identity");
    let entries = labels(&vault_id, &[&acting, &other]);
    let mut state = SyncState::new(&vault_id, &acting.device_id);
    state.entries = entries;
    state.activated_epoch = 1;
    store.save_state(&state).expect("saved state");
    crate::test_support::seal_sync_keys(&vault, &store);
    let before = std::fs::read(vault.path()).expect("vault bytes");
    let server = TestServer::start(move |request: &Recorded| match request.path.as_str() {
        "/v1/sync/checkpoints" => checkpoint_not_found(),
        "/v1/sync/state" => Reply::json(200, &state_json(&vault_id, 1, 0, "approved", 1)),
        path if path.starts_with("/v1/sync/device-list") => {
            Reply::json(200, &json!({"entries": []}))
        }
        "/v1/sync/devices/remove" => Reply::json(500, &json!({"error":{"code":"sync_failed"}})),
        other => panic!("unexpected route {other}"),
    });
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");
    let effects = FakeEffects::new(PathBuf::new());

    assert_eq!(
        block_on(leave_vault_in_state(
            &vault.state,
            &store,
            &effects,
            &client,
            &acting.device_id,
            PASSWORD,
        ))
        .expect_err("the service refused the removal"),
        sesame_sync::wire::SERVER_ERROR
    );
    assert_eq!(store.load_state().expect("state"), Some(state));
    assert_eq!(std::fs::read(vault.path()).expect("vault bytes"), before);
    assert!(!rekey_journal::is_pending(&store.journal_path()));
}

#[test]
fn a_conflict_kind_that_is_not_a_side_writes_nothing() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    let state = SyncState::new(VAULT, DEVICE);
    store.save_state(&state).expect("saved state");
    let before = std::fs::read(vault.path()).expect("vault bytes");
    let effects = FakeEffects::new(PathBuf::new());
    let server =
        TestServer::start(|_| panic!("choosing an invalid side must not reach the service"));
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");

    assert_eq!(
        block_on(resolve_conflict_in_state(
            &vault.state,
            &crate::test_support::granted_presence(&vault),
            &store,
            &effects,
            &client,
            "both".into(),
        ))
        .err()
        .expect("an invalid choice is refused"),
        "Choose which vault to keep."
    );
    assert_eq!(std::fs::read(vault.path()).expect("vault bytes"), before);
    assert_eq!(store.load_state().expect("state"), Some(state));
    assert!(server.requests().is_empty());
}

#[test]
fn a_locked_vault_cannot_take_a_key() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let vault_id = vault_id_of_test_vault(&vault);
    *vault.state.session.lock().expect("session lock") = None;
    let scratch = Scratch::new();
    let store = scratch.store();
    let identity = DeviceIdentity::generate().expect("identity");
    identity
        .save(&store.identity_path())
        .expect("saved identity");
    let entries = labels(&vault_id, &[&identity]);
    let mut state = SyncState::new(&vault_id, &identity.device_id);
    state.entries = entries;
    state.activated_epoch = 1;
    store.save_state(&state).expect("saved state");
    let server = TestServer::start(move |request: &Recorded| match request.path.as_str() {
        "/v1/sync/checkpoints" => checkpoint_not_found(),
        "/v1/sync/state" => Reply::json(200, &state_json(&vault_id, 2, 0, "approved", 1)),
        path if path.starts_with("/v1/sync/device-list") => {
            Reply::json(200, &json!({"entries": []}))
        }
        other => panic!("unexpected route {other}"),
    });
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");
    let effects = FakeEffects::new(PathBuf::new());

    assert!(block_on(take_new_key_in_state(
        &vault.state,
        &store,
        &effects,
        &client,
        PASSWORD.into(),
    ))
    .is_err());
    assert_eq!(store.load_state().expect("state"), Some(state));
    assert!(effects.calls().is_empty());
}

#[test]
fn a_rekey_needs_a_correct_master_password_before_any_service_change() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let scratch = Scratch::new();
    let store = scratch.store();
    let acting = DeviceIdentity::generate().expect("identity");
    let other = DeviceIdentity::generate().expect("identity");
    acting.save(&store.identity_path()).expect("saved identity");
    let entries = labels(VAULT, &[&acting, &other]);
    let mut state = SyncState::new(VAULT, &acting.device_id);
    state.entries = entries;
    state.activated_epoch = 1;
    store.save_state(&state).expect("saved state");
    crate::test_support::seal_sync_keys(&vault, &store);
    let before = std::fs::read(vault.path()).expect("vault bytes");
    let server = TestServer::start(|request: &Recorded| match request.path.as_str() {
        "/v1/sync/checkpoints" => checkpoint_not_found(),
        "/v1/sync/state" => Reply::json(200, &state_json(VAULT, 1, 0, "approved", 1)),
        path if path.starts_with("/v1/sync/device-list") => {
            Reply::json(200, &json!({"entries": []}))
        }
        other => panic!("unexpected route {other}"),
    });
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");
    let effects = FakeEffects::new(PathBuf::new());
    let prepared = crate::sync::key_change::PreparedKeyChange::default();

    assert_eq!(
        block_on(crate::application::sync_transfer::rekey_without_in_state(
            &vault.state,
            &store,
            &effects,
            &client,
            crate::application::sync_transfer::RekeyRequest {
                prepared: &prepared,
                subject: Some(&other.device_id),
                master_password: WRONG_PASSWORD,
                adopt_locally: true,
                shown_kit: None,
            },
        ))
        .expect_err("a wrong password is refused"),
        "That master password is not correct."
    );
    assert_eq!(store.load_state().expect("state"), Some(state));
    assert_eq!(std::fs::read(vault.path()).expect("vault bytes"), before);
    assert!(!rekey_journal::is_pending(&store.journal_path()));
    assert!(effects.calls().is_empty());
    assert!(
        !server
            .paths()
            .iter()
            .any(|path| path == "/v1/sync/devices/remove"),
        "a refused password must not post a removal"
    );
}

#[test]
fn joining_a_synced_vault_keeps_a_copy_and_reports_every_effect_in_order() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let vault_id = vault_id_of_test_vault(&vault);
    let scratch = Scratch::new();
    let store = scratch.store();
    let effects = FakeEffects::new(PathBuf::new());
    let payload = {
        let session = vault.state.session.lock().expect("session lock");
        session
            .as_ref()
            .expect("unlocked")
            .open_payload()
            .expect("payload")
            .clone()
    };
    let epoch = vault.state.session_epoch();

    let kit = finish_adoption_in_state(
        &vault.state,
        &store,
        &effects,
        &[5u8; 32],
        payload,
        PASSWORD,
        &vault_id,
        None,
    )
    .expect("joined the synced vault");

    assert!(!kit.is_empty());
    assert_eq!(vault.state.session_epoch(), epoch + 1);
    let key = {
        let session = vault.state.session.lock().expect("session lock");
        session
            .as_ref()
            .expect("unlocked")
            .expose_vault_key(|key| Ok(*key))
            .expect("key")
    };
    assert_eq!(key, [5u8; 32]);
    assert_eq!(
        effects.calls(),
        vec![
            Effect::ReportKeyPageFallback,
            Effect::CancelBreachScan,
            Effect::EmitBreachScanFinished,
            Effect::ClearPinThrottle,
            Effect::CancelPendingApprovals,
        ]
    );
    let copies: Vec<PathBuf> = std::fs::read_dir(store.backup_dir())
        .expect("backup directory")
        .flatten()
        .map(|entry| entry.path())
        .collect();
    assert_eq!(copies.len(), 1);
    assert_eq!(
        copies[0].extension().and_then(|value| value.to_str()),
        Some("sesame")
    );
}

#[test]
fn joining_a_synced_vault_while_locked_writes_no_copy_and_touches_nothing() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let vault_id = vault_id_of_test_vault(&vault);
    *vault.state.session.lock().expect("session lock") = None;
    let scratch = Scratch::new();
    let store = scratch.store();
    let effects = FakeEffects::new(PathBuf::new());
    let payload = {
        let (opened, _) =
            sesame_core::api::create_vault(WRONG_PASSWORD, "Fictional other vault").expect("vault");
        opened.payload.clone()
    };
    let before = std::fs::read(vault.path()).expect("vault bytes");

    assert_eq!(
        finish_adoption_in_state(
            &vault.state,
            &store,
            &effects,
            &[5u8; 32],
            payload,
            PASSWORD,
            &vault_id,
            None,
        )
        .expect_err("a locked vault cannot join"),
        "Unlock Sesame before joining a synced vault."
    );
    assert_eq!(std::fs::read(vault.path()).expect("vault bytes"), before);
    assert!(!store.backup_dir().exists());
    assert!(effects.calls().is_empty());
}

#[cfg(test)]
mod survivor_tests {
    use super::*;

    const VAULT: &str = "vaultAAAAAAAAAAAA01";

    fn identity(hybrid: bool) -> DeviceIdentity {
        let generated = DeviceIdentity::generate().expect("identity");
        if hybrid {
            generated
        } else {
            generated.without_hybrid_key()
        }
    }

    fn mixed_vault(
        creator: &DeviceIdentity,
        joiners: &[&DeviceIdentity],
    ) -> (DeviceList, DeviceListEntry) {
        let label = |device: &DeviceIdentity| {
            seal_label(&[9u8; 32], VAULT, &device.device_id, "Device").expect("label")
        };
        let mut entries = vec![create_entry(creator, VAULT, &label(creator))];
        let mut list = DeviceList::verify(&entries).expect("list");
        for joiner in joiners {
            let entry = add_entry(
                creator,
                &list,
                &NewDevice {
                    device_id: &joiner.device_id,
                    signing_key: &URL_SAFE_NO_PAD.encode(joiner.signing_public_key()),
                    package_key: &URL_SAFE_NO_PAD.encode(joiner.package_public_key()),
                },
                &label(joiner),
                0,
            )
            .expect("add");
            list.extend(&entry).expect("extend");
            entries.push(entry);
        }
        let removal =
            remove_entry(creator, &list, &joiners[joiners.len() - 1].device_id).expect("removal");
        (list, removal)
    }

    fn package_for<'a>(
        packages: &'a [KeyPackageV3],
        device: &DeviceIdentity,
    ) -> Option<&'a KeyPackageV3> {
        packages
            .iter()
            .find(|package| package.recipient_device_id == device.device_id)
    }

    #[test]
    fn a_rekey_seals_the_suite_each_survivor_advertises_and_nothing_to_the_removed_device() {
        let creator = identity(true);
        let older = identity(false);
        let newer = identity(true);
        let removed = identity(true);
        let (list, removal) = mixed_vault(&creator, &[&older, &newer, &removed]);
        let new_key = [4u8; 32];
        let excluded = [removed.device_id.as_str(), creator.device_id.as_str()];

        let packages = survivor_packages(
            &creator,
            &list,
            VAULT,
            &new_key,
            &excluded,
            removal.epoch_after,
            &removal.digest(),
        )
        .expect("packages");

        assert_eq!(packages.len(), 2);
        assert!(package_for(&packages, &removed).is_none());
        assert!(package_for(&packages, &creator).is_none());
        let sealed = |device: &DeviceIdentity| {
            let package = package_for(&packages, device).expect("package");
            assert_eq!(package.sender_device_id, creator.device_id);
            assert_eq!(package.vault_epoch, removal.epoch_after);
            assert_eq!(package.entry_digest, removal.digest());
            assert!(package
                .verify(&URL_SAFE_NO_PAD.encode(creator.signing_public_key()))
                .is_ok());
            URL_SAFE_NO_PAD.decode(&package.ciphertext).expect("bytes")
        };

        let for_older = sealed(&older);
        let for_newer = sealed(&newer);
        assert_eq!(
            for_older.len(),
            crate::sync::keys::X25519_KEY_BYTES
                + crate::sync::keys::KEY_PACKAGE_NONCE_BYTES
                + new_key.len()
                + 16
        );
        assert_eq!(for_newer[0], crate::sync::keys::HYBRID_PACKAGE_VERSION);
        assert!(for_newer.len() > for_older.len());

        assert_eq!(
            older
                .open_key_package(&for_older, VAULT, removal.epoch_after)
                .expect("older opens"),
            new_key
        );
        assert_eq!(
            newer
                .open_key_package(&for_newer, VAULT, removal.epoch_after)
                .expect("newer opens"),
            new_key
        );
        assert!(older
            .open_key_package(&for_newer, VAULT, removal.epoch_after)
            .is_err());
        assert!(newer
            .open_key_package(&for_older, VAULT, removal.epoch_after)
            .is_err());
        assert!(newer
            .open_key_package(&for_newer, VAULT, removal.epoch_after + 1)
            .is_err());
        assert!(newer
            .open_key_package(&for_newer, "vaultBBBBBBBBBBBB02", removal.epoch_after)
            .is_err());
        assert!(removed
            .open_key_package(&for_newer, VAULT, removal.epoch_after)
            .is_err());
    }

    #[test]
    fn a_rekey_to_a_vault_of_older_devices_seals_only_the_older_suite() {
        let creator = identity(false);
        let first = identity(false);
        let removed = identity(false);
        let (list, removal) = mixed_vault(&creator, &[&first, &removed]);
        let packages = survivor_packages(
            &creator,
            &list,
            VAULT,
            &[4u8; 32],
            &[removed.device_id.as_str(), creator.device_id.as_str()],
            removal.epoch_after,
            &removal.digest(),
        )
        .expect("packages");
        assert_eq!(packages.len(), 1);
        let bytes = URL_SAFE_NO_PAD
            .decode(&packages[0].ciphertext)
            .expect("bytes");
        assert!(bytes.len() < 512);
        assert_eq!(
            first
                .open_key_package(&bytes, VAULT, removal.epoch_after)
                .expect("opens"),
            [4u8; 32]
        );
    }
}

#[cfg(test)]
mod key_change_tests {
    use super::*;

    const VAULT: &str = "vaultAAAAAAAAAAAA01";

    fn lists() -> (DeviceListEntry, DeviceList, DeviceList) {
        let creator = DeviceIdentity::generate().expect("identity");
        let other = DeviceIdentity::generate().expect("identity");
        let label = |device: &DeviceIdentity| {
            seal_label(&[9u8; 32], VAULT, &device.device_id, "Device").expect("label")
        };
        let mut base =
            DeviceList::verify(&[create_entry(&creator, VAULT, &label(&creator))]).expect("list");
        let add = add_entry(
            &creator,
            &base,
            &NewDevice {
                device_id: &other.device_id,
                signing_key: &URL_SAFE_NO_PAD.encode(other.signing_public_key()),
                package_key: &URL_SAFE_NO_PAD.encode(other.package_public_key()),
            },
            &label(&other),
            0,
        )
        .expect("add");
        base.extend(&add).expect("extend");
        let removal = remove_entry(&creator, &base, &other.device_id).expect("removal");
        let mut committed = base.clone();
        committed.extend(&removal).expect("extend");
        (removal, base, committed)
    }

    fn reconcile(
        path: &std::path::Path,
        list: &DeviceList,
        activated: u64,
    ) -> Result<KeyChange, String> {
        let vault = TestVault::with_login("fictional-login", "https://northwind.example");
        let store = SyncStore::new(path.parent().expect("folder").to_path_buf());
        reconcile_key_change(&vault.state, &store, list, activated)
    }

    fn reconcile_saved(
        journal: &Journal,
        path: &std::path::Path,
        list: &DeviceList,
        activated: u64,
    ) -> Result<KeyChange, String> {
        let vault = TestVault::with_login("fictional-login", "https://northwind.example");
        let store = SyncStore::new(path.parent().expect("folder").to_path_buf());
        {
            let session = vault.state.session.lock().expect("session lock");
            store
                .save_journal_for(session.as_ref().expect("unlocked"), journal)
                .expect("saved");
        }
        reconcile_key_change(&vault.state, &store, list, activated)
    }

    fn path(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sesame-keychange-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        rekey_journal::journal_path(&dir)
    }

    #[test]
    fn without_a_journal_nothing_changes() {
        let (_, base, _) = lists();
        let path = path("none");
        assert!(matches!(reconcile(&path, &base, 1), Ok(KeyChange::Proceed)));
    }

    #[test]
    fn a_removal_in_the_list_hands_back_the_saved_key_and_keeps_the_journal_until_adoption() {
        let (removal, base, committed) = lists();
        let path = path("adopt");
        let journal = Journal::new(
            &removal,
            base.head_digest(),
            &[4u8; 32],
            fictional_recovery(),
            1,
        );
        match reconcile_saved(&journal, &path, &committed, 2) {
            Ok(KeyChange::Adopt(journal)) => assert_eq!(*journal.key(), [4u8; 32]),
            _ => panic!("expected the saved key"),
        }
        assert!(rekey_journal::is_pending(&path));
    }

    #[test]
    fn a_journal_the_device_protector_alone_wrote_is_never_adopted() {
        let (removal, base, committed) = lists();
        let path = path("planted");
        Journal::new(
            &removal,
            base.head_digest(),
            &[66u8; 32],
            fictional_recovery(),
            1,
        )
        .save(&path)
        .expect("planted");
        let planted = std::fs::read(&path).expect("bytes");

        let error = match reconcile(&path, &committed, 2) {
            Err(error) => error,
            Ok(_) => panic!("a planted journal must not hand back a key"),
        };

        assert!(
            error.contains("Turn Sesame Sync off on this device and pair it again."),
            "{error}"
        );
        assert_eq!(std::fs::read(&path).expect("bytes"), planted);
    }

    #[test]
    fn a_removal_that_did_not_commit_drops_the_journal_and_says_nothing_changed() {
        let (removal, base, _) = lists();
        let path = path("not-done");
        let journal = Journal::new(
            &removal,
            base.head_digest(),
            &[4u8; 32],
            fictional_recovery(),
            1,
        );
        assert!(matches!(
            reconcile_saved(&journal, &path, &base, 1),
            Ok(KeyChange::NotDone)
        ));
        assert!(!rekey_journal::is_pending(&path));
    }

    #[test]
    fn a_journal_that_matches_nothing_drops_and_leaves_the_normal_path_to_a_device_that_is_behind()
    {
        let (removal, base, _) = lists();
        let path = path("stale");
        let journal = Journal::new(
            &removal,
            base.head_digest(),
            &[4u8; 32],
            fictional_recovery(),
            1,
        );
        assert!(matches!(
            reconcile_saved(&journal, &path, &base, 0),
            Ok(KeyChange::Proceed)
        ));
        assert!(!rekey_journal::is_pending(&path));
    }

    #[test]
    fn an_unreadable_journal_is_kept_and_reported() {
        let (_, base, _) = lists();
        let path = path("unreadable");
        std::fs::write(&path, b"damaged").unwrap();
        let error = match reconcile(&path, &base, 1) {
            Err(error) => error,
            Ok(_) => panic!("a damaged journal was accepted"),
        };
        assert!(error.contains("pair it again"));
        assert!(rekey_journal::is_pending(&path));
    }

    #[test]
    fn only_an_answer_the_service_could_not_have_committed_drops_the_journal() {
        for refused in [
            SyncError::Conflict,
            SyncError::NotApproved,
            SyncError::NotActivated,
            SyncError::NotEntitled,
            SyncError::PaymentDue,
            SyncError::NotFound,
            SyncError::StorageFull,
        ] {
            assert!(refused_before_commit(&refused), "{refused:?}");
        }
        for unknown in [
            SyncError::SyncOff { hosted: true },
            SyncError::CertificateUntrusted,
            SyncError::ServerError,
            SyncError::Unrecognized,
            SyncError::SignatureRefused,
            SyncError::Replayed,
            SyncError::ServerFull { hosted: true },
            SyncError::AccountSuspended { hosted: true },
            SyncError::Failed("timed out".into()),
            SyncError::Busy {
                retry_after_secs: 5,
            },
            SyncError::RateLimited {
                retry_after_secs: 30,
            },
            SyncError::TooLarge,
            SyncError::LinkEnded,
            SyncError::Unreachable,
            SyncError::NoAnswer,
        ] {
            assert!(!refused_before_commit(&unknown), "{unknown:?}");
        }
    }

    #[test]
    fn a_vault_key_change_needs_every_current_device_to_have_the_newer_key() {
        let creator = DeviceIdentity::generate().expect("identity");
        let older = DeviceIdentity::generate()
            .expect("identity")
            .without_hybrid_key();
        let label = |device: &DeviceIdentity| {
            seal_label(&[9u8; 32], VAULT, &device.device_id, "Device").expect("label")
        };
        let mut list =
            DeviceList::verify(&[create_entry(&creator, VAULT, &label(&creator))]).expect("list");
        assert!(every_member_has_the_newer_key(&list));
        let add = add_entry(
            &creator,
            &list,
            &NewDevice {
                device_id: &older.device_id,
                signing_key: &URL_SAFE_NO_PAD.encode(older.signing_public_key()),
                package_key: &URL_SAFE_NO_PAD.encode(older.package_public_key()),
            },
            &label(&older),
            0,
        )
        .expect("add");
        list.extend(&add).expect("extend");
        assert!(!every_member_has_the_newer_key(&list));

        let upgraded = older.with_hybrid_key().expect("hybrid");
        let replacement = key_entry(
            &upgraded,
            &list,
            &URL_SAFE_NO_PAD.encode(upgraded.package_public_key()),
        )
        .expect("replacement");
        list.extend(&replacement).expect("extend");
        assert!(every_member_has_the_newer_key(&list));
    }

    #[test]
    fn a_journal_for_a_rotation_is_adopted_once_the_rotation_is_in_the_list() {
        let creator = DeviceIdentity::generate().expect("identity");
        let label = seal_label(&[9u8; 32], VAULT, &creator.device_id, "Device").expect("label");
        let mut list = DeviceList::verify(&[create_entry(&creator, VAULT, &label)]).expect("list");
        let rotation = rotate_entry(&creator, &list).expect("rotation");
        let path = path("rotation");
        let journal = Journal::new(
            &rotation,
            list.head_digest(),
            &[4u8; 32],
            fictional_recovery(),
            1,
        );
        assert!(matches!(
            reconcile_saved(&journal, &path, &list, 1),
            Ok(KeyChange::NotDone)
        ));
        let journal = Journal::new(
            &rotation,
            list.head_digest(),
            &[4u8; 32],
            fictional_recovery(),
            1,
        );
        list.extend(&rotation).expect("extend");
        assert!(matches!(
            reconcile_saved(&journal, &path, &list, 2),
            Ok(KeyChange::Adopt(_))
        ));
    }
}

#[cfg(test)]
mod applied_digest_tests {
    use super::*;

    const PASSWORD: &str = "fictional master password";

    fn session() -> UnlockedVault {
        let (opened, _) = create_vault(PASSWORD, "Fictional vault").expect("created vault");
        let directory =
            std::env::temp_dir().join(format!("sesame-applied-{}", crate::vault::random_id()));
        std::fs::create_dir_all(&directory).expect("directory");
        UnlockedVault::from_opened(directory.join("vault.sesame"), &opened).expect("unlocked vault")
    }

    fn remote_payload(vault: &UnlockedVault) -> crate::vault::types::VaultPayload {
        let mut payload = vault.open_payload().expect("payload").clone();
        payload.vault_name = "Fictional vault from another device".into();
        payload.revision = 40;
        payload
    }

    fn has_changes(state: &SyncState, vault: &UnlockedVault) -> bool {
        state
            .has_local_changes(&vault.open_payload().expect("payload"))
            .expect("digest")
    }

    #[test]
    fn a_device_that_just_applied_a_remote_vault_has_no_changes_of_its_own() {
        let mut vault = session();
        let mut state = SyncState::new("fictionalVault00000001", "fictionalDevice001");
        let remote = remote_payload(&vault);

        let (digest, _) = apply_remote_payload(&mut vault, remote).expect("applied");
        state.payload_digest = digest;

        assert!(
            !has_changes(&state, &vault),
            "the stored digest must describe the vault as it is on disk after the commit"
        );
    }

    #[test]
    fn a_local_edit_after_applying_a_remote_vault_is_still_seen() {
        let mut vault = session();
        let mut state = SyncState::new("fictionalVault00000001", "fictionalDevice001");
        let remote = remote_payload(&vault);
        let (digest, _) = apply_remote_payload(&mut vault, remote).expect("applied");
        state.payload_digest = digest;

        let mut edited = vault.open_payload().expect("payload").clone();
        edited.vault_name = "Fictional vault renamed here".into();
        crate::vault::storage::commit_payload_change(&mut vault, edited).expect("edit");

        assert!(has_changes(&state, &vault));
    }

    #[test]
    fn a_prepared_kit_stays_valid_after_adoption_and_no_second_kit_is_made() {
        let mut vault = session();
        let payload = vault.open_payload().expect("payload").clone();
        let key = [7u8; 32];
        let (kit, recovery) = prepare_recovery(&key).expect("prepared");

        let shown = adopt_with(
            &mut vault,
            &key,
            payload.clone(),
            PASSWORD,
            Some(recovery.clone()),
            &no_identity(),
        )
        .expect("adopted");
        assert!(shown.is_none());
        assert!(recovery_opens(&vault, &kit, &key));
        assert!(!recovery_opens(
            &vault,
            "AAAAA-AAAAA-AAAAA-AAAAA-AAAAA",
            &key
        ));

        let again = adopt_with(
            &mut vault,
            &key,
            payload,
            PASSWORD,
            Some(recovery),
            &no_identity(),
        )
        .expect("adopted again");
        assert!(again.is_none());
        assert!(
            recovery_opens(&vault, &kit, &key),
            "adopting twice from the journal keeps the saved kit working"
        );
    }

    fn recovery_opens(vault: &UnlockedVault, kit: &str, key: &[u8; 32]) -> bool {
        let (Some(kdf), Some(wrap)) = (&vault.recovery_kdf, &vault.recovery_wrap) else {
            return false;
        };
        let wrapping = crate::vault::crypto::derive_key(kit, kdf).expect("derived");
        decrypt_bytes(&wrapping, wrap, RECOVERY_WRAP_AAD)
            .is_ok_and(|opened| opened.as_slice() == key.as_slice())
    }

    #[test]
    fn without_a_prepared_kit_adoption_makes_one_that_opens_the_new_key() {
        let mut vault = session();
        let payload = vault.open_payload().expect("payload").clone();
        let key = [9u8; 32];
        let kit = adopt_with(&mut vault, &key, payload, PASSWORD, None, &no_identity())
            .expect("adopted")
            .expect("a kit");
        assert!(recovery_opens(&vault, &kit, &key));
    }

    fn bytes_of(vault: &UnlockedVault) -> Vec<u8> {
        serde_json::to_vec(&*vault.open_payload().expect("payload")).expect("bytes")
    }

    fn state_matching(vault: &UnlockedVault) -> SyncState {
        let mut state = SyncState::new("fictionalVault00000001", "device");
        state.payload_digest = payload_digest(&bytes_of(vault));
        state
    }

    #[test]
    fn taking_a_new_key_does_not_make_a_synced_vault_look_edited() {
        let mut vault = session();
        let mut state = state_matching(&vault);
        let kept = crate::application::sync_adopt::digest_kept_through_adoption(
            &state,
            &vault,
            [None, None],
        )
        .expect("digest");
        let payload = vault.open_payload().expect("payload").clone();
        adopt_with(
            &mut vault,
            &[5u8; 32],
            payload,
            PASSWORD,
            None,
            &no_identity(),
        )
        .expect("adopted");
        state.payload_digest = kept.expect("a clean vault keeps its digest");
        assert!(!has_changes(&state, &vault));
    }

    #[test]
    fn taking_a_new_key_never_hides_an_edit_that_was_not_synced() {
        let mut vault = session();
        let state = state_matching(&vault);
        let mut edited = vault.open_payload().expect("payload").clone();
        edited.vault_name = "Fictional vault edited offline".into();
        crate::vault::storage::commit_payload_change(&mut vault, edited).expect("edit");
        assert!(has_changes(&state, &vault));

        assert_eq!(
            crate::application::sync_adopt::digest_kept_through_adoption(
                &state,
                &vault,
                [None, None],
            )
            .expect("digest"),
            None
        );
        let payload = vault.open_payload().expect("payload").clone();
        adopt_with(
            &mut vault,
            &[5u8; 32],
            payload,
            PASSWORD,
            None,
            &no_identity(),
        )
        .expect("adopted");
        assert!(has_changes(&state, &vault));
    }

    #[test]
    fn the_digest_a_join_stores_before_adopting_matches_the_vault_after_it() {
        let mut vault = session();
        let mut remote = vault.open_payload().expect("payload").clone();
        remote.vault_name = "Fictional vault from the first device".into();
        remote.revision = 12;
        let expected = digest_after_commit(&remote).expect("digest");
        adopt_with(
            &mut vault,
            &[6u8; 32],
            remote,
            PASSWORD,
            None,
            &no_identity(),
        )
        .expect("adopted");
        assert_eq!(
            crate::sync::state::change_digest(&vault.open_payload().expect("payload"))
                .expect("digest"),
            expected
        );
    }

    #[test]
    fn names_read_before_a_key_is_taken_are_still_shown_after_it() {
        let mut vault = session();
        let old_key = vault.expose_vault_key(|key| Ok(*key)).expect("key");
        let creator = DeviceIdentity::generate().expect("identity");
        let sealed = seal_label(
            &old_key,
            "fictionalVault00000001",
            &creator.device_id,
            "Fictional laptop",
        )
        .expect("label");
        let create = create_entry(&creator, "fictionalVault00000001", &sealed);
        let list = DeviceList::verify(std::slice::from_ref(&create)).expect("list");
        let mut state = state_matching(&vault);

        let kept = crate::application::sync_adopt::KeptThroughAdoption::capture(
            &state,
            &list,
            &vault,
            [None, None],
        )
        .expect("kept");
        let payload = vault.open_payload().expect("payload").clone();
        adopt_with(
            &mut vault,
            &[5u8; 32],
            payload,
            PASSWORD,
            None,
            &no_identity(),
        )
        .expect("adopted");
        kept.apply(&mut state);

        let new_key = vault.expose_vault_key(|key| Ok(*key)).expect("key");
        assert_ne!(new_key, old_key);
        let shown = crate::application::sync::names_for(
            &list,
            &state.remembered_names(),
            "fictionalVault00000001",
            Some(&new_key),
        );
        assert_eq!(
            shown.get(&creator.device_id).map(String::as_str),
            Some("Fictional laptop")
        );
        assert!(!has_changes(&state, &vault));
    }

    #[test]
    fn a_kit_prepared_for_one_key_does_not_open_another() {
        let (kit, recovery) = prepare_recovery(&[1u8; 32]).expect("prepared");
        let wrapping = crate::vault::crypto::derive_key(&kit, &recovery.kdf).expect("derived");
        let opened = decrypt_bytes(&wrapping, &recovery.wrap, RECOVERY_WRAP_AAD).expect("opens");
        assert_eq!(opened.as_slice(), [1u8; 32].as_slice());
        assert!(decrypt_bytes(&wrapping, &recovery.wrap, crate::vault::WRAP_AAD).is_err());
    }
}

#[cfg(test)]
mod save_after_disable_tests {
    use std::sync::{Arc, Barrier};
    use std::thread;

    use super::*;
    use crate::application::sync::Refreshed;
    use crate::application::sync_transfer::record_checkpoint_if_due_in_state;
    use crate::sync::client::StateView;
    use crate::sync::engine::VerifiedUpdate;

    #[test]
    fn a_checkpoint_that_finishes_after_sync_was_turned_off_does_not_recreate_the_state() {
        let vault = TestVault::with_login("fictional-login", "https://northwind.example");
        let vault_id = vault_id_of_test_vault(&vault);
        let scratch = Scratch::new();
        let store = scratch.store();
        let identity = DeviceIdentity::generate().expect("identity");
        identity
            .save(&store.identity_path())
            .expect("saved identity");
        let entries = labels(&vault_id, &[&identity]);
        let list = DeviceList::verify(&entries).expect("list");
        let mut local = SyncState::new(&vault_id, &identity.device_id);
        local.entries = entries.clone();
        local.activated_epoch = 1;
        let (plaintext, _) = {
            let session = vault.state.session.lock().expect("session lock");
            local_payload_bytes(session.as_ref().expect("unlocked")).expect("payload")
        };
        local.payload_digest = payload_digest(&plaintext);
        store.save_state(&local).expect("saved state");
        let refreshed = Refreshed {
            server: StateView {
                vault_id: vault_id.clone(),
                vault_epoch: 1,
                current_revision: 0,
                device_state: "approved".into(),
                activated_epoch: 1,
            },
            update: VerifiedUpdate {
                entries,
                list,
                head: None,
                receipt: None,
                signers_after_head: Vec::new(),
            },
            confirmed_at: None,
            peer_checks_skipped: false,
            invalid_checkpoints: 0,
        };
        let started = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let server = TestServer::start({
            let started = started.clone();
            let release = release.clone();
            move |request: &Recorded| match (request.method.as_str(), request.path.as_str()) {
                ("POST", "/v1/sync/checkpoints") => {
                    started.wait();
                    release.wait();
                    Reply::json(200, &json!({}))
                }
                other => panic!("unexpected route {other:?}"),
            }
        });
        let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");
        let checkpoint_store = SyncStore::new(scratch.path.clone());
        let checkpoint_vault_id = vault_id.clone();
        let checkpoint_device = identity.device_id.clone();
        let run = thread::spawn(move || {
            let local = SyncState {
                vault_id: checkpoint_vault_id,
                device_id: checkpoint_device,
                ..local
            };
            let vault = TestVault::with_login("fictional-login", "https://northwind.example");
            crate::test_support::seal_sync_keys(&vault, &checkpoint_store);
            block_on(record_checkpoint_if_due_in_state(
                &vault.state,
                &checkpoint_store,
                &client,
                &local,
                &refreshed,
            ));
        });

        started.wait();
        store.forget_everything().expect("sync turned off");
        release.wait();
        run.join().expect("checkpoint thread");

        assert!(
            store.load_state().expect("state").is_none(),
            "a checkpoint that finishes after Sync is off must not bring the state file back"
        );
        assert!(!store.identity_present());
    }
}

#[cfg(test)]
mod adoption_and_publish_tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::sync::request::Receipt;

    const ACTING_TOKEN: &str = "fictional-acting-token";
    const RECIPIENT_TOKEN: &str = "fictional-recipient-token";

    struct FakeSyncWorld {
        vault_id: String,
        epoch: u64,
        revision: u64,
        device_state: String,
        entries: Vec<DeviceListEntry>,
        headers: Vec<Value>,
        snapshot: Option<(Value, String)>,
        packages: HashMap<String, KeyPackageV3>,
        tokens: HashMap<String, String>,
        activated: HashMap<String, u64>,
        drop_activation_answer: bool,
        drop_rekey_unapplied: bool,
        drop_rekey_answer: bool,
        conflict_next_rekey: bool,
        before_upload_answer: Option<Box<dyn FnOnce() + Send>>,
        fail_next_upload: bool,
        conflict_next_upload: bool,
        winner_next_upload: Option<(Value, String)>,
        refuse_checkpoints: bool,
        refuse_activation: bool,
        reported_activated: Option<u64>,
        reported_epoch: Option<u64>,
        instance: SigningKey,
    }

    impl FakeSyncWorld {
        fn new(vault_id: &str, entries: Vec<DeviceListEntry>, epoch: u64) -> Self {
            Self {
                vault_id: vault_id.to_string(),
                epoch,
                revision: 0,
                device_state: "approved".to_string(),
                entries,
                headers: Vec::new(),
                snapshot: None,
                packages: HashMap::new(),
                tokens: HashMap::new(),
                activated: HashMap::new(),
                drop_activation_answer: false,
                drop_rekey_unapplied: false,
                drop_rekey_answer: false,
                conflict_next_rekey: false,
                before_upload_answer: None,
                fail_next_upload: false,
                conflict_next_upload: false,
                winner_next_upload: None,
                refuse_checkpoints: false,
                refuse_activation: false,
                reported_activated: None,
                reported_epoch: None,
                instance: SigningKey::from_bytes(&[7u8; 32]),
            }
        }

        fn instance_key(&self) -> String {
            URL_SAFE_NO_PAD.encode(self.instance.verifying_key().as_bytes())
        }
    }

    fn after_of(path: &str) -> u64 {
        path.split("after=")
            .nth(1)
            .and_then(|value| value.split('&').next())
            .and_then(|value| value.parse().ok())
            .unwrap_or(0)
    }

    fn served_header(header: &Header, instance: &SigningKey) -> (Value, String) {
        let receipt = Receipt {
            vault_id: &header.vault_id,
            revision: header.revision,
            header_digest: &header.digest(),
            vault_epoch: header.vault_epoch,
            accepted_at: ACCEPTED_UNIX,
        };
        let signature = instance.sign(&receipt.signing_payload());
        let receipt = URL_SAFE_NO_PAD.encode(signature.to_bytes());
        let mut document = serde_json::to_value(header).expect("header json");
        document["digest"] = json!(header.digest());
        document["receipt"] = json!(receipt);
        document["acceptedAt"] = json!(ACCEPTED_AT);
        (document, receipt)
    }

    fn handler(
        world: Arc<Mutex<FakeSyncWorld>>,
    ) -> impl Fn(&Recorded) -> Reply + Send + Sync + 'static {
        move |request: &Recorded| {
            let token = request
                .headers
                .get("authorization")
                .and_then(|value| value.strip_prefix("Sesame "))
                .unwrap_or_default()
                .to_string();
            let mut world = world.lock().expect("world");
            let device = world.tokens.get(&token).cloned().unwrap_or_default();
            let activated = world.activated.get(&device).copied().unwrap_or(0);
            match (request.method.as_str(), request.path.as_str()) {
                ("GET", "/v1/sync/checkpoints") => checkpoint_not_found(),
                ("POST", "/v1/sync/checkpoints") if world.refuse_checkpoints => {
                    Reply::json(409, &json!({"error":{"code":"sync_conflict"}}))
                }
                ("POST", "/v1/sync/checkpoints") => Reply::json(200, &json!({})),
                ("GET", "/v1/sync/state") => Reply::json(
                    200,
                    &json!({
                        "vaultId": world.vault_id,
                        "vaultEpoch": world.reported_epoch.unwrap_or(world.epoch),
                        "currentRevision": world.revision,
                        "deviceState": world.device_state,
                        "activatedEpoch": world.reported_activated.unwrap_or(activated),
                    }),
                ),
                ("GET", path) if path.starts_with("/v1/sync/device-list") => {
                    let after = after_of(path);
                    let entries: Vec<DeviceListEntry> = world
                        .entries
                        .iter()
                        .filter(|entry| entry.index > after)
                        .cloned()
                        .collect();
                    Reply::json(200, &json!({ "entries": entries }))
                }
                ("GET", path) if path.starts_with("/v1/sync/headers") => {
                    let after = after_of(path);
                    let headers: Vec<Value> = world
                        .headers
                        .iter()
                        .filter(|header| header["revision"].as_u64().unwrap_or(0) > after)
                        .cloned()
                        .collect();
                    Reply::json(200, &json!({ "headers": headers }))
                }
                ("GET", "/v1/sync/key-package") => {
                    let package = world
                        .packages
                        .get(&device)
                        .cloned()
                        .expect("key package for this device");
                    Reply::json(200, &json!({ "package": package }))
                }
                ("POST", "/v1/sync/activate") if world.refuse_activation => {
                    Reply::json(503, &json!({"error":{"code":"sync_unavailable"}}))
                }
                ("POST", "/v1/sync/activate") => {
                    let epoch = world.epoch;
                    world.activated.insert(device, epoch);
                    if world.drop_activation_answer {
                        Reply::disconnect()
                    } else {
                        Reply::json(200, &json!({}))
                    }
                }
                ("POST", "/v1/sync/devices/rotate" | "/v1/sync/devices/remove")
                    if world.drop_rekey_unapplied =>
                {
                    Reply::disconnect()
                }
                ("POST", "/v1/sync/devices/rotate" | "/v1/sync/devices/remove")
                    if std::mem::take(&mut world.conflict_next_rekey) =>
                {
                    Reply::json(409, &json!({"error":{"code":"sync_conflict"}}))
                }
                ("POST", "/v1/sync/devices/rotate" | "/v1/sync/devices/remove")
                    if activated != world.epoch =>
                {
                    Reply::json(403, &json!({"error":{"code":"sync_not_activated"}}))
                }
                ("POST", "/v1/sync/devices/rotate" | "/v1/sync/devices/remove") => {
                    let body: Value = serde_json::from_slice(&request.body).expect("rotate body");
                    let entry: DeviceListEntry =
                        serde_json::from_value(body["entry"].clone()).expect("rotation");
                    let packages: Vec<KeyPackageV3> =
                        serde_json::from_value(body["packages"].clone()).expect("packages");
                    world.entries.push(entry.clone());
                    world.epoch = entry.epoch_after;
                    if let Some(sender) = world.tokens.get(&token).cloned() {
                        let epoch = world.epoch;
                        world.activated.insert(sender, epoch);
                    }
                    for package in packages {
                        world
                            .packages
                            .insert(package.recipient_device_id.clone(), package);
                    }
                    if std::mem::take(&mut world.drop_rekey_answer) {
                        return Reply::disconnect();
                    }
                    Reply::json(200, &json!({}))
                }
                ("POST", "/v1/sync/snapshots") => {
                    if world.conflict_next_upload {
                        world.conflict_next_upload = false;
                        return Reply::json(409, &json!({"error":{"code":"sync_conflict"}}));
                    }
                    if let Some((document, ciphertext)) = world.winner_next_upload.take() {
                        let winner: Header =
                            serde_json::from_value(document.clone()).expect("winner header");
                        world.revision = winner.revision;
                        world.headers.push(document.clone());
                        world.snapshot = Some((document, ciphertext));
                        return Reply::json(409, &json!({"error":{"code":"sync_conflict"}}));
                    }
                    if world.fail_next_upload {
                        world.fail_next_upload = false;
                        return Reply::json(500, &json!({"error":{"code":"sync_failed"}}));
                    }
                    let body: Value = serde_json::from_slice(&request.body).expect("upload body");
                    let header: Header =
                        serde_json::from_value(body["header"].clone()).expect("header");
                    let ciphertext = body["ciphertext"].as_str().expect("ciphertext").to_string();
                    let (document, receipt) = served_header(&header, &world.instance);
                    let accepted = json!({
                        "revision": header.revision,
                        "digest": header.digest(),
                        "receipt": receipt,
                        "acceptedAt": ACCEPTED_AT,
                    });
                    world.revision = header.revision;
                    world.headers.push(document.clone());
                    world.snapshot = Some((document, ciphertext));
                    if let Some(before_answer) = world.before_upload_answer.take() {
                        before_answer();
                    }
                    Reply::json(200, &accepted)
                }
                ("GET", "/v1/sync/snapshot") => {
                    let (header, ciphertext) = world.snapshot.clone().expect("stored snapshot");
                    Reply::json(
                        200,
                        &json!({
                            "header": header,
                            "acceptedAt": ACCEPTED_AT,
                            "ciphertext": ciphertext,
                        }),
                    )
                }
                other => panic!("unexpected route {other:?}"),
            }
        }
    }

    fn recovery_opens(vault: &UnlockedVault, kit: &str, key: &[u8; 32]) -> bool {
        let (Some(kdf), Some(wrap)) = (&vault.recovery_kdf, &vault.recovery_wrap) else {
            return false;
        };
        let wrapping = crate::vault::crypto::derive_key(kit, kdf).expect("derived");
        decrypt_bytes(&wrapping, wrap, RECOVERY_WRAP_AAD)
            .is_ok_and(|opened| opened.as_slice() == key.as_slice())
    }

    fn vault_key(vault: &TestVault) -> [u8; 32] {
        let session = vault.state.session.lock().expect("session lock");
        session
            .as_ref()
            .expect("unlocked")
            .expose_vault_key(|key| Ok(*key))
            .expect("key")
    }

    fn state_digest(vault: &TestVault, state: &mut SyncState) {
        let (plaintext, _) = {
            let session = vault.state.session.lock().expect("session lock");
            local_payload_bytes(session.as_ref().expect("unlocked")).expect("payload")
        };
        state.payload_digest = payload_digest(&plaintext);
    }

    #[test]
    fn a_lost_activation_answer_can_be_finished_after_a_restart_and_still_shows_the_kit() {
        let vault = TestVault::with_login("fictional-login", "https://northwind.example");
        let vault_id = vault_id_of_test_vault(&vault);
        let scratch = Scratch::new();
        let store = scratch.store();
        let acting = DeviceIdentity::generate().expect("acting identity");
        let recipient = DeviceIdentity::generate().expect("recipient identity");
        recipient
            .save(&store.identity_path())
            .expect("saved identity");
        let entries = labels(&vault_id, &[&acting, &recipient]);
        let list = DeviceList::verify(&entries).expect("list");
        let rotation = rotate_entry(&acting, &list).expect("rotation");
        let new_key = [5u8; 32];
        let packages = survivor_packages(
            &acting,
            &list,
            &vault_id,
            &new_key,
            &[acting.device_id.as_str()],
            rotation.epoch_after,
            &rotation.digest(),
        )
        .expect("packages");
        let package = packages
            .iter()
            .find(|package| package.recipient_device_id == recipient.device_id)
            .expect("recipient package")
            .clone();
        let mut local = SyncState::new(&vault_id, &recipient.device_id);
        local.entries = entries.clone();
        local.activated_epoch = 1;
        state_digest(&vault, &mut local);
        store.save_state(&local).expect("saved state");
        crate::test_support::seal_sync_keys(&vault, &store);
        let mut committed = entries.clone();
        committed.push(rotation.clone());
        let world = Arc::new(Mutex::new(FakeSyncWorld::new(&vault_id, committed, 2)));
        {
            let mut world = world.lock().expect("world");
            world
                .tokens
                .insert(RECIPIENT_TOKEN.into(), recipient.device_id.clone());
            world.activated.insert(recipient.device_id.clone(), 1);
            world.packages.insert(recipient.device_id.clone(), package);
            world.drop_activation_answer = true;
        }
        let server = TestServer::start(handler(world.clone()));
        let instance = world.lock().expect("world").instance_key();
        let client = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);
        let effects = FakeEffects::new(PathBuf::new());
        let old_key = vault_key(&vault);

        let first = block_on(take_new_key_in_state(
            &vault.state,
            &store,
            &effects,
            &client,
            PASSWORD.into(),
        ));
        assert!(first.is_err(), "the lost answer is reported as a failure");
        assert!(
            rekey_journal::is_pending(&store.journal_path()),
            "the new key and its kit are saved before the vault changes"
        );
        assert_eq!(
            vault_key(&vault),
            new_key,
            "the vault already holds the new key"
        );
        assert_ne!(vault_key(&vault), old_key);
        assert_eq!(
            store
                .load_state()
                .expect("state")
                .expect("state")
                .activated_epoch,
            1,
            "activation was not recorded locally"
        );

        world.lock().expect("world").drop_activation_answer = false;
        let restarted = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);
        let result = block_on(take_new_key_in_state(
            &vault.state,
            &store,
            &effects,
            &restarted,
            PASSWORD.into(),
        ))
        .expect("the retry finishes the saved adoption");

        assert!(
            !result.recovery_kit.is_empty(),
            "the saved kit is shown again"
        );
        assert!(recovery_opens(
            vault
                .state
                .session
                .lock()
                .expect("session lock")
                .as_ref()
                .expect("unlocked"),
            &result.recovery_kit,
            &new_key
        ));
        assert!(!rekey_journal::is_pending(&store.journal_path()));
        assert_eq!(
            store
                .load_state()
                .expect("state")
                .expect("state")
                .activated_epoch,
            rotation.epoch_after
        );
        assert_eq!(
            server
                .paths()
                .iter()
                .filter(|path| path.as_str() == "/v1/sync/activate")
                .count(),
            1,
            "the retry reads the service state instead of activating again"
        );
    }

    struct LostActivation {
        vault: TestVault,
        scratch: Scratch,
        store: SyncStore,
        world: Arc<Mutex<FakeSyncWorld>>,
        new_key: [u8; 32],
        acting_device_id: String,
    }

    impl LostActivation {
        fn block_vault_writes(&self) -> PathBuf {
            let blocked = self.scratch.path.join("blocked");
            std::fs::write(&blocked, b"not a directory").expect("blocking file");
            let mut session = self.vault.state.session.lock().expect("session lock");
            let unlocked = session.as_mut().expect("unlocked");
            std::mem::replace(&mut unlocked.path, blocked.join("vault.sesame"))
        }

        fn allow_vault_writes(&self, original: PathBuf) {
            let mut session = self.vault.state.session.lock().expect("session lock");
            session.as_mut().expect("unlocked").path = original;
        }
    }

    fn lost_activation() -> LostActivation {
        let vault = TestVault::with_login("fictional-login", "https://northwind.example");
        let vault_id = vault_id_of_test_vault(&vault);
        let scratch = Scratch::new();
        let store = scratch.store();
        let acting = DeviceIdentity::generate().expect("acting identity");
        let recipient = DeviceIdentity::generate().expect("recipient identity");
        recipient
            .save(&store.identity_path())
            .expect("saved identity");
        let entries = labels_sealed_with(&vault_key(&vault), &vault_id, &[&acting, &recipient]);
        let list = DeviceList::verify(&entries).expect("list");
        let rotation = rotate_entry(&acting, &list).expect("rotation");
        let new_key = [5u8; 32];
        let packages = survivor_packages(
            &acting,
            &list,
            &vault_id,
            &new_key,
            &[acting.device_id.as_str()],
            rotation.epoch_after,
            &rotation.digest(),
        )
        .expect("packages");
        let package = packages
            .iter()
            .find(|package| package.recipient_device_id == recipient.device_id)
            .expect("recipient package")
            .clone();
        let mut local = SyncState::new(&vault_id, &recipient.device_id);
        local.entries = entries.clone();
        local.activated_epoch = 1;
        state_digest(&vault, &mut local);
        store.save_state(&local).expect("saved state");
        crate::test_support::seal_sync_keys(&vault, &store);
        let mut committed = entries;
        committed.push(rotation);
        let mut world = FakeSyncWorld::new(&vault_id, committed, 2);
        world
            .tokens
            .insert(RECIPIENT_TOKEN.into(), recipient.device_id.clone());
        world.activated.insert(recipient.device_id.clone(), 1);
        world.packages.insert(recipient.device_id.clone(), package);
        world.drop_activation_answer = true;
        LostActivation {
            vault,
            scratch,
            store,
            world: Arc::new(Mutex::new(world)),
            new_key,
            acting_device_id: acting.device_id,
        }
    }

    fn take_key(fixture: &LostActivation, client: &SyncClient) -> Result<(), String> {
        block_on(take_new_key_in_state(
            &fixture.vault.state,
            &fixture.store,
            &FakeEffects::new(PathBuf::new()),
            client,
            PASSWORD.into(),
        ))
        .map(|_| ())
    }

    fn changed_since(state: &SyncState, vault: &TestVault) -> bool {
        let session = vault.state.session.lock().expect("session lock");
        crate::application::sync::vault_has_local_changes(
            state,
            session.as_ref().expect("unlocked"),
        )
        .expect("digest")
    }

    #[test]
    fn a_retry_after_a_lost_activation_leaves_the_vault_without_local_changes() {
        let fixture = lost_activation();
        let server = TestServer::start(handler(fixture.world.clone()));
        let instance = fixture.world.lock().expect("world").instance_key();
        let client = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);

        take_key(&fixture, &client).expect_err("the lost answer is reported as a failure");
        fixture.world.lock().expect("world").drop_activation_answer = false;
        let retry = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);
        take_key(&fixture, &retry).expect("the retry finishes the saved adoption");

        assert_eq!(vault_key(&fixture.vault), fixture.new_key);
        let saved = fixture
            .store
            .load_state()
            .expect("state")
            .expect("saved state");
        assert!(
            !changed_since(&saved, &fixture.vault),
            "an adoption-only revision bump is not a local edit"
        );
    }

    #[test]
    fn a_retry_after_a_lost_activation_still_reports_an_edit_made_in_between() {
        let fixture = lost_activation();
        let server = TestServer::start(handler(fixture.world.clone()));
        let instance = fixture.world.lock().expect("world").instance_key();
        let client = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);

        take_key(&fixture, &client).expect_err("the lost answer is reported as a failure");
        fixture
            .vault
            .seed(|payload| payload.vault_name = "Fictional vault edited between attempts".into());
        fixture.world.lock().expect("world").drop_activation_answer = false;
        let retry = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);
        take_key(&fixture, &retry).expect("the retry finishes the saved adoption");

        let saved = fixture
            .store
            .load_state()
            .expect("state")
            .expect("saved state");
        assert!(
            changed_since(&saved, &fixture.vault),
            "the edit made between attempts is still local"
        );
    }

    #[test]
    fn a_retry_after_a_lost_activation_keeps_names_read_with_the_old_key() {
        let fixture = lost_activation();
        let server = TestServer::start(handler(fixture.world.clone()));
        let instance = fixture.world.lock().expect("world").instance_key();
        let client = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);

        take_key(&fixture, &client).expect_err("the lost answer is reported as a failure");
        fixture.world.lock().expect("world").drop_activation_answer = false;
        let retry = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);
        take_key(&fixture, &retry).expect("the retry finishes the saved adoption");

        let saved = fixture
            .store
            .load_state()
            .expect("state")
            .expect("saved state");
        let list = saved.list().expect("list");
        let shown = crate::application::sync::names_for(
            &list,
            &saved.remembered_names(),
            &saved.vault_id,
            Some(&vault_key(&fixture.vault)),
        );
        assert_eq!(
            shown.get(&fixture.acting_device_id).map(String::as_str),
            Some("Fictional laptop"),
            "the name read under the old key survives the retry"
        );
    }

    #[test]
    fn a_journal_retry_saves_names_read_with_the_old_key_before_changing_it() {
        let fixture = lost_activation();
        let server = TestServer::start(handler(fixture.world.clone()));
        let instance = fixture.world.lock().expect("world").instance_key();
        fixture.world.lock().expect("world").drop_activation_answer = false;

        let original = fixture.block_vault_writes();
        let client = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);
        take_key(&fixture, &client).expect_err("the first attempt cannot save the vault");
        let mut forgotten = fixture
            .store
            .load_state()
            .expect("state")
            .expect("saved state");
        forgotten
            .remember_names(&std::collections::BTreeMap::new())
            .expect("cleared names");
        fixture.store.save_state(&forgotten).expect("saved state");

        let retry = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);
        take_key(&fixture, &retry).expect_err("the retry cannot save the vault either");
        fixture.allow_vault_writes(original);

        let saved = fixture
            .store
            .load_state()
            .expect("state")
            .expect("saved state");
        assert_eq!(
            saved
                .remembered_names()
                .get(&fixture.acting_device_id)
                .map(String::as_str),
            Some("Fictional laptop"),
            "the journal retry saved the name before it tried to change the key"
        );
    }

    #[test]
    fn a_replay_whose_vault_commit_fails_is_retried_without_a_local_change() {
        let fixture = lost_activation();
        let server = TestServer::start(handler(fixture.world.clone()));
        let instance = fixture.world.lock().expect("world").instance_key();
        let client = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);

        take_key(&fixture, &client).expect_err("the lost answer is reported as a failure");
        fixture.world.lock().expect("world").drop_activation_answer = false;
        let original = fixture.block_vault_writes();
        let replay = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);
        take_key(&fixture, &replay).expect_err("the replay cannot save the vault");
        fixture.allow_vault_writes(original);

        let retry = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);
        take_key(&fixture, &retry).expect("the next retry finishes the saved adoption");

        let saved = fixture
            .store
            .load_state()
            .expect("state")
            .expect("saved state");
        assert!(
            !changed_since(&saved, &fixture.vault),
            "the adoption's revision bump is not a local edit"
        );
    }

    #[test]
    fn an_edit_between_a_failed_replay_and_its_retry_is_still_local() {
        let fixture = lost_activation();
        let server = TestServer::start(handler(fixture.world.clone()));
        let instance = fixture.world.lock().expect("world").instance_key();
        let client = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);

        take_key(&fixture, &client).expect_err("the lost answer is reported as a failure");
        fixture.world.lock().expect("world").drop_activation_answer = false;
        let original = fixture.block_vault_writes();
        let replay = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);
        take_key(&fixture, &replay).expect_err("the replay cannot save the vault");
        fixture.allow_vault_writes(original);
        fixture.vault.seed(|payload| {
            payload.vault_name = "Fictional vault edited after the failed replay".into()
        });

        let retry = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);
        take_key(&fixture, &retry).expect("the next retry finishes the saved adoption");

        let saved = fixture
            .store
            .load_state()
            .expect("state")
            .expect("saved state");
        assert!(
            changed_since(&saved, &fixture.vault),
            "the edit made after the failed replay is still local"
        );
    }

    #[test]
    fn a_master_password_change_during_a_vault_key_change_keeps_the_new_password() {
        const NEW_PASSWORD: &str = "fictional replacement passphrase 9031";
        let acting_vault = TestVault::with_login("fictional-login", "https://northwind.example");
        {
            let mut session = acting_vault.state.session.lock().expect("session lock");
            let session = session.as_mut().expect("session");
            session.recovery_wrap = None;
            session.recovery_kdf = None;
            crate::vault::storage::persist_session(session).expect("saved");
        }
        let vault_id = vault_id_of_test_vault(&acting_vault);
        let scratch = Scratch::new();
        let acting_store = scratch.store();
        let acting = DeviceIdentity::generate().expect("acting identity");
        let other = DeviceIdentity::generate().expect("other identity");
        acting
            .save(&acting_store.identity_path())
            .expect("saved identity");
        let entries = labels(&vault_id, &[&acting, &other]);
        let mut acting_state = SyncState::new(&vault_id, &acting.device_id);
        acting_state.entries = entries.clone();
        acting_state.activated_epoch = 1;
        state_digest(&acting_vault, &mut acting_state);
        acting_store
            .save_state(&acting_state)
            .expect("saved acting state");
        crate::test_support::seal_sync_keys(&acting_vault, &acting_store);
        let world = Arc::new(Mutex::new(FakeSyncWorld::new(&vault_id, entries, 1)));
        {
            let mut world = world.lock().expect("world");
            world
                .tokens
                .insert(ACTING_TOKEN.into(), acting.device_id.clone());
            world.activated.insert(acting.device_id.clone(), 1);
        }
        let server = TestServer::start(handler(world.clone()));
        let instance = world.lock().expect("world").instance_key();
        let acting_client = SyncClient::for_tests(&server.base(), ACTING_TOKEN, &instance);
        let new_key = [6u8; 32];
        let prepared = crate::sync::key_change::PreparedKeyChange::default();
        let (_, recovery) = prepare_recovery(&new_key).expect("prepared");
        prepared.stage(&new_key, recovery, std::time::Instant::now());
        let path = acting_vault.path().to_path_buf();
        let changed_path = path.clone();
        *acting_vault.state.test_pause.lock().expect("pause") =
            Some(std::sync::Arc::new(move |state, point| {
                if point == "adoptionSealed" {
                    crate::application::unlock::change_master_password_in_state(
                        state,
                        &crate::release::ReleasePresence::default(),
                        &FakeEffects::new(changed_path.clone()),
                        crate::vault::ChangeMasterPasswordRequest {
                            current_password: Some(PASSWORD.to_string()),
                            recovery_kit: None,
                            new_password: NEW_PASSWORD.to_string(),
                        },
                    )
                    .expect("changed the master password");
                }
            }));

        let removed = block_on(crate::application::sync_transfer::rekey_without_in_state(
            &acting_vault.state,
            &acting_store,
            &FakeEffects::new(PathBuf::new()),
            &acting_client,
            crate::application::sync_transfer::RekeyRequest {
                prepared: &prepared,
                subject: None,
                master_password: PASSWORD,
                adopt_locally: true,
                shown_kit: None,
            },
        ));
        *acting_vault.state.test_pause.lock().expect("pause") = None;

        assert_eq!(
            removed.err().as_deref(),
            Some(crate::vault::key_proof::VAULT_CHANGED_DURING_CHECK)
        );
        assert_ne!(vault_key(&acting_vault), new_key);
        let file = sesame_core::loader::VaultLoader::read(&path).expect("vault file");
        assert!(sesame_core::api::open_vault_with_password(&file, NEW_PASSWORD).is_ok());
        assert!(sesame_core::api::open_vault_with_password(&file, PASSWORD).is_err());
    }

    #[test]
    fn a_clean_rekey_publishes_a_snapshot_a_second_device_can_read() {
        let acting_vault = TestVault::with_login("fictional-login", "https://northwind.example");
        acting_vault.seed(|payload| {
            payload.vault_name = "Fictional vault from the acting device".into();
        });
        let vault_id = vault_id_of_test_vault(&acting_vault);
        let recipient_vault = TestVault::with_login("fictional-login", "https://northwind.example");
        recipient_vault.seed(|payload| payload.vault_id = Some(vault_id.clone()));
        let scratch = Scratch::new();
        let acting_store = scratch.store();
        let acting = DeviceIdentity::generate().expect("acting identity");
        let recipient = DeviceIdentity::generate().expect("recipient identity");
        acting
            .save(&acting_store.identity_path())
            .expect("saved identity");
        let entries = labels(&vault_id, &[&acting, &recipient]);
        let mut acting_state = SyncState::new(&vault_id, &acting.device_id);
        acting_state.entries = entries.clone();
        acting_state.activated_epoch = 1;
        state_digest(&acting_vault, &mut acting_state);
        acting_store
            .save_state(&acting_state)
            .expect("saved acting state");
        crate::test_support::seal_sync_keys(&acting_vault, &acting_store);
        let world = Arc::new(Mutex::new(FakeSyncWorld::new(
            &vault_id,
            entries.clone(),
            1,
        )));
        {
            let mut world = world.lock().expect("world");
            world
                .tokens
                .insert(ACTING_TOKEN.into(), acting.device_id.clone());
            world.activated.insert(acting.device_id.clone(), 1);
        }
        let server = TestServer::start(handler(world.clone()));
        let instance = world.lock().expect("world").instance_key();
        let acting_client = SyncClient::for_tests(&server.base(), ACTING_TOKEN, &instance);
        let effects = FakeEffects::new(PathBuf::new());
        let new_key = [6u8; 32];
        let prepared = crate::sync::key_change::PreparedKeyChange::default();
        let (kit, recovery) = prepare_recovery(&new_key).expect("prepared");
        prepared.stage(&new_key, recovery, std::time::Instant::now());
        assert!(!kit.is_empty());

        block_on(crate::application::sync_transfer::rekey_without_in_state(
            &acting_vault.state,
            &acting_store,
            &effects,
            &acting_client,
            crate::application::sync_transfer::RekeyRequest {
                prepared: &prepared,
                subject: None,
                master_password: PASSWORD,
                adopt_locally: true,
                shown_kit: None,
            },
        ))
        .expect("the clean vault is rekeyed");

        assert_eq!(vault_key(&acting_vault), new_key);
        assert!(
            server
                .paths()
                .iter()
                .any(|path| path == "/v1/sync/snapshots"),
            "a clean rekey must publish under the new key"
        );
        let (published, ciphertext) = world
            .lock()
            .expect("world")
            .snapshot
            .clone()
            .expect("published snapshot");
        let published_header: Header =
            serde_json::from_value(published.clone()).expect("published header");
        let ciphertext = URL_SAFE_NO_PAD
            .decode(&ciphertext)
            .expect("ciphertext bytes");
        let opened = crate::application::sync_transfer::decrypt_remote(
            &new_key,
            &published_header,
            &URL_SAFE_NO_PAD.encode(&ciphertext),
        )
        .expect("the published snapshot opens with the new key");
        assert_eq!(opened.payload().entries.len(), 1);

        let recipient_scratch = Scratch::new();
        let recipient_store = recipient_scratch.store();
        recipient
            .save(&recipient_store.identity_path())
            .expect("saved identity");
        let mut recipient_state = SyncState::new(&vault_id, &recipient.device_id);
        recipient_state.entries = entries;
        recipient_state.activated_epoch = 1;
        state_digest(&recipient_vault, &mut recipient_state);
        recipient_store
            .save_state(&recipient_state)
            .expect("saved recipient state");
        crate::test_support::seal_sync_keys(&recipient_vault, &recipient_store);
        world
            .lock()
            .expect("world")
            .tokens
            .insert(RECIPIENT_TOKEN.into(), recipient.device_id.clone());
        world
            .lock()
            .expect("world")
            .activated
            .insert(recipient.device_id.clone(), 1);
        let recipient_client = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);

        let taken = block_on(take_new_key_in_state(
            &recipient_vault.state,
            &recipient_store,
            &effects,
            &recipient_client,
            PASSWORD.into(),
        ))
        .expect("the second device takes the new key");
        assert!(!taken.recovery_kit.is_empty());
        assert_eq!(vault_key(&recipient_vault), new_key);

        block_on(download_vault_in_state(
            &recipient_vault.state,
            &recipient_store,
            &recipient_client,
            &effects,
        ))
        .expect("the second device reads the snapshot under the new key");
        let name = {
            let session = recipient_vault.state.session.lock().expect("session lock");
            session
                .as_ref()
                .expect("unlocked")
                .open_payload()
                .expect("payload")
                .vault_name
                .clone()
        };
        assert_eq!(name, "Fictional vault from the acting device");
    }

    #[test]
    fn a_clean_rekey_retries_a_failed_first_snapshot_on_the_next_run() {
        let acting_vault = TestVault::with_login("fictional-login", "https://northwind.example");
        acting_vault.seed(|payload| {
            payload.vault_name = "Fictional vault from the acting device".into();
        });
        let vault_id = vault_id_of_test_vault(&acting_vault);
        let recipient_vault = TestVault::with_login("fictional-login", "https://northwind.example");
        recipient_vault.seed(|payload| payload.vault_id = Some(vault_id.clone()));
        let scratch = Scratch::new();
        let acting_store = scratch.store();
        let acting = DeviceIdentity::generate().expect("acting identity");
        let recipient = DeviceIdentity::generate().expect("recipient identity");
        acting
            .save(&acting_store.identity_path())
            .expect("saved identity");
        let entries = labels(&vault_id, &[&acting, &recipient]);
        let mut acting_state = SyncState::new(&vault_id, &acting.device_id);
        acting_state.entries = entries.clone();
        acting_state.activated_epoch = 1;
        state_digest(&acting_vault, &mut acting_state);
        acting_store
            .save_state(&acting_state)
            .expect("saved acting state");
        crate::test_support::seal_sync_keys(&acting_vault, &acting_store);
        let mut world = FakeSyncWorld::new(&vault_id, entries.clone(), 1);
        world
            .tokens
            .insert(ACTING_TOKEN.into(), acting.device_id.clone());
        world.activated.insert(acting.device_id.clone(), 1);
        world.fail_next_upload = true;
        let world = Arc::new(Mutex::new(world));
        let server = TestServer::start(handler(world.clone()));
        let instance = world.lock().expect("world").instance_key();
        let acting_client = SyncClient::for_tests(&server.base(), ACTING_TOKEN, &instance);
        let effects = FakeEffects::new(PathBuf::new());
        let new_key = [6u8; 32];
        let prepared = crate::sync::key_change::PreparedKeyChange::default();
        let (kit, recovery) = prepare_recovery(&new_key).expect("prepared");
        prepared.stage(&new_key, recovery, std::time::Instant::now());
        assert!(!kit.is_empty());

        block_on(crate::application::sync_transfer::rekey_without_in_state(
            &acting_vault.state,
            &acting_store,
            &effects,
            &acting_client,
            crate::application::sync_transfer::RekeyRequest {
                prepared: &prepared,
                subject: None,
                master_password: PASSWORD,
                adopt_locally: true,
                shown_kit: None,
            },
        ))
        .expect("the clean vault is rekeyed");

        assert_eq!(vault_key(&acting_vault), new_key);
        assert_eq!(
            server
                .paths()
                .iter()
                .filter(|path| path.as_str() == "/v1/sync/snapshots")
                .count(),
            1,
            "the rekey attempts its first upload"
        );
        assert!(
            world.lock().expect("world").snapshot.is_none(),
            "the first upload did not reach the service"
        );

        let local = acting_store
            .load_state()
            .expect("state")
            .expect("saved state");
        let reconnect_base = server.base();
        let reconnect_instance = instance.clone();
        let outcome = block_on(
            crate::application::sync_transfer::run_one_transfer_in_state(
                &acting_vault.state,
                &acting_store,
                &acting_client,
                &effects,
                local,
                move || {
                    let base = reconnect_base.clone();
                    let instance = reconnect_instance.clone();
                    async move { Ok(SyncClient::for_tests(&base, ACTING_TOKEN, &instance)) }
                },
            ),
        )
        .expect("the ordinary run publishes the snapshot");
        assert!(
            matches!(
                outcome,
                crate::sync::coordinator::Outcome::Uploaded { revision: 1 }
            ),
            "the ordinary run retries the upload instead of reporting that everything is current"
        );
        assert_eq!(
            server
                .paths()
                .iter()
                .filter(|path| path.as_str() == "/v1/sync/snapshots")
                .count(),
            2,
            "the second upload succeeded"
        );

        let recipient_scratch = Scratch::new();
        let recipient_store = recipient_scratch.store();
        recipient
            .save(&recipient_store.identity_path())
            .expect("saved identity");
        let mut recipient_state = SyncState::new(&vault_id, &recipient.device_id);
        recipient_state.entries = entries;
        recipient_state.activated_epoch = 1;
        state_digest(&recipient_vault, &mut recipient_state);
        recipient_store
            .save_state(&recipient_state)
            .expect("saved recipient state");
        crate::test_support::seal_sync_keys(&recipient_vault, &recipient_store);
        world
            .lock()
            .expect("world")
            .tokens
            .insert(RECIPIENT_TOKEN.into(), recipient.device_id.clone());
        world
            .lock()
            .expect("world")
            .activated
            .insert(recipient.device_id.clone(), 1);
        let recipient_client = SyncClient::for_tests(&server.base(), RECIPIENT_TOKEN, &instance);

        let taken = block_on(take_new_key_in_state(
            &recipient_vault.state,
            &recipient_store,
            &effects,
            &recipient_client,
            PASSWORD.into(),
        ))
        .expect("the second device takes the new key");
        assert!(!taken.recovery_kit.is_empty());
        assert_eq!(vault_key(&recipient_vault), new_key);

        block_on(download_vault_in_state(
            &recipient_vault.state,
            &recipient_store,
            &recipient_client,
            &effects,
        ))
        .expect("the second device reads the snapshot under the new key");
        let name = {
            let session = recipient_vault.state.session.lock().expect("session lock");
            session
                .as_ref()
                .expect("unlocked")
                .open_payload()
                .expect("payload")
                .vault_name
                .clone()
        };
        assert_eq!(name, "Fictional vault from the acting device");
    }

    struct TwoDevices {
        laptop: TestVault,
        desktop: TestVault,
        laptop_store: SyncStore,
        desktop_store: SyncStore,
        server: TestServer,
        instance: String,
        world: Arc<Mutex<FakeSyncWorld>>,
        _scratch: [Scratch; 2],
    }

    impl TwoDevices {
        fn run(
            &self,
            on_laptop: bool,
        ) -> Result<crate::sync::coordinator::Outcome, crate::sync::failure::SyncFailure> {
            let (vault, store, token) = if on_laptop {
                (&self.laptop, &self.laptop_store, ACTING_TOKEN)
            } else {
                (&self.desktop, &self.desktop_store, RECIPIENT_TOKEN)
            };
            let base = self.server.base();
            let instance = self.instance.clone();
            let client = SyncClient::for_tests(&base, token, &instance);
            let local = store.load_state().expect("state").expect("saved state");
            block_on(
                crate::application::sync_transfer::run_one_transfer_in_state(
                    &vault.state,
                    store,
                    &client,
                    &FakeEffects::new(PathBuf::new()),
                    local,
                    move || {
                        let base = base.clone();
                        let instance = instance.clone();
                        async move { Ok(SyncClient::for_tests(&base, token, &instance)) }
                    },
                ),
            )
        }

        fn uploads(&self) -> usize {
            self.server
                .paths()
                .iter()
                .filter(|path| path.as_str() == "/v1/sync/snapshots")
                .count()
        }
    }

    fn login_of(vault: &TestVault) -> crate::vault::VaultEntry {
        let session = vault.state.session.lock().expect("session lock");
        session
            .as_ref()
            .expect("unlocked")
            .open_payload()
            .expect("payload")
            .entries
            .iter()
            .find(|entry| entry.id == "fictional-login")
            .expect("shared login")
            .clone()
    }

    fn vault_name_of(vault: &TestVault) -> String {
        let session = vault.state.session.lock().expect("session lock");
        session
            .as_ref()
            .expect("unlocked")
            .open_payload()
            .expect("payload")
            .vault_name
            .clone()
    }

    fn two_synced_devices() -> TwoDevices {
        synced_devices_with(&[])
    }

    fn synced_devices_with(others: &[&DeviceIdentity]) -> TwoDevices {
        use crate::sync::coordinator::Outcome;

        let laptop = TestVault::with_login("fictional-login", "https://northwind.example");
        let vault_id = vault_id_of_test_vault(&laptop);
        let desktop = TestVault::with_login("fictional-other", "https://contoso.example");
        let (key, payload) = {
            let session = laptop.state.session.lock().expect("session lock");
            let unlocked = session.as_ref().expect("unlocked");
            (
                unlocked.expose_vault_key(|key| Ok(*key)).expect("key"),
                unlocked.open_payload().expect("payload").clone(),
            )
        };
        {
            let mut session = desktop.state.session.lock().expect("session lock");
            adopt_with(
                session.as_mut().expect("unlocked"),
                &key,
                payload,
                PASSWORD,
                None,
                &no_identity(),
            )
            .expect("the desktop holds the same vault");
        }
        let scratch = [Scratch::new(), Scratch::new()];
        let laptop_store = scratch[0].store();
        let desktop_store = scratch[1].store();
        let laptop_identity = DeviceIdentity::generate().expect("laptop identity");
        let desktop_identity = DeviceIdentity::generate().expect("desktop identity");
        laptop_identity
            .save(&laptop_store.identity_path())
            .expect("saved identity");
        desktop_identity
            .save(&desktop_store.identity_path())
            .expect("saved identity");
        let members: Vec<&DeviceIdentity> = [&laptop_identity, &desktop_identity]
            .into_iter()
            .chain(others.iter().copied())
            .collect();
        let entries = labels(&vault_id, &members);
        let mut laptop_state = SyncState::new(&vault_id, &laptop_identity.device_id);
        laptop_state.entries = entries.clone();
        laptop_state.activated_epoch = 1;
        laptop_store
            .save_state(&laptop_state)
            .expect("laptop state");
        crate::test_support::seal_sync_keys(&laptop, &laptop_store);
        let mut desktop_state = SyncState::new(&vault_id, &desktop_identity.device_id);
        desktop_state.entries = entries.clone();
        desktop_state.activated_epoch = 1;
        state_digest(&desktop, &mut desktop_state);
        desktop_store
            .save_state(&desktop_state)
            .expect("desktop state");
        crate::test_support::seal_sync_keys(&desktop, &desktop_store);
        let mut world = FakeSyncWorld::new(&vault_id, entries, 1);
        world
            .tokens
            .insert(ACTING_TOKEN.into(), laptop_identity.device_id.clone());
        world
            .tokens
            .insert(RECIPIENT_TOKEN.into(), desktop_identity.device_id.clone());
        world.activated.insert(laptop_identity.device_id.clone(), 1);
        world
            .activated
            .insert(desktop_identity.device_id.clone(), 1);
        let instance = world.instance_key();
        let world = Arc::new(Mutex::new(world));
        let server = TestServer::start(handler(world.clone()));
        let devices = TwoDevices {
            laptop,
            desktop,
            laptop_store,
            desktop_store,
            server,
            instance,
            world,
            _scratch: scratch,
        };
        assert_eq!(devices.run(true), Ok(Outcome::Uploaded { revision: 1 }));
        assert_eq!(devices.run(false), Ok(Outcome::Downloaded { revision: 1 }));
        assert_eq!(devices.run(true), Ok(Outcome::AlreadyCurrent));
        assert_eq!(devices.run(false), Ok(Outcome::AlreadyCurrent));
        devices
    }

    #[test]
    fn two_devices_that_only_used_the_vault_while_apart_sync_without_a_conflict() {
        use crate::sync::coordinator::Outcome;

        let devices = two_synced_devices();
        crate::application::logins::record_item_use_in_state(
            &devices.laptop.state,
            "fictional-login",
        )
        .expect("laptop use");
        crate::application::logins::record_item_use_in_state(
            &devices.desktop.state,
            "fictional-login",
        )
        .expect("desktop use");
        devices.desktop.seed(|payload| {
            payload.entries[0].last_used_at = Some(4_000_000_000);
        });

        assert_eq!(devices.run(true), Ok(Outcome::AlreadyCurrent));
        assert_eq!(devices.run(false), Ok(Outcome::AlreadyCurrent));
        assert_eq!(devices.run(true), Ok(Outcome::AlreadyCurrent));
        assert_eq!(devices.uploads(), 1, "use alone never uploads");
        assert!(login_of(&devices.laptop).last_used_at.is_some());
        assert_eq!(
            login_of(&devices.desktop).last_used_at,
            Some(4_000_000_000),
            "each device keeps its own use times"
        );
    }

    #[test]
    fn an_update_unlocked_during_a_run_upgrades_its_digest_so_a_copy_does_not_upload() {
        use crate::sync::coordinator::{Coordinator, Outcome, Phase};

        let devices = two_synced_devices();
        let unlock_laptop = |coordinator: &Coordinator| {
            devices.laptop.state.lock_for_lifecycle().expect("locked");
            crate::application::lifecycle::unlock_vault_in_state(
                &devices.laptop.state,
                &crate::release::ReleasePresence::default(),
                &FakeEffects::with_sync(
                    devices.laptop.path().to_path_buf(),
                    devices._scratch[0].path.clone(),
                    coordinator.clone(),
                ),
                zeroize::Zeroizing::new(PASSWORD.to_string()),
            )
            .expect("unlocked");
        };
        let stored_digest = || {
            devices
                .laptop_store
                .load_state()
                .expect("state")
                .expect("saved state")
                .payload_digest
        };
        unlock_laptop(&Coordinator::new());
        let mut earlier = devices
            .laptop_store
            .load_state()
            .expect("state")
            .expect("saved state");
        state_digest(&devices.laptop, &mut earlier);
        devices
            .laptop_store
            .save_state(&earlier)
            .expect("state written by the earlier version");
        devices.laptop.state.lock_for_lifecycle().expect("locked");
        let coordinator = Coordinator::new();
        assert!(coordinator.begin());

        let stopped = devices.run(true);
        assert_eq!(stopped, Err(crate::sync::failure::SyncFailure::locked()));
        unlock_laptop(&coordinator);
        assert_eq!(
            stored_digest(),
            earlier.payload_digest,
            "the unlock found a run in progress"
        );
        crate::application::sync_transfer::finish_run_in_state(
            &devices.laptop.state,
            Some(&devices.laptop_store),
            &coordinator,
            stopped,
        );
        assert_eq!(coordinator.status().phase, Phase::Paused);
        assert_ne!(stored_digest(), earlier.payload_digest);

        crate::application::logins::record_item_use_in_state(
            &devices.laptop.state,
            "fictional-login",
        )
        .expect("laptop use");
        assert!(coordinator.begin());
        assert_eq!(devices.run(true), Ok(Outcome::AlreadyCurrent));
        coordinator.finish(Outcome::AlreadyCurrent);
        assert_eq!(devices.uploads(), 1, "copying a password uploads nothing");
    }

    #[test]
    fn an_edit_on_one_device_and_use_on_the_other_download_without_a_conflict() {
        use crate::sync::coordinator::Outcome;

        let devices = two_synced_devices();
        devices.laptop.seed(|payload| {
            payload.vault_name = "Fictional vault renamed on the laptop".into();
        });
        crate::application::logins::record_item_use_in_state(
            &devices.desktop.state,
            "fictional-login",
        )
        .expect("desktop use");
        let used_at = login_of(&devices.desktop)
            .last_used_at
            .expect("recorded use");

        assert_eq!(devices.run(false), Ok(Outcome::AlreadyCurrent));
        assert_eq!(devices.run(true), Ok(Outcome::Uploaded { revision: 2 }));
        assert_eq!(devices.run(false), Ok(Outcome::Downloaded { revision: 2 }));
        assert_eq!(
            vault_name_of(&devices.desktop),
            "Fictional vault renamed on the laptop"
        );
        assert_eq!(
            login_of(&devices.desktop).last_used_at,
            Some(used_at),
            "the download keeps the newer use time recorded here"
        );
        assert_eq!(devices.run(false), Ok(Outcome::AlreadyCurrent));
        assert_eq!(devices.uploads(), 2);
    }

    #[test]
    fn an_edit_on_one_device_keeps_the_newer_use_time_it_carries() {
        use crate::sync::coordinator::Outcome;

        let devices = two_synced_devices();
        devices.desktop.seed(|payload| {
            payload.entries[0].last_used_at = Some(1_000);
        });
        devices.laptop.seed(|payload| {
            payload.entries[0].last_used_at = Some(2_000);
            payload.entries[0].title = "Northwind edited on the laptop".into();
        });

        assert_eq!(devices.run(true), Ok(Outcome::Uploaded { revision: 2 }));
        assert_eq!(devices.run(false), Ok(Outcome::Downloaded { revision: 2 }));
        let login = login_of(&devices.desktop);
        assert_eq!(login.title, "Northwind edited on the laptop");
        assert_eq!(login.last_used_at, Some(2_000));
    }

    #[test]
    fn edits_on_both_devices_still_conflict() {
        use crate::sync::coordinator::Outcome;

        let devices = two_synced_devices();
        devices.laptop.seed(|payload| {
            payload.vault_name = "Fictional vault renamed on the laptop".into();
        });
        devices.desktop.seed(|payload| {
            payload.entries[0].username = "fictional-user-edited-on-the-desktop".into();
        });

        assert_eq!(devices.run(true), Ok(Outcome::Uploaded { revision: 2 }));
        assert_eq!(
            devices.run(false),
            Err(crate::sync::failure::SyncFailure::conflict(2))
        );
        assert_eq!(devices.uploads(), 2, "the conflicting side uploads nothing");
        assert_eq!(
            login_of(&devices.desktop).username,
            "fictional-user-edited-on-the-desktop",
            "a conflict leaves the local edit in place"
        );
    }

    fn recovery_copies(store: &SyncStore) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(store.backup_dir()) else {
            return Vec::new();
        };
        let mut found: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().and_then(|value| value.to_str()) == Some("sesame"))
            .collect();
        found.sort();
        found
    }

    fn copies_added(store: &SyncStore, before: &[PathBuf]) -> Vec<PathBuf> {
        recovery_copies(store)
            .into_iter()
            .filter(|path| !before.contains(path))
            .collect()
    }

    fn entry_ids(vault: &TestVault) -> Vec<String> {
        let session = vault.state.session.lock().expect("session lock");
        session
            .as_ref()
            .expect("unlocked")
            .open_payload()
            .expect("payload")
            .entries
            .iter()
            .map(|entry| entry.id.clone())
            .collect()
    }

    fn laptop_empties_the_vault(devices: &TwoDevices) {
        use crate::sync::coordinator::Outcome;

        devices.laptop.seed(|payload| payload.entries.clear());
        assert_eq!(devices.run(true), Ok(Outcome::Uploaded { revision: 2 }));
    }

    #[test]
    fn an_automatic_download_saves_the_vault_it_replaces_before_replacing_it() {
        use crate::sync::coordinator::Outcome;

        let devices = two_synced_devices();
        let before = recovery_copies(&devices.desktop_store);
        let replaced = entry_ids(&devices.desktop);
        assert!(!replaced.is_empty());
        laptop_empties_the_vault(&devices);

        assert_eq!(devices.run(false), Ok(Outcome::Downloaded { revision: 2 }));

        assert!(entry_ids(&devices.desktop).is_empty());
        let added = copies_added(&devices.desktop_store, &before);
        assert_eq!(added.len(), 1, "one copy before the replacement");
        let name = added[0]
            .file_name()
            .expect("file name")
            .to_string_lossy()
            .into_owned();
        assert!(name.contains("-this-device-1-"), "{name}");
        let copy =
            crate::sync::conflict_backup::read_verified(&added[0], &vault_key(&devices.desktop))
                .expect("the copy opens with the vault key");
        assert_eq!(copy.revision, 1);
        let kept: Vec<String> = copy
            .payload
            .payload()
            .entries
            .iter()
            .map(|entry| entry.id.clone())
            .collect();
        assert_eq!(kept, replaced, "the copy holds the vault as it was");
    }

    fn desktop_client(devices: &TwoDevices) -> SyncClient {
        SyncClient::for_tests(&devices.server.base(), RECIPIENT_TOKEN, &devices.instance)
    }

    fn assert_scan_stopped_before_approvals(effects: &FakeEffects) {
        let calls = effects.calls();
        let stopped = calls
            .iter()
            .position(|call| *call == Effect::CancelBreachScan)
            .expect("the running scan stops");
        assert_eq!(
            calls.get(stopped + 1),
            Some(&Effect::EmitBreachScanFinished)
        );
        let approvals = calls
            .iter()
            .position(|call| *call == Effect::CancelPendingApprovals)
            .expect("pending approvals end");
        assert!(stopped < approvals, "{calls:?}");
    }

    #[test]
    fn a_download_stops_the_breach_scan_of_the_vault_it_replaces() {
        let devices = two_synced_devices();
        laptop_empties_the_vault(&devices);
        let effects = FakeEffects::new(PathBuf::new());

        block_on(download_vault_in_state(
            &devices.desktop.state,
            &devices.desktop_store,
            &desktop_client(&devices),
            &effects,
        ))
        .expect("downloaded");

        assert!(entry_ids(&devices.desktop).is_empty());
        assert_scan_stopped_before_approvals(&effects);
    }

    #[test]
    fn keeping_the_other_device_stops_the_breach_scan_of_the_vault_it_replaces() {
        let devices = two_synced_devices();
        laptop_empties_the_vault(&devices);
        devices.desktop.seed(|payload| {
            payload.vault_name = "Fictional edit on the desktop".into();
        });
        let effects = FakeEffects::new(PathBuf::new());
        let presence = crate::test_support::granted_presence(&devices.desktop);

        block_on(resolve_conflict_in_state(
            &devices.desktop.state,
            &presence,
            &devices.desktop_store,
            &effects,
            &desktop_client(&devices),
            "other".into(),
        ))
        .expect("resolved");

        assert!(entry_ids(&devices.desktop).is_empty());
        assert_scan_stopped_before_approvals(&effects);
    }

    #[test]
    fn a_download_that_cannot_save_a_recovery_copy_changes_nothing() {
        let devices = two_synced_devices();
        laptop_empties_the_vault(&devices);
        let directory = devices.desktop_store.backup_dir();
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::write(&directory, b"not a folder").expect("blocking file");
        let vault_bytes = std::fs::read(devices.desktop.path()).expect("vault bytes");
        let state = devices.desktop_store.load_state().expect("state");
        let replaced = entry_ids(&devices.desktop);

        let refused = devices.run(false);

        assert_eq!(
            refused,
            Err(crate::sync::failure::SyncFailure::local(
                "Sesame could not create the recovery copy folder."
            ))
        );
        assert_eq!(
            std::fs::read(devices.desktop.path()).expect("vault bytes"),
            vault_bytes
        );
        assert_eq!(entry_ids(&devices.desktop), replaced);
        assert_eq!(devices.desktop_store.load_state().expect("state"), state);
    }

    #[test]
    fn a_vault_whose_recovery_kit_was_never_verified_is_not_replaced_without_a_copy() {
        let devices = two_synced_devices();
        laptop_empties_the_vault(&devices);
        {
            let mut session = devices.desktop.state.session.lock().expect("session lock");
            session.as_mut().expect("unlocked").setup_complete = false;
        }
        let before = recovery_copies(&devices.desktop_store);
        let replaced = entry_ids(&devices.desktop);

        assert_eq!(
            devices.run(false),
            Err(crate::sync::failure::SyncFailure::local(
                "Verify your recovery kit before creating recovery copies."
            ))
        );
        assert_eq!(entry_ids(&devices.desktop), replaced);
        assert_eq!(recovery_copies(&devices.desktop_store), before);
    }

    #[test]
    fn a_run_that_replaces_nothing_writes_no_recovery_copy() {
        use crate::sync::coordinator::Outcome;

        let devices = two_synced_devices();
        let before = recovery_copies(&devices.desktop_store);

        assert_eq!(devices.run(false), Ok(Outcome::AlreadyCurrent));
        devices.laptop.seed(|payload| {
            payload.vault_name = "Fictional vault renamed on the laptop".into();
        });
        devices.desktop.seed(|payload| {
            payload.entries[0].username = "fictional-user-edited-on-the-desktop".into();
        });
        assert_eq!(devices.run(true), Ok(Outcome::Uploaded { revision: 2 }));
        assert_eq!(
            devices.run(false),
            Err(crate::sync::failure::SyncFailure::conflict(2))
        );

        assert_eq!(recovery_copies(&devices.desktop_store), before);
    }

    #[test]
    fn copies_stay_within_the_limit_and_the_new_one_is_kept() {
        use crate::sync::coordinator::Outcome;

        let devices = two_synced_devices();
        let directory = devices.desktop_store.backup_dir();
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("copy folder");
        let limit = crate::sync::conflict_backup::MAX_BACKUPS;
        for index in 0..limit {
            let path = directory.join(format!("old-{index:02}.sesame"));
            let file = std::fs::File::create(&path).expect("old copy");
            file.set_modified(
                std::time::SystemTime::now()
                    - std::time::Duration::from_secs(3_600 + index as u64 * 60),
            )
            .expect("aged copy");
        }
        let before = recovery_copies(&devices.desktop_store);
        laptop_empties_the_vault(&devices);

        assert_eq!(devices.run(false), Ok(Outcome::Downloaded { revision: 2 }));

        let after = recovery_copies(&devices.desktop_store);
        assert_eq!(after.len(), limit);
        assert_eq!(copies_added(&devices.desktop_store, &before).len(), 1);
        assert!(
            !after.contains(&directory.join(format!("old-{:02}.sesame", limit - 1))),
            "the oldest copy makes room"
        );
    }

    #[test]
    fn a_download_cut_off_after_the_copy_is_finished_by_the_next_run() {
        use crate::sync::coordinator::Outcome;

        let devices = two_synced_devices();
        laptop_empties_the_vault(&devices);
        let before = recovery_copies(&devices.desktop_store);
        let state = devices.desktop_store.load_state().expect("state");
        let replaced = entry_ids(&devices.desktop);
        let blocked = devices.desktop_store.backup_dir().join("blocked");
        let original = {
            std::fs::create_dir_all(devices.desktop_store.backup_dir()).expect("copy folder");
            std::fs::write(&blocked, b"not a directory").expect("blocking file");
            let mut session = devices.desktop.state.session.lock().expect("session lock");
            let unlocked = session.as_mut().expect("unlocked");
            std::mem::replace(&mut unlocked.path, blocked.join("vault.sesame"))
        };

        assert!(devices.run(false).is_err());
        assert_eq!(entry_ids(&devices.desktop), replaced);
        assert_eq!(copies_added(&devices.desktop_store, &before).len(), 1);
        assert_eq!(devices.desktop_store.load_state().expect("state"), state);

        {
            let mut session = devices.desktop.state.session.lock().expect("session lock");
            session.as_mut().expect("unlocked").path = original;
        }
        std::fs::remove_file(&blocked).expect("unblocked");
        assert_eq!(devices.run(false), Ok(Outcome::Downloaded { revision: 2 }));
        assert!(entry_ids(&devices.desktop).is_empty());
        assert_eq!(copies_added(&devices.desktop_store, &before).len(), 2);
    }

    fn posted_checkpoints(devices: &TwoDevices) -> Vec<crate::sync::checkpoint::Checkpoint> {
        devices
            .server
            .requests()
            .into_iter()
            .filter(|request| request.method == "POST" && request.path == "/v1/sync/checkpoints")
            .map(|request| {
                let body: Value = serde_json::from_slice(&request.body).expect("checkpoint body");
                serde_json::from_value(body["checkpoint"].clone()).expect("checkpoint")
            })
            .collect()
    }

    fn roll_the_service_back_to_revision_one(devices: &TwoDevices) {
        use crate::sync::coordinator::Outcome;

        devices.laptop.seed(|payload| {
            payload.vault_name = "Fictional vault renamed on the laptop".into();
        });
        assert_eq!(devices.run(true), Ok(Outcome::Uploaded { revision: 2 }));
        assert_eq!(devices.run(false), Ok(Outcome::Downloaded { revision: 2 }));
        let mut world = devices.world.lock().expect("world");
        world.revision = 1;
        world.headers.truncate(1);
    }

    #[test]
    fn a_device_that_finds_the_service_behind_it_leaves_its_own_signed_checkpoint() {
        let devices = two_synced_devices();
        roll_the_service_back_to_revision_one(&devices);
        let before = posted_checkpoints(&devices).len();
        let applied = devices
            .desktop_store
            .load_state()
            .expect("state")
            .expect("saved state");

        let halted = devices.run(false).expect_err("a rollback is a fork");

        assert!(
            matches!(halted, crate::sync::failure::SyncFailure::Fork(_)),
            "{halted:?}"
        );
        let posted = posted_checkpoints(&devices);
        assert_eq!(posted.len(), before + 1, "one checkpoint as evidence");
        let evidence = posted.last().expect("evidence");
        let identity = devices
            .desktop_store
            .this_identity(&devices.desktop.state)
            .expect("identity");
        assert_eq!(evidence.device_id, identity.device_id);
        evidence
            .verify_signature(&URL_SAFE_NO_PAD.encode(identity.signing_public_key()))
            .expect("signed by this device");
        let head = applied.head.as_ref().expect("applied head");
        assert_eq!(evidence.header_revision, 2);
        assert_eq!(evidence.header_digest, head.digest());
        let list = applied.list().expect("list");
        assert_eq!(evidence.device_list_index, list.head());
        assert_eq!(evidence.device_list_digest, list.head_digest());
    }

    #[test]
    fn a_device_whose_missed_history_is_gone_leaves_its_own_signed_checkpoint() {
        use crate::sync::coordinator::Outcome;

        let devices = two_synced_devices();
        for (revision, name) in [
            (2, "Fictional vault, second name"),
            (3, "Fictional vault, third name"),
            (4, "Fictional vault, fourth name"),
        ] {
            devices.laptop.seed(|payload| {
                payload.vault_name = name.into();
            });
            assert_eq!(devices.run(true), Ok(Outcome::Uploaded { revision }));
        }
        devices
            .world
            .lock()
            .expect("world")
            .headers
            .retain(|header| {
                let revision = header["revision"].as_u64().unwrap_or(0);
                revision == 1 || revision == 4
            });
        let before = posted_checkpoints(&devices).len();
        let applied = devices
            .desktop_store
            .load_state()
            .expect("state")
            .expect("saved state");

        let halted = devices
            .run(false)
            .expect_err("the history cannot be checked");

        assert_eq!(
            String::from(halted),
            crate::application::sync::HISTORY_NOT_KEPT
        );
        let posted = posted_checkpoints(&devices);
        assert_eq!(posted.len(), before + 1, "one checkpoint as evidence");
        let evidence = posted.last().expect("evidence");
        let identity = devices
            .desktop_store
            .this_identity(&devices.desktop.state)
            .expect("identity");
        assert_eq!(evidence.device_id, identity.device_id);
        evidence
            .verify_signature(&URL_SAFE_NO_PAD.encode(identity.signing_public_key()))
            .expect("signed by this device");
        let head = applied.head.as_ref().expect("applied head");
        assert_eq!(evidence.header_revision, 1);
        assert_eq!(evidence.header_digest, head.digest());
    }

    #[test]
    fn a_failure_that_is_not_a_fork_leaves_no_evidence_checkpoint() {
        use crate::sync::coordinator::Outcome;

        let devices = two_synced_devices();
        devices.laptop.seed(|payload| {
            payload.vault_name = "Fictional vault renamed on the laptop".into();
        });
        assert_eq!(devices.run(true), Ok(Outcome::Uploaded { revision: 2 }));
        let before = posted_checkpoints(&devices).len();
        let directory = devices.desktop_store.backup_dir();
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::write(&directory, b"not a folder").expect("blocking file");

        let halted = devices.run(false).expect_err("no recovery copy");

        assert!(!matches!(
            halted,
            crate::sync::failure::SyncFailure::Fork(_)
        ));
        assert_eq!(posted_checkpoints(&devices).len(), before);
    }

    #[test]
    fn no_evidence_checkpoint_while_a_key_change_is_unfinished_or_the_device_is_not_activated() {
        let devices = two_synced_devices();
        roll_the_service_back_to_revision_one(&devices);
        let before = posted_checkpoints(&devices).len();
        std::fs::write(
            devices.desktop_store.journal_path(),
            b"fictional unfinished change",
        )
        .expect("journal");

        assert!(devices.run(false).is_err());
        assert_eq!(posted_checkpoints(&devices).len(), before);

        std::fs::remove_file(devices.desktop_store.journal_path()).expect("journal removed");
        let desktop_id = devices
            .desktop_store
            .this_identity(&devices.desktop.state)
            .expect("identity")
            .device_id;
        devices
            .world
            .lock()
            .expect("world")
            .activated
            .insert(desktop_id, 0);
        assert!(devices.run(false).is_err());
        assert_eq!(posted_checkpoints(&devices).len(), before);
    }

    #[test]
    fn an_evidence_checkpoint_is_recorded_on_the_saved_state_and_keeps_its_upload_marker() {
        let devices = two_synced_devices();
        let before = devices
            .desktop_store
            .load_state()
            .expect("state")
            .expect("saved state");
        let mut uploading = before.clone();
        uploading.last_checkpoint = None;
        uploading.pending_upload = Some(crate::sync::state::PendingUpload {
            header: before.head.clone().expect("head"),
            payload_digest: "fictional-upload-digest".into(),
        });
        devices
            .desktop_store
            .save_state(&uploading)
            .expect("marker saved");
        let client =
            SyncClient::for_tests(&devices.server.base(), RECIPIENT_TOKEN, &devices.instance);
        let server = block_on(client.state()).expect("server state");

        block_on(
            crate::application::sync_transfer::leave_evidence_after_fork_in_state(
                &devices.desktop.state,
                &devices.desktop_store,
                &client,
                &before,
                &server,
            ),
        );

        let saved = devices
            .desktop_store
            .load_state()
            .expect("state")
            .expect("saved state");
        assert_eq!(saved.pending_upload, uploading.pending_upload);
        assert!(saved.last_checkpoint.is_some());
        let mut expected = uploading.clone();
        expected.last_checkpoint = saved.last_checkpoint.clone();
        assert_eq!(saved, expected, "only the checkpoint record changes");
    }

    #[test]
    fn a_refused_evidence_checkpoint_keeps_the_fork_error_and_the_stored_record() {
        let devices = two_synced_devices();
        roll_the_service_back_to_revision_one(&devices);
        let stored = devices
            .desktop_store
            .load_state()
            .expect("state")
            .expect("saved state")
            .last_checkpoint;
        devices.world.lock().expect("world").refuse_checkpoints = true;

        let halted = devices.run(false).expect_err("a rollback is a fork");

        assert!(matches!(halted, crate::sync::failure::SyncFailure::Fork(_)));
        assert_eq!(
            devices
                .desktop_store
                .load_state()
                .expect("state")
                .expect("saved state")
                .last_checkpoint,
            stored
        );
    }

    #[test]
    fn a_master_password_change_on_one_device_leaves_the_vault_readable_on_the_other() {
        use crate::sync::coordinator::Outcome;

        let devices = two_synced_devices();
        let data_dir = devices
            .laptop_store
            .state_path()
            .parent()
            .expect("data folder")
            .to_path_buf();
        let effects = FakeEffects::new(devices.laptop.path().to_path_buf()).syncing(data_dir);

        let changed = crate::application::unlock::change_master_password_in_state(
            &devices.laptop.state,
            &crate::release::ReleasePresence::default(),
            &effects,
            crate::vault::ChangeMasterPasswordRequest {
                current_password: Some(PASSWORD.to_string()),
                recovery_kit: Some(devices.laptop.recovery_kit.clone()),
                new_password: "fictional new master password 4471".to_string(),
            },
        )
        .expect("changed");
        assert!(!changed.key_changed);
        devices.laptop.seed(|payload| {
            payload.vault_name = "Fictional vault renamed after the change".into();
        });

        assert_eq!(devices.run(true), Ok(Outcome::Uploaded { revision: 2 }));
        assert_eq!(devices.run(false), Ok(Outcome::Downloaded { revision: 2 }));
        assert_eq!(
            vault_name_of(&devices.desktop),
            "Fictional vault renamed after the change"
        );
    }

    const NEW_PASSWORD: &str = "fictional new master password 4471";

    fn opens_the_vault_file(
        vault: &TestVault,
        credential: sesame_core::loader::Credential<'_>,
    ) -> bool {
        sesame_core::loader::VaultLoader::read(vault.path())
            .and_then(|file| sesame_core::loader::VaultLoader::authenticate(&file, credential))
            .is_ok()
    }

    struct PasswordAndKeyChange {
        devices: TwoDevices,
        effects_dir: PathBuf,
        prepared: crate::sync::key_change::PreparedKeyChange,
        kit: String,
    }

    impl PasswordAndKeyChange {
        fn staged() -> Self {
            let devices = two_synced_devices();
            let effects_dir = devices
                .laptop_store
                .state_path()
                .parent()
                .expect("data folder")
                .to_path_buf();
            let prepared = crate::sync::key_change::PreparedKeyChange::default();
            let kit = crate::application::sync::prepare_key_change_in_state(
                &devices.laptop.state,
                &devices.laptop_store,
                &prepared,
                PASSWORD,
            )
            .expect("staged")
            .recovery_kit;
            Self {
                devices,
                effects_dir,
                prepared,
                kit,
            }
        }

        fn effects(&self) -> FakeEffects<'static> {
            FakeEffects::new(self.devices.laptop.path().to_path_buf())
                .syncing(self.effects_dir.clone())
        }

        fn change_the_password(
            &self,
        ) -> crate::vault::VaultResult<crate::vault::ChangeMasterPasswordResult> {
            crate::application::unlock::change_master_password_before_a_key_change_in_state(
                &self.devices.laptop.state,
                &crate::release::ReleasePresence::default(),
                &self.effects(),
                &self.prepared,
                crate::vault::ChangeMasterPasswordRequest {
                    current_password: Some(PASSWORD.to_string()),
                    recovery_kit: Some(self.devices.laptop.recovery_kit.clone()),
                    new_password: NEW_PASSWORD.to_string(),
                },
                &self.kit,
            )
        }

        fn change_the_key(&self, base: &str) -> Result<(), String> {
            self.change_the_key_with(base, NEW_PASSWORD)
        }

        fn change_the_key_with(&self, base: &str, master_password: &str) -> Result<(), String> {
            let client = SyncClient::for_tests(base, ACTING_TOKEN, &self.devices.instance);
            block_on(crate::application::sync_transfer::rekey_without_in_state(
                &self.devices.laptop.state,
                &self.devices.laptop_store,
                &self.effects(),
                &client,
                crate::application::sync_transfer::RekeyRequest {
                    prepared: &self.prepared,
                    subject: None,
                    master_password,
                    adopt_locally: true,
                    shown_kit: Some(&self.kit),
                },
            ))
        }
    }

    #[test]
    fn one_recovery_kit_opens_the_vault_after_the_password_change_and_after_the_key_change() {
        use sesame_core::loader::Credential;

        let change = PasswordAndKeyChange::staged();
        let old_kit = change.devices.laptop.recovery_kit.clone();
        let old_key = vault_key(&change.devices.laptop);

        let changed = change.change_the_password().expect("password changed");

        assert_eq!(changed.recovery_kit, change.kit, "the kit shown first");
        assert!(!changed.key_changed);
        assert_eq!(vault_key(&change.devices.laptop), old_key);
        let laptop = &change.devices.laptop;
        assert!(opens_the_vault_file(
            laptop,
            Credential::RecoveryKit(&change.kit)
        ));
        assert!(opens_the_vault_file(
            laptop,
            Credential::MasterPassword(NEW_PASSWORD)
        ));
        assert!(!opens_the_vault_file(
            laptop,
            Credential::RecoveryKit(&old_kit)
        ));
        assert!(!opens_the_vault_file(
            laptop,
            Credential::MasterPassword(PASSWORD)
        ));

        change
            .change_the_key(&change.devices.server.base())
            .expect("key changed");

        assert_ne!(vault_key(laptop), old_key);
        assert!(opens_the_vault_file(
            laptop,
            Credential::RecoveryKit(&change.kit)
        ));
        assert!(opens_the_vault_file(
            laptop,
            Credential::MasterPassword(NEW_PASSWORD)
        ));
        assert!(!opens_the_vault_file(
            laptop,
            Credential::RecoveryKit(&old_kit)
        ));
        assert!(!opens_the_vault_file(
            laptop,
            Credential::MasterPassword(PASSWORD)
        ));
        assert!(!change.prepared.is_staged());
    }

    #[test]
    fn a_key_change_the_service_refuses_keeps_the_new_password_and_kit_and_can_be_tried_again() {
        use sesame_core::loader::Credential;

        let change = PasswordAndKeyChange::staged();
        let old_key = vault_key(&change.devices.laptop);
        change.change_the_password().expect("password changed");
        let inner = handler(change.devices.world.clone());
        let refusing = TestServer::start(move |request: &Recorded| {
            if request.path == "/v1/sync/devices/rotate" {
                Reply::json(409, &json!({"error":{"code":"sync_conflict"}}))
            } else {
                inner(request)
            }
        });

        assert!(change.change_the_key(&refusing.base()).is_err());

        let laptop = &change.devices.laptop;
        assert_eq!(vault_key(laptop), old_key, "the vault key did not change");
        assert!(opens_the_vault_file(
            laptop,
            Credential::RecoveryKit(&change.kit)
        ));
        assert!(opens_the_vault_file(
            laptop,
            Credential::MasterPassword(NEW_PASSWORD)
        ));
        assert!(!change.devices.laptop_store.pending_key_change());
        assert_eq!(
            change
                .prepared
                .staged_kit(std::time::Instant::now())
                .expect("still staged")
                .as_str(),
            change.kit
        );

        change
            .change_the_key(&change.devices.server.base())
            .expect("the second try changes the key");
        assert_ne!(vault_key(laptop), old_key);
        assert!(opens_the_vault_file(
            laptop,
            Credential::RecoveryKit(&change.kit)
        ));
    }

    #[test]
    fn a_kit_staged_after_the_one_the_person_saved_stops_both_changes() {
        use sesame_core::loader::Credential;

        let change = PasswordAndKeyChange::staged();
        let old_kit = change.devices.laptop.recovery_kit.clone();
        let old_key = vault_key(&change.devices.laptop);
        let later_kit = crate::application::sync::prepare_key_change_in_state(
            &change.devices.laptop.state,
            &change.devices.laptop_store,
            &change.prepared,
            PASSWORD,
        )
        .expect("staged again")
        .recovery_kit;
        assert_ne!(later_kit, change.kit);
        let before = std::fs::read(change.devices.laptop.path()).expect("vault bytes");

        assert_eq!(
            change.change_the_password().err().as_deref(),
            Some(crate::sync::key_change::KIT_REPLACED)
        );
        assert_eq!(
            change
                .change_the_key_with(&change.devices.server.base(), PASSWORD)
                .err()
                .as_deref(),
            Some(crate::sync::key_change::KIT_REPLACED)
        );

        let laptop = &change.devices.laptop;
        assert_eq!(std::fs::read(laptop.path()).expect("vault bytes"), before);
        assert_eq!(vault_key(laptop), old_key);
        assert!(opens_the_vault_file(
            laptop,
            Credential::MasterPassword(PASSWORD)
        ));
        assert!(opens_the_vault_file(
            laptop,
            Credential::RecoveryKit(&old_kit)
        ));
        assert!(change.prepared.still_shows(&later_kit));
    }

    #[test]
    fn a_kit_staged_while_the_password_change_runs_stops_it_before_anything_is_written() {
        let change = PasswordAndKeyChange::staged();
        let before = std::fs::read(change.devices.laptop.path()).expect("vault bytes");
        let prepared = std::sync::Arc::new(crate::sync::key_change::PreparedKeyChange::default());
        prepared.stage_with_kit(
            &[8u8; 32],
            crate::sync::key_change::fictional_recovery(),
            &change.kit,
            std::time::Instant::now(),
        );
        let racing = prepared.clone();
        *change
            .devices
            .laptop
            .state
            .test_pause
            .lock()
            .expect("pause") = Some(std::sync::Arc::new(move |_, point| {
            if point == "passwordChangeDerived" {
                racing.stage_with_kit(
                    &[9u8; 32],
                    crate::sync::key_change::fictional_recovery(),
                    "FICTI-ONALK-ITAAA-BBBBB-CCCCC",
                    std::time::Instant::now(),
                );
            }
        }));

        let result =
            crate::application::unlock::change_master_password_before_a_key_change_in_state(
                &change.devices.laptop.state,
                &crate::release::ReleasePresence::default(),
                &change.effects(),
                &prepared,
                crate::vault::ChangeMasterPasswordRequest {
                    current_password: Some(PASSWORD.to_string()),
                    recovery_kit: Some(change.devices.laptop.recovery_kit.clone()),
                    new_password: NEW_PASSWORD.to_string(),
                },
                &change.kit,
            );
        *change
            .devices
            .laptop
            .state
            .test_pause
            .lock()
            .expect("pause") = None;

        assert_eq!(
            result.err().as_deref(),
            Some(crate::sync::key_change::KIT_REPLACED)
        );
        assert_eq!(
            std::fs::read(change.devices.laptop.path()).expect("vault bytes"),
            before
        );
    }

    #[test]
    fn a_password_change_before_a_key_change_needs_a_staged_kit_and_sync() {
        use sesame_core::loader::Credential;

        let devices = two_synced_devices();
        let data_dir = devices
            .laptop_store
            .state_path()
            .parent()
            .expect("data folder")
            .to_path_buf();
        let request = || crate::vault::ChangeMasterPasswordRequest {
            current_password: Some(PASSWORD.to_string()),
            recovery_kit: Some(devices.laptop.recovery_kit.clone()),
            new_password: NEW_PASSWORD.to_string(),
        };
        let nothing_staged = crate::sync::key_change::PreparedKeyChange::default();
        assert!(
            crate::application::unlock::change_master_password_before_a_key_change_in_state(
                &devices.laptop.state,
                &crate::release::ReleasePresence::default(),
                &FakeEffects::new(devices.laptop.path().to_path_buf()).syncing(data_dir),
                &nothing_staged,
                request(),
                "FICTI-ONALK-ITAAA-BBBBB-CCCCC",
            )
            .is_err()
        );
        let staged = crate::sync::key_change::PreparedKeyChange::default();
        staged.stage_with_kit(
            &[8u8; 32],
            crate::sync::key_change::fictional_recovery(),
            "FICTI-ONALK-ITAAA-BBBBB-CCCCC",
            std::time::Instant::now(),
        );
        let no_sync = Scratch::new();
        assert_eq!(
            crate::application::unlock::change_master_password_before_a_key_change_in_state(
                &devices.laptop.state,
                &crate::release::ReleasePresence::default(),
                &FakeEffects::new(devices.laptop.path().to_path_buf())
                    .syncing(no_sync.path.clone()),
                &staged,
                request(),
                "FICTI-ONALK-ITAAA-BBBBB-CCCCC",
            )
            .err()
            .as_deref(),
            Some(crate::application::unlock::STAGED_KIT_NEEDS_SYNC)
        );
        assert!(opens_the_vault_file(
            &devices.laptop,
            Credential::MasterPassword(PASSWORD)
        ));
        assert!(opens_the_vault_file(
            &devices.laptop,
            Credential::RecoveryKit(&devices.laptop.recovery_kit)
        ));
    }

    fn upload_a_snapshot_from_a_newer_sesame(devices: &TwoDevices) {
        let identity = devices
            .laptop_store
            .this_identity(&devices.laptop.state)
            .expect("laptop identity");
        let local = devices
            .laptop_store
            .load_state()
            .expect("state")
            .expect("saved state");
        let client = SyncClient::for_tests(&devices.server.base(), ACTING_TOKEN, &devices.instance);
        let refreshed =
            block_on(crate::application::sync::refresh(&client, &local)).expect("refreshed");
        let plan = plan_header(
            &identity.device_id,
            &refreshed.update.list,
            local.head.as_ref(),
        )
        .expect("plan");
        let (key, mut document) = {
            let session = devices.laptop.state.session.lock().expect("session lock");
            let unlocked = session.as_ref().expect("unlocked");
            (
                unlocked.expose_vault_key(|key| Ok(*key)).expect("key"),
                serde_json::to_value(&*unlocked.open_payload().expect("payload")).expect("json"),
            )
        };
        document["fictionalFieldFromFormatTwelve"] = json!({"fictional": true});
        let plaintext = serde_json::to_vec(&document).expect("bytes");
        let blob =
            crate::vault::crypto::encrypt_bytes(&key, &plaintext, &plan.aad()).expect("sealed");
        let nonce = URL_SAFE_NO_PAD.decode(&blob.nonce).expect("nonce");
        let ciphertext = URL_SAFE_NO_PAD
            .decode(&blob.ciphertext)
            .expect("ciphertext");
        let header = build_header(&identity, &plan, &nonce, &ciphertext);
        block_on(client.upload(&identity, &header, &ciphertext)).expect("accepted");
    }

    #[test]
    fn a_snapshot_from_a_newer_sesame_stops_sync_and_leaves_this_vault_exactly_as_it_was() {
        let devices = two_synced_devices();
        upload_a_snapshot_from_a_newer_sesame(&devices);
        let before = std::fs::read(devices.desktop.path()).expect("vault bytes");
        let state_before = devices.desktop_store.load_state().expect("state");

        let coordinator = crate::sync::coordinator::Coordinator::new();
        assert!(coordinator.begin());
        let failure = devices
            .run(false)
            .expect_err("the newer snapshot is refused");
        assert_eq!(failure, crate::sync::failure::SyncFailure::newer_vault());
        crate::application::sync_transfer::finish_run_in_state(
            &devices.desktop.state,
            Some(&devices.desktop_store),
            &coordinator,
            Err(failure),
        );
        let view = crate::application::sync::coordinator_view(&coordinator.status());
        assert_eq!(view.phase, "halted");
        assert_eq!(view.halt, "newer_vault");
        assert!(
            view.reason.contains("newer version of Sesame"),
            "{}",
            view.reason
        );
        assert!(
            !coordinator.begin(),
            "a newer vault is never retried on its own"
        );
        assert_eq!(
            std::fs::read(devices.desktop.path()).expect("vault bytes"),
            before
        );
        assert_eq!(
            format!("{:?}", devices.desktop_store.load_state().expect("state")),
            format!("{state_before:?}")
        );
        assert_eq!(vault_name_of(&devices.desktop), "Fictional vault");
    }

    include!("sync_format_upgrade_tests.rs");
    include!("sync_epoch_tests.rs");
    include!("sync_departed_tests.rs");
    include!("sync_fork_tests.rs");

    fn resolve_on_desktop(
        devices: &TwoDevices,
        presence: &crate::release::ReleasePresence,
        keep: &str,
    ) -> Result<crate::application::sync_transfer::SyncResolutionResult, String> {
        let client =
            SyncClient::for_tests(&devices.server.base(), RECIPIENT_TOKEN, &devices.instance);
        block_on(resolve_conflict_in_state(
            &devices.desktop.state,
            presence,
            &devices.desktop_store,
            &FakeEffects::new(PathBuf::new()),
            &client,
            keep.into(),
        ))
    }

    fn in_conflict() -> TwoDevices {
        let devices = two_synced_devices();
        laptop_empties_the_vault(&devices);
        devices.desktop.seed(|payload| {
            payload.vault_name = "Fictional edit on the desktop".into();
        });
        devices
    }

    fn vault_bytes(vault: &TestVault) -> Vec<u8> {
        std::fs::read(vault.path()).expect("vault bytes")
    }

    #[test]
    fn resolving_a_conflict_needs_a_current_master_password_check() {
        for keep in ["this", "other"] {
            let devices = in_conflict();
            let copies = recovery_copies(&devices.desktop_store);
            let before = vault_bytes(&devices.desktop);
            let uploads = devices.uploads();

            assert_eq!(
                resolve_on_desktop(&devices, &crate::release::ReleasePresence::default(), keep)
                    .err()
                    .as_deref(),
                Some(crate::release::PRESENCE_REQUIRED),
                "{keep}"
            );

            assert_eq!(recovery_copies(&devices.desktop_store), copies, "{keep}");
            assert_eq!(vault_bytes(&devices.desktop), before, "{keep}");
            assert_eq!(devices.uploads(), uploads, "{keep}");

            let presence = crate::test_support::granted_presence(&devices.desktop);
            resolve_on_desktop(&devices, &presence, keep).expect("resolved after the check");
        }
    }

    #[test]
    fn a_passkey_from_the_vault_not_kept_stays_in_a_recovery_copy() {
        let devices = two_synced_devices();
        laptop_empties_the_vault(&devices);
        devices.desktop.seed(|payload| {
            let mut passkey = crate::vault::Passkey::default();
            passkey.rp_id = "northwind.example".into();
            passkey.private_key = "fictional-private-key".into();
            payload.entries[0].passkeys.push(passkey);
        });
        let before = recovery_copies(&devices.desktop_store);
        let presence = crate::test_support::granted_presence(&devices.desktop);

        resolve_on_desktop(&devices, &presence, "other").expect("resolved");

        assert!(entry_ids(&devices.desktop).is_empty());
        let session = devices.desktop.state.session.lock().expect("session lock");
        let unlocked = session.as_ref().expect("unlocked");
        let kept = copies_added(&devices.desktop_store, &before)
            .iter()
            .filter(|path| {
                let copy = unlocked
                    .expose_vault_key(|key| crate::sync::conflict_backup::read_verified(path, key))
                    .expect("recovery copy");
                copy.payload.payload().entries.iter().any(|entry| {
                    entry
                        .passkeys
                        .iter()
                        .any(|passkey| passkey.private_key == "fictional-private-key")
                })
            })
            .count();
        assert_eq!(kept, 1);
    }

    #[test]
    fn a_resolved_conflict_cannot_be_resolved_again_to_push_out_recovery_copies() {
        for keep in ["this", "other"] {
            let devices = in_conflict();
            let presence = crate::test_support::granted_presence(&devices.desktop);
            resolve_on_desktop(&devices, &presence, keep).expect("resolved");
            let copies = recovery_copies(&devices.desktop_store);
            let before = vault_bytes(&devices.desktop);

            for _ in 0..3 {
                let presence = crate::test_support::granted_presence(&devices.desktop);
                assert_eq!(
                    resolve_on_desktop(&devices, &presence, keep)
                        .err()
                        .as_deref(),
                    Some(crate::application::sync_transfer::NO_CONFLICT),
                    "{keep}"
                );
            }

            assert_eq!(recovery_copies(&devices.desktop_store), copies, "{keep}");
            assert_eq!(vault_bytes(&devices.desktop), before, "{keep}");
        }
    }

    #[test]
    fn a_resolution_without_a_conflict_writes_nothing_and_asks_for_nothing() {
        let behind = two_synced_devices();
        laptop_empties_the_vault(&behind);
        let ahead = two_synced_devices();
        ahead.desktop.seed(|payload| {
            payload.vault_name = "Fictional edit that is not uploaded".into();
        });
        for (name, devices) in [("behind", &behind), ("ahead", &ahead)] {
            let copies = recovery_copies(&devices.desktop_store);
            let before = vault_bytes(&devices.desktop);
            for presence in [
                crate::release::ReleasePresence::default(),
                crate::test_support::granted_presence(&devices.desktop),
            ] {
                assert_eq!(
                    resolve_on_desktop(devices, &presence, "other")
                        .err()
                        .as_deref(),
                    Some(crate::application::sync_transfer::NO_CONFLICT),
                    "{name}"
                );
            }
            assert_eq!(recovery_copies(&devices.desktop_store), copies, "{name}");
            assert_eq!(vault_bytes(&devices.desktop), before, "{name}");
        }
    }

    #[test]
    fn one_check_covers_one_resolution() {
        let devices = in_conflict();
        let presence = crate::test_support::granted_presence(&devices.desktop);
        resolve_on_desktop(&devices, &presence, "this").expect("resolved");
        devices.run(true).expect("the laptop takes the resolution");
        devices.laptop.seed(|payload| {
            payload.vault_name = "Fictional second edit on the laptop".into();
        });
        devices.run(true).expect("the laptop uploads again");
        devices.desktop.seed(|payload| {
            payload.vault_name = "Fictional second edit on the desktop".into();
        });
        let copies = recovery_copies(&devices.desktop_store);

        assert_eq!(
            resolve_on_desktop(&devices, &presence, "other")
                .err()
                .as_deref(),
            Some(crate::release::PRESENCE_REQUIRED)
        );
        assert_eq!(recovery_copies(&devices.desktop_store), copies);
    }

    #[test]
    fn the_resolution_check_runs_under_the_session_lock() {
        use std::sync::atomic::{AtomicBool, Ordering};
        for lock in [false, true] {
            let devices = in_conflict();
            let presence = crate::test_support::granted_presence(&devices.desktop);
            let copies = recovery_copies(&devices.desktop_store);
            let before = vault_bytes(&devices.desktop);
            let fetched = std::sync::Arc::new(AtomicBool::new(false));
            let held = std::sync::Arc::new(AtomicBool::new(false));
            let (hook_fetched, hook_held) = (fetched.clone(), held.clone());
            *devices.desktop.state.test_pause.lock().expect("pause") =
                Some(std::sync::Arc::new(move |_state, point| {
                    if point != "resolveFetched" {
                        return;
                    }
                    hook_fetched.store(true, Ordering::SeqCst);
                    while !hook_held.load(Ordering::SeqCst) {
                        std::thread::yield_now();
                    }
                }));

            let state = &devices.desktop.state;
            let result = std::thread::scope(|scope| {
                scope.spawn(|| {
                    while !fetched.load(Ordering::SeqCst) {
                        std::thread::yield_now();
                    }
                    let mut guard = state.session.lock().expect("session lock");
                    held.store(true, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    if lock {
                        *guard = None;
                    } else {
                        state.advance_session_epoch();
                    }
                });
                resolve_on_desktop(&devices, &presence, "other")
            });

            let expected = if lock {
                "Unlock Sesame before syncing."
            } else {
                crate::release::PRESENCE_REQUIRED
            };
            assert_eq!(result.err().as_deref(), Some(expected));
            assert_eq!(recovery_copies(&devices.desktop_store), copies);
            assert_eq!(vault_bytes(&devices.desktop), before);
        }
    }

    #[test]
    fn a_lock_and_unlock_after_the_backups_stops_the_resolution() {
        for keep in ["this", "other"] {
            let devices = in_conflict();
            let presence = crate::test_support::granted_presence(&devices.desktop);
            let before = vault_bytes(&devices.desktop);
            let server_before = devices.desktop_store.load_state().expect("state");
            *devices.desktop.state.test_pause.lock().expect("pause") =
                Some(std::sync::Arc::new(|state, point| {
                    if point != "resolveBackedUp" {
                        return;
                    }
                    let unlocked = state.session.lock().expect("session lock").take();
                    state.lock_for_lifecycle().expect("locked");
                    state.install_session(
                        &mut state.session.lock().expect("session lock"),
                        unlocked.expect("unlocked vault"),
                    );
                }));

            let result = resolve_on_desktop(&devices, &presence, keep);

            assert_eq!(
                result.err().as_deref(),
                Some(crate::application::sync_transfer::RELOCKED_DURING_RESOLVE),
                "{keep}"
            );
            assert_eq!(vault_bytes(&devices.desktop), before, "{keep}");
            assert_eq!(
                format!("{:?}", devices.desktop_store.load_state().expect("state")),
                format!("{server_before:?}"),
                "{keep}"
            );
        }
    }

    #[test]
    fn every_resolution_stops_a_running_breach_scan() {
        for keep in ["this", "other"] {
            let devices = in_conflict();
            let presence = crate::test_support::granted_presence(&devices.desktop);
            let effects = FakeEffects::new(PathBuf::new());
            let client =
                SyncClient::for_tests(&devices.server.base(), RECIPIENT_TOKEN, &devices.instance);
            block_on(resolve_conflict_in_state(
                &devices.desktop.state,
                &presence,
                &devices.desktop_store,
                &effects,
                &client,
                keep.into(),
            ))
            .expect("resolved");
            assert!(
                effects
                    .calls()
                    .contains(&crate::application::tests::Effect::CancelBreachScan),
                "{keep}"
            );
        }
    }

    #[test]
    fn only_a_finished_or_needless_resolution_lets_sync_carry_on() {
        use crate::application::sync_transfer::{resolution_settles_the_halt, NO_CONFLICT};
        use crate::sync::coordinator::{Coordinator, Halt, Outcome};
        let devices = in_conflict();
        let presence = crate::test_support::granted_presence(&devices.desktop);
        let resolved = resolve_on_desktop(&devices, &presence, "this");
        assert!(resolution_settles_the_halt(&resolved));
        assert!(resolution_settles_the_halt(&Err(NO_CONFLICT.into())));
        for refused in [
            crate::release::PRESENCE_REQUIRED,
            crate::application::sync_transfer::RELOCKED_DURING_RESOLVE,
            "Unlock Sesame before syncing.",
        ] {
            assert!(
                !resolution_settles_the_halt(&Err(refused.into())),
                "{refused}"
            );
        }

        let coordinator = Coordinator::new();
        assert!(coordinator.begin());
        coordinator.finish(Outcome::Halt(Halt::Conflict { server_revision: 7 }));
        assert!(!coordinator.begin());
        if resolution_settles_the_halt(&Err(NO_CONFLICT.into())) {
            coordinator.resume();
        }
        assert!(coordinator.begin());
    }
}

#[cfg(test)]
mod coordinator_classification_tests {
    use super::*;
    use crate::application::sync::SyncFailure;
    use crate::sync::coordinator::{Halt, Outcome, Trouble};

    fn outcome_of(error: SyncError) -> Outcome {
        classify_transfer_failure(&SyncFailure::Service(error))
    }

    #[test]
    fn an_entitlement_code_halts_the_coordinator() {
        assert_eq!(
            outcome_of(SyncError::NotEntitled),
            Outcome::Halt(Halt::NotEntitled)
        );
    }

    #[test]
    fn words_in_a_message_never_halt_anything() {
        for message in [
            "Your subscription has lapsed.",
            "sync_not_entitled:x",
            "subscription",
            "This device is not approved to sync.",
        ] {
            assert_eq!(
                classify_transfer_failure(&SyncFailure::local(message)),
                Outcome::Transient(Trouble::Local),
                "{message}"
            );
        }
    }

    #[test]
    fn the_kill_switch_refusal_halts_as_incompatible_and_never_as_a_removed_device() {
        assert_eq!(
            classify_transfer_failure(&SyncFailure::from_floor(
                crate::sync::floor::FloorRefusal::TooOld
            )),
            Outcome::Halt(Halt::Incompatible)
        );
    }

    #[test]
    fn a_damaged_floor_file_halts_with_its_own_reason_and_not_as_an_old_version() {
        assert_eq!(
            classify_transfer_failure(&SyncFailure::from_floor(
                crate::sync::floor::FloorRefusal::Damaged
            )),
            Outcome::Halt(Halt::FloorDamaged)
        );
    }

    #[test]
    fn a_device_that_has_not_taken_the_new_key_halts_with_its_own_reason_and_never_looks_offline() {
        assert_eq!(
            classify_transfer_failure(&SyncFailure::not_activated()),
            Outcome::Halt(Halt::NeedsNewKey)
        );
        assert_eq!(
            outcome_of(SyncError::NotActivated),
            Outcome::Halt(Halt::NeedsNewKey)
        );
    }

    #[test]
    fn a_busy_or_rate_limited_service_waits_as_told_and_never_counts_as_a_failure() {
        assert_eq!(
            outcome_of(SyncError::Busy {
                retry_after_secs: 7
            }),
            Outcome::Busy {
                retry_after_secs: 7
            }
        );
        assert_eq!(
            outcome_of(SyncError::RateLimited {
                retry_after_secs: 40
            }),
            Outcome::Busy {
                retry_after_secs: 40
            }
        );
        assert_eq!(
            outcome_of(SyncError::Busy {
                retry_after_secs: 999_999
            }),
            Outcome::Busy {
                retry_after_secs: 300
            }
        );
        assert_eq!(
            outcome_of(SyncError::RateLimited {
                retry_after_secs: 0
            }),
            Outcome::Busy {
                retry_after_secs: 1
            }
        );
    }

    #[test]
    fn a_vault_too_large_to_sync_halts_with_its_size_and_the_limit() {
        assert_eq!(
            classify_transfer_failure(&SyncFailure::too_large(12_000_000, 10_485_760)),
            Outcome::Halt(Halt::TooLarge {
                vault_bytes: 12_000_000,
                limit_bytes: 10_485_760
            })
        );
        assert_eq!(
            outcome_of(SyncError::TooLarge),
            Outcome::Halt(Halt::TooLarge {
                vault_bytes: 0,
                limit_bytes: crate::sync::canonical::MAX_CIPHERTEXT_BYTES
            })
        );
    }

    #[test]
    fn a_full_sync_server_gets_its_own_message_and_never_a_size_of_zero() {
        let message = present(SyncError::StorageFull);
        assert_eq!(message, crate::application::sync::STORAGE_FULL);
        assert!(!message.starts_with(crate::application::sync::TOO_LARGE_PREFIX));
        assert_eq!(
            outcome_of(SyncError::StorageFull),
            Outcome::Halt(Halt::StorageFull)
        );
    }

    #[test]
    fn an_ended_desktop_link_is_never_mistaken_for_a_removed_device() {
        assert_eq!(
            outcome_of(SyncError::LinkEnded),
            Outcome::Halt(Halt::LinkEnded)
        );
        assert_eq!(
            outcome_of(SyncError::NotFound),
            Outcome::Transient(Trouble::Unrecognized)
        );
        assert_eq!(
            outcome_of(SyncError::Unreachable),
            Outcome::Transient(Trouble::Unreachable)
        );
    }

    #[test]
    fn answers_that_need_a_person_are_never_retried_as_unreachable() {
        for (status, code, halt) in [
            (403, "sync_unavailable", Halt::SyncOff { hosted: true }),
            (
                423,
                "account_suspended",
                Halt::AccountSuspended { hosted: true },
            ),
            (507, "sync_server_full", Halt::ServerFull { hosted: true }),
            (413, "sync_storage_limit_reached", Halt::StorageFull),
            (401, "not_authenticated", Halt::LinkEnded),
            (402, "sync_not_entitled", Halt::NotEntitled),
        ] {
            let body = serde_json::to_vec(&json!({"error":{"code":code}})).unwrap();
            let error = sesame_sync::wire::classify(status, None, &body, true);
            assert_eq!(outcome_of(error), Outcome::Halt(halt), "{status} {code}");
        }
        assert_eq!(
            classify_transfer_failure(&SyncFailure::from_capability(
                crate::network::capabilities::CapabilityError::DesktopTooOld,
                true
            )),
            Outcome::Halt(Halt::Incompatible)
        );
    }

    #[test]
    fn an_answer_sesame_does_not_understand_is_retried_under_its_own_name() {
        let body = serde_json::to_vec(&json!({"error":{"code":"fictional_new_code"}})).unwrap();
        let error = sesame_sync::wire::classify(418, None, &body, true);
        assert_eq!(outcome_of(error), Outcome::Transient(Trouble::Unrecognized));
    }

    #[test]
    fn other_terminal_answers_still_halt() {
        assert_eq!(
            classify_transfer_failure(&SyncFailure::conflict(7)),
            Outcome::Halt(Halt::Conflict { server_revision: 7 })
        );
        assert_eq!(
            classify_transfer_failure(&SyncFailure::locked()),
            Outcome::Halt(Halt::Locked)
        );
        assert_eq!(
            classify_transfer_failure(&SyncFailure::not_approved()),
            Outcome::Halt(Halt::Revoked)
        );
        assert_eq!(
            classify_transfer_failure(&SyncFailure::Fork("x".into())),
            Outcome::Halt(Halt::Fork)
        );
    }
}
