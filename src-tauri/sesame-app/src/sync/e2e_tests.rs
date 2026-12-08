use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;

use super::client::SyncClient;
use super::devicelist::DeviceList;
use super::engine::*;
use super::identity::DeviceIdentity;
use super::pairing::{ApproverIdentity, NewDeviceIdentity};
use super::pake::{self, Offer};
use super::request::KeyPackageV3;
use super::state::SyncState;

const VAULT: &str = "vault0000000000000009";

fn device_token(device: &str, fixed: &str) -> String {
    std::env::var(format!("SESAME_SYNC_E2E_TOKEN_{device}")).unwrap_or_else(|_| fixed.to_string())
}

fn run<T>(future: impl std::future::Future<Output = T>) -> T {
    crate::test_support::block_on(future)
}

fn key_of(identity: &DeviceIdentity) -> String {
    URL_SAFE_NO_PAD.encode(identity.signing_public_key())
}

fn package_key_of(identity: &DeviceIdentity) -> String {
    URL_SAFE_NO_PAD.encode(identity.package_public_key())
}

#[test]
#[ignore = "needs the Go server named by SESAME_SYNC_E2E_URL and SESAME_SYNC_E2E_KEY, with device tokens in SESAME_SYNC_E2E_TOKEN_A and SESAME_SYNC_E2E_TOKEN_B when it checks them"]
fn the_rust_client_and_engine_round_trip_against_the_real_service() {
    let url = std::env::var("SESAME_SYNC_E2E_URL").expect("url");
    let instance = std::env::var("SESAME_SYNC_E2E_KEY").expect("key");
    let laptop = DeviceIdentity::generate().expect("identity");
    let phone = DeviceIdentity::generate().expect("identity");
    let laptop_client = SyncClient::for_tests(&url, &device_token("A", "token-a"), &instance);
    let phone_client = SyncClient::for_tests(&url, &device_token("B", "token-b"), &instance);
    let vault_key = [9u8; 32];

    let missing = run(laptop_client.state());
    assert!(matches!(missing, Err(super::client::SyncError::NotFound)));

    let sealed = seal_label(&vault_key, VAULT, &laptop.device_id, "Laptop").expect("label");
    let create = create_entry(&laptop, VAULT, &sealed);
    run(laptop_client.create_vault(&laptop, &create)).expect("create vault");
    let mut laptop_state = SyncState::new(VAULT, &laptop.device_id);
    laptop_state.entries = vec![create.clone()];
    laptop_state.activated_epoch = 1;

    let list = laptop_state.list().expect("list");
    let plan = plan_header(&laptop.device_id, &list, None).expect("plan");
    let ciphertext = vec![5u8; 128];
    let first = build_header(&laptop, &plan, &[1u8; 24], &ciphertext);
    let accepted = run(laptop_client.upload(&laptop, &first, &ciphertext)).expect("upload");
    verify_accepted(
        &first,
        &accepted.digest,
        accepted.revision,
        &accepted.receipt,
        &accepted.accepted_at,
        &instance,
    )
    .expect("the receipt verifies under the instance key");
    laptop_state.head = Some(first.clone());

    let code = pake::generate_code().expect("code");
    let phone_ad = NewDeviceIdentity {
        device_id: phone.device_id.clone(),
        signing_key: key_of(&phone),
        package_key: super::pairing::package_key_commitment(&package_key_of(&phone)),
        label: "Phone".to_string(),
    }
    .encode()
    .expect("ad");
    let offer = Offer::begin(&code, &phone_ad).expect("offer");
    run(phone_client.begin_pairing(
        &phone,
        &phone.device_id,
        &key_of(&phone),
        &package_key_of(&phone),
        &offer.message,
    ))
    .expect("begin pairing");

    let view = run(laptop_client.devices()).expect("devices");
    let offered = view
        .pairings
        .iter()
        .find(|pairing| pairing.state == "offered")
        .expect("offered pairing");
    assert!(offered.confirm.is_none());
    let received = URL_SAFE_NO_PAD.decode(&offered.offer).expect("offer bytes");
    let approver_ad = ApproverIdentity {
        device_id: laptop.device_id.clone(),
        signing_key: key_of(&laptop),
        vault_id: VAULT.to_string(),
        head_digest: list.head_digest().to_string(),
    }
    .encode()
    .expect("ad");
    let (answered, seen) = pake::answer(&code, &received, &approver_ad).expect("answer");
    assert_eq!(
        NewDeviceIdentity::decode(&seen).expect("decode").label,
        "Phone"
    );
    run(laptop_client.answer_pairing(&laptop, &offered.device_id, &answered.message))
        .expect("answer pairing");

    let status = run(phone_client.pairing_status()).expect("status");
    assert_eq!(status.state, "answered");
    let answer = URL_SAFE_NO_PAD
        .decode(status.answer.expect("answer"))
        .expect("answer bytes");
    let completed = offer.finish(&answer).expect("the codes match");
    run(phone_client.confirm_pairing(&phone, &completed.confirmation)).expect("confirm");

    let view = run(laptop_client.devices()).expect("devices");
    let confirmed = view
        .pairings
        .iter()
        .find(|pairing| pairing.device_id == phone.device_id)
        .and_then(|pairing| pairing.confirm.clone())
        .expect("confirmation");
    answered
        .verify_confirmation(&URL_SAFE_NO_PAD.decode(confirmed).expect("bytes"))
        .expect("the phone proved the code");

    let recipient = phone.package_public_key();
    assert_eq!(recipient.len(), super::xwing::PUBLIC_KEY_BYTES);
    let add = add_entry(
        &laptop,
        &list,
        &NewDevice {
            device_id: &phone.device_id,
            signing_key: &key_of(&phone),
            package_key: &package_key_of(&phone),
        },
        &seal_label(&vault_key, VAULT, &phone.device_id, "Phone").expect("label"),
        1,
    )
    .expect("add");
    let package_bytes =
        super::keys::seal_for_recipient(&vault_key, &recipient, VAULT, list.epoch()).expect("seal");
    let package = laptop.sign_key_package(KeyPackageV3 {
        vault_id: VAULT.to_string(),
        sender_device_id: laptop.device_id.clone(),
        recipient_device_id: phone.device_id.clone(),
        vault_epoch: list.epoch(),
        entry_digest: add.digest(),
        ciphertext: URL_SAFE_NO_PAD.encode(&package_bytes),
        signature: String::new(),
    });
    run(laptop_client.approve(&laptop, &add, &package)).expect("approve");
    laptop_state.entries.push(add.clone());

    let received_package = run(phone_client.key_package()).expect("key package");
    let entries = run(phone_client.device_list(0)).expect("device list");
    let approver = ApproverIdentity::decode(&completed.approver_ad).expect("approver");
    let phone_key = key_of(&phone);
    let phone_package_key = package_key_of(&phone);
    verify_join(
        &JoinCheck {
            device_id: &phone.device_id,
            signing_key: &phone_key,
            package_key: &phone_package_key,
            approver: &approver,
        },
        &entries,
        &received_package,
    )
    .expect("the join verifies against the real device list");
    let opened = phone
        .open_key_package(
            &URL_SAFE_NO_PAD
                .decode(&received_package.ciphertext)
                .expect("bytes"),
            VAULT,
            received_package.vault_epoch,
        )
        .expect("open");
    assert_eq!(opened, vault_key);
    run(phone_client.activate(&phone, &received_package.digest())).expect("activate");

    let state = run(phone_client.state()).expect("state");
    assert_eq!(
        (state.device_state.as_str(), state.current_revision),
        ("approved", 1)
    );
    let headers = run(phone_client.headers(0)).expect("headers");
    let mut phone_state = SyncState::new(VAULT, &phone.device_id);
    phone_state.entries = entries.clone();
    let update = verify_server_view(
        &phone_state,
        &instance,
        &ServerView {
            entries_after: &[],
            headers: &headers,
            latest_revision: state.current_revision,
        },
    )
    .expect("the phone verifies the real history");
    let snapshot = run(phone_client.snapshot()).expect("snapshot");
    assert_eq!(
        snapshot.header.digest(),
        update.head.as_ref().expect("head").digest()
    );
    let bytes = URL_SAFE_NO_PAD.decode(&snapshot.ciphertext).expect("bytes");
    snapshot
        .header
        .verify_ciphertext(&bytes)
        .expect("ciphertext matches its header");
    phone_state.head = update.head.clone();

    let phone_list = DeviceList::verify(&entries).expect("list");
    let plan = plan_header(&phone.device_id, &phone_list, phone_state.head.as_ref()).expect("plan");
    let second_ciphertext = vec![6u8; 160];
    let second = build_header(&phone, &plan, &[2u8; 24], &second_ciphertext);
    run(phone_client.upload(&phone, &second, &second_ciphertext)).expect("phone uploads");

    let latest = run(laptop_client.state()).expect("state");
    let headers = run(laptop_client.headers(0)).expect("headers");
    let update = verify_server_view(
        &laptop_state,
        &instance,
        &ServerView {
            entries_after: &[],
            headers: &headers,
            latest_revision: latest.current_revision,
        },
    )
    .expect("the laptop verifies the phone's revision");
    assert_eq!(update.head.as_ref().map(|header| header.revision), Some(2));
    laptop_state.head = update.head.clone();

    let observed_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    let phone_checkpoint = phone.sign_checkpoint(super::checkpoint::Checkpoint::observe(
        &phone_list,
        update.head.as_ref(),
        &phone.device_id,
        observed_at,
    ));
    run(phone_client.post_checkpoint(&phone, &phone_checkpoint)).expect("the phone posts");
    let stale_checkpoint = run(phone_client.post_checkpoint(&phone, &phone_checkpoint));
    assert!(
        matches!(stale_checkpoint, Err(super::client::SyncError::Conflict)),
        "{stale_checkpoint:?}"
    );
    let served = run(laptop_client.checkpoints()).expect("the laptop reads checkpoints");
    assert_eq!(served.len(), 1);
    let confirmed = super::engine::check_peer_checkpoints(
        &update.list,
        update.head.as_ref(),
        &laptop.device_id,
        &super::engine::PeerView {
            checkpoints: &served,
            history: &[],
        },
        observed_at,
    )
    .expect("the real service's checkpoint agrees with the laptop");
    assert_eq!(confirmed.confirmed_at, Some(observed_at));
    assert_eq!(confirmed.invalid_records, 0);
    let frozen = super::engine::check_peer_checkpoints(
        &update.list,
        Some(&first),
        &laptop.device_id,
        &super::engine::PeerView {
            checkpoints: &served,
            history: &[],
        },
        observed_at,
    )
    .expect_err("a service that shows an older head than the phone saw is caught");
    assert_eq!(frozen.kind, super::canonical::ProofKind::History);

    let stale = run(phone_client.upload(&phone, &second, &second_ciphertext));
    assert!(
        matches!(stale, Err(super::client::SyncError::Conflict)),
        "{stale:?}"
    );

    let list = laptop_state.list().expect("list");
    let removal = remove_entry(&laptop, &list, &phone.device_id).expect("remove");
    let journal = super::rekey_journal::Journal::new(
        &removal,
        list.head_digest(),
        &[4u8; 32],
        super::key_change::fictional_recovery(),
        1,
    );
    let served = |entries: Vec<super::devicelist::DeviceListEntry>| {
        DeviceList::verify(&entries).expect("the served list verifies")
    };
    assert_eq!(
        journal.outcome(&served(run(laptop_client.device_list(0)).expect("list"))),
        super::rekey_journal::Outcome::Discard
    );
    run(laptop_client.remove(&laptop, &removal, &[])).expect("remove the phone");
    assert_eq!(
        journal.outcome(&served(run(laptop_client.device_list(0)).expect("list"))),
        super::rekey_journal::Outcome::Adopt,
        "the journal recognises the removal in the list the real service serves"
    );
    let after = run(phone_client.state()).expect("state");
    assert_eq!(after.device_state, "none");
    assert!(run(phone_client.snapshot()).is_err());

    run(laptop_client.reset(&laptop, 2)).expect("reset");
    assert!(matches!(
        run(laptop_client.state()),
        Err(super::client::SyncError::NotFound)
    ));
}

