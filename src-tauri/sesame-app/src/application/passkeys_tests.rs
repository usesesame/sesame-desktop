use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use ring::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_ASN1};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::application::broker_tests::{let_delay_pass, state_with_clock};
use crate::application::tests::FakeEffects;
use crate::browser_protocol::{BrowserRequest, BrowserResponse, PasskeyAnswer};
use crate::test_support::TestVault;
use crate::vault::{MatchRule, VaultEntry};

use super::browser_fill::ApprovalDecision;
use super::browser_fill_broker::{ApprovalEvent, BrowserFillState};
use super::browser_replies::{request_needs_unlocked_vault, BrowserReply};
use super::passkeys::{complete_passkey_in_state, passkey_response_in_state, NEW_LOGIN};

const SITE: &str = "https://login.harbor.example";
const RP_ID: &str = "harbor.example";
const USER_VERIFIED: u8 = 0x04;

fn encoded(byte: u8, length: usize) -> String {
    URL_SAFE_NO_PAD.encode(vec![byte; length])
}

fn decoded(value: &str) -> Vec<u8> {
    URL_SAFE_NO_PAD.decode(value).expect("base64url")
}

fn request(kind: &str, origin: &str, change: impl FnOnce(&mut Value)) -> BrowserRequest {
    let mut passkey = json!({
        "rpId": RP_ID,
        "challenge": encoded(7, 32),
        "verify": false,
        "credentials": [],
    });
    if kind == "passkey-create" {
        passkey["userHandle"] = encoded(9, 16).into();
        passkey["username"] = "casey@example.test".into();
        passkey["displayName"] = "Casey Fictional".into();
    }
    change(&mut passkey);
    let request: BrowserRequest = serde_json::from_value(json!({
        "version": 11,
        "type": kind,
        "requestId": format!("{kind}-1"),
        "origin": origin,
        "passkey": passkey,
    }))
    .expect("request");
    assert!(request.validate());
    request
}

struct Outcome {
    response: BrowserResponse,
    stored_before_answer: bool,
}

fn approved(
    vault: &TestVault,
    request: &BrowserRequest,
    choice: &str,
    verified: bool,
    connected: bool,
) -> Outcome {
    let (state, clock) = state_with_clock();
    let effects = FakeEffects::new(vault.path().to_path_buf());
    let BrowserReply::Approval(offer) =
        passkey_response_in_state(&vault.state, &state, &effects, request)
    else {
        panic!("no approval");
    };
    let_delay_pass(&state, &clock);
    state
        .decide_as_confirmed(
            offer.approval.approval_id(),
            ApprovalDecision::Selected(choice.into()),
        )
        .expect("approved");
    let decision = offer.receiver.recv().expect("decision");
    let before = std::fs::read(vault.path()).expect("vault");
    let response = complete_passkey_in_state(
        &vault.state,
        &effects,
        request,
        &offer.approval,
        decision,
        verified,
        &|| connected,
    );
    assert!(response.validate_for(request));
    Outcome {
        stored_before_answer: std::fs::read(vault.path()).expect("vault") != before,
        response,
    }
}

fn refused(vault: &TestVault, request: &BrowserRequest) -> String {
    let effects = FakeEffects::new(vault.path().to_path_buf());
    match passkey_response_in_state(
        &vault.state,
        &BrowserFillState::default(),
        &effects,
        request,
    ) {
        BrowserReply::Response(response) => {
            assert!(response.validate_for(request));
            response.reason.clone().expect("a reason")
        }
        BrowserReply::Approval(_) => panic!("Sesame asked for approval"),
    }
}

fn offered(vault: &TestVault, request: &BrowserRequest) -> Vec<(String, String)> {
    let effects = FakeEffects::new(vault.path().to_path_buf());
    let state = BrowserFillState::default();
    let BrowserReply::Approval(offer) =
        passkey_response_in_state(&vault.state, &state, &effects, request)
    else {
        return Vec::new();
    };
    let ApprovalEvent::Passkey(event) = offer.approval.event() else {
        panic!("another kind of approval");
    };
    event
        .candidates
        .iter()
        .map(|candidate| (candidate.id.clone(), candidate.username.clone()))
        .collect()
}

fn create(vault: &TestVault, choice: &str) -> PasskeyAnswer {
    let request = request("passkey-create", SITE, |_| {});
    approved(vault, &request, choice, false, true)
        .response
        .passkey
        .clone()
        .expect("a passkey")
}

fn data_flags(answer: &PasskeyAnswer) -> u8 {
    decoded(&answer.authenticator_data)[32]
}

fn client_data(answer: &PasskeyAnswer) -> Value {
    serde_json::from_slice(&decoded(&answer.client_data)).expect("client data")
}

