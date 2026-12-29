use super::sync_offered_by;
use crate::network::account_service::service_target;
use crate::network::test_server::{FakeSesame, Reply, TestServer};
use crate::vault::types::{CustomServerPin, ServiceConnectionFile};

fn server_offer(connection: &ServiceConnectionFile) -> Option<bool> {
    let target = service_target(connection).ok()?;
    crate::test_support::block_on(sync_offered_by(&target))
}

fn paired_with(server: &TestServer, fake: &FakeSesame) -> ServiceConnectionFile {
    ServiceConnectionFile {
        format_version: crate::vault::SERVICE_CONNECTION_FORMAT_VERSION,
        api_base_url: server.base(),
        protected_token: "cHJvdGVjdGVk".to_string(),
        device_id: "device-1".to_string(),
        device_name: "Fictional desktop".to_string(),
        expires_at: None,
        custom_server: Some(CustomServerPin {
            instance_id: "instance-1".to_string(),
            name: "Fictional home server".to_string(),
            capability_key_id: fake.key_id.clone(),
            capability_public_key: fake.public_key(),
            fingerprint: fake.fingerprint(),
        }),
    }
}

fn serving(envelope: serde_json::Value) -> TestServer {
    TestServer::start(move |_| Reply::json(200, &envelope))
}

fn offering(fake: &FakeSesame, sync: bool) -> serde_json::Value {
    let mut payload = fake.capability_payload();
    payload["features"]["sync"] = serde_json::json!(sync);
    fake.signed(&payload)
}

#[test]
fn a_paired_server_reports_the_flag_from_its_verified_document() {
    let fake = FakeSesame::new(1);
    for sync in [true, false] {
        let server = serving(offering(&fake, sync));
        let connection = paired_with(&server, &fake);
        assert_eq!(server_offer(&connection), Some(sync));
        assert_eq!(server.paths(), vec!["/v1/capabilities".to_string()]);
    }
}

#[test]
fn a_document_the_pinned_key_did_not_sign_reports_nothing() {
    let pinned = FakeSesame::new(1);
    let mut attacker = FakeSesame::new(2);
    attacker.key_id = pinned.key_id.clone();
    let server = serving(offering(&attacker, true));
    let connection = paired_with(&server, &pinned);
    assert_eq!(server_offer(&connection), None);
}

#[test]
fn an_unsigned_answer_that_claims_sync_reports_nothing() {
    let fake = FakeSesame::new(1);
    let server = serving(serde_json::json!({"features": {"sync": true}}));
    let connection = paired_with(&server, &fake);
    assert_eq!(server_offer(&connection), None);
}