fn pairing_offer_of(identity: &DeviceIdentity, label: &str, code: &str) -> Offer {
    let advertisement = NewDeviceIdentity {
        device_id: identity.device_id.clone(),
        signing_key: key_of(identity),
        package_key: super::pairing::package_key_commitment(&package_key_of(identity)),
        label: label.to_string(),
    }
    .encode()
    .expect("ad");
    Offer::begin(code, &advertisement).expect("offer")
}

#[test]
#[ignore = "needs the older Go test server named by SESAME_SYNC_E2E_OLD_URL and SESAME_SYNC_E2E_OLD_KEY"]
fn a_hybrid_device_is_told_when_the_service_does_not_accept_its_key_yet() {
    let url = std::env::var("SESAME_SYNC_E2E_OLD_URL").expect("url");
    let instance = std::env::var("SESAME_SYNC_E2E_OLD_KEY").expect("key");
    let hybrid = DeviceIdentity::generate().expect("identity");
    let classical = DeviceIdentity::generate()
        .expect("identity")
        .without_hybrid_key();
    let newcomer = DeviceIdentity::generate().expect("identity");
    let older_newcomer = DeviceIdentity::generate()
        .expect("identity")
        .without_hybrid_key();
    let vault_key = [9u8; 32];
    let sealed = |identity: &DeviceIdentity| {
        seal_label(&vault_key, VAULT, &identity.device_id, "Laptop").expect("label")
    };

    let hybrid_client = SyncClient::for_tests(&url, &device_token("A", "token-a"), &instance);
    let refused =
        run(hybrid_client.create_vault(&hybrid, &create_entry(&hybrid, VAULT, &sealed(&hybrid))));
    assert!(
        matches!(refused, Err(super::client::SyncError::ServerNeedsUpdate)),
        "{refused:?}"
    );
    assert!(matches!(
        run(hybrid_client.state()),
        Err(super::client::SyncError::NotFound)
    ));

    let offer = pairing_offer_of(&newcomer, "Phone", "ABCDEFGHJK");
    let refused = run(hybrid_client.begin_pairing(
        &newcomer,
        &newcomer.device_id,
        &key_of(&newcomer),
        &package_key_of(&newcomer),
        &offer.message,
    ));
    assert!(
        matches!(refused, Err(super::client::SyncError::ServerNeedsUpdate)),
        "{refused:?}"
    );
    assert_eq!(
        refused.expect_err("refused").to_string(),
        super::client::SERVER_NEEDS_UPDATE
    );

    let probe = DeviceIdentity::generate().expect("identity");
    let entry = super::engine::key_entry(&probe, &DeviceList::default(), &package_key_of(&probe))
        .expect("entry");
    for refused in [
        run(hybrid_client.upgrade_device_key(&probe, &entry)),
        run(hybrid_client.rotate(&probe, &entry, &[])),
    ] {
        assert!(
            matches!(refused, Err(super::client::SyncError::ServerNeedsUpdate)),
            "{refused:?}"
        );
    }

    let classical_client = SyncClient::for_tests(&url, &device_token("B", "token-b"), &instance);
    run(classical_client.create_vault(
        &classical,
        &create_entry(&classical, VAULT, &sealed(&classical)),
    ))
    .expect("the older service accepts a device with only the older key");
    let offer = pairing_offer_of(&older_newcomer, "Tablet", "ABCDEFGHJK");
    let older_newcomer_client =
        SyncClient::for_tests(&url, &device_token("C", "token-c"), &instance);
    run(older_newcomer_client.begin_pairing(
        &older_newcomer,
        &older_newcomer.device_id,
        &key_of(&older_newcomer),
        &package_key_of(&older_newcomer),
        &offer.message,
    ))
    .expect("the older service accepts an offer with only the older key");
}

