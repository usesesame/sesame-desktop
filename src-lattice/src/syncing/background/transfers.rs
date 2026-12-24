use super::{tests::seen, *};
use crate::{
    host::LatticeVaultHost,
    quick_window::approvals::{Opened, unlocked_window},
    tests::{encode_base64, test_profile::*, test_window::*},
};
use ed25519_dalek::Signer;
use sesame_app::{
    application::{lifecycle, logins},
    network::test_server::{FakeSesame, Recorded, Reply, TestServer},
    sync::{
        canonical::decode_range,
        coordinator::Halt,
        devicelist::{DeviceList, DeviceListEntry},
        engine::{NewDevice, add_entry, build_header, create_entry, plan_header, seal_label},
        failure::SyncFailure,
        header::Header,
        identity::DeviceIdentity,
        request::Receipt,
        state::{SyncState, change_digest},
    },
    test_support::login_input,
    vault::{UnlockedVault, crypto},
};
use sesame_native_ui::{
    Window as NativeWindow,
    backend::{Change, Draft, Fields, Password, RecordVault},
};
use std::sync::{MutexGuard, mpsc};

const CODE: &str = "abcdefghijklmnopqrstuvwxyzABCDEF-_0123456789";
const ACCEPTED_AT: &str = "2026-01-01T00:00:00Z";
const ACCEPTED_UNIX: u64 = 1_767_225_600;
const STATE: &str = "/v1/sync/state";
const DOWNLOAD: &str = "/v1/sync/snapshot";
const UPLOAD: &str = "/v1/sync/snapshots";

