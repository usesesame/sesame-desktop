use std::fs;
use std::path::{Path, PathBuf};

use super::report::{
    build_report, build_report_from, looks_secret, read_log_tail, reportable, server_accepts_name,
    server_accepts_session, server_accepts_sync_state, write_report, ReportContext,
    MAX_CRASH_SITES, MAX_REPORT_BYTES, MAX_REPORT_EVENTS, MAX_UNTIED_REPORT_EVENTS, REPORT_CHANGED,
    REPORT_FUTURE_MARGIN_SECS, REPORT_WINDOW_SECS,
};
use super::*;
use sesame_app::diagnostics::log::{new_session_id, session_id};
use sesame_core::random_id;

pub(crate) const NOW: u64 = 1_795_300_000;

pub(crate) const NUMERIC_CANARIES: &[u64] = &[4_111_111_111_111_111, 739_154, 48_261_937];

pub(crate) const CANARIES: &[&str] = &[
    "Fictional-Master-Passw0rd!",
    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    "K7Q2M-X9P4T-H3R5W-J8L2N-F6V8C",
    "fictional-desktop-token-4f9c2a7b",
    "pairing-code-Zq8Xw3Lm",
    "fictional-alias-token-9d8c7b6a",
    "Fictional Bank Login",
    "fictional.user",
    "https://bank.example.test/login",
    "/home/fictionaluser/Documents/vault.sesame",
    "fictional.person@example.test",
];

pub(crate) fn context() -> ReportContext<'static> {
    ReportContext {
        app_version: "0.6.1",
        platform: "linux",
        sync_state: Some("approved"),
        now: NOW,
        max_events: MAX_REPORT_EVENTS,
    }
}

fn test_directory(name: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("sesame-diagnostics-report-{name}-{}", random_id()));
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn event(timestamp: u64, operation: &str, code: &str) -> serde_json::Value {
    serde_json::json!({
        "timestamp": timestamp,
        "version": "0.6.0",
        "platform": "linux",
        "session": "k3J9fictional",
        "operation": operation,
        "code": code,
        "level": severity(code),
    })
}

fn line(value: &serde_json::Value) -> String {
    format!("{}\n", serde_json::to_string(value).unwrap())
}

fn listed(function: &str) -> Vec<&'static str> {
    let source = include_str!("../../sesame-app/src/diagnostics/mod.rs");
    let start = source.find(&format!("fn {function}(")).unwrap();
    let open = source[start..].find('{').unwrap() + start;
    let close = source[open..].find("\n}\n").unwrap() + open;
    source[open..close].split('"').skip(1).step_by(2).collect()
}

pub(crate) fn planted_log() -> String {
    let mut log = String::new();
    log.push_str(&line(&event(NOW - 60, "app", "started")));
    for canary in CANARIES {
        log.push_str(canary);
        log.push('\n');
        for field in [
            "timestamp",
            "version",
            "platform",
            "session",
            "operation",
            "code",
            "level",
            "crashSite",
        ] {
            let mut value = event(NOW - 30, "runtime", "panic");
            value[field] = serde_json::Value::String((*canary).to_string());
            log.push_str(&line(&value));
        }
        let mut extra = event(NOW - 20, "vault_open", "failed");
        extra["detail"] = serde_json::Value::String((*canary).to_string());
        log.push_str(&line(&extra));
        let mut nested = event(NOW - 20, "vault_open", "failed");
        nested["code"] = serde_json::json!({ "inner": canary });
        log.push_str(&line(&nested));
        log.push_str(&format!(
            "{{\"timestamp\":{},\"operation\":\"app\",\"code\":\"started\",\"note\":\"{canary}\"\n",
            NOW - 10
        ));
        log.push_str(&format!("{{\"timestamp\":{}, {canary}}}\n", NOW - 10));
        let slug = canary
            .to_ascii_lowercase()
            .replace(|c: char| !c.is_ascii_alphanumeric(), "_");
        log.push_str(&line(&event(NOW - 5, &slug, "started")));
        log.push_str(&line(&event(NOW - 5, "app", &slug)));
    }
    for number in NUMERIC_CANARIES {
        let mut site = event(NOW - 15, "runtime", "panic");
        site["crashSite"] = serde_json::json!(number);
        log.push_str(&line(&site));
        log.push_str(&line(&event(*number, "app", "started")));
    }
    log.push_str(&line(&event(NOW - 1, "browser_host", "fill_denied")));
    log
}

