use crate::{
    application::browser_fill_broker::NativePrompt,
    browser_protocol::{BrowserRequest, BrowserResponse, MAX_NATIVE_MESSAGE_BYTES},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ring::digest::{digest, SHA256};
use ring::{aead, agreement, hkdf, rand::SystemRandom, signature};
use serde::{Deserialize, Serialize};
use sesame_core::{UnlockedVault, VaultResult, VaultState};
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};
use zeroize::{Zeroize, Zeroizing};

mod store;
#[cfg(test)]
mod tests;

pub const MAX_PIPE_MESSAGE_BYTES: usize = 24 * 1024;
const PAIR_TTL: Duration = Duration::from_secs(120);
const MESSAGE_TTL: Duration = Duration::from_secs(20);
const MAX_CHALLENGES: usize = 64;
const REFUSED: &str =
    "Sesame could not verify the browser connection. Unlock Sesame and pair the browser again.";
type Secret = Zeroizing<[u8; 32]>;
type Bytes = Zeroizing<Vec<u8>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    version: u8,
    body: Body,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Body {
    Offer {
        commit: String,
    },
    Pair {
        id: String,
        exchange: String,
        signature: String,
    },
    Challenge {
        id: String,
        client: String,
    },
    Sealed {
        id: String,
        client: String,
        nonce: String,
        ciphertext: String,
        signature: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    version: u8,
    result: String,
    value: String,
}

fn reply(result: &str, value: String) -> Vec<u8> {
    serde_json::to_vec(&Reply {
        version: 10,
        result: result.into(),
        value,
    })
    .unwrap_or_default()
}

pub fn offline() -> Vec<u8> {
    reply("offline", String::new())
}

pub fn valid_reply(data: &[u8]) -> bool {
    serde_json::from_slice::<Reply>(data).is_ok_and(|v| {
        v.version == 10
            && match v.result.as_str() {
                "offline" | "refused" => v.value.is_empty(),
                "offer" | "paired" => decode::<32>(&v.value).is_some(),
                "challenge" => decode::<64>(&v.value).is_some(),
                "sealed" => ciphertext(&v.value).is_some(),
                _ => false,
            }
    })
}

fn decode<const N: usize>(s: &str) -> Option<[u8; N]> {
    B64.decode(s).ok()?.try_into().ok()
}
fn ciphertext(s: &str) -> Option<Vec<u8>> {
    let v = B64.decode(s).ok()?;
    (v.len() > 16 && v.len() <= MAX_NATIVE_MESSAGE_BYTES + 16).then_some(v)
}

fn parse(data: &[u8]) -> Option<Body> {
    if data.len() > MAX_PIPE_MESSAGE_BYTES {
        return None;
    }
    let v = serde_json::from_slice::<Frame>(data).ok()?;
    if v.version != 10 {
        return None;
    }
    let valid = match &v.body {
        Body::Offer { commit } => decode::<32>(commit).is_some(),
        Body::Pair {
            id,
            exchange,
            signature,
        } => {
            decode::<32>(id).is_some()
                && decode::<32>(exchange).is_some()
                && decode::<64>(signature).is_some()
        }
        Body::Challenge { id, client } => {
            decode::<32>(id).is_some() && decode::<32>(client).is_some()
        }
        Body::Sealed {
            id,
            client,
            nonce,
            ciphertext: body,
            signature,
        } => {
            decode::<32>(id).is_some()
                && decode::<32>(client).is_some()
                && decode::<32>(nonce).is_some()
                && ciphertext(body).is_some()
                && decode::<64>(signature).is_some()
        }
    };
    valid.then_some(v.body)
}

pub fn is_frame(data: &[u8]) -> bool {
    parse(data).is_some()
}
pub fn decision_session_is_current(
    vault: &VaultState,
    epoch: u64,
    request_id: &str,
    kind: crate::application::browser_fill::ApprovalKind,
) -> bool {
    if vault.session_epoch() == epoch {
        return true;
    }
    if kind != crate::application::browser_fill::ApprovalKind::Save {
        return false;
    }
    vault.session.lock().is_ok_and(|session| {
        session
            .as_ref()
            .is_some_and(|session| session.browser_write_committed(epoch, request_id))
    })
}

pub fn public(request: &BrowserRequest) -> bool {
    matches!(request.message_type.as_str(), "activate" | "capabilities")
}

fn commitment(id: &str, exchange: &str) -> String {
    let text = format!("sesame-browser-v10/commit/{id}/{exchange}");
    B64.encode(digest(&SHA256, text.as_bytes()).as_ref())
}

fn derive(secret: &[u8], info: &str) -> Option<Secret> {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, b"sesame-browser-v10").extract(secret);
    let mut result = Zeroizing::new([0; 32]);
    prk.expand(&[info.as_bytes()], hkdf::HKDF_SHA256)
        .ok()?
        .fill(&mut *result)
        .ok()?;
    Some(result)
}

