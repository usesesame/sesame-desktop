use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::breach_scan::{
    breach_scan_status_in_state, start_breach_scan_in_state, BreachScanPhase, BreachScanState,
};
use super::logins::reveal_login_secret_in_state;
use crate::release::{ReleasePresence, PRESENCE_REQUIRED, SECRET_BURST_SHORT_LIMIT};
use crate::test_support::{grant, TestVault};
use crate::vault::VaultState;

fn vault() -> TestVault {
    let vault = TestVault::with_login("fictional-login", "https://northwind.example");
    vault.seed(|payload| {
        for index in 0..3 {
            let mut entry = payload.entries[0].clone();
            entry.id = format!("fictional-login-{index}");
            entry.password = format!("fictional-secret-{index}");
            payload.entries.push(entry);
        }
    });
    vault
}

fn wait_for(started: &AtomicBool) {
    while !started.load(Ordering::SeqCst) {
        std::thread::yield_now();
    }
    std::thread::sleep(Duration::from_millis(200));
}

fn strict() -> ReleasePresence {
    let presence = ReleasePresence::default();
    presence.set_strict_secret_presence(true);
    presence
}

fn assert_refused_and_idle(vault: &TestVault, presence: &ReleasePresence, scan: &BreachScanState) {
    assert_eq!(
        start_breach_scan_in_state(&vault.state, presence, scan).err(),
        Some(PRESENCE_REQUIRED.to_string())
    );
    let report = breach_scan_status_in_state(&vault.state, scan);
    assert_eq!(report.phase, BreachScanPhase::Idle);
    assert_eq!(report.total, 0);
    assert!(report.results.is_empty());
}

#[test]
fn strict_mode_with_no_grant_refuses_the_scan_and_starts_nothing() {
    let vault = vault();
    let scan = BreachScanState::default();
    assert_refused_and_idle(&vault, &strict(), &scan);
}

#[test]
fn a_stale_or_expired_strict_grant_is_refused() {
    let vault = vault();
    let scan = BreachScanState::default();
    let presence = strict();
    grant(&vault, &presence);
    vault.state.advance_session_epoch();
    assert_refused_and_idle(&vault, &presence, &scan);

    let expired = strict();
    expired.grant_until(
        vault.state.session_epoch(),
        Instant::now() - Duration::from_secs(1),
    );
    assert_refused_and_idle(&vault, &expired, &scan);
}

#[test]
fn a_strict_grant_starts_the_scan_and_is_not_used_up() {
    let vault = vault();
    let scan = BreachScanState::default();
    let presence = strict();
    grant(&vault, &presence);

    let started = start_breach_scan_in_state(&vault.state, &presence, &scan).expect("started");

    assert_eq!(started.epoch, vault.state.session_epoch());
    assert_eq!(started.run.expect("run").logins.len(), 4);
    assert!(presence.require(vault.state.session_epoch()).is_ok());
    scan.cancel();
}

#[test]
fn an_everyday_scan_counts_as_one_read_however_many_passwords_it_checks() {
    let vault = vault();
    let scan = BreachScanState::default();
    let presence = ReleasePresence::default();
    for _ in 1..SECRET_BURST_SHORT_LIMIT {
        reveal_login_secret_in_state(&vault.state, &presence, "fictional-login").expect("read");
    }
    let started = start_breach_scan_in_state(&vault.state, &presence, &scan).expect("last read");
    assert_eq!(started.run.expect("run").logins.len(), 4);
    scan.cancel();

    let fresh = BreachScanState::default();
    assert_refused_and_idle(&vault, &presence, &fresh);

    grant(&vault, &presence);
    start_breach_scan_in_state(&vault.state, &presence, &fresh).expect("budget reset");
    fresh.cancel();
}

#[test]
fn a_locked_vault_is_refused_with_the_unlock_message_and_starts_nothing() {
    let state = VaultState::default();
    let scan = BreachScanState::default();
    let error = start_breach_scan_in_state(&state, &strict(), &scan).expect_err("refused");
    assert!(error.contains("Unlock"));
    assert_eq!(
        breach_scan_status_in_state(&state, &scan).phase,
        BreachScanPhase::Idle
    );
}

