use super::*;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{json, Value};
use sesame_app::test_support::TestVault;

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
    let commit = B64.encode(Sha256::digest(format!(
        "sesame-browser-v10/commit/{id}/{exchange}"
    )));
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
fn enrollment_is_explicit_short_lived_and_bound_to_the_vault_and_committed_keys() {
    let vault = TestVault::with_login("example", "https://example.test");
    let state = Pairings::default();
    let offer = frame(json!({"type":"offer","commit":B64.encode([0;32])}));
    assert_eq!(run(&state, &vault, &offer).result, "refused");
    for action in ["cancel", "start", "forget"] {
        let (_, _, pair) = prepare(&state, &vault);
        state.manage(&vault.state, action).unwrap();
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
    let mut request = crate::browser_fill::parse_pipe_request(SAVE).unwrap();
    for kind in [
        "save", "fill", "identity", "totp", "card", "pending", "change", "create", "unknown",
    ] {
        request.message_type = kind.into();
        assert!(!public(&request));
    }
    assert!(!is_frame(SAVE));
    assert!(!is_frame(&vec![
        0;
        crate::browser_pipe::MAX_PIPE_MESSAGE_BYTES
            + 1
    ]));
    assert!(!valid_reply(SAVE));
    assert!(valid_reply(&offline()));
}

#[test]
fn lookalikes_never_identify_a_saved_site_to_the_browser() {
    use crate::browser_protocol::BrowserResponse;
    for kind in ["fill", "change"] {
        let mut request = crate::browser_fill::parse_pipe_request(SAVE).unwrap();
        request.version = 8;
        request.message_type = kind.into();
        let response = if kind == "fill" {
            BrowserResponse::lookalike_unavailable(&request, "example.test".into())
        } else {
            BrowserResponse::change_lookalike_unavailable(&request, "example.test".into())
        };
        let bytes = crate::browser_fill::browser_reply(&request, response);
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["type"], format!("{kind}-unavailable"));
        assert_eq!(value["reason"], "noMatch");
        assert!(value.get("lookalike").is_none());
    }
}

#[test]
fn the_transport_matches_the_contract_frame_shapes() {
    let vectors: Value =
        serde_json::from_str(include_str!("../../contracts/browser/v10/vectors.json")).unwrap();
    let expected = B64.encode(Sha256::digest(format!(
        "sesame-browser-v10/commit/{}/{}",
        vectors["id"].as_str().unwrap(),
        vectors["exchange"].as_str().unwrap()
    )));
    assert_eq!(vectors["commit"], expected);
    for case in vectors["frames"].as_array().unwrap() {
        assert_eq!(
            is_frame(&serde_json::to_vec(&case["message"]).unwrap()),
            case["valid"]
        );
    }
}
