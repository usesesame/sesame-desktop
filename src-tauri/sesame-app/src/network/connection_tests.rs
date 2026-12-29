use super::*;

const APP_VERSION: &str = "0.6.0";
use crate::network::server_trust::ServerFailure;
use crate::vault::SERVICE_CONNECTION_FORMAT_VERSION;

#[test]
fn link_codes_outside_the_length_bounds_are_refused() {
    assert!(validated_link_code("").is_err());
    assert!(validated_link_code(&"a".repeat(LINK_CODE_MIN_LENGTH - 1)).is_err());
    assert!(validated_link_code(&"a".repeat(LINK_CODE_MAX_LENGTH + 1)).is_err());
}

#[test]
fn a_link_code_is_trimmed_before_its_length_is_checked() {
    let code = format!("  {}  ", "a".repeat(LINK_CODE_MIN_LENGTH));
    assert_eq!(
        validated_link_code(&code).unwrap(),
        "a".repeat(LINK_CODE_MIN_LENGTH)
    );
    let padded_short = format!("  {}  ", "a".repeat(LINK_CODE_MIN_LENGTH - 1));
    assert!(validated_link_code(&padded_short).is_err());
}

#[test]
fn the_default_device_name_names_the_platform() {
    assert_eq!(default_device_name_for("windows"), "Windows desktop");
    assert_eq!(default_device_name_for("linux"), "Linux desktop");
    assert_eq!(default_device_name_for("macos"), "macOS desktop");
    assert_eq!(default_device_name_for("freebsd"), "freebsd desktop");
    assert_eq!(
        default_device_name(),
        default_device_name_for(std::env::consts::OS)
    );
}

use crate::network::test_server::{FakeSesame, Reply, TestServer};

const CODE: &str = "abcdefghijklmnopqrstuvwxyzABCDEF-_0123456789";

fn input(server: &TestServer, fragment: &str) -> PairingInput {
    let text = if fragment.is_empty() {
        server.base()
    } else {
        format!("{}/pair#{fragment}", server.base())
    };
    parse_pairing_input(&text).unwrap()
}

fn pair(
    server: &TestServer,
    parsed: &PairingInput,
    typed: &str,
    confirmed: &str,
) -> VaultResult<(InstanceInfo, DesktopLinkResponse)> {
    let client = client_for_base(&server.base()).unwrap();
    crate::test_support::block_on(pair_with_server(
        APP_VERSION,
        &client,
        parsed,
        typed,
        confirmed,
        || Ok(()),
    ))
}

fn link_posts(server: &TestServer) -> Vec<Vec<u8>> {
    server
        .requests()
        .into_iter()
        .filter(|request| request.method == "POST")
        .map(|request| request.body)
        .collect()
}

fn one_patch_above(version: &str) -> String {
    let core = version.split(['-', '+']).next().unwrap();
    let numbers: Vec<u32> = core.split('.').map(|part| part.parse().unwrap()).collect();
    assert_eq!(numbers.len(), 3, "{version}");
    format!("{}.{}.{}", numbers[0], numbers[1], numbers[2] + 1)
}

fn with_floors(instance: &str, desktop: &str) -> FakeSesame {
    let mut fake = FakeSesame::new(1);
    fake.minimum_client_version = instance.to_string();
    fake.minimum_desktop_version = desktop.to_string();
    fake
}

fn pair_against(fake: &FakeSesame) -> (VaultResult<()>, usize) {
    let server = TestServer::start(fake.handler());
    let parsed = input(&server, &format!("code={CODE}&fp={}", fake.fingerprint()));
    let result = pair(&server, &parsed, "", &fake.fingerprint()).map(|_| ());
    (result, link_posts(&server).len())
}

#[test]
fn a_version_that_meets_both_server_floors_sends_the_code() {
    let (result, posts) = pair_against(&with_floors(APP_VERSION, APP_VERSION));
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(posts, 1);
}