#[test]
fn a_refused_start_leaves_a_running_scan_alone() {
    let vault = vault();
    let scan = BreachScanState::default();
    let presence = strict();
    grant(&vault, &presence);
    let first = start_breach_scan_in_state(&vault.state, &presence, &scan).expect("started");
    let run = first.run.expect("run");
    presence.revoke();

    super::logins::delete_login_in_state(&vault.state, "fictional-login-0")
        .expect("a write moves the epoch");
    assert_eq!(
        start_breach_scan_in_state(&vault.state, &presence, &scan).err(),
        Some(PRESENCE_REQUIRED.to_string())
    );

    assert!(!run.cancel.load(std::sync::atomic::Ordering::Acquire));
    let report = scan.report_for(first.epoch);
    assert_eq!(report.phase, BreachScanPhase::Running);
    assert_eq!(report.total, 4);
    scan.cancel();
}

#[test]
fn progress_from_a_replaced_scan_reaches_no_window() {
    let scan = BreachScanState::default();
    let effects = super::tests::FakeEffects::new(std::path::PathBuf::new());
    let (replaced, _) = scan.begin(1, 4).expect("first scan");
    scan.cancel();
    let (current, _) = scan.begin(1, 4).expect("second scan");

    super::breach_scan::report_breach_scan_progress(&scan, replaced, 3, 4, &effects);
    super::breach_scan::report_breach_scan_progress(&scan, current, 1, 4, &effects);

    assert_eq!(
        effects.calls(),
        vec![super::tests::Effect::EmitBreachScanProgress {
            checked: 1,
            total: 4
        }]
    );
    assert_eq!(scan.report_for(1).checked, 1);
    scan.cancel();
}

#[test]
fn a_refused_start_at_the_same_epoch_keeps_the_finished_report() {
    let vault = vault();
    let scan = BreachScanState::default();
    let presence = strict();
    grant(&vault, &presence);
    let started = start_breach_scan_in_state(&vault.state, &presence, &scan).expect("started");
    let run = started.run.expect("run");
    scan.finish(
        run.generation,
        started.epoch,
        super::breach_scan::ScanOutcome {
            cancelled: false,
            checks: vec![super::breach_scan::LoginBreachCheck {
                id: "fictional-login-0".to_string(),
                verdict: super::breach_scan::BreachVerdict::Breached,
                count: 3,
            }],
        },
    );
    let finished = breach_scan_status_in_state(&vault.state, &scan);
    assert_eq!(finished.phase, BreachScanPhase::Finished);
    presence.revoke();

    assert_eq!(
        start_breach_scan_in_state(&vault.state, &presence, &scan).err(),
        Some(PRESENCE_REQUIRED.to_string())
    );

    let after = breach_scan_status_in_state(&vault.state, &scan);
    assert_eq!(after.phase, BreachScanPhase::Finished);
    assert_eq!(after.results.len(), finished.results.len());
    assert_eq!(after.results.len(), 1);
}

#[test]
fn the_check_and_the_epoch_are_read_under_the_session_lock() {
    for lock in [false, true] {
        let vault = vault();
        let scan = BreachScanState::default();
        let presence = strict();
        grant(&vault, &presence);
        let begun = AtomicBool::new(false);
        let result = std::thread::scope(|scope| {
            let mut guard = vault.state.session.lock().expect("session lock");
            let start = scope.spawn(|| {
                begun.store(true, Ordering::SeqCst);
                start_breach_scan_in_state(&vault.state, &presence, &scan)
                    .map(|started| started.epoch)
            });
            wait_for(&begun);
            if lock {
                *guard = None;
            } else {
                vault.state.advance_session_epoch();
            }
            drop(guard);
            start.join().expect("joined")
        });
        if lock {
            assert!(result.expect_err("locked").contains("Unlock"));
        } else {
            assert_eq!(result.err(), Some(PRESENCE_REQUIRED.to_string()));
        }
        assert_eq!(
            breach_scan_status_in_state(&vault.state, &scan).phase,
            BreachScanPhase::Idle
        );
    }
}

