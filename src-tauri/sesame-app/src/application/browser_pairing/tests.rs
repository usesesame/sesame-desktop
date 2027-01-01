use super::*;
use crate::test_support::TestVault;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{json, Value};

fn frame(body: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"version":10,"body":body})).unwrap()
}

fn run(state: &Pairings, vault: &TestVault, data: &[u8]) -> Reply {
    let output = state.handle(
        &vault.state,
        data,
        |_, _| panic!("unexpected approval"),
        |_| panic!("unexpected operation"),
    );
    serde_json::from_slice(&output).unwrap()
}

fn browser() -> (Ed25519KeyPair, String) {
    let generated = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let signer = Ed25519KeyPair::from_pkcs8(generated.as_ref()).unwrap();
    let id = B64.encode(signer.public_key().as_ref());
    (signer, id)
}

fn prepare(state: &Pairings, vault: &TestVault) -> (Ed25519KeyPair, Secret, Vec<u8>) {
    let (signer, id) = browser();
    let private =
        agreement::EphemeralPrivateKey::generate(&agreement::X25519, &SystemRandom::new()).unwrap();
    let exchange = B64.encode(private.compute_public_key().unwrap().as_ref());
    let commit = commitment(&id, &exchange);
    let offer = frame(json!({"type":"offer","commit":commit}));
    state.manage(&vault.state, "start").unwrap();
    let response = run(state, vault, &offer);
    assert_eq!(response.result, "offer");
    assert_eq!(run(state, vault, &offer).result, "refused");
    let context = format!("sesame-browser-v10/pair/{commit}/{}", response.value);
    let peer = agreement::UnparsedPublicKey::new(
        &agreement::X25519,
        decode::<32>(&response.value).unwrap(),
    );
    let secret =
        agreement::agree_ephemeral(private, &peer, |shared| derive(shared, &context).unwrap())
            .unwrap();
    let pair = frame(
        json!({"type":"pair","id":id,"exchange":exchange,"signature":B64.encode(signer.sign(context.as_bytes()).as_ref())}),
    );
    (signer, secret, pair)
}

fn paired(state: &Pairings, vault: &TestVault) -> (Ed25519KeyPair, Secret) {
    let (signer, secret, pair) = prepare(state, vault);
    let answer = state.handle(
        &vault.state,
        &pair,
        |prompt, wanted| {
            assert!(wanted());
            let check = derive(&*secret, "compare").unwrap();
            let code = check[..6]
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect::<String>();
            assert!(prompt.message.replace(' ', "").contains(&code));
            true
        },
        |_| unreachable!(),
    );
    let response: Reply = serde_json::from_slice(&answer).unwrap();
    assert_eq!(response.result, "paired");
    assert!(response.value == B64.encode(*derive(&*secret, "paired").unwrap()));
    assert_eq!(run(state, vault, &pair).result, "refused");
    (signer, secret)
}

const SAVE:&[u8]=br#"{"version":1,"type":"save","requestId":"fictional-save","kind":"new","origin":"https://example.test","password":"fictional-secret"}"#;

fn sealed(
    state: &Pairings,
    vault: &TestVault,
    signer: &Ed25519KeyPair,
    secret: &Secret,
    request: &[u8],
) -> (Value, String) {
    let id = B64.encode(signer.public_key().as_ref());
    let client = B64.encode([8; 32]);
    let response = run(
        state,
        vault,
        &frame(json!({"type":"challenge","id":id,"client":client})),
    );
    assert_eq!(response.result, "challenge");
    let proof = decode::<64>(&response.value).unwrap();
    let nonce = B64.encode(&proof[..32]);
    let context = format!("sesame-browser-v10/{id}/{client}/{nonce}");
    assert!(proof[32..] == *derive(&**secret, &format!("challenge/{context}")).unwrap());
    let mut bytes = request.to_vec();
    key(&**secret, &format!("request/{context}"))
        .unwrap()
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key([0; 12]),
            aead::Aad::from(context.as_bytes()),
            &mut bytes,
        )
        .unwrap();
    let ciphertext = B64.encode(bytes);
    let signature = B64.encode(
        signer
            .sign(format!("{context}/{ciphertext}").as_bytes())
            .as_ref(),
    );
    (
        json!({"type":"sealed","id":id,"nonce":nonce,"client":client,"ciphertext":ciphertext,"signature":signature}),
        context,
    )
}