type During = (&'static str, Box<dyn FnOnce() + Send>);

struct World {
    vault_id: String,
    entries: Vec<DeviceListEntry>,
    headers: Vec<serde_json::Value>,
    snapshot: Option<(serde_json::Value, String)>,
    during: Option<During>,
}

fn base64url(bytes: &[u8]) -> String {
    encode_base64(bytes)
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_")
}

impl World {
    fn accept(&mut self, fake: &FakeSesame, header: &Header, ciphertext: String) -> Reply {
        let receipt = Receipt {
            vault_id: &header.vault_id,
            revision: header.revision,
            header_digest: &header.digest(),
            vault_epoch: header.vault_epoch,
            accepted_at: ACCEPTED_UNIX,
        };
        let signature = fake.signing_key.sign(&receipt.signing_payload());
        let mut served = serde_json::to_value(header).unwrap();
        served["digest"] = header.digest().into();
        served["receipt"] = base64url(&signature.to_bytes()).into();
        served["acceptedAt"] = ACCEPTED_AT.into();
        self.headers.push(served.clone());
        self.snapshot = Some((served.clone(), ciphertext));
        Reply::json(200, &served)
    }

    fn answer(&mut self, fake: &FakeSesame, request: &Recorded) -> Option<Reply> {
        let (path, query) = request.path.split_once('?').unwrap_or((&request.path, ""));
        let after = query
            .split('&')
            .find_map(|part| part.strip_prefix("after="))
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        Some(match (request.method.as_str(), path) {
            (_, "/v1/capabilities") => {
                let mut offer = fake.challenged_payload(request);
                offer["features"]["sync"] = true.into();
                Reply::json(200, &fake.signed(&offer))
            }
            (_, STATE) => Reply::json(
                200,
                &serde_json::json!({
                    "vaultId": self.vault_id,
                    "vaultEpoch": 1,
                    "currentRevision": self.headers.len(),
                    "deviceState": "approved",
                    "activatedEpoch": 1,
                }),
            ),
            (_, "/v1/sync/device-list") => {
                let entries: Vec<_> = self.entries.iter().filter(|e| e.index > after).collect();
                Reply::json(200, &serde_json::json!({ "entries": entries }))
            }
            (_, "/v1/sync/headers") => {
                let headers: Vec<_> = self
                    .headers
                    .iter()
                    .filter(|header| header["revision"].as_u64() > Some(after))
                    .collect();
                Reply::json(200, &serde_json::json!({ "headers": headers }))
            }
            (_, DOWNLOAD) => {
                let (header, ciphertext) = self.snapshot.clone().unwrap();
                Reply::json(
                    200,
                    &serde_json::json!({
                        "header": header,
                        "acceptedAt": ACCEPTED_AT,
                        "ciphertext": ciphertext,
                    }),
                )
            }
            ("POST", UPLOAD) => {
                let body: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
                let header = serde_json::from_value(body["header"].clone()).unwrap();
                let ciphertext = body["ciphertext"].as_str().unwrap().to_owned();
                self.accept(fake, &header, ciphertext)
            }
            ("POST", "/v1/sync/checkpoints") => Reply::json(200, &serde_json::json!({})),
            _ => return None,
        })
    }
}

struct Paired {
    desk: Opened,
    server: TestServer,
    world: Arc<Mutex<World>>,
    fake: FakeSesame,
    peer: DeviceIdentity,
    store: SyncStore,
    pace: Pace,
    _dir: TempDataDir,
}

fn with_vault<T>(core: &HostCore, read: impl FnOnce(&UnlockedVault) -> T) -> T {
    read(core.state.session.lock().unwrap().as_ref().unwrap())
}

fn paired(label: &str) -> Paired {
    let dir = TempDataDir::new(label);
    let desk = unlocked_window(&dir);
    let store = SyncStore::new(dir.0.clone());
    let peer = DeviceIdentity::generate().unwrap();
    let mut own = DeviceIdentity::generate().unwrap();
    let (vault_id, entries) = with_vault(&desk.core, |vault| {
        let payload = vault.open_payload().unwrap();
        let vault_id = payload.vault_id.clone().unwrap();
        let name = |device: &DeviceIdentity| {
            vault
                .expose_vault_key(|key| {
                    Ok(seal_label(key, &vault_id, &device.device_id, "Fictional desk").unwrap())
                })
                .unwrap()
        };
        let first = create_entry(&peer, &vault_id, &name(&peer));
        let mut list = DeviceList::verify(std::slice::from_ref(&first)).unwrap();
        let keys = create_entry(&own, &vault_id, &name(&own));
        let device = NewDevice {
            device_id: &own.device_id,
            signing_key: &keys.subject_signing_key,
            package_key: &keys.subject_package_key,
        };
        let second = add_entry(&peer, &list, &device, &name(&own), 0).unwrap();
        list.extend(&second).unwrap();
        own.pin_list(&list);
        store.save_identity_for(vault, &own).unwrap();
        let mut state = SyncState::new(&vault_id, &own.device_id);
        state.entries = vec![first, second];
        state.activated_epoch = 1;
        state.payload_digest = change_digest(&payload).unwrap();
        store.save_state(&state).unwrap();
        (vault_id, state.entries)
    });
    let world = Arc::new(Mutex::new(World {
        vault_id,
        entries,
        headers: Vec::new(),
        snapshot: None,
        during: None,
    }));
    let fake = FakeSesame::new(7);
    let server = TestServer::start({
        let (world, fake, other) = (world.clone(), fake.clone(), fake.handler());
        move |request| {
            let during = {
                let mut world = world.lock().unwrap();
                let reached = world
                    .during
                    .as_ref()
                    .is_some_and(|(path, _)| *path == request.path);
                reached.then(|| world.during.take()).flatten()
            };
            if let Some((_, act)) = during {
                act();
                std::thread::sleep(Duration::from_millis(250));
            }
            let answer = world.lock().unwrap().answer(&fake, request);
            answer.unwrap_or_else(|| other(request))
        }
    });
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(account::link(
            &dir.0,
            VERSION,
            &server.base(),
            &fake.fingerprint(),
            CODE,
            &|| true,
        ))
        .unwrap();
    Paired {
        desk,
        server,
        world,
        fake,
        peer,
        store,
        pace: Pace::default(),
        _dir: dir,
    }
}

impl Paired {
    fn world(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap()
    }

    fn other_device_renames(&self, title: &str) {
        let mut world = self.world();
        let list = DeviceList::verify(&world.entries).unwrap();
        let plan = plan_header(&self.peer.device_id, &list, None).unwrap();
        let blob = with_vault(&self.desk.core, |vault| {
            let mut payload = vault.open_payload().unwrap().clone();
            payload.entries[0].title = title.into();
            let bytes = crypto::serialize_payload(&payload).unwrap();
            vault
                .expose_vault_key(|key| crypto::encrypt_bytes(key, &bytes, &plan.aad()))
                .unwrap()
        });
        let bytes = |value: &str| decode_range(value, 1, usize::MAX).unwrap();
        let header = build_header(
            &self.peer,
            &plan,
            &bytes(&blob.nonce),
            &bytes(&blob.ciphertext),
        );
        world.accept(&self.fake, &header, blob.ciphertext);
    }

    fn during(
        &self,
        path: &'static str,
        act: impl FnOnce(&Arc<HostCore>) + Send + 'static,
    ) -> mpsc::Receiver<()> {
        let core = self.desk.core.clone();
        let (done, finished) = mpsc::channel();
        let act = move || {
            act(&core);
            done.send(()).unwrap();
        };
        self.world().during = Some((path, Box::new(act)));
        finished
    }

    fn step(&mut self) -> Duration {
        self.desk
            .core
            .background_sync(&mut self.pace, Duration::ZERO)
    }

    fn asked_for(&self, path: &str) -> usize {
        self.server.paths().iter().filter(|p| *p == path).count()
    }

    fn change(&self, action: SyncAction) {
        LatticeVaultHost::new(self.desk.core.clone())
            .change(
                self.desk.core.current().unwrap().0,
                Change::Sync {
                    action,
                    target: None,
                    proof: self.desk.password.as_str().into(),
                    code: Default::default(),
                    server: String::new(),
                    fingerprint: String::new(),
                    label: String::new(),
                },
                &|| true,
            )
            .unwrap();
    }
}

fn add(core: &Arc<HostCore>, name: &str) {
    LatticeVaultHost::new(core.clone())
        .save(
            Draft {
                target: None,
                changes: Default::default(),
                fields: Fields {
                    name: name.into(),
                    ..Default::default()
                },
                password: Password::Create(Secret::new()),
            },
            None,
            &|| true,
        )
        .unwrap();
    core.services().unwrap();
}

fn save_from_browser(core: &Arc<HostCore>) {
    let input = login_input(None, "https://quay.example", "fictional-quay-password");
    logins::save_login_in_state(&core.state, &core.presence, input).unwrap();
    core.services().unwrap();
}

fn lock(core: &Arc<HostCore>) {
    lifecycle::lock_and_notify(&core.state, core.as_ref()).unwrap();
}

fn unlock(core: &Arc<HostCore>, password: &str) {
    LatticeVaultHost::new(core.clone())
        .unlock(password.into(), &|| true)
        .unwrap();
    core.services().unwrap();
}

fn titles(core: &HostCore) -> Vec<String> {
    let snapshot = core.current().unwrap().1;
    snapshot.entries.into_iter().map(|e| e.title).collect()
}

fn page(window: &NativeWindow) -> String {
    let doc = &window.runtime.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .filter_map(|node| doc.text(node))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn a_background_download_reaches_the_window_and_the_next_save_works() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let mut device = paired("sync-download");
    device.other_device_renames("Harbor");
    assert_eq!(device.step(), Duration::ZERO);
    assert_eq!(device.desk.core.coordinator.status().downloads_applied, 1);
    assert_eq!(titles(&device.desk.core), ["Harbor"]);

    let window = &mut device.desk.window;
    wait_for(window, |w| page(w).contains("Harbor"));
    assert!(!page(window).contains("Orchard"));
    wait_for(window, |w| page(w).contains("Up to date"));
    click(window, "account-0");
    click(window, "edit-login");
    enter(window, "login-title", "Harbor pier");
    click(window, "save-login");
    wait_for(window, |w| {
        node(w, "save-login").is_none() && page(w).contains("Changes not synced yet")
    });
    assert_eq!(titles(&device.desk.core), ["Harbor pier"]);

    let wait = device.step();
    assert!(!wait.is_zero() && wait <= CHANGE_DELAY, "{wait:?}");
    assert_eq!(device.asked_for(UPLOAD), 0);
    std::thread::sleep(CHANGE_DELAY);
    assert_eq!(device.step(), Duration::ZERO);
    assert_eq!(device.asked_for(UPLOAD), 1);
    wait_for(&mut device.desk.window, |w| page(w).contains("Up to date"));
}

#[test]
fn a_lock_during_a_transfer_drops_its_answer() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    for reopened in [false, true] {
        let mut device = paired("sync-locked");
        let core = device.desk.core.clone();
        let password = device.desk.password.clone();
        device.other_device_renames("Harbor");
        let (before, _) = core.opened().unwrap();
        let finished = device.during(DOWNLOAD, {
            let password = password.clone();
            move |core| {
                lock(core);
                if reopened {
                    unlock(core, &password);
                }
            }
        });
        device.step();
        assert_eq!(device.asked_for(DOWNLOAD), 1);
        let status = core.coordinator.status();
        assert_eq!(status.phase, Phase::Paused);
        assert_eq!(status.downloads_applied, 0);
        let kept = device.store.load_state().unwrap().unwrap();
        assert_eq!(kept.head_revision(), 0);
        finished.recv_timeout(Duration::from_secs(20)).unwrap();
        if !reopened {
            assert_eq!(device.step(), INTERVAL);
            unlock(&core, &password);
        }
        assert_eq!(core.epoch_in(before), None);
        assert_eq!(titles(&core), ["Orchard"]);

        assert_eq!(device.step(), Duration::ZERO);
        assert_eq!(titles(&core), ["Harbor"]);
    }
}