#[test]
#[ignore = "needs the Go server named by SESAME_SYNC_E2E_URL and SESAME_SYNC_E2E_KEY, with device tokens in SESAME_SYNC_E2E_TOKEN_A and SESAME_SYNC_E2E_TOKEN_B when it checks them"]
fn a_hybrid_approver_pairs_an_older_device_only_when_the_person_allows_it() {
    let url = std::env::var("SESAME_SYNC_E2E_URL").expect("url");
    let instance = std::env::var("SESAME_SYNC_E2E_KEY").expect("key");
    let laptop = DeviceIdentity::generate().expect("identity");
    let tablet = DeviceIdentity::generate()
        .expect("identity")
        .without_hybrid_key();
    let laptop_client = SyncClient::for_tests(&url, &device_token("A", "token-a"), &instance);
    let tablet_client = SyncClient::for_tests(&url, &device_token("B", "token-b"), &instance);
    let vault_key = [9u8; 32];

    let create = create_entry(
        &laptop,
        VAULT,
        &seal_label(&vault_key, VAULT, &laptop.device_id, "Laptop").expect("label"),
    );
    run(laptop_client.create_vault(&laptop, &create)).expect("create vault");
    let list = DeviceList::verify(std::slice::from_ref(&create)).expect("list");
    let plan = plan_header(&laptop.device_id, &list, None).expect("plan");
    let ciphertext = vec![5u8; 128];
    let first = build_header(&laptop, &plan, &[1u8; 24], &ciphertext);
    run(laptop_client.upload(&laptop, &first, &ciphertext)).expect("upload");

    let code = pake::generate_code().expect("code");
    let offer = pairing_offer_of(&tablet, "Tablet", &code);
    run(tablet_client.begin_pairing(
        &tablet,
        &tablet.device_id,
        &key_of(&tablet),
        &package_key_of(&tablet),
        &offer.message,
    ))
    .expect("begin pairing");
    let view = run(laptop_client.devices()).expect("devices");
    let offered = view
        .pairings
        .iter()
        .find(|pairing| pairing.state == "offered")
        .expect("offered pairing");
    assert_eq!(
        URL_SAFE_NO_PAD
            .decode(&offered.package_key)
            .expect("key")
            .len(),
        super::keys::X25519_KEY_BYTES
    );

    let approver_ad = ApproverIdentity {
        device_id: laptop.device_id.clone(),
        signing_key: key_of(&laptop),
        vault_id: VAULT.to_string(),
        head_digest: list.head_digest().to_string(),
    }
    .encode()
    .expect("ad");
    let received = URL_SAFE_NO_PAD.decode(&offered.offer).expect("offer bytes");
    let (answered, _) = pake::answer(&code, &received, &approver_ad).expect("answer");
    run(laptop_client.answer_pairing(&laptop, &offered.device_id, &answered.message))
        .expect("answer pairing");
    let status = run(tablet_client.pairing_status()).expect("status");
    let answer = URL_SAFE_NO_PAD
        .decode(status.answer.expect("answer"))
        .expect("answer bytes");
    let completed = offer.finish(&answer).expect("the codes match");
    run(tablet_client.confirm_pairing(&tablet, &completed.confirmation)).expect("confirm");

    let members = list
        .current()
        .into_iter()
        .map(|member| member.package_key.clone())
        .collect::<Vec<_>>();
    let refused = crate::application::sync_pairing::refuse_classical_downgrade(
        &offered.package_key,
        members.iter().map(String::as_str),
        false,
    );
    assert_eq!(
        refused,
        Err(crate::application::sync_pairing::CLASSICAL_KEY_REFUSAL.to_string())
    );
    crate::application::sync_pairing::refuse_classical_downgrade(
        &offered.package_key,
        members.iter().map(String::as_str),
        true,
    )
    .expect("the person allowed the older key exchange");

    let recipient = URL_SAFE_NO_PAD.decode(&offered.package_key).expect("key");
    let add = add_entry(
        &laptop,
        &list,
        &NewDevice {
            device_id: &tablet.device_id,
            signing_key: &key_of(&tablet),
            package_key: &package_key_of(&tablet),
        },
        &seal_label(&vault_key, VAULT, &tablet.device_id, "Tablet").expect("label"),
        1,
    )
    .expect("add");
    let sealed =
        super::keys::seal_for_recipient(&vault_key, &recipient, VAULT, list.epoch()).expect("seal");
    assert_eq!(
        sealed.len(),
        super::keys::X25519_KEY_BYTES + super::keys::KEY_PACKAGE_NONCE_BYTES + vault_key.len() + 16
    );
    let package = laptop.sign_key_package(KeyPackageV3 {
        vault_id: VAULT.to_string(),
        sender_device_id: laptop.device_id.clone(),
        recipient_device_id: tablet.device_id.clone(),
        vault_epoch: list.epoch(),
        entry_digest: add.digest(),
        ciphertext: URL_SAFE_NO_PAD.encode(&sealed),
        signature: String::new(),
    });
    run(laptop_client.approve(&laptop, &add, &package)).expect("approve");

    let received = run(tablet_client.key_package()).expect("key package");
    let opened = tablet
        .open_key_package(
            &URL_SAFE_NO_PAD.decode(&received.ciphertext).expect("bytes"),
            VAULT,
            received.vault_epoch,
        )
        .expect("the older device opens its package through the real service");
    assert_eq!(opened, vault_key);
    run(laptop_client.reset(&laptop, 1)).expect("reset");
}

