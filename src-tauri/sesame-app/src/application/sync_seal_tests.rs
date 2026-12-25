use std::path::PathBuf;

use crate::application::sync::SyncStore;
use crate::application::sync_adopt::adopt_with;
use crate::application::tests::FakeEffects;
use crate::network::test_server::{Reply, TestServer};
use crate::sync::client::SyncClient;
use crate::sync::coordinator::Coordinator;
use crate::sync::identity::{DeviceIdentity, IdentityFiles};
use crate::sync::key_change::{fictional_recovery, PreparedKeyChange};
use crate::sync::rekey_journal::{Journal, JournalFiles};
use crate::sync::state::SyncState;
use crate::test_support::{block_on, TestVault};
use crate::vault::random_id;

const PASSWORD: &str = "fictional master password";

struct Folder {
    path: PathBuf,
}

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("sesame-seal-{}", random_id()));
        std::fs::create_dir_all(&path).expect("folder");
        Self { path }
    }

    fn store(&self) -> SyncStore {
        SyncStore::new(self.path.clone())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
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

fn sealed_identity(vault: &TestVault, store: &SyncStore) -> DeviceIdentity {
    let identity = DeviceIdentity::generate().expect("identity");
    let session = vault.state.session.lock().expect("session lock");
    store
        .save_identity_for(session.as_ref().expect("unlocked"), &identity)
        .expect("sealed");
    identity
}

fn payload_of(vault: &TestVault) -> crate::vault::VaultPayload {
    let session = vault.state.session.lock().expect("session lock");
    session
        .as_ref()
        .expect("unlocked")
        .open_payload()
        .expect("payload")
        .clone()
}

fn opens(store: &SyncStore, key: &[u8; 32]) -> bool {
    crate::sync::identity::load_sealed(&store.identity_path(), key).is_ok()
}

#[test]
fn a_key_change_moves_the_device_keys_to_the_new_vault_key() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let folder = Folder::new();
    let store = folder.store();
    let identity = sealed_identity(&vault, &store);
    let old = key_of(&vault);
    let payload = payload_of(&vault);

    {
        let mut session = vault.state.session.lock().expect("session lock");
        adopt_with(
            session.as_mut().expect("unlocked"),
            &[41u8; 32],
            payload,
            PASSWORD,
            None,
            &store.identity_path(),
        )
        .expect("adopted");
    }

    assert!(opens(&store, &[41u8; 32]));
    assert!(!opens(&store, &old));
    let loaded = store.this_identity(&vault.state).expect("loaded");
    assert_eq!(loaded.device_id, identity.device_id);
}

#[test]
fn a_key_change_whose_vault_write_fails_keeps_the_old_seal_and_the_next_unlock_drops_the_extra_one()
{
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let folder = Folder::new();
    let store = folder.store();
    sealed_identity(&vault, &store);
    let old = key_of(&vault);
    let payload = payload_of(&vault);
    let blocked = folder.path.join("blocked");
    std::fs::write(&blocked, b"not a directory").expect("blocking file");

    {
        let mut session = vault.state.session.lock().expect("session lock");
        let unlocked = session.as_mut().expect("unlocked");
        let original = std::mem::replace(&mut unlocked.path, blocked.join("vault.sesame"));
        assert!(adopt_with(
            unlocked,
            &[42u8; 32],
            payload,
            PASSWORD,
            None,
            &store.identity_path(),
        )
        .is_err());
        unlocked.path = original;
    }

    assert_eq!(key_of(&vault), old);
    assert!(opens(&store, &old));
    {
        let session = vault.state.session.lock().expect("session lock");
        store
            .seal_device_files_for(session.as_ref().expect("unlocked"))
            .expect("next unlock");
    }
    assert!(opens(&store, &old));
    assert!(!opens(&store, &[42u8; 32]));
}

#[test]
fn the_state_a_cut_after_the_vault_commit_leaves_opens_with_the_new_key_and_loses_the_old_seal() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let folder = Folder::new();
    let store = folder.store();
    sealed_identity(&vault, &store);
    let old = key_of(&vault);
    crate::sync::identity::add_next_seal(&store.identity_path(), &old, &[43u8; 32])
        .expect("both seals");
    let payload = payload_of(&vault);
    {
        let mut session = vault.state.session.lock().expect("session lock");
        let elsewhere = folder.path.join("not-the-identity.sesame");
        adopt_with(
            session.as_mut().expect("unlocked"),
            &[43u8; 32],
            payload,
            PASSWORD,
            None,
            &elsewhere,
        )
        .expect("adopted");
    }
    assert!(opens(&store, &old), "the old seal is still on disk");

    {
        let session = vault.state.session.lock().expect("session lock");
        store
            .seal_device_files_for(session.as_ref().expect("unlocked"))
            .expect("next unlock");
    }

    assert!(opens(&store, &[43u8; 32]));
    assert!(!opens(&store, &old));
}

