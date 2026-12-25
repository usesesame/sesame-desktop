use crate::diagnostics::ReportLinkage;
use crate::vault::{ServiceConnectionFile, VaultResult};
use std::collections::BTreeSet;

use super::*;
use crate::adapters::network::test_server::{closed_port_base, Recorded, Reply, TestServer};
use crate::diagnostics::report_tests::{assert_no_canary, planted_log, CANARIES};
use crate::vault::types::CustomServerPin;
use crate::vault::SERVICE_CONNECTION_FORMAT_VERSION;

const NOW: i64 = 1_795_300_000;

fn destination_with(
    official: Option<&str>,
    held: ReportLinkage,
    connection: Option<&ServiceConnectionFile>,
    read_token: impl FnOnce(&ServiceConnectionFile) -> VaultResult<String>,
) -> Result<Destination, SupportSendFailure> {
    destination_for(
        official,
        held,
        linkage_of(connection),
        connection,
        read_token,
    )
}
const TOKEN: &str = "fictional-desktop-token-4f9c2a7b";

fn connection(base: &str, custom: bool) -> ServiceConnectionFile {
    ServiceConnectionFile {
        format_version: SERVICE_CONNECTION_FORMAT_VERSION,
        api_base_url: base.to_string(),
        protected_token: "cHJvdGVjdGVk".to_string(),
        device_id: "device-fictional".to_string(),
        device_name: "Fictional desktop".to_string(),
        expires_at: None,
        custom_server: custom.then(|| CustomServerPin {
            instance_id: "instance-fictional".to_string(),
            name: "Fictional home server".to_string(),
            capability_key_id: "key-1".to_string(),
            capability_public_key: "AAAA".to_string(),
            fingerprint: "fictional-fingerprint".to_string(),
        }),
    }
}

fn accepted() -> Reply {
    Reply::json(
        201,
        &serde_json::json!({
            "reportCode": "SD-7K2MQ-X9P4T",
            "expiresAt": "2026-12-21T09:46:40Z",
        }),
    )
}

fn send(destination: &Destination, body: &str) -> Result<SentReport, SupportSendFailure> {
    tauri::async_runtime::block_on(post_report(destination, body.as_bytes(), NOW))
}

fn official(server: &TestServer, linkage: ReportLinkage) -> Destination {
    let base = server.base();
    let stored = match linkage {
        ReportLinkage::Account => Some(connection(&base, false)),
        ReportLinkage::OwnServer => Some(connection("https://home.example.test", true)),
        ReportLinkage::Anonymous | ReportLinkage::Unknown => None,
    };
    destination_with(Some(&base), linkage, stored.as_ref(), |_| {
        Ok(TOKEN.to_string())
    })
    .unwrap()
}

fn header_names(request: &Recorded) -> BTreeSet<String> {
    request.headers.keys().cloned().collect()
}

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|name| (*name).to_string()).collect()
}

#[test]
fn the_report_goes_byte_for_byte_with_only_the_intended_headers() {
    let server = TestServer::start(|_| accepted());
    let report = crate::diagnostics::report_tests::build(&planted_log());
    let sent = send(&official(&server, ReportLinkage::Anonymous), &report).unwrap();
    assert_eq!(sent.report_code, "SD-7K2MQ-X9P4T");
    assert_eq!(sent.kept_days, Some(30));
    assert_eq!(sent.support_url, None);
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.method, "POST");
    assert_eq!(request.path, DIAGNOSTICS_PATH);
    assert_eq!(request.body, report.as_bytes());
    assert_no_canary(
        std::str::from_utf8(&request.body).unwrap(),
        "the request body",
    );
    assert_eq!(
        header_names(request),
        names(&["accept", "content-length", "content-type", "host"])
    );
    assert_eq!(request.headers["content-type"], "application/json");
    assert_eq!(request.headers["accept"], "*/*");
    assert!(!request.headers.contains_key("origin"));
    for value in request.headers.values() {
        for canary in CANARIES {
            assert!(!value.contains(canary), "a header holds {canary}");
        }
    }
}

#[test]
fn a_linked_account_sends_its_token_and_nothing_else_extra() {
    let server = TestServer::start(|_| accepted());
    let destination = official(&server, ReportLinkage::Account);
    assert!(destination.carries_token());
    send(&destination, "{}\n").unwrap();
    let request = &server.requests()[0];
    assert_eq!(
        header_names(request),
        names(&[
            "accept",
            "authorization",
            "content-length",
            "content-type",
            "host"
        ])
    );
    assert_eq!(request.headers["authorization"], format!("Sesame {TOKEN}"));
    assert_eq!(request.body, b"{}\n");
}

