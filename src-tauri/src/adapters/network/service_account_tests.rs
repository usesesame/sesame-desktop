use super::*;
use crate::adapters::network::test_server::{FakeSesame, Reply, TestServer};
use crate::app_identity::APP_VERSION;
use serde_json::json;

fn summary(value: serde_json::Value) -> ServiceAccount {
    summarize_account(&serde_json::to_vec(&value).unwrap())
}

fn official(server: &TestServer) -> ServiceTarget {
    ServiceTarget::Official {
        base_url: server.base(),
    }
}

fn fetch(target: &ServiceTarget) -> Option<ServiceAccount> {
    tauri::async_runtime::block_on(fetch_account(target, "fictional-device-token"))
}

#[test]
fn each_known_state_keeps_only_its_own_fields() {
    let active = summary(
        json!({"email": "alex@example.test", "sync": {"state": "active", "interval": "yearly", "renewsAt": "2027-12-03T10:00:00Z", "graceEndsAt": "2026-12-06T10:00:00Z"}}),
    );
    assert_eq!(active.email.as_deref(), Some("alex@example.test"));
    assert_eq!(active.plan.state, "active");
    assert_eq!(active.plan.interval.as_deref(), Some("yearly"));
    assert_eq!(active.plan.renews_at, Some(1_827_828_000));
    assert_eq!(active.plan.grace_ends_at, None);

    let ending = summary(
        json!({"email": "alex@example.test", "sync": {"state": "active", "interval": "monthly", "endsAt": "2027-12-03T10:00:00Z"}}),
    );
    assert_eq!(ending.plan.ends_at, Some(1_827_828_000));
    assert_eq!(ending.plan.renews_at, None);

    let due = summary(
        json!({"email": "alex@example.test", "sync": {"state": "payment_due", "interval": "monthly", "renewsAt": "2027-12-03T10:00:00Z", "graceEndsAt": "2026-12-06T10:00:00Z"}}),
    );
    assert_eq!(due.plan.state, "payment_due");
    assert_eq!(due.plan.grace_ends_at, Some(1_796_551_200));
    assert_eq!(due.plan.renews_at, None);

    let granted = summary(
        json!({"sync": {"state": "included", "endsAt": "2027-12-03T10:00:00Z", "renewsAt": "2027-12-03T10:00:00Z", "graceEndsAt": "2026-12-06T10:00:00Z"}}),
    );
    assert_eq!(
        granted.plan,
        SyncPlanSummary {
            ends_at: Some(1_827_828_000),
            ..plan("included")
        }
    );

    for state in ["email_unverified", "ended", "none"] {
        let plain = summary(
            json!({"email": "alex@example.test", "sync": {"state": state, "interval": "monthly", "renewsAt": "2027-12-03T10:00:00Z", "graceEndsAt": "2026-12-06T10:00:00Z"}}),
        );
        assert_eq!(plain.plan, plan(state), "{state}");
    }
}

#[test]
fn an_answer_the_desktop_cannot_read_is_unavailable_and_never_no_plan() {
    for body in [
        b"".to_vec(),
        b"not json".to_vec(),
        b"[]".to_vec(),
        br#"{"email":"alex@example.test"}"#.to_vec(),
        br#"{"email":"alex@example.test","sync":{"state":"trialing"}}"#.to_vec(),
        br#"{"email":"alex@example.test","sync":{"state":7}}"#.to_vec(),
        br#"{"email":42,"sync":{"state":"none"}}"#.to_vec(),
        br#"{"email":"alex@example.test","sync":{"state":"None"}}"#.to_vec(),
    ] {
        assert_eq!(
            summarize_account(&body),
            unavailable(),
            "{}",
            String::from_utf8_lossy(&body)
        );
    }
}

#[test]
fn an_email_is_shown_only_when_it_is_short_printable_ascii_with_one_at_sign() {
    let shown = |email: &str| summary(json!({"email": email, "sync": {"state": "none"}})).email;
    assert_eq!(
        shown("alex@example.test").as_deref(),
        Some("alex@example.test")
    );
    for refused in [
        "alex.example.test",
        "@example.test",
        "alex@",
        "alex@@example.test",
        "alex@exa@mple.test",
        "alex @example.test",
        "alex@example.test\n",
        "alex\u{202E}@example.test",
        "álex@example.test",
    ] {
        assert_eq!(shown(refused), None, "{refused:?}");
    }
    let long = format!("{}@example.test", "a".repeat(250));
    assert_eq!(shown(&long), None);
}

#[test]
fn a_date_that_does_not_parse_or_an_unknown_interval_is_left_out() {
    let odd = summary(
        json!({"sync": {"state": "active", "interval": "weekly", "renewsAt": "next tuesday"}}),
    );
    assert_eq!(odd.plan.state, "active");
    assert_eq!(odd.plan.interval, None);
    assert_eq!(odd.plan.renews_at, None);
    let early = summary(json!({"sync": {"state": "active", "renewsAt": "1969-12-31T00:00:00Z"}}));
    assert_eq!(early.plan.renews_at, None);
    let epoch = summary(json!({"sync": {"state": "active", "renewsAt": "1970-01-01T00:00:00Z"}}));
    assert_eq!(epoch.plan.renews_at, None);
}

#[test]
fn the_token_goes_only_to_the_linked_official_address() {
    let server = TestServer::start(|_| {
        Reply::json(
            200,
            &json!({"email": "alex@example.test", "sync": {"state": "included"}}),
        )
    });
    let account = fetch(&official(&server)).expect("an official link asks");
    assert_eq!(account.plan.state, "included");
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/v1/desktop/account");
    assert_eq!(
        requests[0].headers.get("authorization").map(String::as_str),
        Some("Sesame fictional-device-token")
    );
}

