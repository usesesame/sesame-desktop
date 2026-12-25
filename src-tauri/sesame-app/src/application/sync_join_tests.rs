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
use crate::sync::engine::{
    add_entry, build_header, create_entry, plan_header, remove_entry, NewDevice,
};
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
    key_changed_elsewhere: bool,
    snapshot_fetches: usize,
    later_entries: Vec<DeviceListEntry>,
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
    approver: DeviceIdentity,
    entries: Vec<DeviceListEntry>,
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

fn journal_is_sealed(path: &std::path::Path, key: &[u8; 32], package_digest: &str) -> bool {
    let keeps_no_plain_key = std::fs::read(path)
        .ok()
        .and_then(|body| serde_json::from_slice::<Value>(&body).ok())
        .is_some_and(|body| body["version"] == 2 && body.get("protectedKey").is_none());
    keeps_no_plain_key
        && crate::sync::rekey_journal::load_sealed(path, key).is_ok_and(|journal| {
            journal.purpose == Purpose::Join
                && journal.package_digest.as_deref() == Some(package_digest)
        })
}

fn join_world() -> JoinWorld {
    join_world_with(false)
}

fn join_world_with(snapshot_from_a_departed_device: bool) -> JoinWorld {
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
    let mut earlier = vec![first];
    let mut before = DeviceList::verify(&earlier).expect("list");
    let departed = DeviceIdentity::generate().expect("departed device");
    let mut signed_by_the_departed = None;
    if snapshot_from_a_departed_device {
        let joined = add_entry(
            &approver,
            &before,
            &NewDevice {
                device_id: &departed.device_id,
                signing_key: &URL_SAFE_NO_PAD.encode(departed.signing_public_key()),
                package_key: &URL_SAFE_NO_PAD.encode(departed.package_public_key()),
            },
            &URL_SAFE_NO_PAD.encode([6; 40]),
            0,
        )
        .expect("add");
        before.extend(&joined).expect("extend");
        signed_by_the_departed = Some(before.clone());
        let removed = remove_entry(&approver, &before, &departed.device_id).expect("remove");
        before.extend(&removed).expect("extend");
        earlier.extend([joined, removed]);
    }
    let epoch = before.epoch();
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
    earlier.push(added.clone());
    let entries = earlier;
    let list = DeviceList::verify(&entries).expect("list");

    let sealed = crate::sync::keys::seal_for_recipient(
        &synced_key,
        &identity.package_public_key(),
        &vault_id,
        epoch,
    )
    .expect("sealed key");
    let package = approver.sign_key_package(KeyPackageV3 {
        vault_id: vault_id.clone(),
        sender_device_id: approver.device_id.clone(),
        recipient_device_id: identity.device_id.clone(),
        vault_epoch: epoch,
        entry_digest: added.digest(),
        ciphertext: URL_SAFE_NO_PAD.encode(sealed),
        signature: String::new(),
    });

    let (snapshot_signer, snapshot_list) = match &signed_by_the_departed {
        Some(before_leaving) => (&departed, before_leaving),
        None => (&approver, &list),
    };
    let plan = plan_header(&snapshot_signer.device_id, snapshot_list, None).expect("plan");
    let padded = crate::vault::crypto::serialize_payload(&payload).expect("padded");
    let blob =
        crate::vault::crypto::encrypt_bytes(&synced_key, &padded, &plan.aad()).expect("encrypted");
    let nonce = URL_SAFE_NO_PAD.decode(&blob.nonce).expect("nonce");
    let ciphertext = URL_SAFE_NO_PAD
        .decode(&blob.ciphertext)
        .expect("ciphertext");
    let header = build_header(snapshot_signer, &plan, &nonce, &ciphertext);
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
    let served_package_digest = package.digest();
    let snapshot_ciphertext = blob.ciphertext.clone();
    let handler_vault = vault_id.clone();
    let world_entries = entries.clone();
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
                served.journal_sealed_at_activation.push(journal_is_sealed(
                    &journal_path,
                    &joiner_key,
                    &served_package_digest,
                ));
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
                    "vaultEpoch": if served.key_changed_elsewhere { epoch + 1 } else { epoch },
                    "currentRevision": 1,
                    "deviceState": "approved",
                    "activatedEpoch": if served.activated { epoch } else { 0 },
                }),
            ),
            ("GET", path) if path.starts_with("/v1/sync/device-list") => {
                let after: usize = path
                    .split("after=")
                    .nth(1)
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0);
                let tail: Vec<&DeviceListEntry> = entries
                    .iter()
                    .chain(served.later_entries.iter())
                    .skip(after)
                    .collect();
                Reply::json(200, &json!({ "entries": tail }))
            }
            ("GET", path) if path.starts_with("/v1/sync/headers") => {
                Reply::json(200, &json!({ "headers": [header_json.clone()] }))
            }
            ("GET", "/v1/sync/snapshot") => {
                served.snapshot_fetches += 1;
                Reply::json(
                    200,
                    &json!({
                        "header": header_json.clone(),
                        "acceptedAt": ACCEPTED_AT,
                        "ciphertext": snapshot_ciphertext.clone(),
                    }),
                )
            }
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
        approver,
        entries: world_entries,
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

fn save_a_join_journal(world: &JoinWorld, kit: &str) {
    let journal = Journal::for_join(
        &world.package,
        &DeviceList::verify(&world.pending.entries).expect("list"),
        &world.synced_key,
        crate::sync::key_change::fictional_recovery(),
        kit.into(),
        1,
    )
    .expect("journal");
    let session = world.joiner.state.session.lock().expect("session lock");
    world
        .store
        .save_journal_for(session.as_ref().expect("unlocked"), &journal)
        .expect("saved");
}