#[test]
fn a_key_change_on_a_device_without_sync_keys_creates_none() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let folder = Folder::new();
    let store = folder.store();
    let payload = payload_of(&vault);

    {
        let mut session = vault.state.session.lock().expect("session lock");
        adopt_with(
            session.as_mut().expect("unlocked"),
            &[44u8; 32],
            payload,
            PASSWORD,
            None,
            &store.identity_path(),
        )
        .expect("adopted");
    }

    assert!(!store.identity_present());
}

fn legacy_journal(store: &SyncStore) {
    let creator = DeviceIdentity::generate().expect("creator");
    let other = DeviceIdentity::generate().expect("other");
    let label = |device: &DeviceIdentity| {
        crate::sync::engine::seal_label(&[9u8; 32], "vaultAAAAAAAAAAAA01", &device.device_id, "D")
            .expect("label")
    };
    let mut list =
        crate::sync::devicelist::DeviceList::verify(&[crate::sync::engine::create_entry(
            &creator,
            "vaultAAAAAAAAAAAA01",
            &label(&creator),
        )])
        .expect("list");
    let add = crate::sync::engine::add_entry(
        &creator,
        &list,
        &crate::sync::engine::NewDevice {
            device_id: &other.device_id,
            signing_key: "AAAA",
            package_key: "AAAA",
        },
        &label(&other),
        0,
    );
    if let Ok(add) = add {
        let _ = list.extend(&add);
    }
    let removal = crate::sync::engine::rotate_entry(&creator, &list).expect("a key change entry");
    Journal::new(
        &removal,
        list.head_digest(),
        &[45u8; 32],
        fictional_recovery(),
        1,
    )
    .save(&store.journal_path())
    .expect("legacy journal");
}

fn unlock(vault: &TestVault, folder: &Folder) {
    vault.state.lock_for_lifecycle().expect("locked");
    crate::application::lifecycle::unlock_vault_in_state(
        &vault.state,
        &crate::release::ReleasePresence::default(),
        &FakeEffects::with_sync(
            vault.path().to_path_buf(),
            folder.path.clone(),
            Coordinator::new(),
        ),
        zeroize::Zeroizing::new(PASSWORD.to_string()),
    )
    .expect("unlocked");
}

#[test]
fn older_device_keys_and_an_older_journal_are_left_alone_and_never_used() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let vault_id = payload_of(&vault).vault_id.clone().expect("vault id");
    let folder = Folder::new();
    let store = folder.store();
    let identity = DeviceIdentity::generate().expect("identity");
    identity.save(&store.identity_path()).expect("older keys");
    legacy_journal(&store);
    let mut state = SyncState::new(&vault_id, &identity.device_id);
    state.entries = vec![crate::sync::engine::create_entry(
        &identity,
        &vault_id,
        &crate::sync::engine::seal_label(&key_of(&vault), &vault_id, &identity.device_id, "D")
            .expect("label"),
    )];
    state.activated_epoch = 1;
    store.save_state(&state).expect("state");
    let keys = std::fs::read(store.identity_path()).expect("keys bytes");
    let journal = std::fs::read(store.journal_path()).expect("journal bytes");

    unlock(&vault, &folder);

    assert_eq!(std::fs::read(store.identity_path()).expect("keys"), keys);
    assert_eq!(
        std::fs::read(store.journal_path()).expect("journal"),
        journal
    );
    assert!(store.older_keys());
    assert_eq!(
        store.this_identity(&vault.state).err().as_deref(),
        Some(crate::sync::identity::OLDER_KEYS)
    );
    {
        let session = vault.state.session.lock().expect("session lock");
        assert!(store
            .load_journal_for(session.as_ref().expect("unlocked"))
            .is_err());
    }
    std::fs::remove_file(store.journal_path()).expect("no journal");
    let server = TestServer::start(|_| Reply::json(500, &serde_json::json!({})));
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");
    let effects = FakeEffects::new(vault.path().to_path_buf());
    assert_eq!(
        block_on(crate::application::sync_transfer::upload_vault_in_state(
            &vault.state,
            &store,
            &client,
        ))
        .err()
        .map(String::from)
        .as_deref(),
        Some(crate::sync::identity::OLDER_KEYS)
    );
    assert_eq!(
        block_on(crate::application::sync_transfer::download_vault_in_state(
            &vault.state,
            &store,
            &client,
            &effects,
        ))
        .err()
        .map(String::from)
        .as_deref(),
        Some(crate::sync::identity::OLDER_KEYS)
    );
    let view = block_on(crate::application::sync::sync_status_in_state(
        &vault.state,
        &store,
        Some(state),
        true,
        &client,
    ))
    .expect("status");
    assert_eq!(view.state, "older_keys");
    assert!(server.requests().is_empty(), "nothing reached the server");
    assert_eq!(
        crate::application::sync_transfer::classify_transfer_failure(
            &crate::sync::failure::SyncFailure::from_device_keys(
                crate::sync::identity::OLDER_KEYS.to_string()
            )
        ),
        crate::sync::coordinator::Outcome::Halt(crate::sync::coordinator::Halt::SetUpAgain)
    );
    assert_eq!(std::fs::read(store.identity_path()).expect("keys"), keys);
}