#[test]
fn a_desktop_linked_to_its_own_server_never_reads_or_sends_that_token() {
    let own = TestServer::start(|_| accepted());
    let sesame = TestServer::start(|_| accepted());
    let stored = connection(&own.base(), true);
    let destination = destination_with(
        Some(&sesame.base()),
        ReportLinkage::OwnServer,
        Some(&stored),
        |_| panic!("the own server token was read"),
    )
    .unwrap();
    assert!(!destination.carries_token());
    assert_eq!(destination.base_url(), sesame.base());
    let mut log = planted_log();
    for planted in [
        own.base(),
        "Fictional home server".to_string(),
        "Linux desktop".to_string(),
    ] {
        log.push_str(&format!("{planted}\n"));
        log.push_str(&format!(
            "{{\"timestamp\":1795299990,\"version\":\"0.6.0\",\"platform\":\"linux\",\"session\":\"k3J9fictional\",\"operation\":\"app\",\"code\":\"started\",\"level\":\"info\",\"server\":\"{planted}\"}}\n"
        ));
    }
    let report = crate::diagnostics::report_tests::build(&log);
    send(&destination, &report).unwrap();
    assert!(own.requests().is_empty());
    let request = &sesame.requests()[0];
    assert!(!request.headers.contains_key("authorization"));
    assert_eq!(request.body, report.as_bytes());
    let body = String::from_utf8(request.body.clone()).unwrap();
    assert!(body.contains("\"events\": ["));
    assert!(!body.contains(&own.base()));
    assert!(!body.contains("127.0.0.1"));
    assert!(!body.contains("Fictional home server"));
    assert!(!body.contains("Linux desktop"));
    assert_no_canary(&body, "the sent body");
}

#[test]
fn an_unlinked_desktop_sends_no_token_and_never_reads_one() {
    let destination = destination_with(
        Some("https://api.example.test"),
        ReportLinkage::Anonymous,
        None,
        |_| panic!("a token was read for an unlinked desktop"),
    )
    .unwrap();
    assert!(!destination.carries_token());
    assert_eq!(destination.base_url(), "https://api.example.test");
}

#[test]
fn the_destination_is_always_the_compiled_official_base() {
    let stored = connection("https://api.example.test", false);
    let destination = destination_with(
        Some("https://api.example.test"),
        ReportLinkage::Account,
        Some(&stored),
        |_| Ok(TOKEN.to_string()),
    )
    .unwrap();
    assert_eq!(destination.base_url(), "https://api.example.test");

    let moved = connection("https://elsewhere.example.test", false);
    assert!(matches!(
        destination_with(
            Some("https://api.example.test"),
            ReportLinkage::Account,
            Some(&moved),
            |_| Ok(TOKEN.to_string()),
        ),
        Err(SupportSendFailure::ConnectionChanged)
    ));
    assert!(matches!(
        destination_with(None, ReportLinkage::Anonymous, None, |_| Ok(String::new())),
        Err(SupportSendFailure::NotConfigured)
    ));
}

#[test]
fn a_change_of_link_after_the_report_was_shown_sends_nothing() {
    let stored = connection("https://api.example.test", false);
    let custom = connection("https://home.example.test", true);
    for (held, current) in [
        (ReportLinkage::Anonymous, Some(&stored)),
        (ReportLinkage::Account, None),
        (ReportLinkage::OwnServer, Some(&stored)),
        (ReportLinkage::Account, Some(&custom)),
    ] {
        assert!(matches!(
            destination_with(Some("https://api.example.test"), held, current, |_| Ok(
                TOKEN.to_string()
            )),
            Err(SupportSendFailure::ConnectionChanged)
        ));
    }
    assert!(matches!(
        destination_with(
            Some("https://api.example.test"),
            ReportLinkage::Account,
            Some(&stored),
            |_| Err("fictional failure".to_string()),
        ),
        Err(SupportSendFailure::ConnectionUnreadable)
    ));
}

#[test]
fn a_redirect_is_not_followed_with_the_token_or_the_report() {
    let elsewhere = TestServer::start(|_| accepted());
    let location = format!("{}{DIAGNOSTICS_PATH}", elsewhere.base());
    for status in [301, 302, 307, 308] {
        let target = location.clone();
        let server = TestServer::start(move |_| {
            Reply::bytes(status, Vec::new()).with_header("Location", &target)
        });
        let outcome = send(&official(&server, ReportLinkage::Account), "{}\n");
        assert_eq!(outcome, Err(SupportSendFailure::Unrecognized), "{status}");
        assert_eq!(server.requests().len(), 1);
    }
    assert!(elsewhere.requests().is_empty());
}