struct Member<'a> {
    identity: &'a DeviceIdentity,
    client: &'a SyncClient,
}

fn admit(
    approver: &Member<'_>,
    newcomer: &Member<'_>,
    list: &DeviceList,
    floor: u64,
    vault_key: &[u8; 32],
) -> DeviceList {
    let code = pake::generate_code().expect("code");
    let offer = pairing_offer_of(newcomer.identity, "Device", &code);
    run(newcomer.client.begin_pairing(
        newcomer.identity,
        &newcomer.identity.device_id,
        &key_of(newcomer.identity),
        &package_key_of(newcomer.identity),
        &offer.message,
    ))
    .expect("begin pairing");
    let view = run(approver.client.devices()).expect("devices");
    let offered = view
        .pairings
        .iter()
        .find(|pairing| pairing.state == "offered")
        .expect("offered pairing");
    let approver_ad = ApproverIdentity {
        device_id: approver.identity.device_id.clone(),
        signing_key: key_of(approver.identity),
        vault_id: VAULT.to_string(),
        head_digest: list.head_digest().to_string(),
    }
    .encode()
    .expect("ad");
    let received = URL_SAFE_NO_PAD.decode(&offered.offer).expect("offer bytes");
    let (answered, _) = pake::answer(&code, &received, &approver_ad).expect("answer");
    run(approver
        .client
        .answer_pairing(approver.identity, &offered.device_id, &answered.message))
    .expect("answer pairing");
    let status = run(newcomer.client.pairing_status()).expect("status");
    let answer = URL_SAFE_NO_PAD
        .decode(status.answer.expect("answer"))
        .expect("answer bytes");
    let completed = offer.finish(&answer).expect("the codes match");
    run(newcomer
        .client
        .confirm_pairing(newcomer.identity, &completed.confirmation))
    .expect("confirm");

    let add = add_entry(
        approver.identity,
        list,
        &NewDevice {
            device_id: &newcomer.identity.device_id,
            signing_key: &key_of(newcomer.identity),
            package_key: &package_key_of(newcomer.identity),
        },
        &seal_label(vault_key, VAULT, &newcomer.identity.device_id, "Device").expect("label"),
        floor,
    )
    .expect("add");
    let sealed = super::keys::seal_for_recipient(
        vault_key,
        &newcomer.identity.package_public_key(),
        VAULT,
        list.epoch(),
    )
    .expect("seal");
    let package = approver.identity.sign_key_package(KeyPackageV3 {
        vault_id: VAULT.to_string(),
        sender_device_id: approver.identity.device_id.clone(),
        recipient_device_id: newcomer.identity.device_id.clone(),
        vault_epoch: list.epoch(),
        entry_digest: add.digest(),
        ciphertext: URL_SAFE_NO_PAD.encode(&sealed),
        signature: String::new(),
    });
    run(approver.client.approve(approver.identity, &add, &package)).expect("approve");
    let received = run(newcomer.client.key_package()).expect("key package");
    run(newcomer
        .client
        .activate(newcomer.identity, &received.digest()))
    .expect("activate");
    let mut next = list.clone();
    next.extend(&add).expect("extend");
    next
}