#[test]
fn a_website_can_check_the_new_passkey_and_every_later_signature() {
    let vault = TestVault::with_login("login-a", SITE);
    let created = create(&vault, "login-a");

    let stored = vault.stored_login("login-a");
    assert_eq!(stored.passkeys.len(), 1);
    assert_eq!(stored.passkeys[0].credential_id, created.credential_id);
    assert_eq!(stored.password, "fictional-stored-secret");
    assert_eq!(
        client_data(&created),
        json!({ "type": "webauthn.create", "challenge": encoded(7, 32), "origin": SITE, "crossOrigin": false })
    );
    let data = decoded(&created.authenticator_data);
    assert_eq!(data[..32], Sha256::digest(RP_ID)[..]);
    assert_eq!(data[53..55], [0, 32]);
    assert_eq!(data[55..87], decoded(&created.credential_id)[..]);
    let attestation = decoded(created.attestation.as_deref().expect("attestation"));
    assert!(attestation.ends_with(&data));
    let public_key = decoded(created.public_key.as_deref().expect("public key"));
    let point = &public_key[26..];
    assert_eq!(point.len(), 65);
    assert_eq!(data[97..129], point[1..33]);
    assert_eq!(data[132..164], point[33..65]);

    let request = request("passkey-use", SITE, |_| {});
    let used = approved(&vault, &request, &created.credential_id, false, true)
        .response
        .passkey
        .clone()
        .expect("signed in");
    assert_eq!(client_data(&used)["type"], "webauthn.get");
    assert_eq!(client_data(&used)["origin"], SITE);
    assert_eq!(used.user_handle, Some(encoded(9, 16)));
    let mut signed = decoded(&used.authenticator_data);
    assert_eq!(signed.len(), 37);
    signed.extend(Sha256::digest(decoded(&used.client_data)));
    let signature = decoded(used.signature.as_deref().expect("signature"));
    let key = UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, point);
    key.verify(&signed, &signature).expect("a valid signature");
    signed[32] ^= USER_VERIFIED;
    assert!(key.verify(&signed, &signature).is_err());
}

#[test]
fn a_website_cannot_ask_for_another_sites_passkey() {
    let vault = TestVault::with_login("login-a", SITE);
    create(&vault, "login-a");
    for origin in [
        "https://harbor-example.test",
        "https://notharbor.example",
        "https://harbor.example.evil.test",
        "http://login.harbor.example",
    ] {
        for kind in ["passkey-use", "passkey-create"] {
            let request = request(kind, origin, |_| {});
            assert_ne!(refused(&vault, &request), "approvalUnavailable", "{origin}");
        }
    }
    let parent = request("passkey-use", "https://harbor.example", |passkey| {
        passkey["rpId"] = "login.harbor.example".into();
    });
    assert_eq!(refused(&vault, &parent), "noMatch");
    let unrelated = request("passkey-use", "https://other.example", |passkey| {
        passkey["rpId"] = "other.example".into();
    });
    assert_eq!(refused(&vault, &unrelated), "noMatch");
}

#[test]
fn a_website_cannot_claim_a_whole_suffix_or_an_address() {
    let vault = TestVault::with_login("login-a", "https://shop.co.uk");
    for (origin, rp_id) in [
        ("https://shop.co.uk", "co.uk"),
        ("https://shop.co.uk", "uk"),
        ("https://casey.github.io", "github.io"),
        ("https://127.0.0.1", "127.0.0.1"),
        ("https://127.0.0.1", "0.0.1"),
    ] {
        let request = request("passkey-create", origin, |passkey| {
            passkey["rpId"] = rp_id.into();
        });
        assert_eq!(refused(&vault, &request), "noMatch", "{rp_id}");
    }
}

#[test]
fn it_says_the_person_was_checked_only_when_they_were() {
    let vault = TestVault::with_login("login-a", SITE);
    let id = create(&vault, "login-a").credential_id;
    let flags = |verify: bool, verified: bool| {
        let request = request("passkey-use", SITE, |passkey| {
            passkey["verify"] = verify.into();
        });
        let response = approved(&vault, &request, &id, verified, true).response;
        response.passkey.as_ref().map(data_flags)
    };
    assert_eq!(
        flags(false, false).map(|flags| flags & USER_VERIFIED),
        Some(0)
    );
    assert_eq!(
        flags(false, true).map(|flags| flags & USER_VERIFIED),
        Some(USER_VERIFIED)
    );
    assert_eq!(
        flags(true, true).map(|flags| flags & USER_VERIFIED),
        Some(USER_VERIFIED)
    );
    assert_eq!(flags(true, false), None);

    let request = request("passkey-create", SITE, |passkey| {
        passkey["verify"] = true.into();
    });
    let outcome = approved(&vault, &request, NEW_LOGIN, false, true);
    assert_eq!(outcome.response.reason.as_deref(), Some("approvalDeclined"));
    assert!(!outcome.stored_before_answer);
}