fn key(secret: &[u8], info: &str) -> Option<aead::LessSafeKey> {
    let key = derive(secret, info)?;
    Some(aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::AES_256_GCM, &*key).ok()?,
    ))
}

fn verify(id: &str, text: &str, sig: &str) -> Option<()> {
    signature::UnparsedPublicKey::new(&signature::ED25519, decode::<32>(id)?)
        .verify(text.as_bytes(), &decode::<64>(sig)?)
        .ok()
}

struct Offer {
    commit: String,
    private: agreement::EphemeralPrivateKey,
}
struct Window {
    epoch: u64,
    expires: Instant,
    offer: Option<Offer>,
    started: bool,
}
struct Challenge {
    epoch: u64,
    expires: Instant,
    context: String,
}
#[derive(Default)]
struct State {
    enrollment: Option<Window>,
    pending: HashMap<String, Challenge>,
    revision: u64,
}
#[derive(Default)]
pub struct Pairings(Mutex<State>);

struct PairingAttempt<'a> {
    pairings: &'a Pairings,
    revision: u64,
}

impl Drop for PairingAttempt<'_> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.pairings.0.lock() {
            if state.revision == self.revision {
                state.enrollment = None;
            }
        }
    }
}

impl Pairings {
    fn with_vault<T>(
        &self,
        vault: &VaultState,
        operation: impl FnOnce(&mut State, &mut UnlockedVault, u64) -> Option<T>,
    ) -> Option<T> {
        let mut guard = vault.session.lock().ok()?;
        let session = guard.as_mut()?;
        let mut state = self.0.lock().ok()?;
        operation(&mut state, session, vault.session_epoch())
    }

    pub fn enrollment(&self, vault: &VaultState) -> VaultResult<Option<(String, Instant)>> {
        let state = self.0.lock().map_err(|_| REFUSED.to_string())?;
        Ok(state
            .enrollment
            .as_ref()
            .filter(|window| {
                window.epoch == vault.session_epoch() && Instant::now() < window.expires
            })
            .map(|window| (format!("cancel:{}", state.revision), window.expires)))
    }

    pub fn has_browsers(&self, vault: &VaultState) -> bool {
        self.with_vault(vault, |_, session, _| {
            Some(store::load(session).is_none_or(|browsers| !browsers.is_empty()))
        })
        .unwrap_or(false)
    }

    pub fn manage(&self, vault: &VaultState, action: &str) -> VaultResult<String> {
        if action == "status" {
            return Ok(self
                .enrollment(vault)?
                .map(|(cancel, _)| cancel)
                .unwrap_or_default());
        }
        self.with_vault(vault, |state, session, epoch| {
            match action {
                "start" => {
                    if store::load(session)?.len() >= store::LIMIT {
                        return None;
                    }
                    state.revision = state.revision.wrapping_add(1);
                    state.enrollment = Some(Window {
                        epoch,
                        expires: Instant::now() + PAIR_TTL,
                        offer: None,
                        started: false,
                    });
                    return Some(format!("cancel:{}", state.revision));
                }
                "forget" => {
                    store::save(session, &[])?;
                    session.revoke_browser_writes();
                    state.pending.clear();
                    vault.advance_session_epoch();
                }
                _ if action.starts_with("cancel:") => {
                    if action != format!("cancel:{}", state.revision) {
                        return Some(String::new());
                    }
                }
                _ => return None,
            }
            state.enrollment = None;
            state.revision = state.revision.wrapping_add(1);
            Some(String::new())
        })
        .ok_or_else(|| if action == "start" {
            "Unlock Sesame first. If the pairing list is full or your vault key changed, choose Disconnect all and pair each browser again.".into()
        } else {
            REFUSED.into()
        })
    }