#[test]
fn status_and_cancel_need_no_grant() {
    let vault = vault();
    let scan = BreachScanState::default();
    let presence = strict();
    grant(&vault, &presence);
    let started = start_breach_scan_in_state(&vault.state, &presence, &scan).expect("started");
    presence.revoke();
    assert_eq!(
        breach_scan_status_in_state(&vault.state, &scan).phase,
        BreachScanPhase::Running
    );
    scan.cancel();
    assert!(started
        .run
        .expect("run")
        .cancel
        .load(std::sync::atomic::Ordering::Acquire));
}

#[test]
fn a_scan_is_tied_to_the_epoch_it_read_its_passwords_at() {
    let vault = vault();
    let scan = BreachScanState::default();
    let presence = ReleasePresence::default();
    let begun = AtomicBool::new(false);
    let started = std::thread::scope(|scope| {
        let guard = vault.state.session.lock().expect("session lock");
        let start = scope.spawn(|| {
            begun.store(true, Ordering::SeqCst);
            start_breach_scan_in_state(&vault.state, &presence, &scan)
        });
        wait_for(&begun);
        vault.state.advance_session_epoch();
        drop(guard);
        start.join().expect("joined").expect("started")
    });
    assert_eq!(started.epoch, vault.state.session_epoch());
    assert_eq!(
        scan.report_for(vault.state.session_epoch()).phase,
        BreachScanPhase::Running
    );
    scan.cancel();
}

#[test]
fn a_new_scan_stops_the_run_it_replaces() {
    let vault = vault();
    let scan = BreachScanState::default();
    let presence = ReleasePresence::default();
    let first = start_breach_scan_in_state(&vault.state, &presence, &scan)
        .expect("first start")
        .run
        .expect("first run");
    vault.state.advance_session_epoch();
    let second = start_breach_scan_in_state(&vault.state, &presence, &scan)
        .expect("second start")
        .run
        .expect("second run");
    assert!(first.cancel.load(Ordering::SeqCst));
    assert!(!second.cancel.load(Ordering::SeqCst));
    scan.cancel();
    assert!(second.cancel.load(Ordering::SeqCst));
}

#[test]
fn the_scan_begins_while_the_session_lock_is_still_held() {
    let vault = vault();
    let scan = BreachScanState::default();
    let held = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&held);
    let watched = scan.clone();
    *vault.state.test_pause.lock().expect("pause") = Some(Arc::new(move |state, point| {
        if point == "breachScanBegun" {
            let running =
                watched.report_for(state.session_epoch()).phase == BreachScanPhase::Running;
            seen.store(
                running && state.session.try_lock().is_err(),
                Ordering::SeqCst,
            );
        }
    }));

    let started = start_breach_scan_in_state(&vault.state, &ReleasePresence::default(), &scan)
        .expect("started");

    assert!(started.run.is_some());
    assert!(
        held.load(Ordering::SeqCst),
        "a lock, delete or restore could stop nothing and then see this scan begin"
    );
}

#[test]
fn a_start_while_the_same_scan_runs_spends_no_read() {
    let vault = vault();
    let scan = BreachScanState::default();
    let presence = ReleasePresence::default();
    let first = start_breach_scan_in_state(&vault.state, &presence, &scan).expect("started");
    assert!(first.run.is_some());
    for _ in 0..SECRET_BURST_SHORT_LIMIT * 2 {
        let again =
            start_breach_scan_in_state(&vault.state, &presence, &scan).expect("still running");
        assert!(again.run.is_none());
    }
    assert!(presence
        .check_everyday_release(vault.state.session_epoch(), vault.state.lock_generation())
        .is_ok());
}