#[test]
fn failed_disconnect_keeps_an_open_confirmation_valid() {
    let vault = TestVault::with_login("example", "https://example.test");
    let state = Pairings::default();
    let (_, _, pair) = prepare(&state, &vault);
    let path = vault.path().with_extension("browsers");
    let answer = state.handle(
        &vault.state,
        &pair,
        |_, wanted| {
            std::fs::create_dir(&path).unwrap();
            assert!(state.manage(&vault.state, "forget").is_err());
            std::fs::remove_dir(&path).unwrap();
            assert!(wanted());
            assert!(state.manage(&vault.state, "invalid").is_err());
            assert!(wanted());
            true
        },
        |_| unreachable!(),
    );
    assert_eq!(
        serde_json::from_slice::<Reply>(&answer).unwrap().result,
        "paired"
    );
}

#[test]
fn enrollment_status_observes_only_a_live_window_without_changing_it() {
    let vault = TestVault::with_login("example", "https://example.test");
    let state = Pairings::default();
    let status = || state.manage(&vault.state, "status").unwrap();
    let token = state.manage(&vault.state, "start").unwrap();
    assert_eq!(status(), token);
    assert_eq!(status(), token);
    state.0.lock().unwrap().enrollment.as_mut().unwrap().expires = Instant::now();
    assert!(status().is_empty());
    let (_, _, pair) = prepare(&state, &vault);
    assert_ne!(status(), token);
    let answer = state.handle(&vault.state, &pair, |_, _| true, |_| unreachable!());
    assert_eq!(
        serde_json::from_slice::<Reply>(&answer).unwrap().result,
        "paired"
    );
    assert!(status().is_empty());
}

#[test]
fn enrollment_is_explicit_short_lived_and_bound_to_the_vault_and_committed_keys() {
    let vault = TestVault::with_login("example", "https://example.test");
    let state = Pairings::default();
    let offer = frame(json!({"type":"offer","commit":B64.encode([0;32])}));
    assert_eq!(run(&state, &vault, &offer).result, "refused");
    for action in ["cancel", "start", "forget"] {
        let (_, _, pair) = prepare(&state, &vault);
        let cancel = format!("cancel:{}", state.0.lock().unwrap().revision);
        state
            .manage(
                &vault.state,
                if action == "cancel" { &cancel } else { action },
            )
            .unwrap();
        assert_eq!(run(&state, &vault, &pair).result, "refused");
    }
    let (_, _, pair) = prepare(&state, &vault);
    state.0.lock().unwrap().enrollment.as_mut().unwrap().expires = Instant::now();
    assert_eq!(run(&state, &vault, &pair).result, "refused");
    let (_, _, pair) = prepare(&state, &vault);
    let mut edited: Value = serde_json::from_slice(&pair).unwrap();
    edited["body"]["exchange"] = json!(B64.encode([3; 32]));
    assert_eq!(
        run(&state, &vault, &serde_json::to_vec(&edited).unwrap()).result,
        "refused"
    );
    let path = vault.path().with_extension("browsers");
    let empty = std::fs::read(&path).unwrap();
    for lock in [false, true] {
        let (_, _, pair) = prepare(&state, &vault);
        let answer = state.handle(
            &vault.state,
            &pair,
            |_, _| {
                if lock {
                    vault.state.lock_for_lifecycle().unwrap();
                }
                lock
            },
            |_| unreachable!(),
        );
        assert_eq!(answer.as_slice(), reply("refused", String::new()));
        assert_eq!(std::fs::read(&path).unwrap(), empty);
    }
    assert!(state.manage(&vault.state, "start").is_err());
}