#[test]
fn a_save_during_a_transfer_does_not_abandon_it() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    for by_hand in [false, true] {
        let mut device = paired("sync-saving");
        let core = device.desk.core.clone();
        add(&core, "Harbor");
        let finished = device.during(UPLOAD, save_from_browser);
        if by_hand {
            device.change(SyncAction::Run);
        } else {
            assert_eq!(device.step(), Duration::ZERO);
        }
        finished.recv_timeout(Duration::from_secs(20)).unwrap();
        let status = core.coordinator.status();
        assert_eq!(status.phase, Phase::Idle);
        assert_eq!(status.last_success_revision, Some(1));
        let kept = device.store.load_state().unwrap().unwrap();
        assert_eq!(kept.head_revision(), 1);
        assert!(kept.pending_upload.is_none());
        assert!(core.sync_details_now().unwrap().unsynced);

        while device.asked_for(UPLOAD) < 2 {
            let wait = device.step();
            assert!(wait <= CHANGE_DELAY, "{wait:?}");
            std::thread::sleep(wait);
        }
        assert_eq!(core.coordinator.status().last_success_revision, Some(2));
        assert!(!core.sync_details_now().unwrap().unsynced);
    }
}

#[test]
fn ordinary_saves_keep_the_pace_of_the_current_unlock() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("sync-pace");
    let desk = unlocked_window(&dir);
    let core = &desk.core;
    let mut pace = Pace::default();
    let now = Instant::now();
    let noted = |pace: &mut Pace| pace.note(core.background.take(Duration::ZERO), now);
    noted(&mut pace);
    let idle = seen(Phase::Idle, 0);
    assert_eq!(pace.next(&idle, now), Next::Run { recheck: true });
    for (state, wait) in [
        (idle, CHANGE_DELAY),
        (seen(Phase::Retrying { attempt: 3 }, 3), backoff(3)),
        (seen(Phase::Halted(Halt::PaymentDue), 0), RECHECK),
    ] {
        pace.ran(&state.status, now);
        add(core, "Harbor");
        noted(&mut pace);
        assert_eq!(pace.next(&state, now), Next::Wait(wait));
    }
    lock(core);
    unlock(core, &desk.password);
    noted(&mut pace);
    let failing = seen(Phase::Retrying { attempt: 3 }, 3);
    assert_eq!(pace.next(&failing, now), Next::Run { recheck: true });
}

