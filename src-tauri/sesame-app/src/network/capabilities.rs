use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use ed25519_dalek::VerifyingKey;

use super::account_service::{read_limited, service_api_base_url, service_client};
use crate::vault::VaultResult;

pub use sesame_sync::capabilities::{
    require_instance, require_linking_enabled, require_sync_enabled, verify_capability_envelope,
    CapabilityError, Document, CAPABILITY_INVALID, MAX_CAPABILITY_BYTES,
};

pub(crate) fn official_capability_public_key() -> VaultResult<String> {
    option_env!("SESAME_CAPABILITY_PUBLIC_KEY")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| {
            "Desktop capability verification is not configured for this build.".to_string()
        })
}

pub(crate) fn official_capability_key() -> VaultResult<VerifyingKey> {
    let encoded = official_capability_public_key()?;
    let key_bytes = URL_SAFE_NO_PAD
        .decode(encoded.as_str())
        .map_err(|_| "Desktop capability verification key is invalid.")?;
    Ok(VerifyingKey::from_bytes(
        key_bytes
            .as_slice()
            .try_into()
            .map_err(|_| "Desktop capability verification key is invalid.")?,
    )
    .map_err(|_| "Desktop capability verification key is invalid.")?)
}

pub async fn require_desktop_linking(build_version: &str) -> VaultResult<()> {
    let key = official_capability_key()?;
    let client = service_client()?;
    let document = fetch_signed_document(&client, &service_api_base_url()?, &key, None).await?;
    Ok(require_linking_enabled(
        &document,
        build_version,
        sesame_sync::DESKTOP_PLATFORM,
    )?)
}

pub(crate) async fn fetch_signed_document(
    client: &reqwest::Client,
    base_url: &str,
    key: &VerifyingKey,
    expected_key_id: Option<&str>,
) -> Result<Document, CapabilityError> {
    fetch_document(
        client.get(format!("{base_url}/v1/capabilities")),
        key,
        expected_key_id,
    )
    .await
}

pub(super) async fn fetch_live_document(
    client: &reqwest::Client,
    base_url: &str,
    key: &VerifyingKey,
    key_id: &str,
) -> Result<Document, CapabilityError> {
    use rand::{rngs::SysRng, TryRng};
    let mut random = [0u8; 32];
    SysRng.try_fill_bytes(&mut random).map_err(|_| {
        CapabilityError::Unavailable("Sesame could not prepare a server challenge.".into())
    })?;
    let challenge = URL_SAFE_NO_PAD.encode(random);
    let origin = url::Url::parse(base_url)
        .map_err(|_| CapabilityError::Untrusted)?
        .origin()
        .ascii_serialization();
    let request = client
        .get(format!("{base_url}/v1/capabilities"))
        .header("Sesame-Desktop-Challenge", &challenge)
        .header("Cache-Control", "no-store");
    let document = fetch_document(request, key, Some(key_id)).await?;
    if document.desktop_challenge.as_deref() != Some(challenge.as_str())
        || document.purpose.as_deref() != Some("sesame-desktop-v1")
        || document.origin.as_deref() != Some(origin.as_str())
    {
        return Err(CapabilityError::Unavailable(
            "Sesame could not confirm the server's identity. Check the public address and update the server before trying again.".into()
        ));
    }
    let issued = document.issued_at.ok_or(CapabilityError::ClockDifference)?;
    let now = time::OffsetDateTime::now_utc();
    let window = time::Duration::minutes(1);
    if issued > now + window
        || issued < now - window
        || document.expires_at <= issued
        || document.expires_at - issued > window
    {
        return Err(CapabilityError::ClockDifference);
    }
    Ok(document)
}

