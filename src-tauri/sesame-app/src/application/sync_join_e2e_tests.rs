use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;

use crate::application::sync::SyncStore;
use crate::application::sync_join::{join_with_code_in_state, JoinRequest, SyncAdoptResult};
use crate::application::tests::FakeEffects;
use crate::network::test_server::{Recorded, Reply, TestServer};
use crate::sync::client::{SyncClient, SyncError};
use crate::sync::devicelist::DeviceList;
use crate::sync::engine::{
    add_entry, build_header, create_entry, plan_header, seal_label, NewDevice,
};
use crate::sync::identity::DeviceIdentity;
use crate::sync::pairing::ApproverIdentity;
use crate::sync::pake;
use crate::sync::request::KeyPackageV3;
use crate::test_support::{block_on, TestVault};
use crate::vault::random_id;

const PASSWORD: &str = "fictional master password";
const JOINER_LABEL: &str = "Fictional phone";
const ACTIVATE: &str = "/v1/sync/activate";
const KEY_PACKAGE: &str = "/v1/sync/key-package";

fn key_of(vault: &TestVault) -> [u8; 32] {
    let session = vault.state.session.lock().expect("session lock");
    session
        .as_ref()
        .expect("unlocked")
        .expose_vault_key(|key| Ok(*key))
        .expect("key")
}

fn forward(upstream: &str, request: &Recorded) -> Reply {
    let address = upstream.trim_start_matches("http://");
    let mut stream = std::net::TcpStream::connect(address).expect("upstream");
    let wait = Some(std::time::Duration::from_secs(30));
    stream.set_read_timeout(wait).expect("read deadline");
    stream.set_write_timeout(wait).expect("write deadline");
    let asked = format!("{} {}", request.method, request.path);
    let mut head = format!(
        "{} {} HTTP/1.0\r\nHost: {address}\r\n",
        request.method, request.path
    );
    for (name, value) in &request.headers {
        if !matches!(
            name.as_str(),
            "host" | "connection" | "content-length" | "keep-alive" | "transfer-encoding"
        ) {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        request.body.len()
    ));
    stream.write_all(head.as_bytes()).expect("forward head");
    stream.write_all(&request.body).expect("forward body");
    let mut answer = Vec::new();
    stream
        .read_to_end(&mut answer)
        .unwrap_or_else(|error| panic!("the test service did not answer {asked} in time: {error}"));
    let split = answer
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("answer head");
    let text = String::from_utf8_lossy(&answer[..split]).to_string();
    let mut lines = text.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|code| code.parse().ok())
        .expect("status");
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
        .filter(|(name, _)| {
            !matches!(
                name.to_ascii_lowercase().as_str(),
                "content-length" | "connection" | "transfer-encoding"
            )
        })
        .collect();
    Reply {
        status,
        headers,
        body: answer[split + 4..].to_vec(),
    }
}

struct Approver {
    identity: DeviceIdentity,
    client: SyncClient,
    code: String,
    vault_id: String,
    vault_key: [u8; 32],
    list: DeviceList,
    answered: Mutex<Option<pake::Answered>>,
    approved: Mutex<bool>,
}

