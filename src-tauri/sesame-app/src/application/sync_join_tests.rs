use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};

use crate::application::sync::SyncStore;
use crate::application::sync_join::{join_with_code_in_state, JoinRequest};
use crate::application::tests::FakeEffects;
use crate::network::test_server::{Recorded, Reply, TestServer};
use crate::sync::client::SyncClient;
use crate::sync::devicelist::{DeviceList, DeviceListEntry};
use crate::sync::engine::{add_entry, build_header, create_entry, plan_header, NewDevice};
use crate::sync::identity::DeviceIdentity;
use crate::sync::pairing::ApproverIdentity;
use crate::sync::rekey_journal::{Journal, Purpose};
use crate::sync::request::{KeyPackageV3, Receipt};
use crate::sync::state::SyncState;
use crate::test_support::{block_on, TestVault};
use crate::vault::random_id;

const PASSWORD: &str = "fictional master password";
const ACCEPTED_AT: &str = "2026-01-01T00:00:00Z";
const ACCEPTED_UNIX: u64 = 1_767_225_600;

#[derive(Default)]
struct Served {
    activated: bool,
    activations: usize,
    activation_bodies: Vec<Vec<u8>>,
    journal_sealed_at_activation: Vec<bool>,
    key_package_fetches_after_activation: usize,
    drop_next_activation_answer: bool,
    refuse_next_activation: bool,
}

struct JoinWorld {
    joiner: TestVault,
    store: SyncStore,
    directory: PathBuf,
    pending: SyncState,
    package: KeyPackageV3,
    synced_key: [u8; 32],
    joiner_key: [u8; 32],
    synced_name: String,
    served: Arc<Mutex<Served>>,
    server: TestServer,
    instance: String,
}