pub(crate) fn build(log: &str) -> String {
    build_report(log.as_bytes(), &context()).text
}

pub(crate) fn assert_no_canary(text: &str, place: &str) {
    for canary in CANARIES {
        assert!(!text.contains(canary), "{place} holds {canary}");
        let slug = canary
            .to_ascii_lowercase()
            .replace(|c: char| !c.is_ascii_alphanumeric(), "_");
        assert!(!text.contains(&slug), "{place} holds {slug}");
    }
    for fragment in ["fictional", "example.test", "Passw0rd", "K7Q2M", "/home/"] {
        assert!(!text.contains(fragment), "{place} holds {fragment}");
    }
    for number in NUMERIC_CANARIES {
        assert!(
            !text.contains(&number.to_string()),
            "{place} holds {number}"
        );
    }
    if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(text) {
        for event in parsed["events"].as_array().into_iter().flatten() {
            let timestamp = event["timestamp"].as_u64().unwrap();
            assert_eq!(
                timestamp % 60,
                0,
                "{place} holds a time that is not to the minute"
            );
            if let Some(site) = event.get("crashSite") {
                let site = site.as_u64().unwrap();
                assert!(
                    (1..=MAX_CRASH_SITES as u64).contains(&site),
                    "{place} holds crash site {site}"
                );
            }
        }
    }
}

#[test]
fn no_planted_canary_reaches_the_report_in_any_position() {
    let log = planted_log();
    let report = build_report(log.as_bytes(), &context());
    assert_no_canary(&report.text, "the report");
    let session_shaped = CANARIES
        .iter()
        .filter(|canary| server_accepts_session(canary))
        .count();
    assert_eq!(session_shaped, 2);
    assert_eq!(
        report.event_count,
        2 + session_shaped + NUMERIC_CANARIES.len()
    );
    let planted_lines = log.lines().count() as u64;
    assert_eq!(
        report.dropped_lines,
        planted_lines - report.event_count as u64
    );
    let parsed: serde_json::Value = serde_json::from_str(&report.text).unwrap();
    let events = parsed["events"].as_array().unwrap();
    assert_eq!(events.first().unwrap()["code"], "started");
    assert_eq!(events.last().unwrap()["code"], "fill_denied");
    let sessions: Vec<&str> = events
        .iter()
        .map(|event| event["session"].as_str().unwrap())
        .collect();
    assert_eq!(
        sessions,
        [
            "session-0001",
            "session-0002",
            "session-0003",
            "session-0001",
            "session-0001",
            "session-0001",
            "session-0001"
        ]
    );
    let sites: Vec<u64> = events
        .iter()
        .filter_map(|event| event.get("crashSite").and_then(serde_json::Value::as_u64))
        .collect();
    assert_eq!(sites, [1, 2, 3]);
    let times: Vec<u64> = events
        .iter()
        .map(|event| event["timestamp"].as_u64().unwrap())
        .collect();
    assert_eq!(times[0], (NOW - 60) / 60 * 60);
    assert!(times[1..].iter().all(|time| *time == (NOW - 1) / 60 * 60));
}

#[test]
fn the_export_file_is_the_report_text_and_holds_no_canary() {
    let root = test_directory("export");
    let log = root.join(DIAGNOSTIC_FILE);
    fs::write(&log, planted_log()).unwrap();
    let report = build_report_from(&log, &context()).unwrap();
    let destination = root.join("report.json");
    assert_eq!(
        save_report(&destination, &report.text).unwrap(),
        "report.json"
    );
    let written = fs::read_to_string(&destination).unwrap();
    assert_eq!(written, report.text);
    assert_no_canary(&written, "the export file");
    assert!(written.starts_with("{\n  \"format\": \"sesame-diagnostics-v1\",\n"));
    assert!(write_report(&root.join("report.jsonl"), &report.text).is_err());
    assert!(write_report(&root.join("report"), &report.text).is_err());
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn the_report_has_the_fixed_shape_the_server_accepts() {
    let mut panic = event(NOW - 10, "runtime", "panic");
    panic["crashSite"] = serde_json::json!(4_111_111_111_111_111_u64);
    let log = format!(
        "{}{}",
        line(&event(NOW - 20, "browser_host", "fill_denied")),
        line(&panic)
    );
    let report = build_report(log.as_bytes(), &context());
    let expected = format!(
        r#"{{
  "format": "sesame-diagnostics-v1",
  "appVersion": "0.6.1",
  "platform": "linux",
  "syncState": "approved",
  "droppedLines": 0,
  "events": [
    {{
      "timestamp": {first},
      "session": "session-0001",
      "operation": "browser_host",
      "code": "fill_denied",
      "level": "warn"
    }},
    {{
      "timestamp": {second},
      "session": "session-0001",
      "operation": "runtime",
      "code": "panic",
      "level": "error",
      "crashSite": 1
    }}
  ]
}}
"#,
        first = (NOW - 20) / 60 * 60,
        second = (NOW - 10) / 60 * 60
    );
    assert_eq!(report.text, expected);
    assert_eq!(report.dropped_lines, 0);
}