#[test]
fn a_join_retried_after_the_vault_was_adopted_keeps_the_edits_made_since() {
    const KIT: &str = "FICTI-ONALK-ITAAA-AAAAA-AAAAA";
    let world = join_world();
    world.join().expect("joined");
    let mut unfinished = world.store.load_state().expect("state").expect("joined");
    let adopted_head = unfinished.head.clone().expect("head");
    unfinished.pending_join = world.pending.pending_join.clone();
    unfinished.activated_epoch = 0;
    world.store.save_state(&unfinished).expect("unfinished");
    save_a_join_journal(&world, KIT);
    world
        .joiner
        .seed(|payload| payload.vault_name = "Fictional edit after joining".into());
    let fetched = world.served().snapshot_fetches;

    let joined = world.join().expect("the retry finishes");

    assert_eq!(world.vault_name(), "Fictional edit after joining");
    assert_eq!(world.served().snapshot_fetches, fetched);
    assert_eq!(world.served().activations, 1, "no second activation");
    assert_eq!(joined.recovery_kit, KIT);
    assert_eq!(joined.revision, adopted_head.revision);
    assert_eq!(key_of(&world.joiner), world.synced_key);
    let state = world.store.load_state().expect("state").expect("joined");
    assert!(state.pending_join.is_none());
    assert_eq!(state.activated_epoch, 1);
    assert_eq!(state.head, Some(adopted_head));
    assert_eq!(state.payload_digest, unfinished.payload_digest);
    assert!(!world.store.journal_path().exists());
}

#[test]
fn a_join_overtaken_by_a_key_change_says_so_and_can_be_stopped() {
    let world = join_world();
    world.served().refuse_next_activation = true;
    assert!(world.join().is_err());
    assert!(world.store.journal_path().exists());
    world.served().key_changed_elsewhere = true;
    let before = std::fs::read(world.joiner.path()).expect("vault bytes");
    let fetched = world.served().snapshot_fetches;

    for _ in 0..2 {
        assert_eq!(
            world.join().err().as_deref(),
            Some(crate::application::sync_join::JOIN_OVERTAKEN)
        );
    }

    assert_eq!(world.served().snapshot_fetches, fetched);
    assert_eq!(world.served().activations, 1);
    assert_eq!(
        std::fs::read(world.joiner.path()).expect("vault bytes"),
        before
    );
    crate::application::sync::forget_sync_in_state(&world.joiner.state, &world.store, PASSWORD)
        .expect("stopped joining");
    assert!(!world.store.journal_path().exists());
    assert!(!world.store.identity_present());
    assert!(world.store.load_join_state().expect("state").is_none());
}

#[test]
fn a_join_journal_left_after_the_join_finished_is_forgotten_and_blocks_nothing() {
    let world = join_world();
    world.join().expect("joined");
    let list = world
        .store
        .load_state()
        .expect("state")
        .expect("joined")
        .list()
        .expect("list");

    save_a_join_journal(&world, "FICTI-ONALK-ITAAA-AAAAA-AAAAA");
    assert!(world.store.pending_key_change());
    assert!(matches!(
        crate::application::sync_transfer::reconcile_key_change(
            &world.joiner.state,
            &world.store,
            &list,
            1,
        ),
        Ok(crate::application::sync_transfer::KeyChange::Proceed)
    ));
    assert!(!world.store.pending_key_change());

    save_a_join_journal(&world, "FICTI-ONALK-ITAAA-AAAAA-AAAAA");
    {
        let session = world.joiner.state.session.lock().expect("session lock");
        world
            .store
            .seal_device_files_for(session.as_ref().expect("unlocked"))
            .expect("sealed");
    }
    assert!(!world.store.pending_key_change());
}

#[test]
fn a_join_whose_key_is_older_than_the_verified_list_adopts_nothing_whatever_the_server_says() {
    let world = join_world();
    world.served().refuse_next_activation = true;
    assert!(world.join().is_err());
    let list = DeviceList::verify(&world.entries).expect("list");
    let removal = remove_entry(&world.approver, &list, &world.approver.device_id).expect("removal");
    world.served().later_entries.push(removal);
    let before = std::fs::read(world.joiner.path()).expect("vault bytes");

    let joined = world.join();

    assert_eq!(
        joined.err().as_deref(),
        Some(crate::application::sync_join::JOIN_OVERTAKEN)
    );
    assert_eq!(world.served().activations, 1);
    assert_eq!(
        std::fs::read(world.joiner.path()).expect("vault bytes"),
        before
    );
    let pending = world
        .store
        .load_join_state()
        .expect("state")
        .expect("pending join");
    assert_eq!(pending.activated_epoch, 0);
}

#[test]
fn a_join_refuses_a_snapshot_saved_before_the_current_key() {
    let world = join_world_with(true);

    let Err(refused) = world.join() else {
        panic!("a departed device made that snapshot");
    };

    assert_eq!(refused, crate::application::sync_join::NOT_UPLOADED_YET);
    assert_ne!(world.vault_name(), world.synced_name);
    assert_eq!(key_of(&world.joiner), world.joiner_key);
    assert_eq!(world.served().snapshot_fetches, 0);
    assert!(!world.served().activated);
    let pending = world
        .store
        .load_join_state()
        .expect("join state")
        .expect("still joining");
    assert!(pending.pending_join.is_some());
    assert_eq!(pending.head, None);
}