impl Drop for JoinWorld {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

fn key_of(vault: &TestVault) -> [u8; 32] {
    let session = vault.state.session.lock().expect("session lock");
    session
        .as_ref()
        .expect("unlocked")
        .expose_vault_key(|key| Ok(*key))
        .expect("key")
}

fn journal_is_sealed(path: &std::path::Path) -> bool {
    std::fs::read(path)
        .ok()
        .and_then(|body| serde_json::from_slice::<Value>(&body).ok())
        .is_some_and(|body| body["version"] == 2 && body.get("protectedKey").is_none())
}

fn join_world() -> JoinWorld {
    let synced = TestVault::with_login("fictional-synced", "https://contoso.example");
    synced.seed(|payload| payload.vault_name = "Fictional synced vault".into());
    let synced_key = key_of(&synced);
    let payload = {
        let session = synced.state.session.lock().expect("session lock");
        session
            .as_ref()
            .expect("unlocked")
            .open_payload()
            .expect("payload")
            .clone()
    };
    let vault_id = payload.vault_id.clone().expect("vault id");

    let joiner = TestVault::with_login("fictional-login", "https://northwind.example");
    let joiner_key = key_of(&joiner);
    let directory = std::env::temp_dir().join(format!("sesame-join-flow-{}", random_id()));
    std::fs::create_dir_all(&directory).expect("store folder");
    let store = SyncStore::new(directory.clone());

    let approver = DeviceIdentity::generate().expect("approver");
    let identity = DeviceIdentity::generate().expect("joining device");
    {
        let session = joiner.state.session.lock().expect("session lock");
        store
            .save_identity_for(session.as_ref().expect("unlocked"), &identity)
            .expect("sealed identity");
    }
    let first = create_entry(&approver, &vault_id, &URL_SAFE_NO_PAD.encode([7; 40]));
    let before = DeviceList::verify(std::slice::from_ref(&first)).expect("list");
    let added = add_entry(
        &approver,
        &before,
        &NewDevice {
            device_id: &identity.device_id,
            signing_key: &URL_SAFE_NO_PAD.encode(identity.signing_public_key()),
            package_key: &URL_SAFE_NO_PAD.encode(identity.package_public_key()),
        },
        &URL_SAFE_NO_PAD.encode([8; 40]),
        1,
    )
    .expect("add");
    let entries: Vec<DeviceListEntry> = vec![first, added.clone()];
    let list = DeviceList::verify(&entries).expect("list");

    let sealed = crate::sync::keys::seal_for_recipient(
        &synced_key,
        &identity.package_public_key(),
        &vault_id,
        1,
    )
    .expect("sealed key");
    let package = approver.sign_key_package(KeyPackageV3 {
        vault_id: vault_id.clone(),
        sender_device_id: approver.device_id.clone(),
        recipient_device_id: identity.device_id.clone(),
        vault_epoch: 1,
        entry_digest: added.digest(),
        ciphertext: URL_SAFE_NO_PAD.encode(sealed),
        signature: String::new(),
    });

    let plan = plan_header(&approver.device_id, &list, None).expect("plan");
    let padded = crate::vault::crypto::serialize_payload(&payload).expect("padded");
    let blob =
        crate::vault::crypto::encrypt_bytes(&synced_key, &padded, &plan.aad()).expect("encrypted");
    let nonce = URL_SAFE_NO_PAD.decode(&blob.nonce).expect("nonce");
    let ciphertext = URL_SAFE_NO_PAD
        .decode(&blob.ciphertext)
        .expect("ciphertext");
    let header = build_header(&approver, &plan, &nonce, &ciphertext);
    let instance_key = SigningKey::from_bytes(&[7u8; 32]);
    let signature = instance_key.sign(
        &Receipt {
            vault_id: &header.vault_id,
            revision: header.revision,
            header_digest: &header.digest(),
            vault_epoch: header.vault_epoch,
            accepted_at: ACCEPTED_UNIX,
        }
        .signing_payload(),
    );
    let mut header_json = serde_json::to_value(&header).expect("header json");
    header_json["digest"] = json!(header.digest());
    header_json["receipt"] = json!(URL_SAFE_NO_PAD.encode(signature.to_bytes()));
    header_json["acceptedAt"] = json!(ACCEPTED_AT);

    let mut pending = SyncState::new(&vault_id, &identity.device_id);
    pending.entries = entries.clone();
    pending.floor = 1;
    pending.pending_join = Some(ApproverIdentity {
        device_id: approver.device_id.clone(),
        signing_key: URL_SAFE_NO_PAD.encode(approver.signing_public_key()),
        vault_id: vault_id.clone(),
        head_digest: before.head_digest().into(),
    });
    store.save_state(&pending).expect("pending join");

    let served = Arc::new(Mutex::new(Served::default()));
    let handler_served = served.clone();
    let journal_path = store.journal_path();
    let package_json = serde_json::to_value(&package).expect("package json");
    let snapshot_ciphertext = blob.ciphertext.clone();
    let handler_vault = vault_id.clone();
    let server = TestServer::start(move |request: &Recorded| {
        let mut served = handler_served.lock().expect("served");
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/v1/sync/key-package") => {
                if served.activated {
                    served.key_package_fetches_after_activation += 1;
                    return Reply::json(404, &json!({"error":{"code":"sync_not_found"}}));
                }
                Reply::json(200, &json!({ "package": package_json.clone() }))
            }
            ("POST", "/v1/sync/activate") => {
                served.activations += 1;
                served.activation_bodies.push(request.body.clone());
                served
                    .journal_sealed_at_activation
                    .push(journal_is_sealed(&journal_path));
                if served.refuse_next_activation {
                    served.refuse_next_activation = false;
                    return Reply::json(503, &json!({"error":{"code":"sync_unavailable"}}));
                }
                served.activated = true;
                if served.drop_next_activation_answer {
                    served.drop_next_activation_answer = false;
                    return Reply::disconnect();
                }
                Reply::bytes(204, Vec::new())
            }
            ("GET", "/v1/sync/state") => Reply::json(
                200,
                &json!({
                    "vaultId": handler_vault,
                    "vaultEpoch": 1,
                    "currentRevision": 1,
                    "deviceState": "approved",
                    "activatedEpoch": if served.activated { 1 } else { 0 },
                }),
            ),
            ("GET", path) if path.starts_with("/v1/sync/device-list") => {
                let after: usize = path
                    .split("after=")
                    .nth(1)
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0);
                let tail: Vec<&DeviceListEntry> = entries.iter().skip(after).collect();
                Reply::json(200, &json!({ "entries": tail }))
            }
            ("GET", path) if path.starts_with("/v1/sync/headers") => {
                Reply::json(200, &json!({ "headers": [header_json.clone()] }))
            }
            ("GET", "/v1/sync/snapshot") => Reply::json(
                200,
                &json!({
                    "header": header_json.clone(),
                    "acceptedAt": ACCEPTED_AT,
                    "ciphertext": snapshot_ciphertext.clone(),
                }),
            ),
            (method, path) => panic!("unexpected request {method} {path}"),
        }
    });
    JoinWorld {
        joiner,
        store,
        directory,
        pending,
        package,
        synced_key,
        joiner_key,
        synced_name: "Fictional synced vault".into(),
        served,
        server,
        instance: URL_SAFE_NO_PAD.encode(instance_key.verifying_key().as_bytes()),
    }
}

