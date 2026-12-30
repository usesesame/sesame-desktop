use std::fs;
use std::path::PathBuf;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use ed25519_dalek::SigningKey;

use super::*;
use crate::diagnostics::{DiagnosticReportState, ReportLinkage};
use crate::network::server_address::fingerprint_of_public_key;
use crate::network::test_server::{Reply, TestServer};
use crate::vault::types::CustomServerPin;
use crate::vault::SERVICE_CONNECTION_FORMAT_VERSION;

const OWN_SERVER: &str = "https://canary-home.example.test";
const SERVER_NAME: &str = "Canary Home Server";
const DEVICE_NAME: &str = "Canary Desk 4417";
const TOKEN: &str = "fictional-desktop-token-4f9c2a7b";

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn directory(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "sesame-report-flow-{name}-{}",
        crate::vault::util::random_id()
    ));
    fs::create_dir_all(path.join("local")).unwrap();
    path
}

fn event(timestamp: u64, operation: &str, code: &str, level: &str) -> String {
    format!(
        "{}\n",
        serde_json::json!({
            "timestamp": timestamp,
            "version": "0.6.0",
            "platform": "linux",
            "session": "k3J9fictional",
            "operation": operation,
            "code": code,
            "level": level,
        })
    )
}

fn planted_log(events: usize) -> String {
    let mut log = String::new();
    for index in 0..events {
        log.push_str(&event(
            now() - 60 * (events as u64 - index as u64),
            "app",
            "started",
            "info",
        ));
    }
    for canary in [OWN_SERVER, SERVER_NAME, DEVICE_NAME] {
        log.push_str(canary);
        log.push('\n');
        log.push_str(&event(now() - 30, canary, "started", "info"));
        log.push_str(&event(now() - 30, "app", canary, "info"));
        let mut extra: serde_json::Value =
            serde_json::from_str(event(now() - 30, "vault_open", "failed", "error").trim())
                .unwrap();
        extra["server"] = serde_json::json!(canary);
        log.push_str(&format!("{extra}\n"));
    }
    log
}

fn pin() -> CustomServerPin {
    let key = SigningKey::from_bytes(&[7; 32]).verifying_key();
    CustomServerPin {
        instance_id: "instance-fictional".to_string(),
        name: SERVER_NAME.to_string(),
        capability_key_id: "key-1".to_string(),
        capability_public_key: URL_SAFE_NO_PAD.encode(key.as_bytes()),
        fingerprint: fingerprint_of_public_key(key.as_bytes()),
    }
}

fn connection(base: &str, custom: bool) -> ServiceConnectionFile {
    ServiceConnectionFile {
        format_version: SERVICE_CONNECTION_FORMAT_VERSION,
        api_base_url: base.to_string(),
        protected_token: "cHJvdGVjdGVk".to_string(),
        device_id: "device-fictional".to_string(),
        device_name: DEVICE_NAME.to_string(),
        expires_at: None,
        custom_server: custom.then(pin),
    }
}

fn sources(root: &std::path::Path, official: &str) -> ReportSources {
    ReportSources {
        log: root.join("sesame-diagnostics.jsonl"),
        local_data: Some(root.join("local")),
        connection: root.join("service-connection.json"),
        official_base_url: Some(official.to_string()),
    }
}

fn assert_clean(text: &str, place: &str) {
    for canary in [
        OWN_SERVER,
        "canary-home",
        SERVER_NAME,
        DEVICE_NAME,
        "Canary",
        TOKEN,
    ] {
        assert!(!text.contains(canary), "{place} holds {canary}");
    }
}

fn accepted() -> Reply {
    Reply::json(
        201,
        &serde_json::json!({ "reportCode": "SD-7K2MQ-X9P4T", "expiresAt": "2099-01-01T00:00:00Z", "tied": "none" }),
    )
}

fn send(
    sources: &ReportSources,
    held: &DiagnosticReportState,
    id: &str,
    read_token: impl FnOnce(&ServiceConnectionFile) -> crate::vault::VaultResult<String>,
) -> crate::vault::VaultResult<SentReport> {
    crate::test_support::block_on(super::send(None, sources, held, id, read_token))
}