#[test]
fn a_server_instance_floor_one_patch_above_this_release_gets_no_code() {
    let above = one_patch_above(APP_VERSION);
    let (result, posts) = pair_against(&with_floors(&above, "0.0.0"));
    assert_eq!(
        result.unwrap_err(),
        format!("This server needs Sesame {above} or newer. Update Sesame, then try again.")
    );
    assert_eq!(posts, 0);
}

#[test]
fn a_signed_desktop_floor_one_patch_above_this_release_gets_no_code() {
    let above = one_patch_above(APP_VERSION);
    let (result, posts) = pair_against(&with_floors("0.0.0", &above));
    assert_eq!(
        result.unwrap_err(),
        "Update Sesame before linking this desktop."
    );
    assert_eq!(posts, 0);
}

#[test]
fn a_pinned_server_is_checked_against_the_release_version() {
    let at_release = with_floors(APP_VERSION, APP_VERSION);
    let server = TestServer::start(at_release.handler());
    assert!(revoke(&target_for(&server, &at_release)));

    let pinned = FakeSesame::new(1);
    let raised = with_floors(&one_patch_above(APP_VERSION), "0.0.0");
    let server = TestServer::start(raised.handler());
    assert!(!revoke(&target_for(&server, &pinned)));
    assert!(deletes(&server).is_empty());
}

#[test]
fn pairing_sends_the_code_once_after_the_fingerprint_matches() {
    let fake = FakeSesame::new(1);
    let server = TestServer::start(fake.handler());
    let parsed = input(&server, &format!("code={CODE}&fp={}", fake.fingerprint()));
    let (info, linked) = pair(&server, &parsed, "", &fake.fingerprint()).unwrap();
    assert_eq!(info.fingerprint, fake.fingerprint());
    assert_eq!(linked.access_token, "fictional-device-token");
    let posts = link_posts(&server);
    assert_eq!(posts.len(), 1);
    let body: serde_json::Value = serde_json::from_slice(&posts[0]).unwrap();
    assert_eq!(body["code"], CODE);
    assert!(body["deviceName"].as_str().is_some());
}

#[test]
fn a_typed_code_with_a_bare_origin_is_sent() {
    let fake = FakeSesame::new(1);
    let server = TestServer::start(fake.handler());
    let parsed = input(&server, "");
    assert!(pair(&server, &parsed, &format!("  {CODE} "), &fake.fingerprint()).is_ok());
    assert_eq!(link_posts(&server).len(), 1);
}

#[test]
fn a_wrong_confirmed_fingerprint_sends_no_code() {
    let fake = FakeSesame::new(1);
    let server = TestServer::start(fake.handler());
    let parsed = input(&server, &format!("code={CODE}"));
    for confirmed in [
        FakeSesame::new(2).fingerprint(),
        String::new(),
        "abc".to_string(),
    ] {
        assert!(pair(&server, &parsed, "", &confirmed).is_err());
    }
    assert!(link_posts(&server).is_empty());
}

#[test]
fn a_server_whose_key_changed_after_confirmation_gets_no_code() {
    let confirmed = FakeSesame::new(1).fingerprint();
    let rotated = FakeSesame::new(2);
    let server = TestServer::start(rotated.handler());
    let parsed = input(&server, &format!("code={CODE}"));
    assert!(pair(&server, &parsed, "", &confirmed).is_err());
    assert!(link_posts(&server).is_empty());
}

#[test]
fn a_link_fingerprint_from_another_server_sends_no_code() {
    let fake = FakeSesame::new(1);
    let server = TestServer::start(fake.handler());
    let foreign = FakeSesame::new(2).fingerprint();
    let parsed = input(&server, &format!("code={CODE}&fp={foreign}"));
    let error = pair(&server, &parsed, "", &fake.fingerprint())
        .err()
        .unwrap();
    assert_eq!(error, ServerFailure::LinkMismatch.message());
    assert!(link_posts(&server).is_empty());
}