impl JoinWorld {
    fn join(&self) -> Result<crate::application::sync_join::SyncAdoptResult, String> {
        let client = SyncClient::for_tests(&self.server.base(), "fictional-token", &self.instance);
        let pending = self.store.load_join_state().expect("join state");
        block_on(join_with_code_in_state(
            &self.joiner.state,
            &self.store,
            &FakeEffects::new(PathBuf::new()),
            &client,
            JoinRequest {
                code: "unused",
                label: "Fictional phone",
                master_password: PASSWORD,
                pending,
            },
            || async {},
        ))
    }

    fn vault_name(&self) -> String {
        let session = self.joiner.state.session.lock().expect("session lock");
        session
            .as_ref()
            .expect("unlocked")
            .open_payload()
            .expect("payload")
            .vault_name
            .clone()
    }

    fn served(&self) -> std::sync::MutexGuard<'_, Served> {
        self.served.lock().expect("served")
    }

    fn block_vault_writes_at_adoption(&self) -> Arc<Mutex<Option<PathBuf>>> {
        let original = Arc::new(Mutex::new(None));
        let kept = original.clone();
        let blocked = self.directory.join("blocked");
        std::fs::write(&blocked, b"not a directory").expect("blocking file");
        *self.joiner.state.test_pause.lock().expect("pause") =
            Some(Arc::new(move |state, point| {
                if point == "adoptionSealed" {
                    let mut session = state.session.lock().expect("session lock");
                    let unlocked = session.as_mut().expect("unlocked");
                    let path = std::mem::replace(&mut unlocked.path, blocked.join("vault.sesame"));
                    kept.lock().expect("original").get_or_insert(path);
                }
            }));
        original
    }

    fn allow_vault_writes(&self, original: &Arc<Mutex<Option<PathBuf>>>) {
        *self.joiner.state.test_pause.lock().expect("pause") = None;
        if let Some(path) = original.lock().expect("original").take() {
            let mut session = self.joiner.state.session.lock().expect("session lock");
            session.as_mut().expect("unlocked").path = path;
        }
    }

    fn recovery_kit_opens_the_vault(&self, kit: &str) -> bool {
        sesame_core::loader::VaultLoader::read(self.joiner.path())
            .and_then(|file| {
                sesame_core::loader::VaultLoader::authenticate(
                    &file,
                    sesame_core::loader::Credential::RecoveryKit(kit),
                )
            })
            .is_ok()
    }
}

fn joined_keys_work_with_the_joined_list(world: &JoinWorld) {
    let state = world.store.load_state().expect("state").expect("joined");
    let list = state.list().expect("list");
    let identity = world
        .store
        .this_identity(&world.joiner.state)
        .expect("the joined device keys work with its saved device list");
    let pinned = identity.pinned_list().expect("pinned at the join");
    assert_eq!(pinned.vault_id, list.vault_id());
    assert_eq!(list.digest_at(pinned.index), Some(pinned.digest.as_str()));
}

