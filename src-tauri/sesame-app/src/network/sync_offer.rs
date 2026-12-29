use ed25519_dalek::VerifyingKey;

use super::account_service::{client_for_base, ServiceTarget};
use super::capabilities::{
    fetch_signed_document, official_capability_key, require_instance, Document,
};
use super::server_trust::pin_key;

pub fn offers_sync(document: &Document) -> bool {
    document.features.get("sync").copied().unwrap_or(false)
}

pub async fn verified_sync_offer(
    client: &reqwest::Client,
    base_url: &str,
    key: &VerifyingKey,
    key_id: Option<&str>,
    instance_id: Option<&str>,
) -> Option<bool> {
    let document = fetch_signed_document(client, base_url, key, key_id)
        .await
        .ok()?;
    if let Some(expected) = instance_id {
        require_instance(&document, expected).ok()?;
    }
    Some(offers_sync(&document))
}

pub async fn sync_offered_by(target: &ServiceTarget) -> Option<bool> {
    sync_offered_with(target, official_capability_key().ok()).await
}

async fn sync_offered_with(target: &ServiceTarget, official: Option<VerifyingKey>) -> Option<bool> {
    let (key, key_id, instance_id) = match target {
        ServiceTarget::Official { .. } => (official?, None, None),
        ServiceTarget::Custom { pin, .. } => (
            pin_key(pin)?,
            Some(pin.capability_key_id.as_str()),
            Some(pin.instance_id.as_str()),
        ),
    };
    let client = client_for_base(target.base_url()).ok()?;
    verified_sync_offer(&client, target.base_url(), &key, key_id, instance_id).await
}

#[cfg(test)]
mod tests {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine as _;

    use super::*;
    use crate::network::account_service::client_for_base;
    use crate::network::server_address::{fingerprint_of_public_key, ServerAddress};
    use crate::network::test_server::{FakeSesame, Reply, TestServer};
    use crate::vault::types::CustomServerPin;

    fn payload(fake: &FakeSesame, sync: Option<bool>) -> serde_json::Value {
        let mut payload = fake.capability_payload();
        match sync {
            Some(on) => payload["features"]["sync"] = serde_json::json!(on),
            None => {
                payload["features"].as_object_mut().unwrap().remove("sync");
            }
        }
        payload
    }

    fn serving(envelope: serde_json::Value) -> TestServer {
        TestServer::start(move |request| {
            assert_eq!(request.path, "/v1/capabilities");
            Reply::json(200, &envelope)
        })
    }

    fn ask(server: &TestServer, fake: &FakeSesame, instance: Option<&str>) -> Option<bool> {
        let client = client_for_base(&server.base()).unwrap();
        crate::test_support::block_on(verified_sync_offer(
            &client,
            &server.base(),
            &fake.signing_key.verifying_key(),
            Some(&fake.key_id),
            instance,
        ))
    }

    #[test]
    fn a_verified_document_says_whether_the_server_offers_sync() {
        let fake = FakeSesame::new(1);
        for (sync, expected) in [(Some(true), true), (Some(false), false), (None, false)] {
            let server = serving(fake.signed(&payload(&fake, sync)));
            assert_eq!(
                ask(&server, &fake, Some("instance-1")),
                Some(expected),
                "{sync:?}"
            );
            assert_eq!(server.paths(), vec!["/v1/capabilities".to_string()]);
        }
    }

    #[test]
    fn a_document_signed_by_another_key_says_nothing() {
        let pinned = FakeSesame::new(1);
        let mut attacker = FakeSesame::new(2);
        attacker.key_id = pinned.key_id.clone();
        let server = serving(attacker.signed(&payload(&attacker, Some(true))));
        assert_eq!(ask(&server, &pinned, None), None);
    }