#[test]
fn a_server_out_of_reach_is_tried_again_within_a_minute() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let mut device = paired("sync-offline");
    let core = device.desk.core.clone();
    device.server = TestServer::start(|_| Reply::disconnect());
    for _ in 0..7 {
        core.background.soon(false);
        assert_eq!(device.step(), Duration::ZERO);
    }
    let status = core.coordinator.status();
    assert_eq!(status.trouble, Some(Trouble::Unreachable));
    assert_eq!(status.consecutive_failures, 7);
    let wait = device.step();
    assert!(!wait.is_zero() && wait <= BACKOFF_FIRST, "{wait:?}");
    let details = core.sync_details_now().unwrap();
    assert!(details.problem.unwrap().contains("try again soon"));
}

#[test]
fn checking_a_history_warning_again_syncs_at_once() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let mut device = paired("sync-recheck");
    let core = device.desk.core.clone();
    assert_eq!(device.step(), Duration::ZERO);
    assert_eq!(core.coordinator.status().phase, Phase::Idle);
    device
        .store
        .note_fork(&SyncFailure::Fork("fictional histories differ".into()));
    assert!(core.sync_details_now().unwrap().fork);
    core.background.soon(false);
    assert_eq!(device.step(), INTERVAL);
    core.background.take(Duration::ZERO);
    device.pace.asked = false;
    let before = device.asked_for(STATE);

    device.change(SyncAction::RecheckHistory);
    assert!(!core.sync_details_now().unwrap().fork);
    assert_eq!(device.step(), Duration::ZERO);
    assert!(device.asked_for(STATE) > before);
    assert_eq!(core.coordinator.status().phase, Phase::Idle);
}