#[test]
fn a_locked_vault_reaches_no_sync_server_and_leaves_the_device_files_alone() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let vault_id = payload_of(&vault).vault_id.clone().expect("vault id");
    let folder = Folder::new();
    let store = folder.store();
    let identity = sealed_identity(&vault, &store);
    let mut state = SyncState::new(&vault_id, &identity.device_id);
    state.entries = vec![crate::sync::engine::create_entry(
        &identity,
        &vault_id,
        &crate::sync::engine::seal_label(&key_of(&vault), &vault_id, &identity.device_id, "D")
            .expect("label"),
    )];
    state.activated_epoch = 1;
    store.save_state(&state).expect("state");
    let empty = Folder::new();
    let empty_store = empty.store();
    *vault.state.session.lock().expect("session lock") = None;
    let identity_bytes = std::fs::read(store.identity_path()).expect("identity bytes");
    let server = TestServer::start(|_| Reply::json(500, &serde_json::json!({})));
    let client = || SyncClient::for_tests(&server.base(), "fictional-token", "unused");
    let effects = FakeEffects::new(vault.path().to_path_buf());
    let prepared = PreparedKeyChange::default();

    let refusals: Vec<(&str, Result<(), String>)> = vec![
        (
            "upload",
            block_on(crate::application::sync_transfer::upload_vault_in_state(
                &vault.state,
                &store,
                &client(),
            ))
            .map(|_| ())
            .map_err(String::from),
        ),
        (
            "download",
            block_on(crate::application::sync_transfer::download_vault_in_state(
                &vault.state,
                &store,
                &client(),
                &effects,
            ))
            .map(|_| ())
            .map_err(String::from),
        ),
        (
            "take the new key",
            block_on(crate::application::sync_transfer::take_new_key_in_state(
                &vault.state,
                &store,
                &effects,
                &client(),
                PASSWORD.to_string(),
            ))
            .map(|_| ()),
        ),
        (
            "remove a device",
            block_on(crate::application::sync_transfer::rekey_without_in_state(
                &vault.state,
                &store,
                &effects,
                &client(),
                crate::application::sync_transfer::RekeyRequest {
                    prepared: &prepared,
                    subject: Some("fictionalOtherDevice01"),
                    master_password: PASSWORD,
                    adopt_locally: true,
                    shown_kit: None,
                },
            )),
        ),
        (
            "rotate",
            block_on(crate::application::sync_transfer::rekey_without_in_state(
                &vault.state,
                &store,
                &effects,
                &client(),
                crate::application::sync_transfer::RekeyRequest {
                    prepared: &prepared,
                    subject: None,
                    master_password: PASSWORD,
                    adopt_locally: true,
                    shown_kit: None,
                },
            )),
        ),
        (
            "leave",
            block_on(crate::application::sync_transfer::leave_vault_in_state(
                &vault.state,
                &store,
                &effects,
                &client(),
                &identity.device_id,
                PASSWORD,
            )),
        ),
        (
            "upgrade the device key",
            block_on(crate::application::sync::upgrade_device_key_in_state(
                &vault.state,
                &store,
                &client(),
            )),
        ),
        (
            "resolve a conflict",
            block_on(
                crate::application::sync_transfer::resolve_conflict_in_state(
                    &vault.state,
                    &crate::release::ReleasePresence::default(),
                    &store,
                    &effects,
                    &client(),
                    "this".into(),
                ),
            )
            .map(|_| ()),
        ),
        (
            "run",
            block_on(
                crate::application::sync_transfer::run_one_transfer_in_state(
                    &vault.state,
                    &store,
                    &client(),
                    &effects,
                    state.clone(),
                    || async { Ok(client()) },
                ),
            )
            .map(|_| ())
            .map_err(String::from),
        ),
        (
            "create",
            block_on(crate::application::sync::create_vault_in_state(
                &vault.state,
                &empty_store,
                &client(),
                "Fictional laptop",
            ))
            .map(|_| ()),
        ),
        (
            "reset",
            block_on(crate::application::sync::reset_vault_in_state(
                &vault.state,
                &store,
                PASSWORD,
                || async { Ok(client()) },
            )),
        ),
        (
            "join",
            block_on(crate::application::sync_join::join_with_code_in_state(
                &vault.state,
                &empty_store,
                &effects,
                &client(),
                crate::application::sync_join::JoinRequest {
                    code: "unused",
                    label: "Fictional phone",
                    master_password: PASSWORD,
                    pending: None,
                },
                || async {},
            ))
            .map(|_| ()),
        ),
    ];

    for (name, result) in refusals {
        let message = result.expect_err(name);
        assert!(
            message.contains("Unlock") || message == "sync_locked",
            "{name}: {message}"
        );
    }
    assert!(server.requests().is_empty(), "{:?}", server.paths());
    assert_eq!(
        std::fs::read(store.identity_path()).expect("identity bytes"),
        identity_bytes
    );
    assert!(!empty_store.identity_present());
}