#[test]
fn it_never_says_the_passkey_is_already_backed_up() {
    let vault = TestVault::with_login("login-a", SITE);
    let created = create(&vault, "login-a");
    assert_eq!(data_flags(&created) & 0x18, 0x08);
}

#[test]
fn no_answer_carries_the_private_key() {
    let vault = TestVault::with_login("login-a", SITE);
    let created = approved(
        &vault,
        &request("passkey-create", SITE, |_| {}),
        "login-a",
        false,
        true,
    )
    .response;
    let stored = vault.stored_login("login-a");
    let used = approved(
        &vault,
        &request("passkey-use", SITE, |_| {}),
        &stored.passkeys[0].credential_id,
        false,
        true,
    )
    .response;
    let private_key = decoded(&stored.passkeys[0].private_key);
    let secret = &private_key[36..68];
    for response in [created, used] {
        let answer = response.passkey.as_ref().expect("an answer");
        for value in [
            Some(&answer.credential_id),
            Some(&answer.client_data),
            Some(&answer.authenticator_data),
            answer.attestation.as_ref(),
            answer.public_key.as_ref(),
            answer.signature.as_ref(),
            answer.user_handle.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            assert!(!decoded(value).windows(32).any(|bytes| bytes == secret));
        }
    }
}

#[test]
fn a_passkey_that_could_not_be_saved_is_never_given_to_the_website() {
    let vault = TestVault::with_login("login-a", SITE);
    let request = request("passkey-create", SITE, |_| {});
    assert!(approved(&vault, &request, "login-a", false, true).stored_before_answer);

    let disconnected = approved(&vault, &request, "login-a", false, false);
    assert_eq!(
        disconnected.response.reason.as_deref(),
        Some("staleRequest")
    );
    assert_eq!(vault.stored_login("login-a").passkeys.len(), 1);

    let (state, clock) = state_with_clock();
    let effects = FakeEffects::new(vault.path().to_path_buf());
    let BrowserReply::Approval(offer) =
        passkey_response_in_state(&vault.state, &state, &effects, &request)
    else {
        panic!("no approval");
    };
    let_delay_pass(&state, &clock);
    state
        .decide_as_confirmed(
            offer.approval.approval_id(),
            ApprovalDecision::Selected("login-a".into()),
        )
        .expect("approved");
    let folder = vault.path().parent().expect("folder").to_path_buf();
    let moved = folder.with_extension("moved");
    std::fs::rename(&folder, &moved).expect("moved");
    std::fs::write(&folder, b"").expect("blocked");
    let response = complete_passkey_in_state(
        &vault.state,
        &effects,
        &request,
        &offer.approval,
        offer.receiver.recv().expect("decision"),
        false,
        &|| true,
    );
    std::fs::remove_file(&folder).expect("unblocked");
    std::fs::rename(&moved, &folder).expect("moved back");
    assert!(response.passkey.is_none());
    assert_eq!(vault.stored_login("login-a").passkeys.len(), 1);
}

#[test]
fn a_new_login_holds_the_passkey_when_none_was_chosen() {
    let vault = TestVault::with_login("login-a", "https://example.com");
    let request = request("passkey-create", SITE, |_| {});
    assert_eq!(
        offered(&vault, &request),
        [(NEW_LOGIN.to_string(), "casey@example.test".to_string())]
    );
    create(&vault, NEW_LOGIN);
    let session = vault.state.session.lock().expect("session lock");
    let payload = session
        .as_ref()
        .expect("session")
        .open_payload()
        .expect("payload");
    let entry = payload.entries.last().expect("login");
    assert_eq!(entry.title, "login.harbor.example");
    assert_eq!(entry.url, SITE);
    assert_eq!(entry.username, "casey@example.test");
    assert!(entry.password.is_empty());
    assert_eq!(entry.passkeys.len(), 1);
    assert_eq!(entry.passkeys[0].user_display_name, "Casey Fictional");
}

#[test]
fn the_login_with_the_same_username_is_offered_first() {
    let vault = TestVault::with_login("login-a", SITE);
    vault.seed(|payload| {
        let mut entry = VaultEntry::default();
        entry.id = "login-b".into();
        entry.title = "Harbor".into();
        entry.url = SITE.into();
        entry.username = "Casey@example.test".into();
        payload.entries.push(entry);
    });
    let ids = |username: &str| -> Vec<String> {
        let request = request("passkey-create", SITE, |passkey| {
            passkey["username"] = username.into();
        });
        offered(&vault, &request)
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    };
    assert_eq!(ids("casey@example.test"), ["login-b", "login-a", NEW_LOGIN]);
    assert_eq!(ids("robin@example.test")[0], NEW_LOGIN);
}