async fn fetch_document(
    request: reqwest::RequestBuilder,
    key: &VerifyingKey,
    expected_key_id: Option<&str>,
) -> Result<Document, CapabilityError> {
    let response = request.send().await.map_err(|error| {
        match crate::sync::failure::transport_failure(&error) {
            sesame_sync::wire::SyncError::CertificateUntrusted => {
                CapabilityError::CertificateUntrusted
            }
            _ => CapabilityError::Unreachable,
        }
    })?;
    if !response.status().is_success() {
        return Err(CapabilityError::Refused {
            status: response.status().as_u16(),
        });
    }
    let body = read_limited(response, MAX_CAPABILITY_BYTES)
        .await
        .ok_or_else(|| CapabilityError::Unavailable(CAPABILITY_INVALID.to_string()))?;
    verify_capability_envelope(&body, key, expected_key_id, time::OffsetDateTime::now_utc())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::test_server::{FakeSesame, Reply, TestServer};

    const CLIENT: &str = "0.3.0";

    fn now() -> time::OffsetDateTime {
        time::OffsetDateTime::now_utc()
    }

    fn body(value: &serde_json::Value) -> Vec<u8> {
        serde_json::to_vec(value).unwrap()
    }

    fn verify(fake: &FakeSesame, key_id: Option<&str>) -> Result<Document, CapabilityError> {
        verify_capability_envelope(
            &body(&fake.capabilities()),
            &fake.signing_key.verifying_key(),
            key_id,
            now(),
        )
    }

    #[test]
    fn a_document_signed_by_the_pinned_key_is_accepted() {
        let fake = FakeSesame::new(1);
        let document = verify(&fake, Some("key-1")).unwrap();
        assert_eq!(document.schema_version, 1);
        assert!(require_linking_enabled(&document, CLIENT, sesame_sync::DESKTOP_PLATFORM).is_ok());
    }

    #[test]
    fn a_document_signed_by_another_key_is_untrusted() {
        let attacker = FakeSesame::new(2);
        let pinned = FakeSesame::new(1);
        assert_eq!(
            verify_capability_envelope(
                &body(&attacker.capabilities()),
                &pinned.signing_key.verifying_key(),
                None,
                now()
            )
            .unwrap_err(),
            CapabilityError::Untrusted
        );
    }

    #[test]
    fn a_document_replayed_from_another_server_with_a_matching_key_id_is_untrusted() {
        let mut other = FakeSesame::new(2);
        other.key_id = "key-1".into();
        let pinned = FakeSesame::new(1);
        assert_eq!(
            verify_capability_envelope(
                &body(&other.capabilities()),
                &pinned.signing_key.verifying_key(),
                Some("key-1"),
                now()
            )
            .unwrap_err(),
            CapabilityError::Untrusted
        );
    }

    #[test]
    fn a_tampered_payload_is_untrusted() {
        let fake = FakeSesame::new(1);
        let mut envelope = fake.capabilities();
        let mut payload = URL_SAFE_NO_PAD
            .decode(envelope["payload"].as_str().unwrap())
            .unwrap();
        let position = payload.len() / 2;
        payload[position] ^= 1;
        envelope["payload"] = serde_json::json!(URL_SAFE_NO_PAD.encode(payload));
        assert_eq!(
            verify_capability_envelope(
                &body(&envelope),
                &fake.signing_key.verifying_key(),
                None,
                now()
            )
            .unwrap_err(),
            CapabilityError::Untrusted
        );
    }

    #[test]
    fn a_key_id_that_is_not_the_pinned_one_or_is_missing_is_untrusted() {
        let fake = FakeSesame::new(1);
        assert_eq!(
            verify(&fake, Some("key-9")).unwrap_err(),
            CapabilityError::Untrusted
        );
        let mut envelope = fake.capabilities();
        envelope.as_object_mut().unwrap().remove("keyId");
        assert_eq!(
            verify_capability_envelope(
                &body(&envelope),
                &fake.signing_key.verifying_key(),
                Some("key-1"),
                now()
            )
            .unwrap_err(),
            CapabilityError::Untrusted
        );
        assert!(verify_capability_envelope(
            &body(&envelope),
            &fake.signing_key.verifying_key(),
            None,
            now()
        )
        .is_ok());
    }

    #[test]
    fn an_expired_document_is_refused_even_with_a_valid_signature() {
        let mut fake = FakeSesame::new(1);
        let at = time::OffsetDateTime::from_unix_timestamp(1_791_633_600).unwrap();
        let mut check = |expires: &str| {
            fake.capability_expires_at = expires.into();
            verify_capability_envelope(
                &body(&fake.capabilities()),
                &fake.signing_key.verifying_key(),
                None,
                at,
            )
        };
        for expired in ["2026-10-10T11:59:59Z", "2026-10-10T12:00:00Z"] {
            assert_eq!(
                check(expired).unwrap_err(),
                CapabilityError::ClockDifference
            );
        }
        assert!(check("2026-10-10T12:00:01Z").is_ok());
    }

    #[test]
    fn a_document_issued_in_the_future_is_reported_as_a_clock_difference() {
        let fake = FakeSesame::new(1);
        let check = |issued: &str| {
            let mut payload = fake.capability_payload();
            payload["issuedAt"] = serde_json::json!(issued);
            payload["expiresAt"] = serde_json::json!("2026-10-10T12:06:00Z");
            verify_capability_envelope(
                &body(&fake.signed(&payload)),
                &fake.signing_key.verifying_key(),
                None,
                time::OffsetDateTime::from_unix_timestamp(1_791_633_600).unwrap(),
            )
        };
        assert_eq!(
            check("2026-10-10T12:05:01Z").unwrap_err(),
            CapabilityError::ClockDifference
        );
        assert!(check("2026-10-10T12:05:00Z").is_ok());
        assert_eq!(
            check("2026-10-10T11:00:00Z").unwrap_err(),
            CapabilityError::Unavailable(CAPABILITY_INVALID.to_string())
        );
    }

    #[test]
    fn the_clock_message_says_the_clocks_differ() {
        let message = String::from(CapabilityError::ClockDifference);
        assert!(message.contains("clock"));
        assert!(message.contains("differ"));
        assert!(!message.contains("unavailable"));
    }

    #[test]
    fn an_unknown_schema_version_is_refused() {
        let fake = FakeSesame::new(1);
        let mut payload = fake.capability_payload();
        payload["schemaVersion"] = serde_json::json!(2);
        let envelope = fake.signed(&payload);
        assert!(matches!(
            verify_capability_envelope(
                &body(&envelope),
                &fake.signing_key.verifying_key(),
                None,
                now()
            ),
            Err(CapabilityError::Unavailable(_))
        ));
    }

    #[test]
    fn linking_needs_the_feature_and_a_new_enough_client() {
        let mut fake = FakeSesame::new(1);
        fake.desktop_linking = false;
        let disabled = verify(&fake, None).unwrap();
        assert!(require_linking_enabled(&disabled, CLIENT, sesame_sync::DESKTOP_PLATFORM).is_err());

        let fake = FakeSesame::new(1);
        let mut payload = fake.capability_payload();
        payload["minimumDesktopVersion"] = serde_json::json!("0.4.0");
        let document = verify_capability_envelope(
            &body(&fake.signed(&payload)),
            &fake.signing_key.verifying_key(),
            None,
            now(),
        )
        .unwrap();
        let error =
            require_linking_enabled(&document, CLIENT, sesame_sync::DESKTOP_PLATFORM).unwrap_err();
        assert_eq!(
            String::from(error),
            "Update Sesame before linking this desktop."
        );
        assert!(require_linking_enabled(&document, "0.4.0", sesame_sync::DESKTOP_PLATFORM).is_ok());
    }

    #[test]
    fn malformed_envelopes_are_refused() {
        let fake = FakeSesame::new(1);
        let key = fake.signing_key.verifying_key();
        for garbage in [
            b"".to_vec(),
            b"{".to_vec(),
            b"null".to_vec(),
            b"[]".to_vec(),
            body(&serde_json::json!({ "payload": "!!", "signature": "!!" })),
            body(&serde_json::json!({ "payload": "", "signature": "" })),
            body(&serde_json::json!({ "payload": 1, "signature": 2 })),
            body(&serde_json::json!({ "payload": fake.capabilities()["payload"] })),
            body(&serde_json::json!({
                "payload": fake.capabilities()["payload"],
                "signature": URL_SAFE_NO_PAD.encode([0u8; 10]),
            })),
        ] {
            assert!(
                verify_capability_envelope(&garbage, &key, None, now()).is_err(),
                "{}",
                String::from_utf8_lossy(&garbage)
            );
        }
    }

    #[test]
    fn a_validly_signed_payload_that_is_not_a_document_is_refused() {
        let fake = FakeSesame::new(1);
        let envelope = fake.signed(&serde_json::json!({ "hello": "world" }));
        assert!(matches!(
            verify_capability_envelope(
                &body(&envelope),
                &fake.signing_key.verifying_key(),
                None,
                now()
            ),
            Err(CapabilityError::Unavailable(_))
        ));
    }

    fn fetch(server: &TestServer, fake: &FakeSesame) -> Result<Document, CapabilityError> {
        let client = crate::network::account_service::client_for_base(&server.base()).unwrap();
        crate::test_support::block_on(fetch_signed_document(
            &client,
            &server.base(),
            &fake.signing_key.verifying_key(),
            Some(&fake.key_id),
        ))
    }

    #[test]
    fn a_served_document_is_fetched_and_verified() {
        let fake = FakeSesame::new(1);
        let server = TestServer::start(fake.handler());
        assert!(fetch(&server, &fake).is_ok());
        assert_eq!(server.paths(), vec!["/v1/capabilities".to_string()]);
    }

    #[test]
    fn a_server_that_answers_with_an_error_or_an_oversized_body_is_refused() {
        let fake = FakeSesame::new(1);
        let failing = TestServer::start(|_| Reply::bytes(503, b"{}".to_vec()));
        assert!(matches!(
            fetch(&failing, &fake),
            Err(CapabilityError::Refused { status: 503 })
        ));
        let huge = TestServer::start(|_| Reply::bytes(200, vec![b' '; MAX_CAPABILITY_BYTES + 1]));
        assert!(matches!(
            fetch(&huge, &fake),
            Err(CapabilityError::Unavailable(_))
        ));
    }

    #[test]
    fn no_server_text_reaches_what_the_capability_check_says() {
        const MARKER: &str = "FICTIONAL-SERVER-MARKER-7Q";
        let fake = FakeSesame::new(1);
        for status in [200, 400, 401, 403, 404, 418, 429, 500, 502, 503, 507] {
            let body = serde_json::to_vec(&serde_json::json!({
                "error": {"code": MARKER, "message": MARKER},
                "payload": MARKER,
                "signature": MARKER,
                "keyId": MARKER,
            }))
            .unwrap();
            let server = TestServer::start(move |_| Reply::bytes(status, body.clone()));
            let error = fetch(&server, &fake).unwrap_err();
            for hosted in [true, false] {
                let failure =
                    crate::sync::failure::SyncFailure::from_capability(error.clone(), hosted);
                assert!(!format!("{failure:?}").contains(MARKER), "{status}");
                assert!(!String::from(failure).contains(MARKER), "{status}");
            }
            assert!(!String::from(error).contains(MARKER), "{status}");
        }
    }

    #[test]
    fn a_redirect_is_not_followed() {
        let fake = FakeSesame::new(1);
        let target = TestServer::start(fake.handler());
        let target_base = target.base();
        let redirecting = TestServer::start(move |_| {
            Reply::bytes(307, Vec::new())
                .with_header("Location", &format!("{target_base}/v1/capabilities"))
        });
        assert!(fetch(&redirecting, &fake).is_err());
        assert!(target.requests().is_empty());
    }
}