fn label_for(vault: &TestVault, vault_id: &str, device: &DeviceIdentity) -> String {
    crate::sync::engine::seal_label(&key_of(vault), vault_id, &device.device_id, "D")
        .expect("label")
}

fn joined_device(vault: &TestVault, store: &SyncStore) -> (DeviceIdentity, SyncState) {
    let vault_id = payload_of(vault).vault_id.clone().expect("vault id");
    let identity = sealed_identity(vault, store);
    let mut state = SyncState::new(&vault_id, &identity.device_id);
    state.entries = vec![crate::sync::engine::create_entry(
        &identity,
        &vault_id,
        &label_for(vault, &vault_id, &identity),
    )];
    state.activated_epoch = 1;
    {
        let session = vault.state.session.lock().expect("session lock");
        store
            .pin_device_list_for(
                session.as_ref().expect("unlocked"),
                &state.list().expect("list"),
            )
            .expect("pinned");
    }
    store.save_state(&state).expect("state");
    (identity, state)
}

fn with_another_device(
    vault: &TestVault,
    signer: &DeviceIdentity,
    state: &SyncState,
) -> (DeviceIdentity, SyncState) {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;

    let other = DeviceIdentity::generate().expect("other");
    let list = state.list().expect("list");
    let add = crate::sync::engine::add_entry(
        signer,
        &list,
        &crate::sync::engine::NewDevice {
            device_id: &other.device_id,
            signing_key: &URL_SAFE_NO_PAD.encode(other.signing_public_key()),
            package_key: &URL_SAFE_NO_PAD.encode(other.package_public_key()),
        },
        &label_for(vault, &state.vault_id, &other),
        0,
    )
    .expect("add");
    let mut next = state.clone();
    next.entries.push(add);
    (other, next)
}

#[test]
fn a_device_list_that_someone_else_began_is_refused_before_any_key_is_used() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let folder = Folder::new();
    let store = folder.store();
    let (identity, state) = joined_device(&vault, &store);
    assert!(store.this_identity(&vault.state).is_ok());

    let attacker = DeviceIdentity::generate().expect("attacker");
    let forged_label = |device: &DeviceIdentity| {
        crate::sync::engine::seal_label(&[7u8; 32], &state.vault_id, &device.device_id, "D")
            .expect("label")
    };
    let mut forged = SyncState::new(&state.vault_id, &identity.device_id);
    forged.entries = vec![crate::sync::engine::create_entry(
        &attacker,
        &state.vault_id,
        &forged_label(&attacker),
    )];
    forged.activated_epoch = 1;
    let (_, forged) = {
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use base64::Engine;
        let list = forged.list().expect("forged list");
        let add = crate::sync::engine::add_entry(
            &attacker,
            &list,
            &crate::sync::engine::NewDevice {
                device_id: &identity.device_id,
                signing_key: &URL_SAFE_NO_PAD.encode(identity.signing_public_key()),
                package_key: &URL_SAFE_NO_PAD.encode(identity.package_public_key()),
            },
            &forged_label(&identity),
            0,
        )
        .expect("add");
        let mut next = forged.clone();
        next.entries.push(add);
        ((), next)
    };
    forged.list().expect("the forged list is a valid chain");
    store.save_state(&forged).expect("forged state");

    assert_eq!(
        store.this_identity(&vault.state).err().as_deref(),
        Some(crate::sync::identity::LIST_NOT_PINNED)
    );
    let server = TestServer::start(|_| Reply::json(500, &serde_json::json!({})));
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");
    let refused = block_on(crate::application::sync_transfer::upload_vault_in_state(
        &vault.state,
        &store,
        &client,
    ));
    assert_eq!(
        refused.err().map(String::from).as_deref(),
        Some(crate::sync::identity::LIST_NOT_PINNED)
    );
    let view = block_on(crate::application::sync::sync_status_in_state(
        &vault.state,
        &store,
        Some(forged),
        true,
        &client,
    ))
    .expect("status");
    assert_eq!(view.state, "mismatch");
    assert!(server.requests().is_empty(), "nothing reached the server");
    assert_eq!(
        crate::application::sync_transfer::classify_transfer_failure(
            &crate::sync::failure::SyncFailure::from_device_keys(
                crate::sync::identity::LIST_NOT_PINNED.to_string()
            )
        ),
        crate::sync::coordinator::Outcome::Halt(crate::sync::coordinator::Halt::SetUpAgain)
    );
}