#[test]
fn each_refusal_gets_its_own_honest_words() {
    for (reply, expected) in [
        (
            Reply::json(400, &serde_json::json!({})),
            SupportSendFailure::Refused,
        ),
        (Reply::bytes(413, Vec::new()), SupportSendFailure::Refused),
        (Reply::bytes(415, Vec::new()), SupportSendFailure::Refused),
        (Reply::bytes(423, Vec::new()), SupportSendFailure::Suspended),
        (
            Reply::bytes(429, Vec::new()).with_header("Retry-After", "1200"),
            SupportSendFailure::RateLimited {
                retry_after_secs: Some(1200),
            },
        ),
        (
            Reply::bytes(429, Vec::new()).with_header("Retry-After", "soon"),
            SupportSendFailure::RateLimited {
                retry_after_secs: None,
            },
        ),
        (
            Reply::bytes(500, Vec::new()),
            SupportSendFailure::ServerProblem,
        ),
        (
            Reply::bytes(503, Vec::new()),
            SupportSendFailure::ServerProblem,
        ),
        (
            Reply::bytes(401, Vec::new()),
            SupportSendFailure::Unrecognized,
        ),
        (
            Reply::bytes(200, Vec::new()),
            SupportSendFailure::Unrecognized,
        ),
        (Reply::disconnect(), SupportSendFailure::NoAnswer),
    ] {
        let response = reply.clone();
        let server = TestServer::start(move |_| response.clone());
        assert_eq!(
            send(&official(&server, ReportLinkage::Anonymous), "{}\n"),
            Err(expected),
            "{}",
            reply.status
        );
    }
    let destination = destination_with(
        Some(&closed_port_base()),
        ReportLinkage::Anonymous,
        None,
        |_| Ok(String::new()),
    )
    .unwrap();
    assert_eq!(
        send(&destination, "{}\n"),
        Err(SupportSendFailure::Unreachable)
    );
}

#[test]
fn a_stored_report_whose_receipt_cannot_be_read_says_it_was_stored() {
    for body in [
        serde_json::json!({ "reportCode": "SD-7K2MQ", "expiresAt": "2026-12-21T09:46:40Z" }),
        serde_json::json!({ "reportCode": "sd-7k2mq-x9p4t", "expiresAt": "2026-12-21T09:46:40Z" }),
        serde_json::json!({ "reportCode": "SD-7K2MQ-X9P4T<", "expiresAt": "2026-12-21T09:46:40Z" }),
        serde_json::json!({ "reportCode": "SD-7K2MQ-X9P4T", "expiresAt": "next month" }),
        serde_json::json!({ "reportCode": "SD-7K2MQ-X9P4T" }),
    ] {
        let server = TestServer::start(move |_| Reply::json(201, &body));
        assert_eq!(
            send(&official(&server, ReportLinkage::Anonymous), "{}\n"),
            Err(SupportSendFailure::StoredWithoutReceipt)
        );
    }
    let oversized = TestServer::start(|_| Reply::bytes(201, vec![b' '; 8 * 1024]));
    assert_eq!(
        send(&official(&oversized, ReportLinkage::Anonymous), "{}\n"),
        Err(SupportSendFailure::StoredWithoutReceipt)
    );
    let text = SupportSendFailure::StoredWithoutReceipt.to_string();
    assert!(text.contains("stored this report"), "{text}");
    assert!(text.contains("could not read"), "{text}");
    assert!(text.contains("second copy"), "{text}");
}

#[test]
fn the_failure_words_are_plain_and_name_the_real_wait() {
    assert_eq!(
        SupportSendFailure::RateLimited {
            retry_after_secs: Some(1200)
        }
        .to_string(),
        "Sesame support has had too many reports from this connection or this account. Wait 20 minutes, then try again."
    );
    assert!(SupportSendFailure::RateLimited {
        retry_after_secs: Some(45)
    }
    .to_string()
    .contains("Wait 45 seconds"));
    assert!(SupportSendFailure::RateLimited {
        retry_after_secs: Some(7200)
    }
    .to_string()
    .contains("Wait 2 hours"));
    for failure in [
        SupportSendFailure::NotConfigured,
        SupportSendFailure::ConnectionChanged,
        SupportSendFailure::ConnectionUnreadable,
        SupportSendFailure::Refused,
        SupportSendFailure::Suspended,
        SupportSendFailure::RateLimited {
            retry_after_secs: None,
        },
        SupportSendFailure::ServerProblem,
        SupportSendFailure::Unreachable,
        SupportSendFailure::NoAnswer,
        SupportSendFailure::RefusedUntiedLimit { events: 640 },
        SupportSendFailure::CertificateUntrusted,
        SupportSendFailure::Unrecognized,
        SupportSendFailure::StoredWithoutReceipt,
    ] {
        let text = failure.to_string();
        assert!(text.ends_with('.'), "{text}");
        for forbidden in ['\u{2014}', '\u{2013}', '(', ')'] {
            assert!(!text.contains(forbidden), "{text}");
        }
    }
    assert!(SupportSendFailure::CertificateUntrusted
        .to_string()
        .contains("certificate"));
}