impl Approver {
    async fn step(&self) {
        let Ok(view) = self.client.devices().await else {
            return;
        };
        for pairing in view.pairings {
            let unanswered = self.answered.lock().expect("answered").is_none();
            if pairing.state == "offered" && unanswered {
                let ad = ApproverIdentity {
                    device_id: self.identity.device_id.clone(),
                    signing_key: URL_SAFE_NO_PAD.encode(self.identity.signing_public_key()),
                    vault_id: self.vault_id.clone(),
                    head_digest: self.list.head_digest().to_string(),
                }
                .encode()
                .expect("approver ad");
                let offer = URL_SAFE_NO_PAD.decode(&pairing.offer).expect("offer");
                let (answered, _) = pake::answer(&self.code, &offer, &ad).expect("answer");
                self.client
                    .answer_pairing(&self.identity, &pairing.device_id, &answered.message)
                    .await
                    .expect("answer pairing");
                *self.answered.lock().expect("answered") = Some(answered);
                continue;
            }
            let Some(confirm) = pairing.confirm.as_deref() else {
                continue;
            };
            if *self.approved.lock().expect("approved") {
                continue;
            }
            self.answered
                .lock()
                .expect("answered")
                .take()
                .expect("answered first")
                .verify_confirmation(&URL_SAFE_NO_PAD.decode(confirm).expect("confirm"))
                .expect("the joining device proved the code");
            let add = add_entry(
                &self.identity,
                &self.list,
                &NewDevice {
                    device_id: &pairing.device_id,
                    signing_key: &pairing.signing_key,
                    package_key: &pairing.package_key,
                },
                &seal_label(
                    &self.vault_key,
                    &self.vault_id,
                    &pairing.device_id,
                    JOINER_LABEL,
                )
                .expect("label"),
                1,
            )
            .expect("add");
            let recipient = URL_SAFE_NO_PAD
                .decode(&pairing.package_key)
                .expect("package key");
            let sealed = crate::sync::keys::seal_for_recipient(
                &self.vault_key,
                &recipient,
                &self.vault_id,
                self.list.epoch(),
            )
            .expect("sealed key");
            let package = self.identity.sign_key_package(KeyPackageV3 {
                vault_id: self.vault_id.clone(),
                sender_device_id: self.identity.device_id.clone(),
                recipient_device_id: pairing.device_id.clone(),
                vault_epoch: self.list.epoch(),
                entry_digest: add.digest(),
                ciphertext: URL_SAFE_NO_PAD.encode(sealed),
                signature: String::new(),
            });
            self.client
                .approve(&self.identity, &add, &package)
                .await
                .expect("approve");
            *self.approved.lock().expect("approved") = true;
        }
    }
}

struct World {
    synced: TestVault,
    joiner: TestVault,
    store: SyncStore,
    directory: PathBuf,
    synced_key: [u8; 32],
    joiner_key: [u8; 32],
    synced_name: String,
    approver: Approver,
    proxy: TestServer,
    upstream: String,
    instance: String,
    drop_next_activation_answer: Arc<Mutex<bool>>,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

fn world() -> World {
    let upstream = std::env::var("SESAME_SYNC_E2E_URL").expect("url");
    let instance = std::env::var("SESAME_SYNC_E2E_KEY").expect("key");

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

    let approver = DeviceIdentity::generate().expect("approver");
    let approver_client = SyncClient::for_tests(&upstream, "fictional-laptop", &instance);
    let create = create_entry(
        &approver,
        &vault_id,
        &seal_label(
            &synced_key,
            &vault_id,
            &approver.device_id,
            "Fictional laptop",
        )
        .expect("label"),
    );
    block_on(approver_client.create_vault(&approver, &create)).expect("create vault");
    let list = DeviceList::verify(std::slice::from_ref(&create)).expect("list");
    let plan = plan_header(&approver.device_id, &list, None).expect("plan");
    let padded = crate::vault::crypto::serialize_payload(&payload).expect("padded");
    let blob =
        crate::vault::crypto::encrypt_bytes(&synced_key, &padded, &plan.aad()).expect("encrypted");
    let nonce = URL_SAFE_NO_PAD.decode(&blob.nonce).expect("nonce");
    let ciphertext = URL_SAFE_NO_PAD
        .decode(&blob.ciphertext)
        .expect("ciphertext");
    let header = build_header(&approver, &plan, &nonce, &ciphertext);
    block_on(approver_client.upload(&approver, &header, &ciphertext)).expect("upload");

    let joiner = TestVault::with_login("fictional-login", "https://northwind.example");
    let joiner_key = key_of(&joiner);
    let directory = std::env::temp_dir().join(format!("sesame-join-e2e-{}", random_id()));
    std::fs::create_dir_all(&directory).expect("store folder");
    let store = SyncStore::new(directory.clone());

    let drop_next_activation_answer = Arc::new(Mutex::new(false));
    let dropping = drop_next_activation_answer.clone();
    let forwarded = upstream.clone();
    let proxy = TestServer::start(move |request: &Recorded| {
        let reply = forward(&forwarded, request);
        if request.method == "POST" && request.path == ACTIVATE {
            let mut dropping = dropping.lock().expect("drop flag");
            if *dropping && reply.status < 300 {
                *dropping = false;
                return Reply::disconnect();
            }
        }
        reply
    });

    World {
        synced,
        joiner,
        store,
        directory,
        synced_key,
        joiner_key,
        synced_name: "Fictional synced vault".into(),
        approver: Approver {
            identity: approver,
            client: approver_client,
            code: pake::generate_code().expect("code"),
            vault_id,
            vault_key: synced_key,
            list,
            answered: Mutex::new(None),
            approved: Mutex::new(false),
        },
        proxy,
        upstream,
        instance,
        drop_next_activation_answer,
    }
}

impl World {
    fn joiner_client(&self) -> SyncClient {
        SyncClient::for_tests(&self.proxy.base(), "fictional-phone", &self.instance)
    }