#[test]
fn one_concurrent_save_is_delivered_and_only_the_browser_can_read_its_reply() {
    let vault = TestVault::with_login("example", "https://example.test");
    let state = Pairings::default();
    let (signer, secret) = paired(&state, &vault);
    vault.state.lock_for_lifecycle().unwrap();
    vault.reopen();
    let (request, context) = sealed(&state, &vault, &signer, &secret, SAVE);
    let bytes = frame(request);
    assert!(!String::from_utf8_lossy(&bytes).contains("fictional-secret"));
    let handle = || {
        let result = state.handle(
            &vault.state,
            &bytes,
            |_, _| unreachable!(),
            |request| {
                assert_eq!(request.password.as_deref(), Some("fictional-secret"));
                Zeroizing::new(b"fictional-reply".to_vec())
            },
        );
        serde_json::from_slice::<Reply>(&result).unwrap()
    };
    let replies = std::thread::scope(|scope| {
        let first = scope.spawn(handle);
        [handle(), first.join().unwrap()]
    });
    assert_eq!(replies.iter().filter(|r| r.result == "refused").count(), 1);
    let response = replies.iter().find(|r| r.result == "sealed").unwrap();
    let mut encrypted = B64.decode(&response.value).unwrap();
    let clear = key(&*secret, &format!("reply/{context}"))
        .unwrap()
        .open_in_place(
            aead::Nonce::assume_unique_for_key([0; 12]),
            aead::Aad::from(context.as_bytes()),
            &mut encrypted,
        )
        .unwrap();
    assert_eq!(clear, b"fictional-reply");
}

#[test]
fn only_authenticated_current_messages_reach_dispatch() {
    let vault = TestVault::with_login("example", "https://example.test");
    let state = Pairings::default();
    let (signer, secret) = paired(&state, &vault);
    let (other, other_id) = browser();
    let (request, context) = sealed(&state, &vault, &signer, &secret, SAVE);
    for field in ["nonce", "id", "client", "signature", "ciphertext", "extra"] {
        let mut bad = request.clone();
        bad[field] = json!(other_id);
        assert_eq!(run(&state, &vault, &frame(bad)).result, "refused");
    }
    let mut forged = request.clone();
    forged["signature"] = json!(B64.encode(
        other
            .sign(format!("{context}/{}", request["ciphertext"].as_str().unwrap()).as_bytes())
            .as_ref()
    ));
    assert_eq!(run(&state, &vault, &frame(forged)).result, "refused");
    for entry in state.0.lock().unwrap().pending.values_mut() {
        entry.expires = Instant::now();
    }
    assert_eq!(run(&state, &vault, &frame(request)).result, "refused");
    let (invalid, _) = sealed(&state, &vault, &signer, &secret, b"{}");
    assert_eq!(run(&state, &vault, &frame(invalid)).result, "refused");
    let (signed, _) = sealed(&state, &vault, &signer, &secret, SAVE);
    let response = state.handle(
        &vault.state,
        &frame(signed),
        |_, _| unreachable!(),
        |_| {
            vault.state.lock_for_lifecycle().unwrap();
            vault.reopen();
            Zeroizing::new(b"stale response".to_vec())
        },
    );
    assert_eq!(*response, reply("refused", String::new()));
    let (signed, _) = sealed(&state, &vault, &signer, &secret, SAVE);
    vault.state.lock_for_lifecycle().unwrap();
    vault.reopen();
    assert_eq!(run(&state, &vault, &frame(signed)).result, "refused");
    let (signed, _) = sealed(&state, &vault, &signer, &secret, SAVE);
    let response = state.handle(
        &vault.state,
        &frame(signed),
        |_, _| unreachable!(),
        |_| {
            state.manage(&vault.state, "forget").unwrap();
            Zeroizing::new(b"no longer paired".to_vec())
        },
    );
    assert_eq!(*response, reply("refused", String::new()));
    let challenge = frame(
        json!({"type":"challenge","id":B64.encode(signer.public_key()),"client":B64.encode([1;32])}),
    );
    assert_eq!(run(&state, &vault, &challenge).result, "refused");
    let path = vault.path().with_extension("browsers");
    assert!(sesame_core::backup::managed_vault_paths(vault.path()).contains(&path));
    let (another, _) = paired(&state, &vault);
    let challenge = frame(
        json!({"type":"challenge","id":B64.encode(another.public_key()),"client":B64.encode([2;32])}),
    );
    assert_eq!(run(&state, &vault, &challenge).result, "challenge");
    std::fs::write(path, b"[]").unwrap();
    assert_eq!(run(&state, &vault, &challenge).result, "refused");
}