    #[test]
    fn a_tampered_document_says_nothing() {
        let fake = FakeSesame::new(1);
        let mut envelope = fake.signed(&payload(&fake, Some(false)));
        let mut bytes = URL_SAFE_NO_PAD
            .decode(envelope["payload"].as_str().unwrap())
            .unwrap();
        let text = String::from_utf8(bytes.clone()).unwrap();
        bytes = text
            .replace("\"sync\":false", "\"sync\":true ")
            .into_bytes();
        envelope["payload"] = serde_json::json!(URL_SAFE_NO_PAD.encode(bytes));
        let server = serving(envelope);
        assert_eq!(ask(&server, &fake, None), None);
    }

    #[test]
    fn a_document_under_another_key_id_says_nothing() {
        let fake = FakeSesame::new(1);
        let mut other = FakeSesame::new(1);
        other.key_id = "key-9".into();
        let server = serving(other.signed(&payload(&other, Some(true))));
        assert_eq!(ask(&server, &fake, None), None);
    }

    #[test]
    fn an_expired_document_says_nothing() {
        let mut fake = FakeSesame::new(1);
        fake.capability_expires_at = "2020-01-01T00:00:00Z".into();
        let server = serving(fake.signed(&payload(&fake, Some(true))));
        assert_eq!(ask(&server, &fake, None), None);
    }

    #[test]
    fn a_replayed_document_says_nothing() {
        let fake = FakeSesame::new(1);
        let mut captured = payload(&fake, Some(true));
        captured["issuedAt"] = serde_json::json!("2020-01-01T00:00:00Z");
        captured["expiresAt"] = serde_json::json!("2020-01-01T01:00:00Z");
        let server = serving(fake.signed(&captured));
        assert_eq!(ask(&server, &fake, Some("instance-1")), None);

        let mut early = payload(&fake, Some(true));
        early["issuedAt"] = serde_json::json!("2098-01-01T00:00:00Z");
        let server = serving(fake.signed(&early));
        assert_eq!(ask(&server, &fake, Some("instance-1")), None);

        let mut elsewhere = payload(&fake, Some(true));
        elsewhere["instanceId"] = serde_json::json!("instance-2");
        let server = serving(fake.signed(&elsewhere));
        assert_eq!(ask(&server, &fake, Some("instance-1")), None);
    }

    #[test]
    fn the_official_service_is_read_only_with_the_key_built_into_this_desktop() {
        let official = FakeSesame::new(5);
        let stranger = FakeSesame::new(4);
        for (signer, expected) in [(&official, Some(true)), (&stranger, None)] {
            let server = serving(signer.signed(&payload(signer, Some(true))));
            let target = ServiceTarget::Official {
                base_url: server.base(),
            };
            let answer = crate::test_support::block_on(sync_offered_with(
                &target,
                Some(official.signing_key.verifying_key()),
            ));
            assert_eq!(answer, expected);
            assert_eq!(server.paths(), vec!["/v1/capabilities".to_string()]);
        }
        let server = serving(official.signed(&payload(&official, Some(false))));
        let target = ServiceTarget::Official {
            base_url: server.base(),
        };
        assert_eq!(
            crate::test_support::block_on(sync_offered_with(
                &target,
                Some(official.signing_key.verifying_key())
            )),
            Some(false)
        );
    }

    #[test]
    fn a_desktop_built_without_the_official_key_asks_the_official_service_nothing() {
        let official = FakeSesame::new(5);
        let server = serving(official.signed(&payload(&official, Some(true))));
        let target = ServiceTarget::Official {
            base_url: server.base(),
        };
        assert_eq!(
            crate::test_support::block_on(sync_offered_with(&target, None)),
            None
        );
        assert!(server.requests().is_empty());
    }

    #[test]
    fn a_document_for_another_server_says_nothing() {
        let fake = FakeSesame::new(1);
        let server = serving(fake.signed(&payload(&fake, Some(true))));
        assert_eq!(ask(&server, &fake, Some("instance-2")), None);
    }