#[test]
fn a_missing_conflicting_or_malformed_code_sends_nothing() {
    let fake = FakeSesame::new(1);
    let server = TestServer::start(fake.handler());
    let bare = input(&server, "");
    assert!(pair(&server, &bare, "", &fake.fingerprint()).is_err());
    assert!(pair(&server, &bare, "short", &fake.fingerprint()).is_err());
    let linked = input(&server, &format!("code={CODE}"));
    let other = CODE.replace('a', "b");
    assert!(pair(&server, &linked, &other, &fake.fingerprint()).is_err());
    assert!(pair(&server, &linked, CODE, &fake.fingerprint()).is_ok());
    assert_eq!(link_posts(&server).len(), 1);
}

#[test]
fn a_rejected_or_replayed_code_is_reported_without_a_token() {
    let fake = FakeSesame::new(1);
    let inner = fake.handler();
    let used = std::sync::atomic::AtomicBool::new(false);
    let server = TestServer::start(move |request| {
        if request.method == "POST" && used.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Reply::json(
                400,
                &serde_json::json!({ "error": { "code": "invalid_code" } }),
            );
        }
        inner(request)
    });
    let parsed = input(&server, &format!("code={CODE}"));
    assert!(pair(&server, &parsed, "", &fake.fingerprint()).is_ok());
    let error = pair(&server, &parsed, "", &fake.fingerprint())
        .err()
        .unwrap();
    assert_eq!(
        error,
        "That desktop code is invalid, expired, or has already been used."
    );
}

#[test]
fn an_incomplete_or_oversized_link_response_is_refused() {
    let fake = FakeSesame::new(1);
    let responses = [
        serde_json::json!({ "accessToken": "", "device": { "deviceId": "d", "deviceName": "n" }, "syncAvailable": false }),
        serde_json::json!({ "accessToken": "t", "device": { "deviceId": "", "deviceName": "n" }, "syncAvailable": false }),
        serde_json::json!({ "accessToken": "t", "syncAvailable": false }),
        serde_json::json!("token"),
    ];
    for response in responses {
        let inner = fake.handler();
        let server = TestServer::start(move |request| {
            if request.method == "POST" {
                return Reply::json(201, &response);
            }
            inner(request)
        });
        let parsed = input(&server, &format!("code={CODE}"));
        assert!(pair(&server, &parsed, "", &fake.fingerprint()).is_err());
    }
    let inner = fake.handler();
    let server = TestServer::start(move |request| {
        if request.method == "POST" {
            return Reply::bytes(201, vec![b' '; MAX_SERVICE_RESPONSE_BYTES + 1]);
        }
        inner(request)
    });
    let parsed = input(&server, &format!("code={CODE}"));
    assert!(pair(&server, &parsed, "", &fake.fingerprint()).is_err());
}

#[test]
fn a_redirect_on_the_link_route_does_not_forward_the_code() {
    let fake = FakeSesame::new(1);
    let target = TestServer::start(fake.handler());
    let location = format!("{}/v1/desktop/link", target.base());
    let inner = fake.handler();
    let server = TestServer::start(move |request| {
        if request.method == "POST" {
            return Reply::bytes(307, Vec::new()).with_header("Location", &location);
        }
        inner(request)
    });
    let parsed = input(&server, &format!("code={CODE}"));
    assert!(pair(&server, &parsed, "", &fake.fingerprint()).is_err());
    assert!(target.requests().is_empty());
}

#[test]
fn the_official_host_is_refused_as_a_custom_server() {
    let official = service_api_base_url().ok();
    if let Some(official) = official {
        assert!(parse_custom_input(&format!("{official}/pair#code={CODE}")).is_err());
    }
    assert!(parse_custom_input("https://home.example.test").is_ok());
}