#[test]
fn every_name_on_the_fixed_lists_passes_the_server_rules_and_is_kept() {
    let operations = listed("allowed_operation");
    let codes = listed("allowed_code");
    let browser_codes = listed("allowed_browser_host_code");
    let terminal_codes = listed("allowed_terminal_code");
    assert!(operations.len() >= 14 && codes.len() >= 50 && browser_codes.len() >= 70);
    assert_eq!(terminal_codes.len(), 3);
    let refused: Vec<&str> = operations
        .iter()
        .chain(&codes)
        .chain(&browser_codes)
        .chain(&terminal_codes)
        .chain(&["terminal"])
        .copied()
        .filter(|name| !server_accepts_name(name))
        .collect();
    assert_eq!(refused, Vec::<&str>::new());

    let mut pairs: Vec<(&str, &str)> = Vec::new();
    for operation in &operations {
        for code in &codes {
            pairs.push((operation, code));
        }
    }
    for code in &browser_codes {
        pairs.push(("browser_host", code));
    }
    for code in &terminal_codes {
        pairs.push(("terminal", code));
    }
    let log: String = pairs
        .iter()
        .map(|(operation, code)| line(&event(NOW - 100, operation, code)))
        .collect();
    let report = build_report(log.as_bytes(), &context());
    assert!(pairs
        .iter()
        .all(|(operation, code)| reportable(operation, code)));
    assert!(pairs.len() < MAX_REPORT_EVENTS);
    assert_eq!(report.event_count, pairs.len());
    assert_eq!(report.dropped_lines, 0);
}

#[test]
fn the_session_tag_of_this_process_passes_the_server_rules() {
    assert!(server_accepts_session(session_id()));
    for _ in 0..2000 {
        assert!(server_accepts_session(&new_session_id()));
    }
}

#[test]
fn the_session_labels_and_sync_state_names_pass_the_server_rules() {
    for index in [0, 1, 99, 1999] {
        let label = format!("session-{:04}", index + 1);
        assert!(server_accepts_session(&label), "{label}");
    }
    for state in ["approved", "pairing", "not_enrolled"] {
        assert!(server_accepts_sync_state(state), "{state}");
    }
    assert!(server_accepts_session("k3J9fictional"));
    assert!(!server_accepts_session("ABCDEFGHIJKLMN23"));
    assert!(!server_accepts_session("K7Q2M-X9P4T-H3R5W-J8L2N-F6V8C"));
    assert!(!server_accepts_session("short"));
    assert!(!server_accepts_sync_state("Approved"));
}

#[test]
fn the_secret_shapes_the_server_refuses_are_refused_here_too() {
    for value in [
        "token:abc",
        "pin=1234",
        "pin 123456",
        "api key: x",
        "recovery_code=x",
        "otpauth://totp",
        "0123456789abcdef0123456789abcdef",
        "JBSWY3DPEHPK3PXP",
        "abcdefghijklmnopqrstuvwxyzABCDE",
        "K7Q2M-X9P4T-H3R5W-J8L2N-F6V8C",
        "SESAME-ABCD-EFGH",
    ] {
        assert!(looks_secret(value), "{value}");
    }
    for value in [
        "fill_denied",
        "release_record_listener_failed",
        "session-0001",
        "approved",
    ] {
        assert!(!looks_secret(value), "{value}");
    }
}