#[test]
#[ignore = "needs the Go server named by SESAME_SYNC_E2E_URL and SESAME_SYNC_E2E_KEY, with device tokens in SESAME_SYNC_E2E_TOKEN_A and SESAME_SYNC_E2E_TOKEN_B when it checks them"]
fn devices_with_the_older_key_replace_it_and_the_vault_key_rotates_through_the_real_service() {
    let url = std::env::var("SESAME_SYNC_E2E_URL").expect("url");
    let instance = std::env::var("SESAME_SYNC_E2E_KEY").expect("key");
    let mut laptop = DeviceIdentity::generate()
        .expect("identity")
        .without_hybrid_key();
    let mut tablet = DeviceIdentity::generate()
        .expect("identity")
        .without_hybrid_key();
    let laptop_client = SyncClient::for_tests(&url, &device_token("A", "token-a"), &instance);
    let tablet_client = SyncClient::for_tests(&url, &device_token("B", "token-b"), &instance);
    let vault_key = [9u8; 32];

    let create = create_entry(
        &laptop,
        VAULT,
        &seal_label(&vault_key, VAULT, &laptop.device_id, "Laptop").expect("label"),
    );
    run(laptop_client.create_vault(&laptop, &create)).expect("create vault");
    let mut list = DeviceList::verify(std::slice::from_ref(&create)).expect("list");
    let plan = plan_header(&laptop.device_id, &list, None).expect("plan");
    let ciphertext = vec![5u8; 128];
    let first = build_header(&laptop, &plan, &[1u8; 24], &ciphertext);
    run(laptop_client.upload(&laptop, &first, &ciphertext)).expect("upload");
    list = admit(
        &Member {
            identity: &laptop,
            client: &laptop_client,
        },
        &Member {
            identity: &tablet,
            client: &tablet_client,
        },
        &list,
        1,
        &vault_key,
    );

    let hybrid_len = super::xwing::PUBLIC_KEY_BYTES;
    let key_of_member = |list: &DeviceList, id: &str| {
        URL_SAFE_NO_PAD
            .decode(&list.member(id).expect("member").package_key)
            .expect("key")
            .len()
    };
    assert_eq!(key_of_member(&list, &laptop.device_id), 32);

    laptop = laptop.with_hybrid_key().expect("hybrid");
    let replacement =
        super::engine::key_entry(&laptop, &list, &package_key_of(&laptop)).expect("entry");
    run(laptop_client.upgrade_device_key(&laptop, &replacement)).expect("laptop upgrades");
    let again = super::engine::key_entry(&laptop, &list, &package_key_of(&laptop)).expect("entry");
    assert!(
        run(laptop_client.upgrade_device_key(&laptop, &again)).is_err(),
        "the same entry cannot be posted twice"
    );
    list.extend(&replacement).expect("extend");

    tablet = tablet.with_hybrid_key().expect("hybrid");
    let replacement =
        super::engine::key_entry(&tablet, &list, &package_key_of(&tablet)).expect("entry");
    run(tablet_client.upgrade_device_key(&tablet, &replacement)).expect("tablet upgrades");
    list.extend(&replacement).expect("extend");

    let served = DeviceList::verify(&run(laptop_client.device_list(0)).expect("served list"))
        .expect("the served list verifies");
    assert_eq!(served.head_digest(), list.head_digest());
    assert_eq!(key_of_member(&served, &laptop.device_id), hybrid_len);
    assert_eq!(key_of_member(&served, &tablet.device_id), hybrid_len);
    assert_eq!(served.epoch(), 1);

    let rotation = super::engine::rotate_entry(&laptop, &list).expect("rotation");
    let new_key = [4u8; 32];
    let sealed = super::keys::seal_for_recipient(
        &new_key,
        &tablet.package_public_key(),
        VAULT,
        rotation.epoch_after,
    )
    .expect("seal");
    assert_eq!(sealed[0], super::keys::HYBRID_PACKAGE_VERSION);
    let package = laptop.sign_key_package(KeyPackageV3 {
        vault_id: VAULT.to_string(),
        sender_device_id: laptop.device_id.clone(),
        recipient_device_id: tablet.device_id.clone(),
        vault_epoch: rotation.epoch_after,
        entry_digest: rotation.digest(),
        ciphertext: URL_SAFE_NO_PAD.encode(&sealed),
        signature: String::new(),
    });
    run(laptop_client.rotate(&laptop, &rotation, std::slice::from_ref(&package))).expect("rotate");

    let entries = run(tablet_client.device_list(0)).expect("served list");
    let after = DeviceList::verify(&entries).expect("the rotated list verifies");
    assert_eq!((after.epoch(), after.current().len()), (2, 2));
    let delivered = run(tablet_client.key_package()).expect("key package");
    super::engine::verify_package_for_removal(&entries, &delivered)
        .expect("a rotation counts as the entry that made this key");
    delivered
        .verify(&key_of(&laptop))
        .expect("the package is signed by the rotating device");
    let opened = tablet
        .open_key_package(
            &URL_SAFE_NO_PAD
                .decode(&delivered.ciphertext)
                .expect("bytes"),
            VAULT,
            delivered.vault_epoch,
        )
        .expect("the other device opens the new key");
    assert_eq!(opened, new_key);
    run(tablet_client.activate(&tablet, &delivered.digest())).expect("activate");
    let state = run(tablet_client.state()).expect("state");
    assert_eq!((state.vault_epoch, state.activated_epoch), (2, 2));
    run(laptop_client.reset(&laptop, 2)).expect("reset");
}