#[test]
fn what_was_shown_is_what_was_sent() {
    let held = crate::diagnostics::DiagnosticReportState::default();
    let text = crate::diagnostics::report_tests::build(&planted_log());
    let id = held
        .hold(text.clone(), ReportLinkage::Anonymous, 0, String::new())
        .unwrap();
    let shown = held.held_for(&id).unwrap().text;
    let server = TestServer::start(|_| accepted());
    let destination =
        destination_with(Some(&server.base()), ReportLinkage::Anonymous, None, |_| {
            Ok(String::new())
        })
        .unwrap();
    send(&destination, &held.held_for(&id).unwrap().text).unwrap();
    assert_eq!(server.requests()[0].body, shown.as_bytes());
    assert_eq!(shown, text);
    assert_no_canary(&shown, "the preview");
}

#[test]
fn the_server_says_whether_it_tied_the_report_and_anything_else_is_ignored() {
    for (tied, expected) in [
        (serde_json::json!("account"), Some("account")),
        (serde_json::json!("none"), Some("none")),
        (serde_json::json!("Account"), None),
        (serde_json::json!("someone@example.test"), None),
        (serde_json::json!(true), None),
        (serde_json::Value::Null, None),
    ] {
        let body = serde_json::json!({
            "reportCode": "SD-7K2MQ-X9P4T",
            "expiresAt": "2026-12-21T09:46:40Z",
            "tied": tied,
        });
        let server = TestServer::start(move |_| Reply::json(201, &body));
        let sent = send(&official(&server, ReportLinkage::Account), "{}\n").unwrap();
        assert_eq!(sent.tied.as_deref(), expected);
    }
    let server = TestServer::start(|_| accepted());
    let sent = send(&official(&server, ReportLinkage::Account), "{}\n").unwrap();
    assert_eq!(sent.tied, None);
}

#[test]
fn a_connection_that_fails_after_the_request_went_out_is_never_called_unreachable() {
    let server = TestServer::start(|_| Reply::disconnect());
    assert_eq!(
        send(&official(&server, ReportLinkage::Anonymous), "{}\n"),
        Err(SupportSendFailure::NoAnswer)
    );
    assert_eq!(server.requests().len(), 1);
    let text = SupportSendFailure::NoAnswer.to_string();
    assert!(text.contains("may have been stored"));
    assert!(text.contains("second copy"));
    assert!(!text.contains("could not reach"));
}

#[test]
fn an_expiry_in_the_past_or_too_far_ahead_is_left_out() {
    for (expires, kept) in [
        ("2026-12-21T09:46:40Z", Some(30)),
        ("2026-11-28T21:46:40Z", Some(7)),
        ("2026-11-21T08:00:00Z", None),
        ("2026-01-01T00:00:00Z", None),
        ("2027-06-01T00:00:00Z", None),
        ("2126-01-01T00:00:00Z", None),
    ] {
        let body = serde_json::json!({ "reportCode": "SD-7K2MQ-X9P4T", "expiresAt": expires });
        let server = TestServer::start(move |_| Reply::json(201, &body));
        let sent = send(&official(&server, ReportLinkage::Anonymous), "{}\n").unwrap();
        assert_eq!(sent.kept_days, kept, "{expires}");
        assert_eq!(sent.expires_at.is_some(), kept.is_some(), "{expires}");
    }
}

#[test]
fn a_refusal_names_the_untied_limit_only_for_an_account_report_over_it() {
    use sesame_app::diagnostics::MAX_UNTIED_REPORT_EVENTS;
    let over = MAX_UNTIED_REPORT_EVENTS + 140;
    assert_eq!(
        explain_refusal(SupportSendFailure::Refused, ReportLinkage::Account, over),
        SupportSendFailure::RefusedUntiedLimit { events: over }
    );
    for (linkage, events) in [
        (ReportLinkage::Account, MAX_UNTIED_REPORT_EVENTS),
        (ReportLinkage::Anonymous, over),
        (ReportLinkage::OwnServer, over),
        (ReportLinkage::Unknown, over),
    ] {
        assert_eq!(
            explain_refusal(SupportSendFailure::Refused, linkage, events),
            SupportSendFailure::Refused
        );
    }
    assert_eq!(
        explain_refusal(
            SupportSendFailure::ServerProblem,
            ReportLinkage::Account,
            over
        ),
        SupportSendFailure::ServerProblem
    );
    assert!(SupportSendFailure::RefusedUntiedLimit { events: 640 }
        .to_string()
        .contains("It has 640 events, and support takes at most 500"));
}