#[test]
fn a_join_seals_the_key_in_the_journal_before_it_activates_and_ends_with_sealed_device_keys() {
    let world = join_world();

    let joined = world.join().expect("joined");

    assert_eq!(world.vault_name(), world.synced_name);
    assert_eq!(key_of(&world.joiner), world.synced_key);
    assert_eq!(world.served().activations, 1);
    assert_eq!(world.served().journal_sealed_at_activation, vec![true]);
    assert!(!world.store.journal_path().exists(), "the journal is gone");
    assert!(world.recovery_kit_opens_the_vault(&joined.recovery_kit));
    let path = world.store.identity_path();
    assert!(crate::sync::identity::load_sealed(&path, &world.synced_key).is_ok());
    assert_eq!(
        crate::sync::identity::load_sealed(&path, &world.joiner_key)
            .err()
            .as_deref(),
        Some(sesame_sync::seal::SEALED_FOR_ANOTHER_KEY)
    );
    let state = world.store.load_state().expect("state").expect("joined");
    assert!(state.pending_join.is_none());
    assert_eq!(state.activated_epoch, 1);
    joined_keys_work_with_the_joined_list(&world);
}

#[test]
fn a_join_cut_after_activation_finishes_from_the_journal_with_one_recovery_kit() {
    let world = join_world();
    let original = world.block_vault_writes_at_adoption();

    assert!(world.join().is_err());
    world.allow_vault_writes(&original);
    assert!(world.served().activated);
    assert_ne!(key_of(&world.joiner), world.synced_key, "not adopted yet");
    let journaled = {
        let session = world.joiner.state.session.lock().expect("session lock");
        world
            .store
            .load_journal_for(session.as_ref().expect("unlocked"))
            .expect("journal")
    };
    assert_eq!(journaled.purpose, Purpose::Join);

    let joined = world.join().expect("the retry finishes");

    assert_eq!(world.served().key_package_fetches_after_activation, 0);
    assert_eq!(world.served().activations, 1, "no second activation");
    assert_eq!(Some(joined.recovery_kit.clone()), journaled.recovery_kit());
    assert!(world.recovery_kit_opens_the_vault(&joined.recovery_kit));
    assert_eq!(key_of(&world.joiner), world.synced_key);
    assert_eq!(world.vault_name(), world.synced_name);
    assert!(!world.store.journal_path().exists());
    joined_keys_work_with_the_joined_list(&world);
}

#[test]
fn a_join_whose_activation_answer_is_lost_finishes_from_the_journal() {
    let world = join_world();
    world.served().drop_next_activation_answer = true;

    assert!(world.join().is_err());
    assert!(world.served().activated);

    let joined = world.join().expect("the retry finishes");

    assert_eq!(world.served().key_package_fetches_after_activation, 0);
    assert_eq!(world.served().activations, 1, "no second activation");
    assert!(world.recovery_kit_opens_the_vault(&joined.recovery_kit));
    assert_eq!(key_of(&world.joiner), world.synced_key);
    joined_keys_work_with_the_joined_list(&world);
}

#[test]
fn a_join_cut_before_activation_activates_on_retry_with_the_journaled_package() {
    let world = join_world();
    world.served().refuse_next_activation = true;

    assert!(world.join().is_err());
    assert!(!world.served().activated);
    assert!(world.store.journal_path().exists());

    world.join().expect("the retry finishes");

    let served = world.served();
    assert_eq!(served.activations, 2);
    let body: Value = serde_json::from_slice(&served.activation_bodies[1]).expect("body");
    assert_eq!(body["packageDigest"], world.package.digest().as_str());
    assert_eq!(served.journal_sealed_at_activation, vec![true, true]);
}

#[test]
fn a_journal_left_by_a_join_for_another_vault_is_not_used() {
    let world = join_world();
    let other = Journal::for_join(
        &KeyPackageV3 {
            vault_id: "fictionalOtherVault0001".into(),
            ..world.package.clone()
        },
        &DeviceList::verify(&world.pending.entries).expect("list"),
        &[3u8; 32],
        crate::sync::key_change::fictional_recovery(),
        "FICTI-ONALO-THERK-ITAAA-AAAAA".into(),
        1,
    )
    .expect("journal");
    {
        let session = world.joiner.state.session.lock().expect("session lock");
        world
            .store
            .save_journal_for(session.as_ref().expect("unlocked"), &other)
            .expect("saved");
    }

    let joined = world.join().expect("joined");

    assert_eq!(key_of(&world.joiner), world.synced_key);
    assert_ne!(joined.recovery_kit, "FICTI-ONALO-THERK-ITAAA-AAAAA");
    assert!(!world.store.journal_path().exists());
}