#[test]
fn no_raw_credential_operation_is_public() {
    let state = Pairings::default();
    let vault = TestVault::with_login("example", "https://example.test");
    assert_eq!(run(&state, &vault, SAVE).result, "refused");
    for (kind, version) in [("activate", 1), ("capabilities", 9)] {
        let bytes =
            serde_json::to_vec(&json!({"version":version,"type":kind,"requestId":"fictional"}))
                .unwrap();
        let reply = state.handle(
            &vault.state,
            &bytes,
            |_, _| unreachable!(),
            |request| Zeroizing::new(request.message_type.as_bytes().to_vec()),
        );
        assert_eq!(&**reply, kind.as_bytes());
    }
    let mut request = parse_pipe_request(SAVE).unwrap();
    for kind in [
        "save", "fill", "identity", "totp", "card", "pending", "change", "create", "unknown",
    ] {
        request.message_type = kind.into();
        assert!(!public(&request));
    }
    assert!(!is_frame(SAVE));
    assert!(!is_frame(&vec![0; MAX_PIPE_MESSAGE_BYTES + 1]));
    assert!(!valid_reply(SAVE));
    assert!(valid_reply(&offline()));
}

#[test]
fn lookalikes_never_identify_a_saved_site_to_the_browser() {
    use crate::browser_protocol::BrowserResponse;
    for kind in ["fill", "change"] {
        let mut request = parse_pipe_request(SAVE).unwrap();
        request.version = 8;
        request.message_type = kind.into();
        let response = if kind == "fill" {
            BrowserResponse::lookalike_unavailable(&request, "example.test".into())
        } else {
            BrowserResponse::change_lookalike_unavailable(&request, "example.test".into())
        };
        let bytes = browser_reply(&request, response);
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["type"], format!("{kind}-unavailable"));
        assert_eq!(value["reason"], "noMatch");
        assert!(value.get("lookalike").is_none());
    }
}

#[test]
fn the_transport_matches_the_contract_frame_shapes() {
    let vectors: Value = serde_json::from_str(include_str!(
        "../../../../contracts/browser/v10/vectors.json"
    ))
    .unwrap();
    let expected = commitment(
        vectors["id"].as_str().unwrap(),
        vectors["exchange"].as_str().unwrap(),
    );
    assert_eq!(vectors["commit"], expected);
    for case in vectors["frames"].as_array().unwrap() {
        assert_eq!(
            is_frame(&serde_json::to_vec(&case["message"]).unwrap()),
            case["valid"]
        );
    }
}

use crate::application::{
    broker_tests::{let_delay_pass, state_with_clock},
    browser_fill::{resolve_browser_save_in_state, ApprovalDecision},
    browser_replies::{self, BrowserReply},
    pending_changes,
    tests::FakeEffects,
};

fn decrypt_reply(secret: &Secret, context: &str, data: &[u8]) -> Value {
    let reply: Reply = serde_json::from_slice(data).unwrap();
    assert_eq!(reply.result, "sealed");
    let mut bytes = B64.decode(reply.value).unwrap();
    let clear = key(&**secret, &format!("reply/{context}"))
        .unwrap()
        .open_in_place(
            aead::Nonce::assume_unique_for_key([0; 12]),
            aead::Aad::from(context.as_bytes()),
            &mut bytes,
        )
        .unwrap();
    serde_json::from_slice(clear).unwrap()
}