#[test]
fn an_unknown_link_sends_with_no_token_and_must_still_be_unknown() {
    let destination = destination_for(
        Some("https://api.example.test"),
        ReportLinkage::Unknown,
        ReportLinkage::Unknown,
        None,
        |_| panic!("a token was read for an unknown link"),
    )
    .unwrap();
    assert!(!destination.carries_token());
    assert!(matches!(
        destination_for(
            Some("https://api.example.test"),
            ReportLinkage::Unknown,
            ReportLinkage::Anonymous,
            None,
            |_| Ok(String::new()),
        ),
        Err(SupportSendFailure::ConnectionChanged)
    ));
}

#[test]
fn a_missing_link_file_is_unlinked_and_a_damaged_one_is_unknown() {
    let root = std::env::temp_dir().join(format!(
        "sesame-read-link-{}",
        crate::vault::util::random_id()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("service-connection.json");
    assert_eq!(
        read_link(&path, Some("https://api.example.test")).0,
        ReportLinkage::Anonymous
    );
    std::fs::write(&path, b"{").unwrap();
    assert_eq!(
        read_link(&path, Some("https://api.example.test")).0,
        ReportLinkage::Unknown
    );
    std::fs::write(
        &path,
        serde_json::to_vec(&connection("https://api.example.test", false)).unwrap(),
    )
    .unwrap();
    assert_eq!(
        read_link(&path, Some("https://api.example.test")).0,
        ReportLinkage::Account
    );
    assert_eq!(
        read_link(&path, Some("https://other.example.test")).0,
        ReportLinkage::Unknown
    );
    std::fs::remove_dir_all(&root).unwrap();
}

fn send_within(
    destination: &Destination,
    connect: std::time::Duration,
    total: std::time::Duration,
) -> Result<SentReport, SupportSendFailure> {
    tauri::async_runtime::block_on(post_report_within(
        destination,
        b"{}\n",
        NOW,
        connect,
        total,
    ))
}

fn anonymous_to(base: &str) -> Destination {
    destination_with(Some(base), ReportLinkage::Anonymous, None, |_| {
        Ok(String::new())
    })
    .unwrap()
}

#[test]
fn a_server_that_accepts_but_never_finishes_the_secure_handshake_is_unreachable() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("https://{}", listener.local_addr().unwrap());
    let holder = std::thread::spawn(move || {
        let held: Vec<_> = listener.incoming().take(1).filter_map(Result::ok).collect();
        std::thread::sleep(std::time::Duration::from_secs(3));
        drop(held);
    });
    let started = std::time::Instant::now();
    let outcome = send_within(
        &anonymous_to(&base),
        std::time::Duration::from_millis(300),
        std::time::Duration::from_secs(2),
    );
    assert_eq!(outcome, Err(SupportSendFailure::Unreachable));
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    holder.join().unwrap();
}

#[test]
fn a_server_that_never_accepts_the_connection_is_unreachable() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("https://{}", listener.local_addr().unwrap());
    let outcome = send_within(
        &anonymous_to(&base),
        std::time::Duration::from_millis(300),
        std::time::Duration::from_secs(2),
    );
    assert_eq!(outcome, Err(SupportSendFailure::Unreachable));
    drop(listener);
}

#[test]
fn a_server_that_read_the_report_but_never_answered_may_have_stored_it() {
    let server = TestServer::start(|_| {
        std::thread::sleep(std::time::Duration::from_secs(3));
        accepted()
    });
    let outcome = send_within(
        &anonymous_to(&server.base()),
        std::time::Duration::from_millis(300),
        std::time::Duration::from_secs(1),
    );
    assert_eq!(outcome, Err(SupportSendFailure::NoAnswer));
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn the_report_client_gives_up_on_a_slow_connection_well_before_the_whole_send() {
    assert!(REPORT_CONNECT_TIMEOUT < REPORT_TOTAL_TIMEOUT);
    assert!(REPORT_CONNECT_TIMEOUT <= std::time::Duration::from_secs(6));
}