#[test]
fn a_report_from_a_desktop_linked_to_its_own_server_carries_nothing_about_that_server() {
    let root = directory("own");
    let sesame = TestServer::start(|_| accepted());
    let sources = sources(&root, &sesame.base());
    fs::write(&sources.log, planted_log(3)).unwrap();
    fs::write(
        &sources.connection,
        serde_json::to_vec(&connection(OWN_SERVER, true)).unwrap(),
    )
    .unwrap();
    let held = DiagnosticReportState::default();
    let view = prepare("0.6.0", &sources, &held).unwrap();
    assert_eq!(view.linkage, ReportLinkage::OwnServer);
    assert_eq!(view.event_count, 3);
    assert!(view.text.contains("\"syncState\": \"not_enrolled\""));
    assert_clean(&view.text, "the preview");
    let shown = held.held_for(&view.report_id).unwrap();
    assert_eq!(shown.text, view.text);
    send(&sources, &held, &view.report_id, |_| {
        panic!("the own server token was read")
    })
    .unwrap();
    let requests = sesame.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].body, view.text.as_bytes());
    assert!(!requests[0].headers.contains_key("authorization"));
    let body = String::from_utf8(requests[0].body.clone()).unwrap();
    assert_clean(&body, "the sent body");
    for value in requests[0].headers.values() {
        assert_clean(value, "a header");
    }
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_damaged_link_file_is_unknown_and_the_report_goes_without_a_token() {
    let root = directory("damaged");
    let sesame = TestServer::start(|_| accepted());
    let sources = sources(&root, &sesame.base());
    fs::write(&sources.log, planted_log(2)).unwrap();
    fs::write(
        &sources.connection,
        format!("{{\"apiBaseUrl\":\"{OWN_SERVER}\","),
    )
    .unwrap();
    let held = DiagnosticReportState::default();
    let view = prepare("0.6.0", &sources, &held).unwrap();
    assert_eq!(view.linkage, ReportLinkage::Unknown);
    assert_clean(&view.text, "the preview");
    send(&sources, &held, &view.report_id, |_| {
        panic!("a token was read from a damaged link")
    })
    .unwrap();
    let request = &sesame.requests()[0];
    assert!(!request.headers.contains_key("authorization"));
    assert_eq!(request.body, view.text.as_bytes());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn an_unlinked_desktop_keeps_only_the_newest_five_hundred_events() {
    let root = directory("unlinked");
    let sesame = TestServer::start(|_| accepted());
    let sources = sources(&root, &sesame.base());
    fs::write(&sources.log, planted_log(650)).unwrap();
    let held = DiagnosticReportState::default();
    let view = prepare("0.6.0", &sources, &held).unwrap();
    assert_eq!(view.linkage, ReportLinkage::Anonymous);
    assert_eq!(view.event_count, 500);
    assert!(view.dropped_lines >= 150);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn an_account_report_over_the_untied_limit_that_is_refused_says_why_and_is_not_retried() {
    let root = directory("account");
    let sesame = TestServer::start(|_| {
        Reply::json(
            400,
            &serde_json::json!({ "error": { "code": "invalid_diagnostics_report" } }),
        )
    });
    let sources = sources(&root, &sesame.base());
    fs::write(&sources.log, planted_log(600)).unwrap();
    fs::write(
        &sources.connection,
        serde_json::to_vec(&connection(&sesame.base(), false)).unwrap(),
    )
    .unwrap();
    let held = DiagnosticReportState::default();
    let view = prepare("0.6.0", &sources, &held).unwrap();
    assert_eq!(view.linkage, ReportLinkage::Account);
    assert_eq!(view.event_count, 600);
    let failure = send(&sources, &held, &view.report_id, |_| Ok(TOKEN.to_string())).unwrap_err();
    assert!(
        failure.contains("It has 600 events, and support takes at most 500"),
        "{failure}"
    );
    assert_eq!(sesame.requests().len(), 1);
    assert_eq!(
        sesame.requests()[0]
            .headers
            .get("authorization")
            .map(String::as_str),
        Some(format!("Sesame {TOKEN}").as_str())
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_link_that_turns_unreadable_after_the_report_was_shown_sends_nothing() {
    let root = directory("changed");
    let sesame = TestServer::start(|_| accepted());
    let sources = sources(&root, &sesame.base());
    fs::write(&sources.log, planted_log(2)).unwrap();
    fs::write(
        &sources.connection,
        serde_json::to_vec(&connection(&sesame.base(), false)).unwrap(),
    )
    .unwrap();
    let held = DiagnosticReportState::default();
    let view = prepare("0.6.0", &sources, &held).unwrap();
    fs::write(&sources.connection, b"{").unwrap();
    assert!(send(&sources, &held, &view.report_id, |_| Ok(TOKEN.to_string())).is_err());
    assert!(sesame.requests().is_empty());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_relink_to_another_account_after_the_report_was_shown_sends_nothing() {
    let root = directory("relinked");
    let sesame = TestServer::start(|_| accepted());
    let sources = sources(&root, &sesame.base());
    fs::write(&sources.log, planted_log(2)).unwrap();
    fs::write(
        &sources.connection,
        serde_json::to_vec(&connection(&sesame.base(), false)).unwrap(),
    )
    .unwrap();
    let held = DiagnosticReportState::default();
    let view = prepare("0.6.0", &sources, &held).unwrap();
    assert_eq!(view.linkage, ReportLinkage::Account);
    assert_eq!(view.link_id.len(), 16);
    assert!(!view.link_id.contains(TOKEN));
    let mut other = connection(&sesame.base(), false);
    other.device_id = "device-another-account".to_string();
    fs::write(&sources.connection, serde_json::to_vec(&other).unwrap()).unwrap();
    let failure = send(&sources, &held, &view.report_id, |_| Ok(TOKEN.to_string())).unwrap_err();
    assert!(failure.contains("account connection changed"), "{failure}");
    assert!(sesame.requests().is_empty());
    let relinked = prepare("0.6.0", &sources, &held).unwrap();
    assert_ne!(relinked.link_id, view.link_id);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn an_unlinked_desktop_has_no_link_fingerprint() {
    let root = directory("unlinked-fingerprint");
    let sesame = TestServer::start(|_| accepted());
    let sources = sources(&root, &sesame.base());
    fs::write(&sources.log, planted_log(1)).unwrap();
    let view = prepare("0.6.0", &sources, &DiagnosticReportState::default()).unwrap();
    assert_eq!(view.link_id, "");
    fs::remove_dir_all(&root).unwrap();
}