#[test]
fn an_approved_write_returns_its_sealed_answer_only_to_the_live_session() {
    for (kind, edit_after_commit) in ["save", "change", "create"]
        .into_iter()
        .flat_map(|kind| [(kind, false), (kind, true)])
    {
        let vault = TestVault::with_login("example", "https://example.test");
        let state = Pairings::default();
        let (signer, secret) = paired(&state, &vault);
        let epoch = vault.state.session_epoch();
        let (broker, clock) = state_with_clock();
        let effects = FakeEffects::new(vault.path().to_path_buf());
        let request = match kind {
            "save" => SAVE.to_vec(),
            _ => serde_json::to_vec(&json!({"version":8,"type":kind,"requestId":"fictional-id","origin":"https://example.test","style":"characters","size":20})).unwrap()
        };
        let (data, context) = sealed(&state, &vault, &signer, &secret, &request);
        let response = state.handle(
            &vault.state,
            &frame(data),
            |_, _| unreachable!(),
            |mut request| {
                let cancel = state.manage(&vault.state, "start").unwrap();
                state.manage(&vault.state, &cancel).unwrap();
                let reply = match kind {
                    "save" => browser_replies::save_response_at_epoch(
                        &vault.state,
                        &broker,
                        &effects,
                        &mut request,
                        epoch,
                    ),
                    "change" => pending_changes::change_response_at_epoch(
                        &vault.state,
                        &broker,
                        &effects,
                        &request,
                        epoch,
                    ),
                    _ => pending_changes::create_response_at_epoch(
                        &vault.state,
                        &broker,
                        &effects,
                        &request,
                        epoch,
                    ),
                };
                let BrowserReply::Approval(offer) = reply else {
                    panic!("no approval for {kind}")
                };
                let_delay_pass(&broker, &clock);
                let approval = &offer.approval;
                let response = if kind == "save" {
                    resolve_browser_save_in_state(
                        &broker,
                        &vault.state,
                        &effects,
                        approval.approval_id(),
                        true,
                        None,
                    )
                    .unwrap();
                    use crate::application::browser_fill::ApprovalKind;
                    assert!(decision_session_is_current(
                        &vault.state,
                        epoch,
                        &request.request_id,
                        ApprovalKind::Save
                    ));
                    assert!(!decision_session_is_current(
                        &vault.state,
                        epoch,
                        "other",
                        ApprovalKind::Save
                    ));
                    assert!(!decision_session_is_current(
                        &vault.state,
                        epoch,
                        &request.request_id,
                        ApprovalKind::Fill
                    ));
                    browser_replies::complete_save_in_state(
                        &request,
                        offer.receiver.recv().unwrap(),
                    )
                } else {
                    let choice = if kind == "create" {
                        ApprovalDecision::Create(None)
                    } else {
                        ApprovalDecision::Selected("example".into())
                    };
                    broker
                        .decide_as_confirmed(approval.approval_id(), choice)
                        .unwrap();
                    let decision = offer.receiver.recv().unwrap();
                    let complete = if kind == "create" {
                        pending_changes::complete_create_in_state
                    } else {
                        pending_changes::complete_change_in_state
                    };
                    complete(
                        &vault.state,
                        &effects,
                        &request,
                        approval,
                        decision,
                        &|| true,
                    )
                };
                if edit_after_commit {
                    vault
                        .change_folder(crate::application::logins::FolderChange::Create(
                            "Fictional",
                        ))
                        .unwrap();
                    if kind == "save" {
                        assert!(decision_session_is_current(
                            &vault.state,
                            epoch,
                            &request.request_id,
                            crate::application::browser_fill::ApprovalKind::Save,
                        ));
                    }
                }
                browser_reply(&request, response)
            },
        );
        let result = decrypt_reply(&secret, &context, &response);
        assert_eq!(result["type"], format!("{kind}d"));
        let after_write = epoch + 1 + u64::from(edit_after_commit);
        assert_eq!(vault.state.session_epoch(), after_write);
        if kind == "create" {
            let request = serde_json::to_vec(&json!({"version":8,"type":"pending","requestId":"fictional-pending","origin":"https://example.test","action":"accepted","handle":result["handle"],"username":"fictional-user"})).unwrap();
            let (data, context) = sealed(&state, &vault, &signer, &secret, &request);
            let response = state.handle(
                &vault.state,
                &frame(data),
                |_, _| unreachable!(),
                |request| {
                    browser_reply(
                        &request,
                        pending_changes::pending_response_at_epoch(
                            &vault.state,
                            &request,
                            after_write,
                        ),
                    )
                },
            );
            assert_eq!(
                decrypt_reply(&secret, &context, &response)["type"],
                "pending-state"
            );
            assert_eq!(vault.state.session_epoch(), after_write + 1);
        }
    }
}