#[test]
fn a_connection_status_carries_the_pinned_server_only_for_custom_records() {
    let custom = ServiceConnectionFile {
        format_version: SERVICE_CONNECTION_FORMAT_VERSION,
        api_base_url: "https://home.example.test".into(),
        protected_token: "x".into(),
        device_id: "d".into(),
        device_name: "n".into(),
        expires_at: None,
        custom_server: Some(crate::vault::types::CustomServerPin {
            instance_id: "i".into(),
            name: "Home".into(),
            capability_key_id: "k".into(),
            capability_public_key: "p".into(),
            fingerprint: "f".repeat(64),
        }),
    };
    let status = status_for(Some(&custom), "connected", true, true, None, false, false);
    assert_eq!(
        status.server_address.as_deref(),
        Some("https://home.example.test")
    );
    assert_eq!(status.server_name.as_deref(), Some("Home"));
    let official = ServiceConnectionFile {
        custom_server: None,
        ..custom
    };
    let status = status_for(Some(&official), "connected", true, true, None, false, false);
    assert_eq!(status.server_address, None);
    assert_eq!(status.server_fingerprint, None);
}

fn link_error(status: u16, code: &str, retry_after: Option<&str>) -> String {
    let fake = FakeSesame::new(1);
    let inner = fake.handler();
    let code = code.to_string();
    let retry_after = retry_after.map(str::to_string);
    let server = TestServer::start(move |request| {
        if request.method == "POST" {
            let reply = Reply::json(
                status,
                &serde_json::json!({ "error": { "code": code, "message": "x" } }),
            );
            return match &retry_after {
                Some(value) => reply.with_header("Retry-After", value),
                None => reply,
            };
        }
        inner(request)
    });
    let parsed = input(&server, &format!("code={CODE}"));
    pair(&server, &parsed, "", &fake.fingerprint())
        .err()
        .unwrap()
}

#[test]
fn a_host_mismatch_names_the_address_problem() {
    let message = link_error(421, "host_mismatch", None);
    assert!(message.contains("public address"), "{message}");
    assert!(!message.contains("expired"), "{message}");
}

#[test]
fn a_rate_limit_asks_the_person_to_wait_for_the_stated_time() {
    let message = link_error(429, "rate_limited", Some("42"));
    assert!(message.contains("42 seconds"), "{message}");
    assert!(!message.contains("expired"), "{message}");
    let one = link_error(429, "rate_limited", Some("1"));
    assert!(one.contains("1 second"), "{one}");
    assert!(!one.contains("1 seconds"), "{one}");
}

#[test]
fn a_rate_limit_without_a_usable_wait_still_says_to_wait() {
    for header in [None, Some("soon"), Some("-5"), Some("0"), Some("")] {
        let message = link_error(429, "rate_limited", header);
        assert!(message.contains("Wait a moment"), "{message}");
        assert!(!message.contains("seconds"), "{message}");
    }
    let long = link_error(429, "rate_limited", Some("99999999"));
    assert!(long.contains("Wait a moment"), "{long}");
}

#[test]
fn switched_off_pairing_is_reported_as_such() {
    let message = link_error(503, "desktop_linking_disabled", None);
    assert!(message.contains("switched off"), "{message}");
    assert!(!message.contains("expired"), "{message}");
}

#[test]
fn the_sesame_service_never_tells_a_person_to_use_a_server_console() {
    let server = TestServer::start(|_| {
        Reply::json(
            503,
            &serde_json::json!({ "error": { "code": "desktop_linking_disabled", "message": "x" } }),
        )
    });
    let client = client_for_base(&server.base()).unwrap();
    let message = crate::test_support::block_on(request_link(&client, &server.base(), CODE, true))
        .err()
        .expect("refused");
    assert!(
        message.contains("not open for this account yet"),
        "{message}"
    );
    assert!(message.contains("Sesame has switched it off"), "{message}");
    assert!(!message.contains("console"), "{message}");
    let custom = link_error(503, "desktop_linking_disabled", None);
    assert!(custom.contains("server console"), "{custom}");
}

