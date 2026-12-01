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
            [41u8; 32],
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
            [42u8; 32],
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
            [43u8; 32],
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
            [44u8; 32],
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

fn version_of(path: &std::path::Path) -> u64 {
    let body: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path).expect("file")).expect("json");
    body["version"].as_u64().expect("version")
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
fn an_unlock_seals_older_device_keys_and_refuses_an_older_journal() {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let folder = Folder::new();
    let store = folder.store();
    let identity = DeviceIdentity::generate().expect("identity");
    identity
        .save(&store.identity_path())
        .expect("legacy identity");
    legacy_journal(&store);
    let planted = std::fs::read(store.journal_path()).expect("journal bytes");
    assert_eq!(version_of(&store.identity_path()), 2);
    assert_eq!(version_of(&store.journal_path()), 1);

    unlock(&vault, &folder);

    assert_eq!(version_of(&store.identity_path()), 3);
    assert_eq!(
        std::fs::read(store.journal_path()).expect("journal bytes"),
        planted,
        "an unlock leaves a journal it did not seal as it found it"
    );
    let key = key_of(&vault);
    let loaded = crate::sync::identity::load_sealed(&store.identity_path(), &key).expect("sealed");
    assert_eq!(loaded.signing_public_key(), identity.signing_public_key());
    assert_eq!(loaded.package_public_key(), identity.package_public_key());
    assert!(
        crate::sync::rekey_journal::load_sealed(&store.journal_path(), &key).is_err(),
        "a journal the device protector alone could write is not a key change"
    );
    let session = vault.state.session.lock().expect("session lock");
    assert!(store
        .load_journal_for(session.as_ref().expect("unlocked"))
        .is_err());
}

#[cfg(unix)]
#[test]
fn an_unlock_whose_migration_cannot_write_still_unlocks_and_the_next_one_migrates() {
    use std::os::unix::fs::PermissionsExt;

    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    let folder = Folder::new();
    let store = folder.store();
    DeviceIdentity::generate()
        .expect("identity")
        .save(&store.identity_path())
        .expect("legacy identity");
    let before = std::fs::read(store.identity_path()).expect("bytes");
    std::fs::set_permissions(&folder.path, std::fs::Permissions::from_mode(0o555))
        .expect("read only");

    unlock(&vault, &folder);

    std::fs::set_permissions(&folder.path, std::fs::Permissions::from_mode(0o755))
        .expect("writable");
    assert_eq!(std::fs::read(store.identity_path()).expect("bytes"), before);
    assert!(
        store.this_identity(&vault.state).is_ok(),
        "the old file still works"
    );

    unlock(&vault, &folder);

    assert_eq!(version_of(&store.identity_path()), 3);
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
            .map(|_| ()),
        ),
        (
            "download",
            block_on(crate::application::sync_transfer::download_vault_in_state(
                &vault.state,
                &store,
                &client(),
                &effects,
            ))
            .map(|_| ()),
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
            .map(|_| ()),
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