    fn join(&self) -> Result<SyncAdoptResult, String> {
        let client = self.joiner_client();
        let pending = self.store.load_join_state().expect("join state");
        let approver = &self.approver;
        block_on(join_with_code_in_state(
            &self.joiner.state,
            &self.store,
            &FakeEffects::new(PathBuf::new()),
            &client,
            JoinRequest {
                code: &approver.code,
                label: JOINER_LABEL,
                master_password: PASSWORD,
                pending,
            },
            move || approver.step(),
        ))
    }

    fn package_is_gone_from_the_service(&self) -> bool {
        let direct = SyncClient::for_tests(&self.upstream, "fictional-phone", &self.instance);
        matches!(block_on(direct.key_package()), Err(SyncError::NotFound))
    }

    fn package_fetches_after_first_activation(&self) -> usize {
        let requests = self.proxy.requests();
        let first = requests
            .iter()
            .position(|request| request.method == "POST" && request.path == ACTIVATE)
            .expect("an activation");
        requests[first + 1..]
            .iter()
            .filter(|request| request.method == "GET" && request.path == KEY_PACKAGE)
            .count()
    }

    fn activations(&self) -> usize {
        self.proxy
            .requests()
            .iter()
            .filter(|request| request.method == "POST" && request.path == ACTIVATE)
            .count()
    }