#[test]
fn no_server_text_reaches_what_linking_says() {
    const MARKER: &str = "FICTIONAL-SERVER-MARKER-7Q";
    for status in [400, 401, 403, 404, 418, 421, 423, 429, 500, 502, 503, 507] {
        for code in [
            "desktop_linking_disabled",
            "host_mismatch",
            "invalid_desktop_link",
            MARKER,
        ] {
            let reply = move || {
                Reply::json(
                    status,
                    &serde_json::json!({ "error": { "code": code, "message": MARKER } }),
                )
                .with_header("Retry-After", MARKER)
            };
            let official = TestServer::start(move |_| reply());
            let client = client_for_base(&official.base()).unwrap();
            let message =
                crate::test_support::block_on(request_link(&client, &official.base(), CODE, true))
                    .err()
                    .expect("refused");
            assert!(!message.contains(MARKER), "{status} {code}");
            let fake = FakeSesame::new(1);
            let inner = fake.handler();
            let custom = TestServer::start(move |request| {
                if request.method == "POST" {
                    return reply();
                }
                inner(request)
            });
            let parsed = input(&custom, &format!("code={CODE}"));
            let message = pair(&custom, &parsed, "", &fake.fingerprint())
                .err()
                .expect("refused");
            assert!(!message.contains(MARKER), "{status} {code}");
        }
    }
}

#[test]
fn another_server_error_is_not_reported_as_a_bad_code() {
    let message = link_error(503, "unavailable", None);
    assert!(message.contains("Try again later"), "{message}");
    assert!(!message.contains("expired"), "{message}");
    let message = link_error(500, "", None);
    assert!(!message.contains("expired"), "{message}");
}

#[test]
fn a_rejected_code_keeps_the_code_message() {
    for status in [400, 401] {
        let message = link_error(status, "invalid_desktop_link", None);
        assert_eq!(
            message,
            "That desktop code is invalid, expired, or has already been used."
        );
    }
}

#[test]
fn a_host_mismatch_is_recognised_by_its_code_as_well_as_its_status() {
    let message = link_error(400, "host_mismatch", None);
    assert!(message.contains("public address"), "{message}");
}

fn target_for(server: &TestServer, fake: &FakeSesame) -> ServiceTarget {
    let pin = crate::network::server_trust::parse_instance(
        &serde_json::to_vec(&fake.instance()).unwrap(),
        APP_VERSION,
    )
    .unwrap()
    .pin();
    ServiceTarget::Custom {
        address: crate::network::server_address::ServerAddress::parse(&server.base()).unwrap(),
        pin,
    }
}

fn revoke(target: &ServiceTarget) -> bool {
    crate::test_support::block_on(revoke_on_server(
        APP_VERSION,
        target,
        "fictional-device-token",
    ))
}

fn deletes(server: &TestServer) -> Vec<crate::network::test_server::Recorded> {
    server
        .requests()
        .into_iter()
        .filter(|request| request.method == "DELETE")
        .collect()
}