#[test]
fn the_pinned_position_follows_the_list_and_a_list_cut_back_below_it_is_refused() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let folder = Folder::new();
    let store = folder.store();
    let (identity, state) = joined_device(&vault, &store);
    let (_, longer) = with_another_device(&vault, &identity, &state);
    store.save_state(&longer).expect("longer state");

    let loaded = store.this_identity(&vault.state).expect("a longer list");
    assert_eq!(loaded.pinned_list().expect("pinned").index, 1);
    let again = store.this_identity(&vault.state).expect("still fine");
    assert_eq!(
        again.pinned_list().expect("pinned").index,
        2,
        "the pin moved to the new head"
    );

    store.save_state(&state).expect("the list cut back");
    assert_eq!(
        store.this_identity(&vault.state).err().as_deref(),
        Some(crate::sync::identity::LIST_NOT_PINNED)
    );
}

#[test]
fn sealed_keys_with_no_pinned_position_do_not_work_with_a_complete_sync_state() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let folder = Folder::new();
    let store = folder.store();
    let (identity, state) = joined_device(&vault, &store);
    let pinned = std::fs::read(store.identity_path()).expect("pinned file");
    {
        let session = vault.state.session.lock().expect("session lock");
        store
            .save_identity_for(
                session.as_ref().expect("unlocked"),
                &DeviceIdentity::generate().expect("unpinned"),
            )
            .expect("an unpinned file");
    }
    assert_eq!(
        store.this_identity(&vault.state).err().as_deref(),
        Some(crate::sync::identity::LIST_NOT_PINNED)
    );

    std::fs::write(store.identity_path(), &pinned).expect("restored");
    store.forget_state().expect("no state");
    assert_eq!(
        store
            .this_identity(&vault.state)
            .expect("no list to protect")
            .device_id,
        identity.device_id
    );

    let mut edited: serde_json::Value = serde_json::from_slice(&pinned).expect("json");
    edited["pinned"]["digest"] = serde_json::json!("fictional-digest");
    std::fs::write(
        store.identity_path(),
        serde_json::to_vec(&edited).expect("bytes"),
    )
    .expect("edited file");
    assert!(
        store.this_identity(&vault.state).is_err(),
        "the pinned position is covered by the seal"
    );
    let _ = state;
}

#[test]
fn device_keys_sealed_for_another_vault_key_show_as_needing_to_join_again() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let folder = Folder::new();
    let store = folder.store();
    let identity = sealed_identity(&vault, &store);
    let entry = crate::sync::engine::create_entry(&identity, "fictionalVault00000001", "label");
    let mut joined = SyncState::new("fictionalVault00000001", &identity.device_id);
    joined.entries = vec![entry];
    joined.activated_epoch = 1;
    store.save_state(&joined).expect("state");
    crate::sync::identity::save_sealed(&identity, &store.identity_path(), &[9u8; 32])
        .expect("sealed for another key");
    assert!(store.this_identity(&vault.state).is_err());
    let server = TestServer::start(|_| Reply::json(500, &serde_json::json!({})));
    let client = SyncClient::for_tests(&server.base(), "fictional-token", "unused");

    let view = block_on(crate::application::sync::sync_status_in_state(
        &vault.state,
        &store,
        Some(joined),
        true,
        &client,
    ))
    .expect("status");

    assert_eq!(view.state, "mismatch");
    assert!(view.enrolled);
    assert!(server.requests().is_empty(), "nothing reached the server");
}