#[test]
fn a_line_with_a_wrong_level_an_old_shape_or_a_misplaced_crash_site_is_dropped() {
    let mut wrong_level = event(NOW, "app", "started");
    wrong_level["level"] = serde_json::json!("error");
    let mut misplaced = event(NOW, "app", "started");
    misplaced["crashSite"] = serde_json::json!(7);
    let mut old = event(NOW, "app", "started");
    old.as_object_mut().unwrap().remove("level");
    let mut early = event(1_700_000_000, "app", "started");
    early["level"] = serde_json::json!("info");
    let future = event(NOW + REPORT_FUTURE_MARGIN_SECS + 1, "app", "started");
    let mut version = event(NOW, "app", "started");
    version["version"] = serde_json::json!("0.6.1-beta");
    let mut platform = event(NOW, "app", "started");
    platform["platform"] = serde_json::json!("plan9");
    let duplicate = format!(
        "{{\"timestamp\":{NOW},\"version\":\"0.6.0\",\"platform\":\"linux\",\"session\":\"k3J9fictional\",\"operation\":\"app\",\"code\":\"started\",\"code\":\"panic\",\"level\":\"info\"}}\n"
    );
    let log = [
        wrong_level,
        misplaced,
        old,
        early,
        future,
        version,
        platform,
    ]
    .iter()
    .map(line)
    .collect::<String>()
        + &duplicate
        + "\u{0}\u{ff}\n";
    let mut bytes = log.into_bytes();
    bytes.extend_from_slice(&[0xff, 0xfe, b'\n']);
    let report = build_report(&bytes, &context());
    assert_eq!(report.event_count, 0);
    assert_eq!(report.dropped_lines, 10);
}

#[test]
fn a_report_keeps_the_newest_two_thousand_events() {
    let log: String = (0..2500)
        .map(|index| line(&event(NOW - 5000 + index, "app", "started")))
        .collect();
    let report = build_report(log.as_bytes(), &context());
    assert!(report.event_count <= MAX_REPORT_EVENTS);
    assert!(report.text.len() <= MAX_REPORT_BYTES);
    assert_eq!(report.dropped_lines, 2500 - report.event_count as u64);
    let parsed: serde_json::Value = serde_json::from_str(&report.text).unwrap();
    let events = parsed["events"].as_array().unwrap();
    assert_eq!(events.len(), report.event_count);
    assert_eq!(
        events.last().unwrap()["timestamp"],
        (NOW - 5000 + 2499) / 60 * 60
    );
    assert_eq!(parsed["droppedLines"], report.dropped_lines);
}

#[test]
fn a_report_that_would_pass_its_size_limit_keeps_the_newest_events() {
    let log: String = (0..2000)
        .map(|index| {
            line(&event(
                NOW - 5000 + index,
                "browser_host",
                "identity_connection_closed",
            ))
        })
        .collect();
    let report = build_report(log.as_bytes(), &context());
    assert!(
        report.text.len() <= MAX_REPORT_BYTES,
        "{}",
        report.text.len()
    );
    assert!(report.event_count < 2000 && report.event_count > 1000);
    assert_eq!(report.dropped_lines, 2000 - report.event_count as u64);
    let parsed: serde_json::Value = serde_json::from_str(&report.text).unwrap();
    assert_eq!(
        parsed["events"].as_array().unwrap().last().unwrap()["timestamp"],
        (NOW - 5000 + 1999) / 60 * 60
    );
}

#[test]
fn an_invalid_sync_state_is_left_out_of_the_report() {
    let mut context = context();
    context.sync_state = Some("token:fictional");
    let report = build_report(line(&event(NOW, "app", "started")).as_bytes(), &context);
    assert!(!report.text.contains("syncState"));
    assert!(!report.text.contains("fictional"));
}

#[test]
fn a_log_larger_than_the_read_limit_is_read_from_its_tail() {
    let root = test_directory("tail");
    let log = root.join(DIAGNOSTIC_FILE);
    let filler = "x".repeat(1024) + "\n";
    let mut content = filler.repeat(4 * 1024 + 8);
    content.push_str(&line(&event(NOW, "app", "started")));
    fs::write(&log, &content).unwrap();
    let (bytes, skipped) = read_log_tail(&log).unwrap();
    assert_eq!(skipped, 1);
    assert!(bytes.len() as u64 <= 4 * 1024 * 1024);
    let report = build_report_from(&log, &context()).unwrap();
    assert_eq!(report.event_count, 1);
    assert!(report.dropped_lines >= 4000);
    fs::remove_dir_all(&root).unwrap();
}