    pub fn handle(
        &self,
        vault: &VaultState,
        data: &[u8],
        confirm: impl FnOnce(&NativePrompt, &dyn Fn() -> bool) -> bool,
        dispatch: impl FnOnce(BrowserRequest) -> Bytes,
    ) -> Bytes {
        if data.len() <= MAX_NATIVE_MESSAGE_BYTES {
            if let Ok(request) = parse_pipe_request(data) {
                if public(&request) {
                    return dispatch(request);
                }
                return Zeroizing::new(reply("refused", String::new()));
            }
        }
        Zeroizing::new(
            self.process(vault, data, confirm, dispatch)
                .unwrap_or_else(|| reply("refused", String::new())),
        )
    }

    fn process(
        &self,
        vault: &VaultState,
        data: &[u8],
        confirm: impl FnOnce(&NativePrompt, &dyn Fn() -> bool) -> bool,
        dispatch: impl FnOnce(BrowserRequest) -> Bytes,
    ) -> Option<Vec<u8>> {
        match parse(data)? {
            Body::Offer { commit } => self.with_vault(vault, |state, _, epoch| {
                let window = state.enrollment.as_mut()?;
                if window.epoch != epoch || Instant::now() >= window.expires || window.started {
                    return None;
                }
                let private = agreement::EphemeralPrivateKey::generate(
                    &agreement::X25519,
                    &SystemRandom::new(),
                )
                .ok()?;
                let public = B64.encode(private.compute_public_key().ok()?.as_ref());
                window.started = true;
                window.offer = Some(Offer { commit, private });
                Some(reply("offer", public))
            }),
            Body::Pair {
                id,
                exchange,
                signature,
            } => {
                let (offer, epoch, expires, revision) =
                    self.with_vault(vault, |state, _, epoch| {
                        let window = state.enrollment.as_mut()?;
                        if window.epoch != epoch || Instant::now() >= window.expires {
                            return None;
                        }
                        Some((window.offer.take()?, epoch, window.expires, state.revision))
                    })?;
                let _attempt = PairingAttempt {
                    pairings: self,
                    revision,
                };
                let commitment = commitment(&id, &exchange);
                if commitment != offer.commit {
                    return None;
                }
                let public = B64.encode(offer.private.compute_public_key().ok()?.as_ref());
                let context = format!("sesame-browser-v10/pair/{commitment}/{public}");
                verify(&id, &context, &signature)?;
                let peer =
                    agreement::UnparsedPublicKey::new(&agreement::X25519, decode::<32>(&exchange)?);
                let secret = agreement::agree_ephemeral(offer.private, &peer, |shared| {
                    derive(shared, &context)
                })
                .ok()??;
                let digits = derive(&*secret, "compare")?;
                let code = digits[..6]
                    .chunks_exact(2)
                    .map(|p| format!("{:02X}{:02X}", p[0], p[1]))
                    .collect::<Vec<_>>()
                    .join(" ");
                let prompt = NativePrompt {
                    title: "Pair this browser".into(),
                    message: format!(
                        "Does the Sesame extension show {code}?\n\nPair only if you started this in extension settings and all three groups match."
                    ),
                    action: "Pair browser".into(),
                };
                let wanted = || {
                    vault.session_epoch() == epoch
                        && Instant::now() < expires
                        && self.0.lock().is_ok_and(|s| s.revision == revision)
                };
                if !wanted() || !confirm(&prompt, &wanted) || !wanted() {
                    return None;
                }
                self.with_vault(vault, |state, session, current| {
                    if current != epoch || state.revision != revision || Instant::now() >= expires {
                        return None;
                    }
                    state.enrollment = None;
                    let mut keys = store::load(session)?;
                    if keys.len() >= store::LIMIT || keys.iter().any(|entry| entry.id == id) {
                        return None;
                    }
                    let proof = B64.encode(*derive(&*secret, "paired")?);
                    keys.push(store::Entry {
                        id,
                        secret: *secret,
                    });
                    store::save(session, &keys)?;
                    Some(reply("paired", proof))
                })
            }
            Body::Challenge { id, client } => self.with_vault(vault, |state, session, epoch| {
                let secret = store::lookup(session, &id)?;
                let now = Instant::now();
                state
                    .pending
                    .retain(|_, challenge| challenge.expires > now && challenge.epoch == epoch);
                if state.pending.len() >= MAX_CHALLENGES {
                    return None;
                }
                let mut bytes = [0u8; 64];
                sesame_core::util::fill_random(&mut bytes[..32]);
                let nonce = B64.encode(&bytes[..32]);
                let context = format!("sesame-browser-v10/{id}/{client}/{nonce}");
                bytes[32..].copy_from_slice(&*derive(&*secret, &format!("challenge/{context}"))?);
                state.pending.insert(
                    nonce,
                    Challenge {
                        context,
                        epoch,
                        expires: now + MESSAGE_TTL,
                    },
                );
                Some(reply("challenge", B64.encode(bytes)))
            }),
            Body::Sealed {
                id,
                client,
                nonce,
                ciphertext: body,
                signature,
            } => {
                let context = format!("sesame-browser-v10/{id}/{client}/{nonce}");
                verify(&id, &format!("{context}/{body}"), &signature)?;
                let (secret, epoch) = self.with_vault(vault, |state, session, epoch| {
                    let challenge = state.pending.remove(&nonce)?;
                    if challenge.epoch != epoch
                        || challenge.context != context
                        || Instant::now() >= challenge.expires
                    {
                        return None;
                    }
                    Some((store::lookup(session, &id)?, epoch))
                })?;
                let mut bytes = Zeroizing::new(ciphertext(&body)?);
                let clear = key(&*secret, &format!("request/{context}"))?
                    .open_in_place(
                        aead::Nonce::assume_unique_for_key([0; 12]),
                        aead::Aad::from(context.as_bytes()),
                        &mut bytes,
                    )
                    .ok()?;
                let request = parse_pipe_request(clear).ok()?;
                let receipt = match request.message_type.as_str() {
                    "save" | "change" | "create" | "pending" | "passkey-create" => {
                        let mut guard = vault.session.lock().ok()?;
                        if vault.session_epoch() != epoch {
                            return None;
                        }
                        let session = guard.as_mut()?;
                        Some(session.begin_browser_write(epoch, &request.request_id)?)
                    }
                    _ if vault.session_epoch() != epoch => return None,
                    _ => None,
                };
                let mut result = dispatch(request);
                if result.is_empty() || result.len() > MAX_NATIVE_MESSAGE_BYTES {
                    return None;
                }
                self.with_vault(vault, |_, session, current| {
                    let wrote = receipt
                        .as_ref()
                        .is_some_and(|receipt| session.owns_browser_commit(receipt));
                    if (current != epoch && !wrote) || *store::lookup(session, &id)? != *secret {
                        return None;
                    }
                    key(&*secret, &format!("reply/{context}"))?
                        .seal_in_place_append_tag(
                            aead::Nonce::assume_unique_for_key([0; 12]),
                            aead::Aad::from(context.as_bytes()),
                            &mut *result,
                        )
                        .ok()?;
                    Some(reply("sealed", B64.encode(&*result)))
                })
            }
        }
    }
}