#[test]
fn account_requests_each_require_a_fresh_proof() {
    for (valid_proofs, expected) in [
        (0, "needsAttention"),
        (1, "needsAttention"),
        (1, "serverKeyChanged"),
        (1, "serverClockDiffers"),
        (0, "rateLimited"),
        (1, "rateLimited"),
        (0, "serviceUnavailable"),
        (1, "serviceUnavailable"),
        (2, "suspended"),
    ] {
        let fake = FakeSesame::new(1);
        let captured = std::sync::OnceLock::new();
        if valid_proofs == 0 {
            captured
                .set(Reply::json(200, &fake.capabilities()))
                .unwrap();
        }
        let rotated = FakeSesame::new(2).handler();
        let expired = FakeSesame {
            capability_expires_at: "2001-01-01T00:00:00Z".into(),
            ..FakeSesame::new(1)
        }
        .handler();
        let inner = fake.handler();
        let server = TestServer::start(move |request| match request.path.as_str() {
            "/v1/capabilities" if valid_proofs < 2 => match (captured.get(), expected) {
                (Some(_), "rateLimited") => Reply::bytes(429, vec![]),
                (Some(_), "serviceUnavailable") => Reply::bytes(503, vec![]),
                (Some(_), "serverKeyChanged") => rotated(request),
                (Some(_), "serverClockDiffers") => expired(request),
                _ => captured.get_or_init(|| inner(request)).clone(),
            },
            "/v1/desktop/heartbeat" => Reply::bytes(204, vec![]),
            "/v1/desktop/status" => Reply::bytes(423, vec![]),
            _ => inner(request),
        });
        let ServiceTarget::Custom { pin, .. } = target_for(&server, &fake) else {
            unreachable!()
        };
        let connection = ServiceConnectionFile {
            api_base_url: server.base(),
            custom_server: Some(pin),
            ..stored(None)
        };
        let status = crate::test_support::block_on(connection_status(
            APP_VERSION,
            connection,
            |_| {
                assert!(valid_proofs > 0);
                Ok("fictional-device-token".into())
            },
            || panic!("a failed proof must preserve the connection"),
        ))
        .unwrap();
        assert_eq!(status.state, expected);
        assert!(status.connected && status.online);
        assert_eq!(
            status.server_address.as_deref(),
            Some(server.base().as_str())
        );
        if valid_proofs < 2 {
            assert!(!server
                .paths()
                .iter()
                .any(|path| path == "/v1/desktop/status"));
        }
        let authorized: Vec<_> = server
            .requests()
            .into_iter()
            .filter(|r| r.headers.contains_key("authorization"))
            .map(|r| r.path)
            .collect();
        assert_eq!(
            authorized,
            &["/v1/desktop/heartbeat", "/v1/desktop/status"][..valid_proofs]
        );
    }
}

#[test]
fn replayed_capabilities_get_neither_a_pairing_code_nor_a_revocation_token() {
    let fake = FakeSesame::new(1);
    let captured = fake.capabilities();
    let inner = fake.handler();
    let server = TestServer::start(move |request| match request.path.as_str() {
        "/v1/capabilities" => Reply::json(200, &captured),
        _ => inner(request),
    });
    assert!(pair(&server, &input(&server, ""), CODE, &fake.fingerprint()).is_err());
    assert!(!revoke(&target_for(&server, &fake)));
    assert!(link_posts(&server).is_empty());
    assert!(deletes(&server).is_empty());
}

#[test]
fn a_revocation_reaches_the_pinned_server_with_the_device_token() {
    let fake = FakeSesame::new(1);
    let server = TestServer::start(fake.handler());
    assert!(revoke(&target_for(&server, &fake)));
    let sent = deletes(&server);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].path, "/v1/desktop/connection");
    assert_eq!(
        sent[0].headers.get("authorization").map(String::as_str),
        Some("Sesame fictional-device-token")
    );
}

#[test]
fn a_server_that_rotated_its_key_is_not_sent_the_token_and_the_revocation_is_reported_as_unsent() {
    let pinned = FakeSesame::new(1);
    let rotated = FakeSesame::new(2);
    let server = TestServer::start(rotated.handler());
    assert!(!revoke(&target_for(&server, &pinned)));
    assert!(deletes(&server).is_empty());
}

#[test]
fn an_unreachable_or_failing_server_is_reported_as_unrevoked() {
    let fake = FakeSesame::new(1);
    let down = TestServer::start(fake.handler());
    let target = target_for(&down, &fake);
    drop(down);
    assert!(!revoke(&target));

    let inner = fake.handler();
    let failing = TestServer::start(move |request| {
        if request.method == "DELETE" {
            return Reply::json(500, &serde_json::json!({ "error": { "code": "boom" } }));
        }
        inner(request)
    });
    assert!(!revoke(&target_for(&failing, &fake)));
    assert_eq!(deletes(&failing).len(), 1);
}