fn verified_view(
    state: &SyncState,
    client: &SyncClient,
    instance: &str,
) -> Result<super::engine::VerifiedUpdate, super::canonical::ProofError> {
    checked_view(state, client, instance, verify_server_view)
}

fn history_view(
    state: &SyncState,
    client: &SyncClient,
    instance: &str,
) -> super::engine::VerifiedUpdate {
    checked_view(
        state,
        client,
        instance,
        super::engine::verify_server_history,
    )
    .expect("the history verifies")
}

fn checked_view(
    state: &SyncState,
    client: &SyncClient,
    instance: &str,
    check: fn(
        &SyncState,
        &str,
        &ServerView<'_>,
    ) -> Result<super::engine::VerifiedUpdate, super::canonical::ProofError>,
) -> Result<super::engine::VerifiedUpdate, super::canonical::ProofError> {
    let served = run(client.state()).expect("state");
    let known = state.entries.len() as u64;
    let entries = run(client.device_list(known)).expect("entries");
    let after = state.head.as_ref().map_or(0, |head| head.revision - 1);
    let headers = run(client.headers(after)).expect("headers");
    check(
        state,
        instance,
        &ServerView {
            entries_after: &entries,
            headers: &headers,
            latest_revision: served.current_revision,
        },
    )
}