pub fn parse_pipe_request(payload: &[u8]) -> Result<BrowserRequest, zeroize::Zeroizing<Vec<u8>>> {
    match serde_json::from_slice::<BrowserRequest>(payload) {
        Ok(request) if request.validate() => Ok(request),
        _ => Err(response_bytes(BrowserResponse::error(
            "invalid",
            "Invalid browser request.",
        ))),
    }
}

pub fn browser_reply(
    request: &BrowserRequest,
    response: BrowserResponse,
) -> zeroize::Zeroizing<Vec<u8>> {
    let response =
        if response.lookalike.is_some() || response.reason.as_deref() == Some("lookalike") {
            BrowserResponse::operation_unavailable(request, "noMatch")
        } else {
            response
        };
    if !response.validate_for(request) {
        return zeroize::Zeroizing::new(Vec::new());
    }
    response_bytes(response)
}

pub fn response_bytes(response: BrowserResponse) -> zeroize::Zeroizing<Vec<u8>> {
    let version = response.version;
    let request_id = response.request_id.clone();
    let bytes = response
        .to_zeroizing_bytes()
        .unwrap_or_else(|_| zeroize::Zeroizing::new(Vec::new()));
    if bytes.is_empty() || bytes.len() > MAX_NATIVE_MESSAGE_BYTES {
        zeroize::Zeroizing::new(
            serde_json::to_vec(&BrowserResponse::error_with_version(
                version,
                &request_id,
                "Browser response unavailable.",
            ))
            .unwrap_or_default(),
        )
    } else {
        bytes
    }
}