#[test]
fn a_token_the_server_no_longer_knows_counts_as_revoked() {
    let fake = FakeSesame::new(1);
    let inner = fake.handler();
    let server = TestServer::start(move |request| {
        if request.method == "DELETE" {
            return Reply::json(
                401,
                &serde_json::json!({ "error": { "code": "not_authenticated" } }),
            );
        }
        inner(request)
    });
    assert!(revoke(&target_for(&server, &fake)));
}

#[test]
fn a_revocation_does_not_follow_a_redirect() {
    let fake = FakeSesame::new(1);
    let elsewhere = TestServer::start(fake.handler());
    let location = format!("{}/v1/desktop/connection", elsewhere.base());
    let inner = fake.handler();
    let server = TestServer::start(move |request| {
        if request.method == "DELETE" {
            return Reply::bytes(307, Vec::new()).with_header("Location", &location);
        }
        inner(request)
    });
    assert!(!revoke(&target_for(&server, &fake)));
    assert!(elsewhere.requests().is_empty());
}

fn stored(expires_at: Option<u64>) -> ServiceConnectionFile {
    ServiceConnectionFile {
        format_version: SERVICE_CONNECTION_FORMAT_VERSION,
        api_base_url: "https://api.example.test".into(),
        protected_token: "x".into(),
        device_id: "d".into(),
        device_name: "n".into(),
        expires_at,
        custom_server: None,
    }
}

#[test]
fn a_link_whose_stored_expiry_has_passed_is_reported_as_expired() {
    assert_eq!(ended_state(&stored(Some(1_000)), 1_000), "expired");
    assert_eq!(ended_state(&stored(Some(1_000)), 2_000), "expired");
    assert_eq!(ended_state(&stored(Some(1_000)), 999), "revoked");
    assert_eq!(ended_state(&stored(None), 5_000_000_000), "revoked");
    assert_eq!(ended_state(&stored(Some(u64::MAX)), 1_000), "revoked");
}

#[test]
fn the_link_expiry_is_read_from_the_response_and_bad_values_are_ignored() {
    assert_eq!(
        expiry_seconds(Some("2026-10-10T12:00:00Z")),
        Some(1_791_633_600)
    );
    assert_eq!(expiry_seconds(Some("tomorrow")), None);
    assert_eq!(expiry_seconds(Some("1969-12-31T00:00:00Z")), None);
    assert_eq!(expiry_seconds(None), None);
}

#[test]
fn the_expiry_the_server_returns_is_kept_in_the_stored_record() {
    let fake = FakeSesame::new(1);
    let server = TestServer::start(fake.handler());
    let parsed = input(&server, &format!("code={CODE}"));
    let (_, linked) = pair(&server, &parsed, "", &fake.fingerprint()).unwrap();
    assert_eq!(
        expiry_seconds(linked.expires_at.as_deref()),
        Some(4_070_908_800)
    );
}

#[test]
fn a_record_without_an_expiry_still_reads_and_never_expires() {
    let legacy = br#"{"formatVersion":1,"apiBaseUrl":"https://api.example.test","protectedToken":"x","deviceId":"d","deviceName":"n"}"#;
    let parsed: ServiceConnectionFile = serde_json::from_slice(legacy).unwrap();
    assert_eq!(parsed.expires_at, None);
    assert_eq!(ended_state(&parsed, i64::MAX), "revoked");
}

#[test]
fn a_failing_key_store_stops_pairing_before_any_request_reaches_the_server() {
    let fake = FakeSesame::new(1);
    let server = TestServer::start(fake.handler());
    let parsed = input(&server, &format!("code={CODE}&fp={}", fake.fingerprint()));
    let client = client_for_base(&server.base()).unwrap();
    let error = crate::test_support::block_on(pair_with_server(
        APP_VERSION,
        &client,
        &parsed,
        "",
        &fake.fingerprint(),
        || Err("The system key store is not available.".to_string()),
    ))
    .err()
    .unwrap();
    assert_eq!(error, "The system key store is not available.");
    assert!(server.requests().is_empty());
}