#[cfg(unix)]
#[test]
fn a_symlink_at_the_log_path_is_not_read_for_a_report() {
    let root = test_directory("report-link");
    let target = root.join("elsewhere.jsonl");
    fs::write(&target, line(&event(NOW, "app", "started"))).unwrap();
    let log = root.join(DIAGNOSTIC_FILE);
    std::os::unix::fs::symlink(&target, &log).unwrap();
    assert!(build_report_from(&log, &context()).is_err());
    fs::remove_dir_all(&root).unwrap();
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

#[test]
fn record_refuses_an_operation_or_a_code_outside_the_lists() {
    let root = test_directory("record");
    let log = root.join(DIAGNOSTIC_FILE);
    for (operation, code) in [
        ("vault_open", "fictional_code"),
        ("fictional_area", "failed"),
        ("terminal", "pipe_server_started"),
        ("browser_host", "save_denied"),
        ("", ""),
    ] {
        let input = DiagnosticInput {
            operation: operation.into(),
            code: code.into(),
        };
        assert!(record_at(&log, &input).is_err(), "{operation} {code}");
    }
    assert!(!log.exists());
    for canary in CANARIES {
        for input in [
            DiagnosticInput {
                operation: (*canary).into(),
                code: "failed".into(),
            },
            DiagnosticInput {
                operation: "vault_open".into(),
                code: (*canary).into(),
            },
        ] {
            assert!(record_at(&log, &input).is_err());
        }
    }
    assert!(!log.exists());
    let input: DiagnosticInput = serde_json::from_value(serde_json::json!({
        "operation": "vault_open",
        "code": "failed",
        "detail": CANARIES[0],
    }))
    .unwrap();
    record_at(&log, &input).unwrap();
    let written = read(&log);
    assert_eq!(written.lines().count(), 1);
    assert!(written.contains("\"operation\":\"vault_open\""));
    assert_no_canary(&written, "the log");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn the_rust_writers_never_write_a_code_outside_their_lists() {
    let root = test_directory("writers");
    let log = root.join(DIAGNOSTIC_FILE);
    for canary in [
        "fictional.person@example.test",
        "https://bank.example.test/login",
        "/home/fictionaluser/Documents/vault.sesame",
    ] {
        let leaked: &'static str = Box::leak(canary.to_string().into_boxed_str());
        record_browser_host_at(&log, leaked);
        record_terminal_listener_at(&log, leaked);
        record_vault_key_fallback_at(&log, leaked);
    }
    assert!(!log.exists());
    record_browser_host_at(&log, "host_origin_rejected");
    record_terminal_listener_at(&log, "pipe_server_failed");
    record_vault_key_fallback_at(&log, "key_page_fallback");
    let written = read(&log);
    assert_eq!(written.lines().count(), 3);
    assert_no_canary(&written, "the log");
    let report = build_report(
        written.as_bytes(),
        &ReportContext {
            now: unix_now(),
            ..context()
        },
    );
    assert_eq!(report.event_count, 3);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_panic_whose_message_holds_canaries_writes_only_the_panic_code() {
    let root = test_directory("panic");
    let log = root.join(DIAGNOSTIC_FILE);
    let previous = std::panic::take_hook();
    install_panic_hook_at(log.clone());
    let message = CANARIES.join(" ");
    let outcome = std::thread::spawn(move || {
        std::panic::panic_any(message);
    })
    .join();
    let _ = std::panic::take_hook();
    std::panic::set_hook(previous);
    assert!(outcome.is_err());
    let written = read(&log);
    assert!(written.lines().count() >= 1);
    assert!(written
        .lines()
        .all(|line| line.contains("\"operation\":\"runtime\",\"code\":\"panic\"")));
    assert_no_canary(&written, "the log");
    let report = build_report(
        written.as_bytes(),
        &ReportContext {
            now: unix_now(),
            ..context()
        },
    );
    assert!(report.event_count >= 1);
    assert!(report.text.contains("\"crashSite\": 1\n"));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_report_older_than_its_window_or_ahead_of_the_clock_is_left_out() {
    let mut old = event(NOW - REPORT_WINDOW_SECS - 60, "vault_open", "failed");
    old["level"] = serde_json::json!("error");
    let log = [
        old,
        event(NOW - REPORT_WINDOW_SECS + 60, "vault_open", "failed"),
        event(NOW + REPORT_FUTURE_MARGIN_SECS - 60, "app", "started"),
        event(NOW + REPORT_FUTURE_MARGIN_SECS + 60, "app", "started"),
    ]
    .iter()
    .map(line)
    .collect::<String>();
    let report = build_report(log.as_bytes(), &context());
    assert_eq!(report.event_count, 2);
    assert_eq!(report.dropped_lines, 2);
}

#[test]
fn a_report_names_at_most_sixteen_crash_sites_and_keeps_the_newest() {
    let log: String = (0..20_u64)
        .map(|index| {
            let mut panic = event(NOW - 2000 + index * 60, "runtime", "panic");
            panic["crashSite"] = serde_json::json!(9_000_000_000 + index);
            line(&panic)
        })
        .collect();
    let report = build_report(log.as_bytes(), &context());
    assert_eq!(report.event_count, MAX_CRASH_SITES);
    assert_eq!(report.dropped_lines, 4);
    let parsed: serde_json::Value = serde_json::from_str(&report.text).unwrap();
    let events = parsed["events"].as_array().unwrap();
    assert_eq!(events[0]["timestamp"], (NOW - 2000 + 4 * 60) / 60 * 60);
    let sites: Vec<u64> = events
        .iter()
        .map(|event| event["crashSite"].as_u64().unwrap())
        .collect();
    assert_eq!(sites, (1..=16).collect::<Vec<u64>>());
    assert!(!report.text.contains("9000000000"));
}

#[test]
fn a_report_shown_once_cannot_be_swapped_or_sent_after_it_closes() {
    let held = DiagnosticReportState::default();
    assert!(held.held_for("anything").is_err());
    let shown = held
        .hold("{}\n".into(), ReportLinkage::Anonymous, 0, String::new())
        .unwrap();
    assert_eq!(held.held_for(&shown).unwrap().text, "{}\n");
    let second = held
        .hold(
            "{\"second\": true}\n".into(),
            ReportLinkage::Account,
            0,
            String::new(),
        )
        .unwrap();
    assert_ne!(shown, second);
    assert_eq!(held.held_for(&shown).unwrap_err(), REPORT_CHANGED);
    assert_eq!(
        held.held_for(&second).unwrap().linkage,
        ReportLinkage::Account
    );
    held.release_for(&shown);
    assert!(held.held_for(&second).is_ok());
    held.release_for(&second);
    assert_eq!(
        held.held_for(&second).unwrap_err(),
        "Open the diagnostics report again before you send or save it."
    );
    let third = held
        .hold("{}\n".into(), ReportLinkage::Anonymous, 0, String::new())
        .unwrap();
    held.release();
    assert!(held.held_for(&third).is_err());
}

#[test]
fn a_report_that_will_not_be_tied_to_an_account_keeps_the_newest_five_hundred_events() {
    let log: String = (0..800_u64)
        .map(|index| line(&event(NOW - 900 * 60 + index * 60, "app", "started")))
        .collect();
    for linkage in [
        ReportLinkage::Anonymous,
        ReportLinkage::OwnServer,
        ReportLinkage::Unknown,
    ] {
        let report = build_report(
            log.as_bytes(),
            &ReportContext {
                max_events: linkage.max_events(),
                ..context()
            },
        );
        assert_eq!(report.event_count, MAX_UNTIED_REPORT_EVENTS, "{linkage:?}");
        assert_eq!(report.dropped_lines, 300, "{linkage:?}");
        let parsed: serde_json::Value = serde_json::from_str(&report.text).unwrap();
        let events = parsed["events"].as_array().unwrap();
        assert_eq!(
            events[0]["timestamp"],
            NOW - 900 * 60 + 300 * 60 - (NOW % 60)
        );
        assert_eq!(parsed["droppedLines"], 300);
    }
    let account = build_report(
        log.as_bytes(),
        &ReportContext {
            max_events: ReportLinkage::Account.max_events(),
            ..context()
        },
    );
    assert_eq!(account.event_count, 800);
    assert_eq!(MAX_UNTIED_REPORT_EVENTS, 500);
}