#[test]
fn disconnect_before_approval_or_commit_invalidates_the_authenticated_epoch() {
    let vault = TestVault::with_login("example", "https://example.test");
    let state = Pairings::default();
    let (signer, secret) = paired(&state, &vault);
    let epoch = vault.state.session_epoch();
    let (broker, clock) = state_with_clock();
    let effects = FakeEffects::new(vault.path().to_path_buf());
    let (data, _) = sealed(&state, &vault, &signer, &secret, SAVE);
    let reply = state.handle(
        &vault.state,
        &frame(data),
        |_, _| unreachable!(),
        |mut request| {
            let BrowserReply::Approval(offer) = browser_replies::save_response_at_epoch(
                &vault.state,
                &broker,
                &effects,
                &mut request,
                epoch,
            ) else {
                panic!()
            };
            let_delay_pass(&broker, &clock);
            state.manage(&vault.state, "forget").unwrap();
            assert!(resolve_browser_save_in_state(
                &broker,
                &vault.state,
                &effects,
                offer.approval.approval_id(),
                true,
                None
            )
            .is_err());
            let (fresh, _) = state_with_clock();
            let mut another = parse_pipe_request(SAVE).unwrap();
            assert!(matches!(
                browser_replies::save_response_at_epoch(
                    &vault.state,
                    &fresh,
                    &effects,
                    &mut another,
                    epoch
                ),
                BrowserReply::Response(_)
            ));
            Zeroizing::new(b"stale".to_vec())
        },
    );
    assert_eq!(
        serde_json::from_slice::<Reply>(&reply).unwrap().result,
        "refused"
    );
    assert_eq!(
        vault
            .state
            .session
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .open_payload()
            .unwrap()
            .entries
            .len(),
        1
    );
}

#[test]
fn unrelated_edits_valid_oversized_messages_and_stale_enrollments_are_refused() {
    let vault = TestVault::with_login("example", "https://example.test");
    let state = Pairings::default();
    let old = state.manage(&vault.state, "start").unwrap();
    let (_, _, pair) = prepare(&state, &vault);
    state.manage(&vault.state, &old).unwrap();
    assert!(state
        .0
        .lock()
        .unwrap()
        .enrollment
        .as_ref()
        .unwrap()
        .offer
        .is_some());
    vault.state.advance_session_epoch();
    assert_eq!(run(&state, &vault, &pair).result, "refused");
    for action in ["cancel", "start", "edit"] {
        let (_, _, pair) = prepare(&state, &vault);
        let response = state.handle(
            &vault.state,
            &pair,
            |_, wanted| {
                assert!(wanted());
                let cancel = format!("cancel:{}", state.0.lock().unwrap().revision);
                if action == "edit" {
                    vault.state.advance_session_epoch();
                } else {
                    state
                        .manage(
                            &vault.state,
                            if action == "start" { action } else { &cancel },
                        )
                        .unwrap();
                }
                assert!(!wanted());
                true
            },
            |_| unreachable!(),
        );
        assert_eq!(*response, reply("refused", String::new()));
        assert!(!vault.path().with_extension("browsers").exists());
    }
    let (signer, secret) = paired(&state, &vault);
    let (data, _) = sealed(&state, &vault, &signer, &secret, SAVE);
    let response = state.handle(
        &vault.state,
        &frame(data),
        |_, _| unreachable!(),
        |_| {
            vault.state.advance_session_epoch();
            Zeroizing::new(b"unrelated edit".to_vec())
        },
    );
    assert_eq!(*response, reply("refused", String::new()));
    let mut plaintext = SAVE.to_vec();
    plaintext.resize(MAX_NATIVE_MESSAGE_BYTES + 1, b' ');
    let (data, _) = sealed(&state, &vault, &signer, &secret, &plaintext);
    let data = frame(data);
    assert!(data.len() < MAX_PIPE_MESSAGE_BYTES);
    assert_eq!(run(&state, &vault, &data).result, "refused");
    let mut offer = frame(json!({"type":"offer","commit":B64.encode([8;32])}));
    offer.resize(MAX_PIPE_MESSAGE_BYTES, b' ');
    assert!(is_frame(&offer));
    offer.push(b' ');
    assert!(!is_frame(&offer));
}