#[test]
fn a_link_to_your_own_server_never_asks() {
    let fake = FakeSesame::new(1);
    let server = TestServer::start(fake.handler());
    let pin = crate::adapters::network::server_trust::parse_instance(
        &serde_json::to_vec(&fake.instance()).unwrap(),
        APP_VERSION,
    )
    .unwrap()
    .pin();
    let target = ServiceTarget::Custom {
        address: crate::adapters::network::server_address::ServerAddress::parse(&server.base())
            .unwrap(),
        pin,
    };
    assert_eq!(fetch(&target), None);
    assert!(server
        .requests()
        .iter()
        .all(|request| request.path != "/v1/desktop/account"));
}

#[test]
fn every_refusal_or_broken_answer_is_unavailable() {
    for reply in [
        Reply::json(401, &json!({"error": {"code": "not_authenticated"}})),
        Reply::json(404, &json!({"error": {"code": "not_found"}})),
        Reply::json(423, &json!({"error": {"code": "account_suspended"}})),
        Reply::json(429, &json!({"error": {"code": "rate_limited"}})),
        Reply::json(
            503,
            &json!({"error": {"code": "desktop_account_unavailable"}}),
        ),
        Reply::json(
            201,
            &json!({"email": "alex@example.test", "sync": {"state": "included"}}),
        ),
        Reply::bytes(200, vec![b' '; MAX_ACCOUNT_RESPONSE_BYTES + 1]),
        Reply::truncated(
            200,
            br#"{"email":"alex@example.test","sync":{"state":"included"}}"#.to_vec(),
        ),
        Reply::disconnect(),
    ] {
        let status = reply.status;
        let server = TestServer::start(move |_| reply.clone());
        assert_eq!(fetch(&official(&server)), Some(unavailable()), "{status}");
    }
}

#[test]
fn a_redirect_does_not_carry_the_token() {
    let elsewhere = TestServer::start(|_| {
        Reply::json(
            200,
            &json!({"email": "alex@example.test", "sync": {"state": "included"}}),
        )
    });
    let target = format!("{}/v1/desktop/account", elsewhere.base());
    let server =
        TestServer::start(move |_| Reply::bytes(307, Vec::new()).with_header("Location", &target));
    assert_eq!(fetch(&official(&server)), Some(unavailable()));
    assert!(elsewhere.requests().is_empty());
}

#[test]
fn absent_fields_are_left_out_of_what_the_window_receives() {
    let sent = serde_json::to_value(summary(json!({"sync": {"state": "none"}}))).unwrap();
    assert_eq!(sent, json!({"billing": false, "plan": {"state": "none"}}));
}

#[test]
fn billing_is_on_only_when_the_server_says_so() {
    let on = summary(json!({"billing": true, "sync": {"state": "none"}}));
    assert!(on.billing);
    assert_eq!(
        serde_json::to_value(on).unwrap(),
        json!({"billing": true, "plan": {"state": "none"}})
    );
    for off in [
        json!(false),
        json!(null),
        json!("true"),
        json!(1),
        json!([true]),
        json!({"on": true}),
    ] {
        let account = summary(json!({"billing": off, "sync": {"state": "none"}}));
        assert!(!account.billing, "{off}");
        assert_eq!(account.plan, plan("none"), "{off}");
    }
    assert!(!summary(json!({"sync": {"state": "none"}})).billing);
    assert!(!summary(json!({"billing": true, "sync": {"state": "trialing"}})).billing);
}

#[test]
fn a_username_account_shows_its_username() {
    let named = summary(json!({"username": "ada.l-2_b", "email": "", "sync": {"state": "none"}}));
    assert_eq!(named.username.as_deref(), Some("ada.l-2_b"));
    assert_eq!(named.email, None);

    let both =
        summary(json!({"username": "ada", "email": "ada@example.test", "sync": {"state": "none"}}));
    assert_eq!(both.username.as_deref(), Some("ada"));
    assert_eq!(both.email.as_deref(), Some("ada@example.test"));

    let longest = "a".repeat(64);
    let edge = summary(json!({"username": longest, "sync": {"state": "none"}}));
    assert_eq!(edge.username.as_deref(), Some(longest.as_str()));

    let shortest = summary(json!({"username": "ab", "sync": {"state": "none"}}));
    assert_eq!(shortest.username.as_deref(), Some("ab"));
}

#[test]
fn a_username_that_breaks_the_name_rules_is_dropped_and_the_email_stays() {
    for broken in [
        String::new(),
        "a".to_string(),
        "a".repeat(65),
        "Ada".to_string(),
        ".ada".to_string(),
        "ada.".to_string(),
        "-ada".to_string(),
        "ada_".to_string(),
        "a..b".to_string(),
        "ad a".to_string(),
        "ad@a".to_string(),
        "a+b".to_string(),
        "aDa".to_string(),
        "ad\u{202e}a".to_string(),
        "ad\na".to_string(),
        "ádа".to_string(),
    ] {
        let account = summary(
            json!({"username": broken, "email": "alex@example.test", "sync": {"state": "none"}}),
        );
        assert_eq!(account.username, None, "{broken:?}");
        assert_eq!(
            account.email.as_deref(),
            Some("alex@example.test"),
            "{broken:?}"
        );
        assert_eq!(account.plan, plan("none"), "{broken:?}");
    }
    let wrong_type =
        summary(json!({"username": 42, "email": "alex@example.test", "sync": {"state": "none"}}));
    assert_eq!(wrong_type, unavailable());
}