    fn assert_joined(&self, joined: &SyncAdoptResult) {
        let vault_name = {
            let session = self.joiner.state.session.lock().expect("session lock");
            session
                .as_ref()
                .expect("unlocked")
                .open_payload()
                .expect("payload")
                .vault_name
                .clone()
        };
        assert_eq!(vault_name, self.synced_name);
        assert_eq!(key_of(&self.joiner), self.synced_key);
        assert!(!self.store.journal_path().exists(), "the journal is gone");
        let identity = self.store.identity_path();
        assert!(crate::sync::identity::load_sealed(&identity, &self.synced_key).is_ok());
        assert_eq!(
            crate::sync::identity::load_sealed(&identity, &self.joiner_key)
                .err()
                .as_deref(),
            Some(sesame_sync::seal::SEALED_FOR_ANOTHER_KEY)
        );
        let state = self.store.load_state().expect("state").expect("joined");
        assert!(state.pending_join.is_none());
        assert_eq!(state.activated_epoch, 1);
        assert!(sesame_core::loader::VaultLoader::read(self.joiner.path())
            .and_then(|file| {
                sesame_core::loader::VaultLoader::authenticate(
                    &file,
                    sesame_core::loader::Credential::RecoveryKit(&joined.recovery_kit),
                )
            })
            .is_ok());
        assert!(self.package_is_gone_from_the_service());
        assert_eq!(self.package_fetches_after_first_activation(), 0);
    }
}

#[test]
#[ignore = "needs a fresh Go test server named by SESAME_SYNC_E2E_URL and SESAME_SYNC_E2E_KEY"]
fn cancel_then_join_keeps_the_local_copy_and_reopens_the_synced_records() {
    use crate::application::sync_join::join_preflight_in_state;
    use crate::application::sync_pairing::cancel_pairing;
    use crate::application::sync_recovery::list_conflict_backups_in_state;
    use sesame_core::loader::{Credential, VaultLoader};

    fn assert_record(vault: &TestVault, id: &str, url: &str) {
        let session = vault.state.session.lock().expect("session");
        let payload = session
            .as_ref()
            .expect("unlocked")
            .open_payload()
            .expect("payload");
        assert_eq!(payload.entries.len(), 1);
        assert!(payload.entries[0].id == id && payload.entries[0].url == url);
    }

    let _guard = crate::test_support::pairing_state_guard();
    let world = world();
    let local = &world.joiner;
    let original = std::fs::read(local.path()).expect("original vault");
    let preflight = || {
        join_preflight_in_state(&local.state, &world.store, JOINER_LABEL, PASSWORD)
            .expect("ready to join")
    };
    let (label, pending) = preflight();
    let result = block_on(join_with_code_in_state(
        &local.state,
        &world.store,
        &FakeEffects::new(PathBuf::new()),
        &world.joiner_client(),
        JoinRequest {
            code: &world.approver.code,
            label: &label,
            master_password: PASSWORD,
            pending,
        },
        || async { cancel_pairing().expect("cancel the offer") },
    ));
    assert_eq!(result.err().as_deref(), Some("Pairing was cancelled."));
    assert_eq!(world.activations(), 0);
    assert!(world.store.load_join_state().expect("join state").is_none());
    assert!(!world.store.journal_path().exists());
    assert!(!world.store.identity_path().exists());
    assert!(std::fs::read(local.path()).expect("unchanged vault") == original);
    local.reopen();
    assert_record(local, "fictional-login", "https://northwind.example");

    assert!(preflight().1.is_none());
    let joined = world.join().expect("retry with a new offer");
    world.assert_joined(&joined);
    assert_eq!(world.activations(), 1);
    for device in [&world.synced, local] {
        device.reopen();
        assert_record(device, "fictional-synced", "https://contoso.example");
    }
    let store = SyncStore::new(world.directory.clone());
    let copies = list_conflict_backups_in_state(&local.state, &store).expect("recovery copies");
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].side, "before-join");
    let backup = VaultLoader::read(&store.backup_dir().join(&copies[0].name)).expect("local copy");
    let recovered = VaultLoader::open(&backup, Credential::RecoveryKit(&local.recovery_kit))
        .expect("recover the local copy");
    assert_eq!(recovered.payload.entries.len(), 1);
    let entry = &recovered.payload.entries[0];
    assert!(entry.id == "fictional-login" && entry.url == "https://northwind.example");
    let active = VaultLoader::read(local.path()).expect("active vault");
    assert!(
        VaultLoader::authenticate(&active, Credential::RecoveryKit(&local.recovery_kit)).is_err()
    );
}

#[test]
#[ignore = "needs a fresh Go test server named by SESAME_SYNC_E2E_URL and SESAME_SYNC_E2E_KEY"]
fn a_device_joins_through_the_real_service_and_its_key_package_is_gone_afterwards() {
    let world = world();

    let joined = world.join().expect("joined");

    world.assert_joined(&joined);
    assert_eq!(world.activations(), 1);
}

#[test]
#[ignore = "needs a fresh Go test server named by SESAME_SYNC_E2E_URL and SESAME_SYNC_E2E_KEY"]
fn a_join_whose_activation_answer_is_lost_finishes_from_the_journal_through_the_real_service() {
    let world = world();
    *world.drop_next_activation_answer.lock().expect("drop flag") = true;

    assert!(world.join().is_err());
    assert!(world.store.journal_path().exists());
    assert!(world.package_is_gone_from_the_service());

    let joined = world.join().expect("the retry finishes");

    world.assert_joined(&joined);
    assert_eq!(world.activations(), 1, "no second activation");
}