#[test]
fn a_website_is_offered_only_the_passkeys_it_accepts() {
    let vault = TestVault::with_login("login-a", SITE);
    let first = create(&vault, "login-a").credential_id;
    let second = create(&vault, NEW_LOGIN).credential_id;
    let ids = |credentials: Value| {
        let request = request("passkey-use", SITE, |passkey| {
            passkey["credentials"] = credentials;
        });
        offered(&vault, &request)
    };
    assert_eq!(ids(json!([first, second])).len(), 2);
    let only = ids(json!([second, encoded(1, 32)]));
    assert_eq!(only, [(second, "casey@example.test".to_string())]);
    assert!(ids(json!([encoded(1, 32)])).is_empty());

    vault.seed(|payload| payload.entries[0].match_rule = MatchRule::Never);
    assert!(ids(json!([first])).is_empty());
}

#[test]
fn an_older_passkey_stays_available_below_the_newest() {
    let vault = TestVault::with_login("login-a", SITE);
    let old = create(&vault, "login-a").credential_id;
    let new = create(&vault, NEW_LOGIN).credential_id;
    let someone_else = request("passkey-create", SITE, |passkey| {
        passkey["userHandle"] = encoded(8, 16).into();
        passkey["username"] = "robin@example.test".into();
    });
    let other = approved(&vault, &someone_else, NEW_LOGIN, false, true)
        .response
        .passkey
        .clone()
        .expect("a passkey")
        .credential_id;
    let any = request("passkey-use", SITE, |_| {});
    let ids = || -> Vec<String> {
        offered(&vault, &any)
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    };
    vault.seed(|payload| {
        for entry in &mut payload.entries {
            entry.passkeys[0].created_at = 1_779_969_600;
        }
    });
    assert_eq!(ids(), [other.clone(), new.clone(), old.clone()]);
    vault.seed(|payload| payload.entries[0].passkeys[0].created_at += 60);
    assert_eq!(ids(), [old.clone(), other, new]);

    let signed = approved(&vault, &any, &old, false, true);
    assert_eq!(signed.response.message_type, "passkey-used");
}

#[test]
fn a_website_that_already_knows_the_passkey_is_not_offered_another() {
    let vault = TestVault::with_login("login-a", SITE);
    let known = create(&vault, "login-a").credential_id;
    let request = request("passkey-create", SITE, |passkey| {
        passkey["credentials"] = json!([known]);
    });
    assert_eq!(refused(&vault, &request), "noMatch");
    vault.seed(|payload| payload.entries[0].match_rule = MatchRule::Never);
    assert_eq!(refused(&vault, &request), "noMatch");
}

#[test]
fn a_site_on_the_never_save_list_gets_no_passkey() {
    let vault = TestVault::with_login("login-a", SITE);
    vault.seed(|payload| payload.never_save_sites.push(SITE.into()));
    let request = request("passkey-create", SITE, |_| {});
    assert_eq!(refused(&vault, &request), "approvalDeclined");
}

#[test]
fn a_locked_vault_answers_nothing() {
    let vault = TestVault::with_login("login-a", SITE);
    create(&vault, "login-a");
    *vault.state.session.lock().expect("session lock") = None;
    for kind in ["passkey-create", "passkey-use"] {
        let request = request(kind, SITE, |_| {});
        assert!(request_needs_unlocked_vault(&request));
        assert_eq!(refused(&vault, &request), "locked");
    }
}

#[test]
fn a_repeated_request_is_refused() {
    let vault = TestVault::with_login("login-a", SITE);
    create(&vault, "login-a");
    let state = BrowserFillState::default();
    let effects = FakeEffects::new(vault.path().to_path_buf());
    let request = request("passkey-use", SITE, |_| {});
    let BrowserReply::Approval(offer) =
        passkey_response_in_state(&vault.state, &state, &effects, &request)
    else {
        panic!("no approval");
    };
    state.revoke(offer.approval.approval_id());
    assert!(matches!(
        passkey_response_in_state(&vault.state, &state, &effects, &request),
        BrowserReply::Response(_)
    ));
}

#[test]
fn hidden_letters_in_the_name_a_website_sends_are_removed() {
    let vault = TestVault::with_login("login-a", SITE);
    let request = request("passkey-create", SITE, |passkey| {
        passkey["username"] = "casey\u{202e}\n@example.test".into();
    });
    let names = offered(&vault, &request);
    assert!(names.iter().any(|(_, name)| name == "casey@example.test"));
}