    #[test]
    fn a_refused_malformed_or_oversized_answer_says_nothing() {
        let fake = FakeSesame::new(1);
        for reply in [
            Reply::bytes(503, b"{}".to_vec()),
            Reply::bytes(429, b"{}".to_vec()),
            Reply::bytes(200, b"{".to_vec()),
            Reply::bytes(200, b"null".to_vec()),
            Reply::json(200, &serde_json::json!({"features": {"sync": true}})),
            Reply::bytes(
                200,
                vec![b' '; crate::network::capabilities::MAX_CAPABILITY_BYTES + 1],
            ),
        ] {
            let served = std::sync::Mutex::new(Some(reply));
            let server = TestServer::start(move |_| {
                served
                    .lock()
                    .unwrap()
                    .take()
                    .unwrap_or_else(|| Reply::bytes(500, Vec::new()))
            });
            assert_eq!(ask(&server, &fake, None), None);
        }
    }

    #[test]
    fn an_unreachable_server_says_nothing() {
        let fake = FakeSesame::new(1);
        let base = {
            let server = TestServer::start(|_| Reply::bytes(200, Vec::new()));
            server.base()
        };
        let client = client_for_base(&base).unwrap();
        assert_eq!(
            crate::test_support::block_on(verified_sync_offer(
                &client,
                &base,
                &fake.signing_key.verifying_key(),
                None,
                None,
            )),
            None
        );
    }

    #[test]
    fn a_redirect_to_a_document_that_offers_sync_is_not_followed() {
        let fake = FakeSesame::new(1);
        let target = serving(fake.signed(&payload(&fake, Some(true))));
        let target_base = target.base();
        let redirecting = TestServer::start(move |_| {
            Reply::bytes(307, Vec::new())
                .with_header("Location", &format!("{target_base}/v1/capabilities"))
        });
        assert_eq!(ask(&redirecting, &fake, None), None);
        assert!(target.requests().is_empty());
    }

    fn pin_for(fake: &FakeSesame) -> CustomServerPin {
        CustomServerPin {
            instance_id: "instance-1".to_string(),
            name: "Home server".to_string(),
            capability_key_id: fake.key_id.clone(),
            capability_public_key: fake.public_key(),
            fingerprint: fingerprint_of_public_key(fake.signing_key.verifying_key().as_bytes()),
        }
    }

    fn custom(server: &TestServer, pin: CustomServerPin) -> ServiceTarget {
        ServiceTarget::Custom {
            address: ServerAddress::parse(&server.base()).unwrap(),
            pin,
        }
    }

    #[test]
    fn a_paired_server_is_read_with_its_pinned_key_and_instance() {
        let fake = FakeSesame::new(1);
        let server = serving(fake.signed(&payload(&fake, Some(true))));
        assert_eq!(
            crate::test_support::block_on(sync_offered_by(&custom(&server, pin_for(&fake)))),
            Some(true)
        );

        let mut moved = pin_for(&fake);
        moved.instance_id = "instance-2".into();
        assert_eq!(
            crate::test_support::block_on(sync_offered_by(&custom(&server, moved))),
            None
        );

        let stranger = FakeSesame::new(3);
        assert_eq!(
            crate::test_support::block_on(sync_offered_by(&custom(&server, pin_for(&stranger)))),
            None
        );
    }

    #[test]
    fn a_damaged_pin_says_nothing_and_sends_nothing() {
        let fake = FakeSesame::new(1);
        let server = serving(fake.signed(&payload(&fake, Some(true))));
        let mut damaged = pin_for(&fake);
        damaged.capability_public_key = "not-a-key".into();
        assert_eq!(
            crate::test_support::block_on(sync_offered_by(&custom(&server, damaged))),
            None
        );
        assert!(server.requests().is_empty());
    }
}

#[cfg(test)]
#[path = "sync_offer_tests.rs"]
mod server_offer_tests;