#[test]
#[ignore = "needs a fresh Go test server named by SESAME_SYNC_E2E_URL and SESAME_SYNC_E2E_KEY"]
fn a_join_cut_after_activation_finishes_from_the_journal_through_the_real_service() {
    let world = world();
    let blocked = world.directory.join("blocked");
    std::fs::write(&blocked, b"not a directory").expect("blocking file");
    let original = Arc::new(Mutex::new(None));
    let kept = original.clone();
    *world.joiner.state.test_pause.lock().expect("pause") = Some(Arc::new(move |state, point| {
        if point == "adoptionSealed" {
            let mut session = state.session.lock().expect("session lock");
            let unlocked = session.as_mut().expect("unlocked");
            let path = std::mem::replace(&mut unlocked.path, blocked.join("vault.sesame"));
            kept.lock().expect("original").get_or_insert(path);
        }
    }));

    assert!(world.join().is_err());
    *world.joiner.state.test_pause.lock().expect("pause") = None;
    if let Some(path) = original.lock().expect("original").take() {
        let mut session = world.joiner.state.session.lock().expect("session lock");
        session.as_mut().expect("unlocked").path = path;
    }
    assert_ne!(key_of(&world.joiner), world.synced_key, "not adopted yet");
    assert_eq!(world.activations(), 1);
    assert!(world.package_is_gone_from_the_service());

    let joined = world.join().expect("the retry finishes");

    world.assert_joined(&joined);
    assert_eq!(world.activations(), 1, "no second activation");
}

#[test]
#[ignore = "needs a fresh Go test server named by SESAME_SYNC_E2E_URL and SESAME_SYNC_E2E_KEY"]
fn a_device_with_older_keys_resets_sync_through_the_real_service_and_sets_it_up_again() {
    use crate::application::sync::{create_vault_in_state, reset_vault_in_state};
    use crate::sync::identity::IdentityFiles;

    let upstream = std::env::var("SESAME_SYNC_E2E_URL").expect("url");
    let instance = std::env::var("SESAME_SYNC_E2E_KEY").expect("key");
    let client = || SyncClient::for_tests(&upstream, "fictional-laptop", &instance);
    let directory = std::env::temp_dir().join(format!("sesame-e2e-reset-{}", random_id()));
    std::fs::create_dir_all(&directory).expect("directory");
    let store = SyncStore::new(directory.clone());
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");

    block_on(create_vault_in_state(
        &vault.state,
        &store,
        &client(),
        "Fictional laptop",
    ))
    .expect("created");
    let first_device = store.this_identity(&vault.state).expect("keys");
    assert!(
        block_on(client().state()).is_ok(),
        "the service has the vault"
    );

    first_device
        .save(&store.identity_path())
        .expect("the same keys in the older format");
    assert!(store.older_keys());
    assert_eq!(
        store.this_identity(&vault.state).err().as_deref(),
        Some(crate::sync::identity::OLDER_KEYS)
    );

    assert!(block_on(reset_vault_in_state(
        &vault.state,
        &store,
        "fictional wrong password",
        || std::future::ready(Ok(client())),
    ))
    .is_err());
    assert!(
        block_on(client().state()).is_ok(),
        "a wrong password deletes nothing"
    );

    block_on(reset_vault_in_state(&vault.state, &store, PASSWORD, || {
        std::future::ready(Ok(client()))
    }))
    .expect("reset");

    assert!(matches!(
        block_on(client().state()),
        Err(SyncError::NotFound)
    ));
    assert!(!store.identity_present());
    assert!(store.load_state().expect("state").is_none());

    block_on(create_vault_in_state(
        &vault.state,
        &store,
        &client(),
        "Fictional laptop",
    ))
    .expect("set up again");
    let second_device = store.this_identity(&vault.state).expect("new keys");
    assert_ne!(second_device.device_id, first_device.device_id);
    assert!(second_device.pinned_list().is_some());
    let _ = std::fs::remove_dir_all(&directory);
}