#[test]
#[ignore = "needs the Go server named by SESAME_SYNC_E2E_URL and SESAME_SYNC_E2E_KEY, with device tokens in SESAME_SYNC_E2E_TOKEN_A, SESAME_SYNC_E2E_TOKEN_B and SESAME_SYNC_E2E_TOKEN_C when it checks them"]
fn two_devices_keep_syncing_through_a_removal_and_a_key_change_on_the_real_service() {
    let url = std::env::var("SESAME_SYNC_E2E_URL").expect("url");
    let instance = std::env::var("SESAME_SYNC_E2E_KEY").expect("key");
    let laptop = DeviceIdentity::generate().expect("identity");
    let phone = DeviceIdentity::generate().expect("identity");
    let tablet = DeviceIdentity::generate().expect("identity");
    let laptop_client = SyncClient::for_tests(&url, &device_token("A", "token-a"), &instance);
    let phone_client = SyncClient::for_tests(&url, &device_token("B", "token-b"), &instance);
    let tablet_client = SyncClient::for_tests(&url, &device_token("C", "token-c"), &instance);
    let old_key = [9u8; 32];
    let new_key = [4u8; 32];

    let create = create_entry(
        &laptop,
        VAULT,
        &seal_label(&old_key, VAULT, &laptop.device_id, "Laptop").expect("label"),
    );
    run(laptop_client.create_vault(&laptop, &create)).expect("create vault");
    let mut list = DeviceList::verify(std::slice::from_ref(&create)).expect("list");
    let plan = plan_header(&laptop.device_id, &list, None).expect("plan");
    let first_ciphertext = vec![5u8; 128];
    let first = build_header(&laptop, &plan, &[1u8; 24], &first_ciphertext);
    run(laptop_client.upload(&laptop, &first, &first_ciphertext)).expect("upload");
    let member = |identity, client| Member { identity, client };
    for newcomer in [
        member(&phone, &phone_client),
        member(&tablet, &tablet_client),
    ] {
        list = admit(
            &member(&laptop, &laptop_client),
            &newcomer,
            &list,
            1,
            &old_key,
        );
    }

    let plan = plan_header(&tablet.device_id, &list, Some(&first)).expect("plan");
    let second_ciphertext = vec![6u8; 128];
    let second = build_header(&tablet, &plan, &[2u8; 24], &second_ciphertext);
    run(tablet_client.upload(&tablet, &second, &second_ciphertext)).expect("tablet uploads");

    let mut phone_state = SyncState::new(VAULT, &phone.device_id);
    phone_state.entries = run(phone_client.device_list(0)).expect("entries");
    phone_state.activated_epoch = 1;
    phone_state.head = Some(first.clone());
    let update = verified_view(&phone_state, &phone_client, &instance).expect("phone verifies");
    assert_eq!(update.head.as_ref(), Some(&second));
    let mut laptop_state = phone_state.clone();
    laptop_state.device_id = laptop.device_id.clone();
    laptop_state.head = Some(first.clone());

    let removal = remove_entry(&laptop, &list, &tablet.device_id).expect("removal");
    let sealed = super::keys::seal_for_recipient(
        &new_key,
        &phone.package_public_key(),
        VAULT,
        removal.epoch_after,
    )
    .expect("seal");
    let package = laptop.sign_key_package(KeyPackageV3 {
        vault_id: VAULT.to_string(),
        sender_device_id: laptop.device_id.clone(),
        recipient_device_id: phone.device_id.clone(),
        vault_epoch: removal.epoch_after,
        entry_digest: removal.digest(),
        ciphertext: URL_SAFE_NO_PAD.encode(&sealed),
        signature: String::new(),
    });
    run(laptop_client.remove(&laptop, &removal, std::slice::from_ref(&package)))
        .expect("the laptop removes the tablet");
    list.extend(&removal).expect("extend");
    laptop_state.entries.push(removal.clone());
    laptop_state.activated_epoch = removal.epoch_after;

    let served = run(phone_client.state()).expect("state");
    assert_eq!((served.vault_epoch, served.activated_epoch), (2, 1));
    let update = verified_view(&phone_state, &phone_client, &instance)
        .expect("the phone on the old key verifies the list");
    assert_eq!(update.list.epoch(), 2);
    assert!(!phone_state.holds_key_for(&update.list));
    phone_state.entries = update.entries.clone();
    let plan = plan_header(&phone.device_id, &update.list, Some(&second)).expect("plan");
    let stale = build_header(&phone, &plan, &[3u8; 24], &[7u8; 128]);
    assert!(matches!(
        run(phone_client.upload(&phone, &stale, &[7u8; 128])),
        Err(super::client::SyncError::NotActivated)
    ));

    let delivered = run(phone_client.key_package()).expect("key package");
    let opened = phone
        .open_key_package(
            &URL_SAFE_NO_PAD
                .decode(&delivered.ciphertext)
                .expect("bytes"),
            VAULT,
            delivered.vault_epoch,
        )
        .expect("the phone opens the new key");
    assert_eq!(opened, new_key);
    run(phone_client.activate(&phone, &delivered.digest())).expect("activate");
    phone_state.activated_epoch = delivered.vault_epoch;
    assert!(phone_state.holds_key_for(&update.list));
    let waiting = verified_view(&phone_state, &phone_client, &instance)
        .expect_err("the newest version is from the removed tablet");
    assert_eq!(waiting.kind, super::canonical::ProofKind::OlderKey);
    let stuck = verified_view(&laptop_state, &laptop_client, &instance)
        .expect_err("the laptop never applied the tablet's last version");
    assert_eq!(stuck.kind, super::canonical::ProofKind::OlderKey);
    let laptop_view = history_view(&laptop_state, &laptop_client, &instance);
    assert!(laptop_view.only_devices_that_left_signed_after_the_head(&laptop_state));
    let update = history_view(&phone_state, &phone_client, &instance);
    assert!(update.only_devices_that_left_signed_after_the_head(&phone_state));
    assert_eq!(update.head.as_ref(), Some(&second));

    let plan = plan_header(&phone.device_id, &update.list, Some(&second)).expect("plan");
    let third_ciphertext = vec![8u8; 128];
    let third = build_header(&phone, &plan, &[4u8; 24], &third_ciphertext);
    assert_eq!(third.vault_epoch, 2);
    run(phone_client.upload(&phone, &third, &third_ciphertext))
        .expect("the phone publishes over the tablet's version under the new key");
    phone_state.entries = update.entries.clone();
    phone_state.head = Some(third.clone());

    let update = verified_view(&laptop_state, &laptop_client, &instance)
        .expect("the laptop verifies the version published over the tablet's");
    assert_eq!(update.head.as_ref(), Some(&third));
    laptop_state.head = update.head.clone();
    let plan = plan_header(&laptop.device_id, &list, Some(&third)).expect("plan");
    let fourth_ciphertext = vec![9u8; 128];
    let fourth = build_header(&laptop, &plan, &[5u8; 24], &fourth_ciphertext);
    run(laptop_client.upload(&laptop, &fourth, &fourth_ciphertext))
        .expect("the laptop uploads under the new key");

    let update = verified_view(&phone_state, &phone_client, &instance)
        .expect("the phone verifies the laptop's version");
    assert_eq!(update.head.as_ref(), Some(&fourth));
    let removed = run(tablet_client.state()).expect("state");
    assert_ne!(removed.device_state, "approved");
    run(laptop_client.reset(&laptop, 2)).expect("reset");
}