#[test]
fn encrypted_records_reject_substitution_and_offer_a_reset_after_key_rotation() {
    use sesame_core::{
        crypto::decrypt_bytes,
        storage::{rotate_master_password_for_session, RotationCredentials},
        CipherBlob,
    };
    let vault = TestVault::with_login("example", "https://example.test");
    let state = Pairings::default();
    let (signer, _) = paired(&state, &vault);
    let path = vault.path().with_extension("browsers");
    let bytes = std::fs::read(&path).unwrap();
    let mut blob: CipherBlob = serde_json::from_slice(&bytes).unwrap();
    let challenge = frame(
        json!({"type":"challenge","id":B64.encode(signer.public_key()),"client":B64.encode([2;32])}),
    );
    {
        let guard = vault.state.session.lock().unwrap();
        let session = guard.as_ref().unwrap();
        session
            .expose_vault_key(|key| {
                let plain = decrypt_bytes(key, &blob, b"sesame-browser-pairings-v10").unwrap();
                assert_eq!(
                    serde_json::from_slice::<Vec<store::Entry>>(&plain)
                        .unwrap()
                        .len(),
                    1
                );
                assert!(decrypt_bytes(key, &blob, b"other").is_err());
                Ok(())
            })
            .unwrap();
    }
    blob.ciphertext.replace_range(
        0..1,
        if blob.ciphertext.starts_with('A') {
            "B"
        } else {
            "A"
        },
    );
    std::fs::write(&path, serde_json::to_vec(&blob).unwrap()).unwrap();
    assert_eq!(run(&state, &vault, &challenge).result, "refused");
    std::fs::write(&path, bytes).unwrap();
    assert_eq!(run(&state, &vault, &challenge).result, "challenge");
    {
        let mut guard = vault.state.session.lock().unwrap();
        let session = guard.as_mut().unwrap();
        rotate_master_password_for_session(
            session,
            RotationCredentials {
                current_password: Some("fictional master password"),
                recovery_kit: Some(&vault.recovery_kit),
            },
            "Another fictional phrase for testing 42!",
        )
        .unwrap();
        assert!(session
            .expose_vault_key(|key| decrypt_bytes(
                key,
                &serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap(),
                b"sesame-browser-pairings-v10"
            ))
            .is_err());
    }
    assert_eq!(run(&state, &vault, &challenge).result, "refused");
    assert!(state
        .manage(&vault.state, "start")
        .unwrap_err()
        .contains("Disconnect all"));
    state.manage(&vault.state, "forget").unwrap();
    paired(&state, &vault);
    assert_eq!(run(&state, &vault, &challenge).result, "refused");
}

#[test]
fn commit_receipts_belong_to_one_live_request_and_one_session() {
    let vault = TestVault::with_login("example", "https://example.test");
    let state = Pairings::default();
    let mut slot = vault.state.session.lock().unwrap();
    let session = slot.as_mut().unwrap();
    let epoch = vault.state.session_epoch();
    let first = session.begin_browser_write(epoch, "first").unwrap();
    assert!(session.begin_browser_write(epoch, "first").is_none());
    assert!(!session.owns_browser_commit(&first));
    session.record_browser_write(&vault.state, "first");
    let next = vault.state.session_epoch();
    let second = session.begin_browser_write(next, "second").unwrap();
    session.record_browser_write(&vault.state, "second");
    assert!(session.owns_browser_commit(&first));
    assert!(session.owns_browser_commit(&second));
    assert!(!session.browser_write_committed(next, "first"));
    drop(first);
    assert!(!session.browser_write_committed(epoch, "first"));
    let reused = session
        .begin_browser_write(vault.state.session_epoch(), "first")
        .unwrap();
    assert!(!session.owns_browser_commit(&reused));
    drop(slot);
    state.manage(&vault.state, "forget").unwrap();
    assert!(!vault
        .state
        .session
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .owns_browser_commit(&second));
}

#[test]
fn locking_and_reopening_before_sealing_invalidates_a_committed_reply() {
    let vault = TestVault::with_login("example", "https://example.test");
    let state = Pairings::default();
    let (signer, secret) = paired(&state, &vault);
    let (data, _) = sealed(&state, &vault, &signer, &secret, SAVE);
    let answer = state.handle(
        &vault.state,
        &frame(data),
        |_, _| unreachable!(),
        |request| {
            vault
                .state
                .session
                .lock()
                .unwrap()
                .as_mut()
                .unwrap()
                .record_browser_write(&vault.state, &request.request_id);
            vault.state.lock_for_lifecycle().unwrap();
            vault.reopen();
            Zeroizing::new(b"fictional".to_vec())
        },
    );
    assert_eq!(*answer, reply("refused", String::new()));
}

#[test]
fn declined_pairing_closes_the_consumed_window_until_a_fresh_start() {
    let vault = TestVault::with_login("example", "https://example.test");
    let state = Pairings::default();
    let (_, _, pair) = prepare(&state, &vault);
    let first = state.manage(&vault.state, "status").unwrap();
    let response = state.handle(
        &vault.state,
        &pair,
        |_, wanted| {
            assert!(wanted());
            assert_eq!(state.manage(&vault.state, "status").unwrap(), first);
            false
        },
        |_| unreachable!(),
    );
    assert_eq!(*response, reply("refused", String::new()));
    assert_eq!(state.manage(&vault.state, "status").unwrap(), "");
    assert_eq!(run(&state, &vault, &pair).result, "refused");
    assert!(!vault.path().with_extension("browsers").exists());
    paired(&state, &vault);
}

#[test]
fn invalid_consumed_pairing_clears_the_waiting_status_without_a_prompt() {
    let vault = TestVault::with_login("example", "https://example.test");
    let state = Pairings::default();
    let (_, _, pair) = prepare(&state, &vault);
    let mut request: Value = serde_json::from_slice(&pair).unwrap();
    request["body"]["signature"] = json!(B64.encode([0; 64]));
    let invalid = serde_json::to_vec(&request).unwrap();
    assert_eq!(run(&state, &vault, &invalid).result, "refused");
    assert_eq!(state.manage(&vault.state, "status").unwrap(), "");
    assert_eq!(run(&state, &vault, &pair).result, "refused");
}

#[test]
fn a_late_decline_does_not_close_the_replacement_pairing() {
    let vault = TestVault::with_login("example", "https://example.test");
    let state = Pairings::default();
    let (_, _, pair) = prepare(&state, &vault);
    let mut replacement = String::new();
    let response = state.handle(
        &vault.state,
        &pair,
        |_, wanted| {
            replacement = state.manage(&vault.state, "start").unwrap();
            assert!(!wanted());
            false
        },
        |_| unreachable!(),
    );
    assert_eq!(*response, reply("refused", String::new()));
    assert_eq!(state.manage(&vault.state, "status").unwrap(), replacement);
}

#[test]
fn a_vault_knows_whether_any_browser_was_paired() {
    let vault = TestVault::with_login("example", "https://example.test");
    let state = Pairings::default();
    assert!(!state.has_browsers(&vault.state));
    let (_, _, pair) = prepare(&state, &vault);
    assert!(!state.has_browsers(&vault.state));
    state.handle(&vault.state, &pair, |_, _| true, |_| unreachable!());
    assert!(state.has_browsers(&vault.state));
    vault.reopen();
    assert!(state.has_browsers(&vault.state));
    state.manage(&vault.state, "forget").unwrap();
    assert!(!state.has_browsers(&vault.state));
    std::fs::write(vault.path().with_extension("browsers"), "unreadable").unwrap();
    assert!(state.has_browsers(&vault.state));
}
