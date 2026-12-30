use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use crate::application::broker_tests::FakeClock;
use crate::application::tests::{Effect, FakeEffects};
use crate::browser_protocol::BrowserRequest;
use crate::cli_protocol::{
    parse_request, CliErrorCode, CliReply, CliReplyType, WaitReason, MAX_CLI_LIST_BYTES,
    MAX_CLI_REPLY_BYTES, MAX_CLI_REQUEST_BYTES,
};
use crate::release::ReleasePresence;
use crate::test_support::{grant, TestVault};
use crate::vault::release_record::{EntryKind, FieldKind, Outcome};
use crate::vault::{CustomFieldEntry, VaultEntry};

use super::approval_slot::ApprovalSlot;
use super::browser_fill::ApprovalAnswer;
use super::browser_fill::NormalizedOrigin;
use super::browser_fill_broker::{ApprovalRequest, BrowserFillState};
use super::cli_broker::{
    CliApprovalRequestEvent, CliApprovalState, CliCandidate, CliDecisionInput, CliDecisionKind,
    CliUnlockRequestEvent, COOLING_FIRST, COOLING_MESSAGE,
};
use super::cli_requests::{
    list_within, release_at, resolve_connected_request, resolve_terminal_request_in_state,
    serve_cli_request, CliContext, CliHost,
};
use super::lifecycle::{lock_and_notify, unlock_vault_in_state};
use super::release_record::{release_record_page_in_state, ReleaseRecordQuery};
use super::terminal_allowances::{
    TerminalAllowances, TerminalKey, TerminalOrigin, UnverifiedProgram, ALLOWANCE_TTL,
};

const CANARY: &str = "fictional-password-canary";
const RFC_KEY: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

#[derive(Default)]
struct FakeHost {
    gone: AtomicBool,
    sent: Mutex<Vec<CliReply>>,
    events: Mutex<Vec<String>>,
}

impl FakeHost {
    fn sent(&self) -> Vec<CliReply> {
        self.sent.lock().expect("sent").clone()
    }

    fn events(&self) -> Vec<String> {
        self.events.lock().expect("events").clone()
    }

    fn note(&self, event: String) {
        self.events.lock().expect("events").push(event);
    }
}

impl CliHost for FakeHost {
    fn peer_connected(&self) -> bool {
        !self.gone.load(Ordering::SeqCst)
    }

    fn send(&self, reply: &CliReply) -> bool {
        if self.gone.load(Ordering::SeqCst) {
            return false;
        }
        self.sent.lock().expect("sent").push(reply.clone());
        true
    }

    fn unlock_requested(&self, event: &CliUnlockRequestEvent) {
        self.note("unlockRequested".to_string());
        self.note(format!(
            "unlockAsks:{}:{}",
            event.field.as_deref().unwrap_or_default(),
            event.copy
        ));
    }

    fn unlock_ended(&self, reason: &'static str) {
        self.note(format!("unlockEnded:{reason}"));
    }

    fn approval_requested(&self, _event: &CliApprovalRequestEvent) {
        self.note("approvalRequested".to_string());
    }

    fn approval_cancelled(&self, _approval_id: &str, reason: &'static str) {
        self.note(format!("approvalCancelled:{reason}"));
    }

    fn allowances_changed(&self) {
        self.note("allowancesChanged".to_string());
    }
}

type Hook<'h> = Mutex<Option<Box<dyn FnOnce() + Send + 'h>>>;

#[derive(Default)]
struct HookedHost<'h> {
    inner: FakeHost,
    on_peer_check: Hook<'h>,
    on_unlock_request: Hook<'h>,
}

fn run_hook(hook: &Hook<'_>) {
    let taken = hook.lock().expect("hook").take();
    if let Some(hook) = taken {
        hook();
    }
}

impl CliHost for HookedHost<'_> {
    fn peer_connected(&self) -> bool {
        run_hook(&self.on_peer_check);
        self.inner.peer_connected()
    }

    fn send(&self, reply: &CliReply) -> bool {
        self.inner.send(reply)
    }

    fn unlock_requested(&self, event: &CliUnlockRequestEvent) {
        self.inner.unlock_requested(event);
        run_hook(&self.on_unlock_request);
    }

    fn unlock_ended(&self, reason: &'static str) {
        self.inner.unlock_ended(reason);
    }

    fn approval_requested(&self, event: &CliApprovalRequestEvent) {
        self.inner.approval_requested(event);
    }

    fn approval_cancelled(&self, approval_id: &str, reason: &'static str) {
        self.inner.approval_cancelled(approval_id, reason);
    }

    fn allowances_changed(&self) {
        self.inner.allowances_changed();
    }
}

struct Harness {
    vault: TestVault,
    presence: ReleasePresence,
    slot: ApprovalSlot,
    approvals: CliApprovalState,
    allowances: TerminalAllowances,
    clock: Arc<FakeClock>,
    unlock_timeout: Duration,
    poll: Duration,
    list_budget: Option<usize>,
}

impl Harness {
    fn new() -> Self {
        Self::build(false)
    }

    fn without_allowance_epoch_check() -> Self {
        Self::build(true)
    }

    fn build(skip_epoch: bool) -> Self {
        let vault = TestVault::with_login("fictional-login", "https://northwind.example");
        vault.seed(|payload| {
            let entry = &mut payload.entries[0];
            entry.title = "Northwind mail".to_string();
            entry.username = "casey@northwind.example".to_string();
            entry.password = CANARY.to_string();
            entry.totp = Some(RFC_KEY.to_string());
            entry.custom_fields = vec![
                CustomFieldEntry {
                    label: "Member number".to_string(),
                    value: "fictional-member-4471".to_string(),
                    kind: "text".to_string(),
                },
                CustomFieldEntry {
                    label: "Security answer".to_string(),
                    value: format!("{CANARY}-answer"),
                    kind: "secret".to_string(),
                },
            ];
        });
        let clock = FakeClock::new();
        let slot = ApprovalSlot::default();
        Self {
            vault,
            presence: ReleasePresence::default(),
            approvals: CliApprovalState::with_clock(slot.clone(), clock.clone()),
            allowances: if skip_epoch {
                TerminalAllowances::without_epoch_check(clock.clone())
            } else {
                TerminalAllowances::with_clock(clock.clone())
            },
            slot,
            clock,
            unlock_timeout: Duration::from_secs(10),
            poll: Duration::from_millis(10),
            list_budget: None,
        }
    }

    fn effects(&self) -> FakeEffects<'_> {
        FakeEffects::with_allowances(
            self.vault.path().to_path_buf(),
            &self.presence,
            &self.allowances,
        )
    }

    fn serve(
        &self,
        host: &dyn CliHost,
        effects: &FakeEffects<'_>,
        payload: &[u8],
        origin: &TerminalOrigin,
    ) {
        let mut context = CliContext::new(
            &self.vault.state,
            &self.presence,
            effects,
            &self.approvals,
            &self.allowances,
            host,
        );
        context.poll = self.poll;
        context.unlock_timeout = self.unlock_timeout;
        if let Some(budget) = self.list_budget {
            context.list_budget = budget;
        }
        serve_cli_request(&context, payload, origin);
    }

    fn run(&self, payload: &[u8], origin: &TerminalOrigin) -> Vec<CliReply> {
        let host = FakeHost::default();
        let effects = self.effects();
        self.serve(&host, &effects, payload, origin);
        host.sent()
    }

    fn run_with(
        &self,
        payload: &[u8],
        origin: &TerminalOrigin,
        act: impl FnOnce(&FakeHost, &FakeEffects<'_>),
    ) -> (Vec<CliReply>, Vec<String>) {
        let host = FakeHost::default();
        let effects = self.effects();
        std::thread::scope(|scope| {
            scope.spawn(|| self.serve(&host, &effects, payload, origin));
            act(&host, &effects);
        });
        (host.sent(), host.events())
    }

    fn run_hooked(
        &self,
        payload: &[u8],
        origin: &TerminalOrigin,
        host: &HookedHost<'_>,
        act: impl FnOnce(),
    ) -> (Vec<CliReply>, Vec<String>) {
        let effects = self.effects();
        std::thread::scope(|scope| {
            scope.spawn(|| self.serve(host, &effects, payload, origin));
            act();
        });
        (host.inner.sent(), host.inner.events())
    }

    fn context<'c>(
        &'c self,
        host: &'c dyn CliHost,
        effects: &'c FakeEffects<'c>,
    ) -> CliContext<'c> {
        CliContext::new(
            &self.vault.state,
            &self.presence,
            effects,
            &self.approvals,
            &self.allowances,
            host,
        )
    }

    fn pending(&self) -> CliApprovalRequestEvent {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(event) = self.approvals.pending_request() {
                return event;
            }
            assert!(Instant::now() < until, "no approval was shown");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn decide(
        &self,
        event: &CliApprovalRequestEvent,
        decision: CliDecisionKind,
        item_id: Option<&str>,
        allow_terminal: bool,
    ) -> Result<(), &'static str> {
        self.approvals.window_focus_changed(true);
        self.clock.advance(Duration::from_secs(1));
        self.approvals.decide_as_confirmed(
            CliDecisionInput {
                approval_id: event.approval_id.clone(),
                decision,
                item_id: item_id.map(str::to_string),
                allow_terminal: Some(allow_terminal),
                clear_after_seconds: None,
            },
            self.allowances.revision(),
            self.presence
                .require(self.vault.state.session_epoch())
                .is_ok(),
        )
    }

    fn allow(&self, allow_terminal: bool) {
        let event = self.pending();
        self.decide(&event, CliDecisionKind::Allow, None, allow_terminal)
            .expect("allowed");
    }

    fn deny(&self) {
        let event = self.pending();
        self.decide(&event, CliDecisionKind::Deny, None, false)
            .expect("denied");
    }

    fn lock(&self, effects: &FakeEffects<'_>) {
        lock_and_notify(&self.vault.state, effects).expect("locked");
    }
}

fn wait_for(host: &FakeHost, event: &str) {
    let until = Instant::now() + Duration::from_secs(5);
    while !host.events().iter().any(|seen| seen == event) {
        assert!(Instant::now() < until, "{event} never happened");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn id(n: u8) -> String {
    format!("{n:02x}").repeat(16)
}

fn request(n: u8, value: serde_json::Value) -> Vec<u8> {
    let mut value = value;
    value["version"] = serde_json::json!(1);
    value["requestId"] = serde_json::json!(id(n));
    serde_json::to_vec(&value).expect("encodes")
}

fn get(n: u8, field: Option<&str>, copy: bool) -> Vec<u8> {
    let mut value = serde_json::json!({ "type": "get", "item": "northwind MAIL " });
    if let Some(field) = field {
        value["field"] = serde_json::json!(field);
    }
    if copy {
        value["copy"] = serde_json::json!(true);
    }
    request(n, value)
}

fn terminal(leader_started: u64) -> TerminalOrigin {
    TerminalOrigin {
        key: Some(TerminalKey::controlling(34_819, 4_101, leader_started)),
        device: Some("pts/3".to_string()),
        program: Some(UnverifiedProgram::reported("bash".to_string())),
        remote: false,
    }
}

fn error_code(replies: &[CliReply]) -> Option<CliErrorCode> {
    replies.last().and_then(CliReply::error_code)
}

fn wire(replies: &[CliReply]) -> String {
    replies
        .iter()
        .map(|reply| String::from_utf8(reply.to_bytes().expect("encodes").to_vec()).expect("utf8"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn allow_terminal_for_five_minutes(harness: &Harness, origin: &TerminalOrigin) {
    let (replies, _) = harness.run_with(&get(200, Some("username"), false), origin, |_, _| {
        harness.allow(true)
    });
    assert_eq!(
        replies
            .last()
            .and_then(|reply| reply.value.clone())
            .as_deref(),
        Some("casey@northwind.example")
    );
}

fn record_entries(harness: &Harness) -> Vec<super::release_record::ReleaseEntryView> {
    release_record_page_in_state(
        &harness.vault.state,
        ReleaseRecordQuery {
            limit: Some(1_000),
            ..ReleaseRecordQuery::default()
        },
    )
    .expect("record page")
    .entries
}

#[test]
fn malformed_oversized_and_empty_requests_are_refused_as_invalid() {
    let harness = Harness::new();
    let origin = terminal(100);
    for payload in [
        b"not json".to_vec(),
        Vec::new(),
        vec![b' '; MAX_CLI_REQUEST_BYTES + 1],
        request(
            1,
            serde_json::json!({ "type": "get", "item": "Northwind mail", "origin": "https://northwind.example" }),
        ),
    ] {
        let replies = harness.run(&payload, &origin);
        assert_eq!(replies.len(), 1);
        assert_eq!(error_code(&replies), Some(CliErrorCode::Invalid));
    }
    assert!(harness.approvals.pending_request().is_none());
}

#[test]
fn a_replayed_request_id_is_stale() {
    let harness = Harness::new();
    let origin = terminal(100);
    let (first, _) = harness.run_with(&get(2, None, false), &origin, |_, _| harness.deny());
    assert_eq!(error_code(&first), Some(CliErrorCode::Cancelled));

    let replayed = harness.run(&get(2, None, false), &origin);
    assert_eq!(error_code(&replayed), Some(CliErrorCode::Stale));
    assert!(harness.approvals.pending_request().is_none());
}

#[test]
fn a_second_request_while_one_is_pending_is_busy_at_once() {
    let harness = Harness::new();
    let origin = terminal(100);
    let (first, _) = harness.run_with(&get(3, None, false), &origin, |_, _| {
        harness.pending();
        let second = harness.run(&get(4, None, false), &origin);
        assert_eq!(second.len(), 1);
        assert_eq!(error_code(&second), Some(CliErrorCode::Busy));
        harness.deny();
    });
    assert_eq!(error_code(&first), Some(CliErrorCode::Cancelled));
}

#[test]
fn a_request_while_locked_waits_for_the_unlock_and_then_still_asks() {
    let harness = Harness::new();
    let origin = terminal(100);
    grant(&harness.vault, &harness.presence);
    harness.lock(&harness.effects());

    let (replies, events) =
        harness.run_with(&get(5, Some("password"), false), &origin, |host, _| {
            wait_for(host, "unlockRequested");
            assert!(harness.approvals.pending_request().is_none());
            harness.vault.reopen();
            let event = harness.pending();
            assert_eq!(event.candidates.len(), 1);
            harness.deny();
        });

    assert_eq!(replies[0], CliReply::waiting(&id(5), WaitReason::Unlock));
    assert_eq!(replies[1], CliReply::waiting(&id(5), WaitReason::Approval));
    assert_eq!(error_code(&replies), Some(CliErrorCode::Cancelled));
    assert!(events.contains(&"unlockEnded:unlocked".to_string()));
    assert!(events.contains(&"unlockAsks:password:false".to_string()));
    assert!(!wire(&replies).contains(CANARY));
}

fn unlock_for_real(harness: &Harness, effects: &FakeEffects<'_>) {
    unlock_vault_in_state(
        &harness.vault.state,
        &harness.presence,
        effects,
        Zeroizing::new("fictional master password".to_string()),
    )
    .expect("unlocked");
}

#[test]
fn a_hidden_value_asked_for_while_locked_needs_the_master_password_after_the_unlock() {
    let harness = Harness::new();
    let origin = terminal(100);
    harness.lock(&harness.effects());

    let (replies, _) = harness.run_with(
        &get(160, Some("password"), false),
        &origin,
        |host, effects| {
            wait_for(host, "unlockRequested");
            unlock_for_real(&harness, effects);
            assert!(harness
                .presence
                .require(harness.vault.state.session_epoch())
                .is_ok());
            let event = harness.pending();
            assert!(event.needs_presence);
            assert!(event.field_hidden);
            harness
                .decide(&event, CliDecisionKind::Allow, None, false)
                .expect("allowed without the password");
        },
    );
    assert_eq!(error_code(&replies), Some(CliErrorCode::Cancelled));
    assert!(!wire(&replies).contains(CANARY));
    let entries = record_entries(&harness);
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].kind, EntryKind::TerminalRead);
    assert_eq!(entries[0].outcome, Outcome::Withdrawn);
}

#[test]
fn a_hidden_value_asked_for_while_locked_is_released_after_a_fresh_password_check() {
    let harness = Harness::new();
    let origin = terminal(100);
    grant(&harness.vault, &harness.presence);
    harness.lock(&harness.effects());

    let (replies, _) = harness.run_with(
        &get(161, Some("password"), false),
        &origin,
        |host, effects| {
            wait_for(host, "unlockRequested");
            unlock_for_real(&harness, effects);
            let event = harness.pending();
            assert!(event.needs_presence);
            grant(&harness.vault, &harness.presence);
            harness
                .decide(&event, CliDecisionKind::Allow, None, false)
                .expect("allowed after the password");
        },
    );
    assert_eq!(
        replies.last(),
        Some(&CliReply::value(&id(161), CANARY, true))
    );
}

#[test]
fn a_visible_field_asked_for_while_locked_needs_no_password_after_the_unlock() {
    let harness = Harness::new();
    let origin = terminal(100);
    harness.lock(&harness.effects());

    let (replies, _) = harness.run_with(
        &get(162, Some("username"), false),
        &origin,
        |host, effects| {
            wait_for(host, "unlockRequested");
            unlock_for_real(&harness, effects);
            let event = harness.pending();
            assert!(!event.needs_presence);
            harness
                .decide(&event, CliDecisionKind::Allow, None, false)
                .expect("allowed");
        },
    );
    assert_eq!(
        replies
            .last()
            .and_then(|reply| reply.value.clone())
            .as_deref(),
        Some("casey@northwind.example")
    );
}

#[test]
fn a_request_made_while_unlocked_still_uses_the_unlock_grant() {
    let harness = Harness::new();
    let effects = harness.effects();
    harness.lock(&effects);
    unlock_for_real(&harness, &effects);

    let (replies, _) = harness.run_with(
        &get(163, Some("password"), false),
        &terminal(100),
        |_, _| {
            let event = harness.pending();
            assert!(!event.needs_presence);
            harness.allow(false);
        },
    );
    assert_eq!(
        replies.last(),
        Some(&CliReply::value(&id(163), CANARY, true))
    );
}

#[test]
fn an_unlock_that_never_comes_ends_at_the_deadline() {
    let mut harness = Harness::new();
    harness.unlock_timeout = Duration::from_millis(150);
    harness.lock(&harness.effects());

    let replies = harness.run(&get(6, Some("password"), false), &terminal(100));

    assert_eq!(replies.len(), 2);
    assert_eq!(replies[0], CliReply::waiting(&id(6), WaitReason::Unlock));
    assert_eq!(error_code(&replies), Some(CliErrorCode::Timeout));
}

#[test]
fn a_lock_between_the_unlock_and_the_answer_is_stale() {
    let harness = Harness::new();
    harness.lock(&harness.effects());

    let (replies, events) = harness.run_with(
        &get(7, Some("username"), false),
        &terminal(100),
        |host, effects| {
            wait_for(host, "unlockRequested");
            harness.vault.reopen();
            harness.pending();
            harness.lock(effects);
        },
    );

    assert_eq!(error_code(&replies), Some(CliErrorCode::Stale));
    assert!(events.contains(&"approvalCancelled:vaultChanged".to_string()));
    assert!(harness.approvals.pending_request().is_none());
}

#[test]
fn a_lock_during_a_pending_approval_is_stale_and_its_decision_expires() {
    let harness = Harness::new();
    let mut late_event = None;
    let (replies, _) = harness.run_with(
        &get(8, Some("username"), false),
        &terminal(100),
        |_, effects| {
            let event = harness.pending();
            harness.lock(effects);
            late_event = Some(event);
        },
    );
    assert_eq!(error_code(&replies), Some(CliErrorCode::Stale));
    let late_event = late_event.expect("an approval was shown");
    assert_eq!(
        harness.decide(&late_event, CliDecisionKind::Allow, None, false),
        Err("approvalExpired")
    );
}

#[test]
fn a_denial_sent_after_a_lock_is_a_lock_and_does_not_turn_the_next_request_away() {
    let harness = Harness::new();
    let origin = terminal(100);
    let (replies, events) =
        harness.run_with(&get(9, Some("username"), false), &origin, |_, effects| {
            let event = harness.pending();
            harness.lock(effects);
            let _ = harness.decide(&event, CliDecisionKind::Deny, None, false);
        });
    assert_eq!(error_code(&replies), Some(CliErrorCode::Stale));
    assert!(events.contains(&"approvalCancelled:vaultChanged".to_string()));

    harness.vault.reopen();
    let (replies, events) = harness.run_with(&get(10, Some("username"), false), &origin, |_, _| {
        harness.allow(false)
    });
    assert!(events.contains(&"approvalRequested".to_string()));
    assert_eq!(
        replies
            .last()
            .and_then(|reply| reply.value.clone())
            .as_deref(),
        Some("casey@northwind.example")
    );
}

#[test]
fn an_allowance_skips_the_click_and_lists_the_request() {
    let harness = Harness::new();
    let origin = terminal(100);
    allow_terminal_for_five_minutes(&harness, &origin);

    let replies = harness.run(&get(9, Some("Member number"), false), &origin);

    assert_eq!(replies.len(), 1);
    assert_eq!(
        replies[0],
        CliReply::value(&id(9), "fictional-member-4471", false)
    );
    let listed = harness.allowances.list(harness.vault.state.session_epoch());
    assert_eq!(listed.allowances.len(), 1);
    assert_eq!(listed.requests.len(), 1);
    assert_eq!(listed.requests[0].field.as_deref(), Some("Member number"));
    assert_eq!(listed.requests[0].terminal, "pts/3");
}

fn assert_needs_a_new_approval(harness: &Harness, origin: &TerminalOrigin, n: u8) {
    let (replies, _) = harness.run_with(&get(n, Some("username"), false), origin, |_, _| {
        let event = harness.pending();
        assert!(!event.allowed);
        harness.deny();
    });
    assert_eq!(error_code(&replies), Some(CliErrorCode::Cancelled));
}

#[test]
fn an_allowance_used_after_a_lock_and_unlock_needs_a_new_approval() {
    let harness = Harness::new();
    let origin = terminal(100);
    allow_terminal_for_five_minutes(&harness, &origin);

    harness.lock(&harness.effects());
    harness.vault.reopen();

    assert_needs_a_new_approval(&harness, &origin, 10);
    assert!(harness
        .allowances
        .list(harness.vault.state.session_epoch())
        .requests
        .is_empty());
}

#[test]
fn the_clearing_on_lock_alone_ends_an_allowance() {
    let harness = Harness::without_allowance_epoch_check();
    let origin = terminal(100);
    allow_terminal_for_five_minutes(&harness, &origin);

    let effects = harness.effects();
    harness.lock(&effects);
    harness.vault.reopen();

    assert!(effects.calls().contains(&Effect::ForgetTerminalAllowances));
    assert_needs_a_new_approval(&harness, &origin, 11);
}

#[test]
fn the_epoch_check_alone_ends_an_allowance_when_the_vault_changes_without_a_lock() {
    let harness = Harness::new();
    let origin = terminal(100);
    allow_terminal_for_five_minutes(&harness, &origin);

    harness.vault.reopen();

    assert_needs_a_new_approval(&harness, &origin, 12);
}

#[test]
fn a_save_in_the_window_ends_an_allowance() {
    let harness = Harness::new();
    let origin = terminal(100);
    allow_terminal_for_five_minutes(&harness, &origin);

    super::logins::save_login_in_state(
        &harness.vault.state,
        &crate::release::ReleasePresence::default(),
        crate::test_support::login_input(None, "https://contoso.example", "fictional-other"),
    )
    .expect("saved in the window");

    assert_needs_a_new_approval(&harness, &origin, 140);
}

#[test]
fn a_favourite_change_in_the_window_ends_an_allowance() {
    let harness = Harness::new();
    let origin = terminal(100);
    allow_terminal_for_five_minutes(&harness, &origin);

    harness
        .vault
        .change_items(
            &["fictional-login"],
            super::logins::BulkItemChange::Favourite(true),
        )
        .expect("favourite set");

    assert_needs_a_new_approval(&harness, &origin, 141);
}

#[test]
fn an_allowance_ends_after_five_minutes_and_with_its_session_leader() {
    let clock = FakeClock::new();
    let allowances = TerminalAllowances::with_clock(clock.clone());
    let origin = terminal(100);
    assert!(allowances.grant(&origin, 4, allowances.revision()));
    clock.advance(ALLOWANCE_TTL - Duration::from_secs(1));
    assert!(allowances.covers(&origin, 4));
    assert!(!allowances.covers(&terminal(101), 4));
    clock.advance(Duration::from_secs(1));
    assert!(!allowances.covers(&origin, 4));

    let other_vault = TerminalAllowances::with_clock(clock.clone());
    assert!(other_vault.grant(&origin, 4, other_vault.revision()));
    assert!(!other_vault.covers(&origin, 5));
}

#[test]
fn a_request_with_no_terminal_never_offers_or_uses_an_allowance() {
    let harness = Harness::new();
    let origin = TerminalOrigin::without_terminal();
    assert!(!harness
        .allowances
        .grant(&origin, harness.vault.state.session_epoch(), 0));

    let (replies, _) = harness.run_with(&get(13, Some("username"), false), &origin, |_, _| {
        let event = harness.pending();
        assert!(!event.can_allow_terminal);
        assert_eq!(event.terminal, None);
        harness
            .decide(&event, CliDecisionKind::Allow, None, true)
            .expect("allowed");
    });
    assert_eq!(
        replies
            .last()
            .and_then(|reply| reply.value.clone())
            .as_deref(),
        Some("casey@northwind.example")
    );
    assert!(harness
        .allowances
        .list(harness.vault.state.session_epoch())
        .allowances
        .is_empty());
    assert_needs_a_new_approval(&harness, &origin, 14);
}

#[test]
fn an_allowance_with_lapsed_presence_asks_for_the_master_password_and_a_denial_cancels() {
    let harness = Harness::new();
    let origin = terminal(100);
    allow_terminal_for_five_minutes(&harness, &origin);

    let (replies, _) = harness.run_with(&get(15, Some("password"), false), &origin, |_, _| {
        let event = harness.pending();
        assert!(event.allowed);
        assert!(event.needs_presence);
        assert!(event.field_hidden);
        harness.deny();
    });

    assert_eq!(error_code(&replies), Some(CliErrorCode::Cancelled));
    assert!(!wire(&replies).contains(CANARY));
}

#[test]
fn an_approval_without_presence_still_releases_no_hidden_value() {
    let harness = Harness::new();
    let (replies, _) =
        harness.run_with(&get(16, Some("password"), false), &terminal(100), |_, _| {
            let event = harness.pending();
            assert_eq!(
                harness.decide(&event, CliDecisionKind::Allow, None, false),
                Err(super::cli_broker::PRESENCE_NEEDED)
            );
            harness
                .approvals
                .decide_as_confirmed(
                    CliDecisionInput {
                        approval_id: event.approval_id.clone(),
                        decision: CliDecisionKind::Allow,
                        item_id: None,
                        allow_terminal: None,
                        clear_after_seconds: None,
                    },
                    harness.allowances.revision(),
                    true,
                )
                .expect("a window that claims presence");
        });
    assert_eq!(error_code(&replies), Some(CliErrorCode::Cancelled));
    assert!(!wire(&replies).contains(CANARY));
    let entries = record_entries(&harness);
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].kind, EntryKind::TerminalRead);
    assert_eq!(entries[0].outcome, Outcome::Withdrawn);
}

#[test]
fn presence_without_an_allowance_still_shows_the_approval_and_the_release_is_recorded() {
    let harness = Harness::new();
    grant(&harness.vault, &harness.presence);
    let (replies, _) =
        harness.run_with(&get(17, Some("password"), false), &terminal(100), |_, _| {
            let event = harness.pending();
            assert!(!event.needs_presence);
            assert!(!event.allowed);
            harness.allow(false);
        });

    assert_eq!(
        replies.last(),
        Some(&CliReply::value(&id(17), CANARY, true))
    );
    let entries = record_entries(&harness);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].kind, EntryKind::TerminalRead);
    assert_eq!(entries[0].outcome, Outcome::Released);
    assert_eq!(entries[0].host.as_deref(), Some("terminal"));
    assert_eq!(entries[0].item_id.as_deref(), Some("fictional-login"));
}

#[test]
fn a_copied_value_never_crosses_the_channel_and_is_recorded_as_a_copy() {
    let harness = Harness::new();
    grant(&harness.vault, &harness.presence);
    let effects_calls = Mutex::new(Vec::new());
    let (replies, _) = harness.run_with(
        &get(18, Some("password"), true),
        &terminal(100),
        |_, effects| {
            harness.allow(false);
            let until = Instant::now() + Duration::from_secs(5);
            while !effects
                .calls()
                .iter()
                .any(|call| matches!(call, Effect::CopySecret { .. }))
            {
                assert!(Instant::now() < until);
                std::thread::sleep(Duration::from_millis(5));
            }
            *effects_calls.lock().expect("calls") = effects.calls();
        },
    );

    assert_eq!(replies.last(), Some(&CliReply::copied(&id(18), Some(30))));
    assert!(!wire(&replies).contains(CANARY));
    assert!(effects_calls
        .lock()
        .expect("calls")
        .contains(&Effect::CopySecret {
            value: CANARY.to_string(),
            clear_after_ms: Some(30_000),
        }));
    let entries = record_entries(&harness);
    assert_eq!(entries[0].kind, EntryKind::TerminalCopy);
    assert_eq!(entries[0].host.as_deref(), Some("terminal"));
}

#[test]
fn a_whole_item_names_hidden_fields_without_their_values() {
    let harness = Harness::new();
    let (replies, _) = harness.run_with(&get(19, None, false), &terminal(100), |_, _| {
        harness.allow(false)
    });
    let item = replies.last().expect("an item reply");
    assert_eq!(item.reply_type, CliReplyType::Item);
    let fields = item.fields.clone().expect("fields");
    let password = fields
        .iter()
        .find(|field| field.name == "password")
        .expect("password listed");
    assert!(password.hidden);
    assert_eq!(password.value, None);
    assert!(fields
        .iter()
        .any(|field| field.name == "Security answer" && field.hidden));
    assert!(!wire(&replies).contains(CANARY));
    assert!(!wire(&replies).contains(RFC_KEY));
}

#[test]
fn not_found_arrives_only_after_the_person_saw_it() {
    let harness = Harness::new();
    let origin = terminal(100);
    let missing = request(20, serde_json::json!({ "type": "get", "item": "Northwnd" }));
    let (replies, _) = harness.run_with(&missing, &origin, |host, _| {
        let event = harness.pending();
        assert_eq!(event.not_found.as_deref(), Some("Northwnd"));
        assert!(event.candidates.is_empty());
        assert!(!event.can_allow_terminal);
        assert!(host
            .sent()
            .iter()
            .all(|reply| reply.reply_type == CliReplyType::Waiting));
        harness
            .decide(&event, CliDecisionKind::Dismiss, None, false)
            .expect("dismissed");
    });
    assert_eq!(error_code(&replies), Some(CliErrorCode::NotFound));
    harness.clock.advance(COOLING_FIRST);

    allow_terminal_for_five_minutes(&harness, &origin);
    let missing = request(21, serde_json::json!({ "type": "get", "item": "Northwnd" }));
    assert_eq!(
        error_code(&harness.run(&missing, &origin)),
        Some(CliErrorCode::NotFound)
    );
}

#[test]
fn a_field_the_item_does_not_have_offers_only_a_notice() {
    let harness = Harness::new();
    let origin = terminal(100);
    let (replies, _) = harness.run_with(&get(28, Some("Recovery PIN"), false), &origin, |_, _| {
        let event = harness.pending();
        assert!(event.missing_field);
        assert!(event.not_found.is_none());
        assert!(!event.can_allow_terminal);
        assert_eq!(event.candidates.len(), 1);
        assert!(event.candidates[0].field_name.is_none());
        harness
            .decide(&event, CliDecisionKind::Allow, None, true)
            .expect("only dismissed");
    });
    assert_eq!(error_code(&replies), Some(CliErrorCode::NoField));
    assert!(harness
        .allowances
        .list(harness.vault.state.session_epoch())
        .allowances
        .is_empty());

    let (replies, events) = harness.run_with(&get(29, Some("username"), false), &origin, |_, _| {
        let event = harness.pending();
        assert!(!event.missing_field);
        harness.allow(false);
    });
    assert!(events.contains(&"approvalRequested".to_string()));
    assert_eq!(
        replies
            .last()
            .and_then(|reply| reply.value.clone())
            .as_deref(),
        Some("casey@northwind.example")
    );
}

#[test]
fn one_dismissed_name_the_vault_lacks_is_forgiven_but_a_run_of_them_waits() {
    let harness = Harness::new();
    let origin = terminal(100);
    let missing = |n: u8| request(n, serde_json::json!({ "type": "get", "item": "Northwnd" }));
    let dismiss = || {
        let event = harness.pending();
        harness
            .decide(&event, CliDecisionKind::Dismiss, None, false)
            .expect("dismissed");
    };

    let (replies, _) = harness.run_with(&missing(22), &origin, |_, _| dismiss());
    assert_eq!(error_code(&replies), Some(CliErrorCode::NotFound));
    let (replies, events) = harness.run_with(&missing(23), &origin, |_, _| dismiss());
    assert!(events.contains(&"approvalRequested".to_string()));
    assert_eq!(error_code(&replies), Some(CliErrorCode::NotFound));
    let (replies, events) = harness.run_with(&missing(24), &origin, |_, _| {});
    assert_eq!(error_message(&replies).as_deref(), Some(COOLING_MESSAGE));
    assert!(events.is_empty());

    harness.clock.advance(COOLING_FIRST);
    let (_, _) = harness.run_with(&get(25, Some("username"), false), &origin, |_, _| {
        harness.allow(false)
    });
    let (replies, _) = harness.run_with(&missing(26), &origin, |_, _| dismiss());
    assert_eq!(error_code(&replies), Some(CliErrorCode::NotFound));
    let (_, events) = harness.run_with(&get(27, Some("username"), false), &origin, |_, _| {
        harness.allow(false)
    });
    assert!(events.contains(&"approvalRequested".to_string()));
}

#[test]
fn several_matches_open_the_chooser_and_refuse_an_item_it_did_not_offer() {
    let harness = Harness::new();
    let origin = terminal(100);
    harness.vault.seed(|payload| {
        let mut twin = VaultEntry::default();
        twin.id = "fictional-twin".to_string();
        twin.title = "Northwind Mail".to_string();
        twin.username = "robin@northwind.example".to_string();
        payload.entries.push(twin);
        let mut other = VaultEntry::default();
        other.id = "fictional-other".to_string();
        other.title = "Contoso".to_string();
        payload.entries.push(other);
    });
    allow_terminal_for_five_minutes_on(&harness, &origin);

    let (replies, _) = harness.run_with(&get(22, Some("username"), false), &origin, |_, _| {
        let event = harness.pending();
        assert_eq!(event.candidates.len(), 2);
        assert!(event.allowed);
        assert_eq!(
            harness.decide(
                &event,
                CliDecisionKind::Allow,
                Some("fictional-other"),
                false
            ),
            Err("selectionNotOffered")
        );
    });
    assert_eq!(error_code(&replies), Some(CliErrorCode::Cancelled));
    harness.clock.advance(COOLING_FIRST);

    let (replies, _) = harness.run_with(&get(23, Some("username"), false), &origin, |_, _| {
        let event = harness.pending();
        harness
            .decide(
                &event,
                CliDecisionKind::Allow,
                Some("fictional-twin"),
                false,
            )
            .expect("chosen");
    });
    assert_eq!(
        replies
            .last()
            .and_then(|reply| reply.value.clone())
            .as_deref(),
        Some("robin@northwind.example")
    );
}

fn shown_fields(harness: &Harness, n: u8, field: &str) -> Vec<(String, Option<String>, bool)> {
    let mut shown = Vec::new();
    harness.run_with(&get(n, Some(field), false), &terminal(100), |_, _| {
        let event = harness.pending();
        assert_eq!(event.field.as_deref(), Some(field));
        shown = event
            .candidates
            .iter()
            .map(|candidate| {
                (
                    candidate.id.clone(),
                    candidate.field_name.clone(),
                    candidate.field_hidden,
                )
            })
            .collect();
        harness.deny();
    });
    harness.clock.advance(Duration::from_secs(301));
    shown
}

#[test]
fn the_approval_names_the_field_the_vault_resolved_not_the_spelling_asked_for() {
    let harness = Harness::new();
    let one = |n, field| shown_fields(&harness, n, field)[0].clone();
    assert_eq!(
        one(150, "field:1"),
        (
            "fictional-login".to_string(),
            Some("Security answer".to_string()),
            true
        )
    );
    assert_eq!(
        one(151, "PASSWORD"),
        (
            "fictional-login".to_string(),
            Some("Password".to_string()),
            true
        )
    );
    assert_eq!(
        one(152, "member NUMBER"),
        (
            "fictional-login".to_string(),
            Some("Member number".to_string()),
            false
        )
    );
    assert_eq!(
        one(153, "username"),
        (
            "fictional-login".to_string(),
            Some("Username".to_string()),
            false
        )
    );
    assert_eq!(
        one(154, "Nothing like it"),
        ("fictional-login".to_string(), None, false)
    );
}

#[test]
fn the_chooser_names_the_resolved_field_for_each_item() {
    let harness = Harness::new();
    harness.vault.seed(|payload| {
        let mut twin = VaultEntry::default();
        twin.id = "fictional-twin".to_string();
        twin.title = "Northwind Mail".to_string();
        twin.custom_fields = vec![CustomFieldEntry {
            label: "Recovery PIN".to_string(),
            value: "fictional-pin".to_string(),
            kind: "secret".to_string(),
        }];
        payload.entries.push(twin);
    });
    let mut shown = shown_fields(&harness, 155, "field:0");
    shown.sort();
    assert_eq!(
        shown,
        vec![
            (
                "fictional-login".to_string(),
                Some("Member number".to_string()),
                false
            ),
            (
                "fictional-twin".to_string(),
                Some("Recovery PIN".to_string()),
                true
            ),
        ]
    );
}

fn allow_terminal_for_five_minutes_on(harness: &Harness, origin: &TerminalOrigin) {
    let by_id = request(
        201,
        serde_json::json!({ "type": "get", "item": "fictional-login", "field": "username" }),
    );
    harness.run_with(&by_id, origin, |_, _| harness.allow(true));
    assert!(harness
        .allowances
        .covers(origin, harness.vault.state.session_epoch()));
}

#[test]
fn a_closed_terminal_ends_the_approval_without_an_answer() {
    let harness = Harness::new();
    let (replies, events) = harness.run_with(
        &get(24, Some("username"), false),
        &terminal(100),
        |host, _| {
            wait_for(host, "approvalRequested");
            host.gone.store(true, Ordering::SeqCst);
        },
    );
    assert_eq!(
        replies,
        vec![CliReply::waiting(&id(24), WaitReason::Approval)]
    );
    assert!(events.contains(&"approvalCancelled:connectionClosed".to_string()));
    assert!(harness.approvals.pending_request().is_none());
    assert!(!harness.slot.is_taken());
}

#[test]
fn a_program_that_leaves_while_an_answer_is_checked_still_starts_the_back_off() {
    for leaves_after_confirming in [false, true] {
        let harness = Harness::new();
        let (_, events) = harness.run_with(
            &get(24, Some("username"), false),
            &terminal(100),
            |host, effects| {
                let event = harness.pending();
                harness.approvals.window_focus_changed(true);
                harness.clock.advance(Duration::from_secs(1));
                let asked = AtomicBool::new(false);
                let connected = || {
                    let waiting = harness
                        .approvals
                        .is_waiting_for_confirmation(&event.approval_id);
                    leaves_after_confirming && (waiting || !asked.load(Ordering::SeqCst)) && {
                        asked.fetch_or(waiting, Ordering::SeqCst);
                        true
                    }
                };
                let answer = resolve_connected_request(
                    &harness.approvals,
                    effects,
                    CliDecisionInput {
                        approval_id: event.approval_id.clone(),
                        decision: CliDecisionKind::Allow,
                        item_id: None,
                        allow_terminal: Some(false),
                        clear_after_seconds: None,
                    },
                    &|| harness.allowances.revision(),
                    &|| true,
                    &connected,
                );
                assert_eq!(asked.load(Ordering::SeqCst), leaves_after_confirming);
                assert_eq!(answer, Ok(ApprovalAnswer::Declined));
                host.gone.store(true, Ordering::SeqCst);
            },
        );
        assert!(
            events.contains(&"approvalCancelled:connectionClosed".to_string()),
            "{leaves_after_confirming}: {events:?}"
        );
        assert!(harness.approvals.start(&id(25)).is_err());
    }
}

#[test]
fn an_unanswered_approval_times_out() {
    let harness = Harness::new();
    harness
        .approvals
        .shorten_approval_timeout(Duration::from_millis(150));
    let (replies, events) =
        harness.run_with(&get(25, Some("username"), false), &terminal(100), |_, _| {});
    assert_eq!(error_code(&replies), Some(CliErrorCode::Timeout));
    assert!(events.contains(&"approvalCancelled:expired".to_string()));
}

fn browser_origin() -> NormalizedOrigin {
    NormalizedOrigin::from_request("https://northwind.example").expect("origin")
}

fn error_message(replies: &[CliReply]) -> Option<String> {
    replies.last().and_then(|reply| reply.message.clone())
}

const BROWSER_WATCHDOG: Duration = Duration::from_secs(10);

fn finished_or_shown(host: &FakeHost) {
    let until = Instant::now() + Duration::from_secs(5);
    while !host
        .events()
        .iter()
        .any(|event| event == "approvalRequested")
        && !host
            .sent()
            .iter()
            .any(|reply| reply.reply_type == CliReplyType::Error)
    {
        assert!(
            Instant::now() < until,
            "the request neither ended nor asked"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_browser_approval_makes_the_tool_busy_and_takes_the_slot_from_a_tool_approval() {
    let harness = Harness::new();
    let browser = BrowserFillState::sharing(harness.slot.clone());
    let epoch = harness.vault.state.session_epoch();
    let held = browser
        .begin("fill-1", browser_origin(), epoch, ApprovalRequest::Create)
        .expect("a browser approval");

    let (replies, events) =
        harness.run_with(&get(26, Some("username"), false), &terminal(100), |_, _| {});
    assert_eq!(error_code(&replies), Some(CliErrorCode::Busy));
    assert!(!events.contains(&"approvalRequested".to_string()));
    browser.revoke(&held.0);

    let mut browser_wait = Duration::ZERO;
    let (replies, events) = harness.run_with(
        &get(27, Some("username"), false),
        &terminal(100),
        |host, _| {
            wait_for(host, "approvalRequested");
            let shown = harness.pending();
            let started = Instant::now();
            let preempting = browser
                .begin("fill-2", browser_origin(), epoch, ApprovalRequest::Create)
                .expect("the browser goes first");
            browser_wait = started.elapsed();
            assert!(harness.approvals.pending_request().is_none());
            assert_eq!(
                harness.decide(&shown, CliDecisionKind::Allow, None, false),
                Err("approvalExpired")
            );
            browser.revoke(&preempting.0);
        },
    );
    assert!(browser_wait < BROWSER_WATCHDOG, "{browser_wait:?}");
    assert_eq!(error_code(&replies), Some(CliErrorCode::Busy));
    assert_eq!(
        error_message(&replies).as_deref(),
        Some("Sesame set this request aside to answer your browser. Try again shortly.")
    );
    assert!(events.contains(&"approvalCancelled:preempted".to_string()));
    assert!(!wire(&replies).contains("casey@northwind.example"));
    assert!(!harness.slot.is_taken());
}

#[test]
fn a_loop_of_tool_requests_never_holds_up_the_browser_and_stops_raising_the_window() {
    let harness = Harness::new();
    let browser = BrowserFillState::sharing(harness.slot.clone());
    let epoch = harness.vault.state.session_epoch();
    let mut shown = 0;
    let mut turned_away = 0;
    for n in 0..30_u8 {
        let mut browser_wait = Duration::ZERO;
        let (replies, events) = harness.run_with(
            &get(120 + n, Some("username"), false),
            &terminal(100),
            |host, _| {
                finished_or_shown(host);
                let started = Instant::now();
                let held = browser
                    .begin(
                        &format!("fill-loop-{n}"),
                        browser_origin(),
                        epoch,
                        ApprovalRequest::Create,
                    )
                    .expect("the browser is never turned away");
                browser_wait = started.elapsed();
                browser.revoke(&held.0);
            },
        );
        assert!(browser_wait < BROWSER_WATCHDOG, "{browser_wait:?}");
        assert_eq!(error_code(&replies), Some(CliErrorCode::Busy));
        if events.contains(&"approvalRequested".to_string()) {
            shown += 1;
        }
        if error_message(&replies).as_deref() == Some(COOLING_MESSAGE) {
            turned_away += 1;
            assert_eq!(replies.len(), 1);
            assert!(events.is_empty());
        }
    }
    assert_eq!(shown, 1);
    assert_eq!(turned_away, 29);
}

#[test]
fn a_loop_while_locked_stops_raising_the_window_after_a_hang_up() {
    let harness = Harness::new();
    harness.lock(&harness.effects());
    let (_, events) = harness.run_with(
        &get(160, Some("username"), false),
        &terminal(100),
        |host, _| {
            wait_for(host, "unlockRequested");
            host.gone.store(true, Ordering::SeqCst);
        },
    );
    assert!(events.contains(&"unlockEnded:connectionClosed".to_string()));

    for n in 161..170_u8 {
        let (replies, events) =
            harness.run_with(&get(n, Some("username"), false), &terminal(100), |_, _| {});
        assert_eq!(replies.len(), 1);
        assert_eq!(error_message(&replies).as_deref(), Some(COOLING_MESSAGE));
        assert!(events.is_empty());
    }
}

#[test]
fn a_denial_turns_requests_away_until_the_cooling_off_ends_and_an_approval_resets_it() {
    let harness = Harness::new();
    let origin = terminal(100);
    let ask = |n: u8| harness.run_with(&get(n, Some("username"), false), &origin, |_, _| {});
    let (replies, _) = harness.run_with(&get(170, Some("username"), false), &origin, |_, _| {
        harness.deny()
    });
    assert_eq!(error_code(&replies), Some(CliErrorCode::Cancelled));

    let (replies, events) = ask(171);
    assert_eq!(error_message(&replies).as_deref(), Some(COOLING_MESSAGE));
    assert!(events.is_empty());

    harness.clock.advance(COOLING_FIRST);
    let (replies, _) = harness.run_with(&get(172, Some("username"), false), &origin, |_, _| {
        harness.deny()
    });
    assert_eq!(error_code(&replies), Some(CliErrorCode::Cancelled));
    harness.clock.advance(COOLING_FIRST);
    let (replies, events) = ask(173);
    assert_eq!(error_message(&replies).as_deref(), Some(COOLING_MESSAGE));
    assert!(events.is_empty());

    harness.clock.advance(COOLING_FIRST);
    let (replies, events) =
        harness.run_with(&get(174, Some("username"), false), &origin, |_, _| {
            harness.allow(false)
        });
    assert!(events.contains(&"approvalRequested".to_string()));
    assert_eq!(
        replies
            .last()
            .and_then(|reply| reply.value.clone())
            .as_deref(),
        Some("casey@northwind.example")
    );

    let (replies, _) = harness.run_with(&get(175, Some("username"), false), &origin, |_, _| {
        harness.deny()
    });
    assert_eq!(error_code(&replies), Some(CliErrorCode::Cancelled));
    harness.clock.advance(COOLING_FIRST);
    let (replies, _) = harness.run_with(&get(176, Some("username"), false), &origin, |_, _| {
        harness.allow(false)
    });
    assert_eq!(
        replies
            .last()
            .and_then(|reply| reply.value.clone())
            .as_deref(),
        Some("casey@northwind.example")
    );
}

#[test]
fn a_failed_unlock_while_a_request_waits_answers_nothing_and_the_real_unlock_still_asks() {
    let harness = Harness::new();
    let origin = terminal(100);
    harness.lock(&harness.effects());

    let (replies, events) = harness.run_with(
        &get(180, Some("username"), false),
        &origin,
        |host, effects| {
            wait_for(host, "unlockRequested");
            assert!(unlock_vault_in_state(
                &harness.vault.state,
                &harness.presence,
                effects,
                Zeroizing::new("fictional wrong password".to_string()),
            )
            .is_err());
            std::thread::sleep(Duration::from_millis(100));
            assert!(harness.approvals.pending_request().is_none());
            assert_eq!(
                host.sent(),
                vec![CliReply::waiting(&id(180), WaitReason::Unlock)]
            );
            unlock_vault_in_state(
                &harness.vault.state,
                &harness.presence,
                effects,
                Zeroizing::new("fictional master password".to_string()),
            )
            .expect("unlocked");
            let event = harness.pending();
            assert!(!event.allowed);
            harness.deny();
        },
    );
    assert_eq!(error_code(&replies), Some(CliErrorCode::Cancelled));
    assert!(events.contains(&"unlockEnded:unlocked".to_string()));
    assert!(!wire(&replies).contains("casey@northwind.example"));
}

#[test]
fn a_browser_request_is_invalid_on_the_tool_channel_and_the_reverse() {
    let browser = serde_json::json!({
        "version": 1, "type": "capabilities", "requestId": id(28)
    });
    let refused =
        parse_request(&serde_json::to_vec(&browser).expect("encodes")).expect_err("refused");
    assert_eq!(refused.code, CliErrorCode::Invalid);
    let fill = serde_json::json!({
        "version": 5, "type": "fill", "requestId": "fill-5-1", "origin": "https://northwind.example"
    });
    assert!(parse_request(&serde_json::to_vec(&fill).expect("encodes")).is_err());

    let tool = serde_json::json!({
        "version": 1, "type": "get", "requestId": id(29), "item": "Northwind mail", "field": "password"
    });
    assert!(serde_json::from_value::<BrowserRequest>(tool.clone())
        .map(|request| request.validate())
        .unwrap_or(false)
        .eq(&false));
    let tool_list = serde_json::json!({ "version": 1, "type": "list", "requestId": id(30) });
    assert!(!serde_json::from_value::<BrowserRequest>(tool_list)
        .map(|request| request.validate())
        .unwrap_or(false));
}

#[test]
fn a_totp_request_returns_a_bounded_code_and_records_it() {
    let harness = Harness::new();
    let totp = request(
        31,
        serde_json::json!({ "type": "totp", "item": "Northwind mail" }),
    );
    let (replies, _) = harness.run_with(&totp, &terminal(100), |_, _| harness.allow(false));
    let reply = replies.last().expect("a reply");
    assert_eq!(reply.reply_type, CliReplyType::Totp);
    let code = reply.code.clone().expect("a code");
    assert!(code.len() <= 9 && code.bytes().all(|byte| byte.is_ascii_digit()));
    assert!(!wire(&replies).contains(RFC_KEY));
    let entries = record_entries(&harness);
    assert_eq!(entries[0].kind, EntryKind::TerminalCode);
    assert_eq!(entries[0].fields, vec![FieldKind::TwoFactorCode]);
    assert_eq!(entries[0].host.as_deref(), Some("terminal"));
}

#[test]
fn a_long_list_arrives_in_frames_that_each_fit() {
    let harness = Harness::new();
    harness.vault.seed(|payload| {
        for index in 0..400 {
            let mut entry = VaultEntry::default();
            entry.id = format!("fictional-{index:04}");
            entry.title = format!("Fictional service {index} {}", "x".repeat(300));
            payload.entries.push(entry);
        }
    });
    let list = request(32, serde_json::json!({ "type": "list" }));
    let (replies, _) = harness.run_with(&list, &terminal(100), |_, _| harness.allow(false));

    let frames: Vec<&CliReply> = replies
        .iter()
        .filter(|reply| reply.reply_type == CliReplyType::Items)
        .collect();
    assert!(frames.len() > 1);
    for reply in &replies {
        assert!(reply.to_bytes().expect("encodes").len() <= MAX_CLI_REPLY_BYTES);
    }
    let listed: usize = frames
        .iter()
        .map(|reply| reply.items.as_ref().map_or(0, Vec::len))
        .sum();
    assert_eq!(listed, 401);
    assert_eq!(
        replies.last().map(|reply| reply.reply_type),
        Some(CliReplyType::Done)
    );
}

#[test]
fn labels_with_control_characters_reach_the_tool_readable_distinct_and_matchable() {
    let harness = Harness::new();
    let origin = terminal(100);
    harness.vault.seed(|payload| {
        payload.entries[0].custom_fields = [
            ("Gate\tcode", "fictional-gate-tab"),
            ("Gate code", "fictional-gate-space"),
            ("Locker\u{1b}[31m", "fictional-locker"),
            ("Bad\u{2409}twin", "fictional-literal-picture"),
            ("Bad\ttwin", "fictional-real-tab"),
            ("Trailing\u{7f}", "fictional-delete"),
            ("Wide\u{9b}", "fictional-c1"),
        ]
        .into_iter()
        .map(|(label, value)| CustomFieldEntry {
            label: label.to_string(),
            value: value.to_string(),
            kind: "text".to_string(),
        })
        .collect();
    });

    let whole = get(210, None, false);
    let (replies, _) = harness.run_with(&whole, &origin, |_, _| harness.allow(false));
    let reply = replies.last().expect("an item reply").clone();
    let (request_id, command) = parse_request(&whole).expect("a valid request");
    let bytes = reply.to_bytes().expect("encodes");
    assert!(crate::cli_protocol::parse_reply(&bytes)
        .is_some_and(|parsed| parsed.answers(&request_id, &command)));
    let names: Vec<String> = reply
        .fields
        .as_ref()
        .expect("fields")
        .iter()
        .map(|field| field.name.clone())
        .collect();
    for expected in [
        "Gate\u{2409}code",
        "Gate code",
        "Locker\u{241b}[31m",
        "Bad\u{2409}twin",
        "field:4",
        "Trailing\u{2421}",
        "Wide\u{fffd}",
    ] {
        assert!(
            names.iter().any(|name| name == expected),
            "{expected} in {names:?}"
        );
    }
    let mut unique = names.clone();
    unique.sort_by_key(|name| name.to_lowercase());
    unique.dedup_by_key(|name| name.to_lowercase());
    assert_eq!(unique.len(), names.len());

    for (n, field, expected) in [
        (211, "Gate\u{2409}code", "fictional-gate-tab"),
        (212, "gate code", "fictional-gate-space"),
        (213, "Locker\u{241b}[31m", "fictional-locker"),
        (214, "Bad\u{2409}twin", "fictional-literal-picture"),
        (215, "field:4", "fictional-real-tab"),
    ] {
        let (replies, _) = harness.run_with(&get(n, Some(field), false), &origin, |_, _| {
            harness.allow(false)
        });
        assert_eq!(
            replies
                .last()
                .and_then(|reply| reply.value.clone())
                .as_deref(),
            Some(expected),
            "{field}"
        );
    }
}

const PREEMPTED: &str = "Sesame set this request aside to answer your browser. Try again shortly.";

fn northwind() -> CliCandidate {
    CliCandidate {
        id: "fictional-login".to_string(),
        kind: "login".to_string(),
        title: "Northwind mail".to_string(),
        ..CliCandidate::default()
    }
}

fn totp_request(n: u8, copy: bool) -> Vec<u8> {
    request(
        n,
        serde_json::json!({ "type": "totp", "item": "Northwind mail", "copy": copy }),
    )
}

#[test]
fn a_vault_change_after_the_approval_releases_nothing_from_the_newer_vault() {
    let harness = Harness::new();
    grant(&harness.vault, &harness.presence);
    let approved = harness.vault.state.session_epoch();
    let host = FakeHost::default();
    let effects = harness.effects();
    let context = harness.context(&host, &effects);
    let chosen = northwind();
    let requests = [
        get(220, Some("username"), false),
        get(221, None, false),
        get(222, Some("username"), true),
        get(223, Some("password"), false),
        get(224, Some("password"), true),
        totp_request(225, false),
        totp_request(226, true),
        request(227, serde_json::json!({ "type": "list" })),
    ];
    for payload in &requests {
        assert!(release_at(&context, payload, Some(&chosen), approved).is_ok());
    }
    let released = record_entries(&harness).len();

    super::logins::save_login_in_state(
        &harness.vault.state,
        &crate::release::ReleasePresence::default(),
        crate::test_support::login_input(None, "https://contoso.example", "fictional-other"),
    )
    .expect("saved in the window");
    grant(&harness.vault, &harness.presence);
    let copies_before = effects.calls().len();
    for payload in &requests {
        assert_eq!(
            release_at(&context, payload, Some(&chosen), approved).err(),
            Some(CliErrorCode::Stale)
        );
    }
    assert_eq!(effects.calls().len(), copies_before);
    assert_eq!(record_entries(&harness).len(), released);
}

#[test]
fn a_terminal_copy_reaches_the_clipboard_while_the_vault_cannot_lock() {
    let harness = Harness::new();
    grant(&harness.vault, &harness.presence);
    let epoch = harness.vault.state.session_epoch();
    let host = FakeHost::default();
    let effects = harness.effects().probing_copies(&harness.vault.state);
    let context = harness.context(&host, &effects);
    for payload in [
        get(230, Some("username"), true),
        get(231, Some("password"), true),
        totp_request(232, true),
    ] {
        release_at(&context, &payload, Some(&northwind()), epoch).expect("copied");
    }
    let probes: Vec<bool> = effects
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Effect::CopiedWhileSessionHeld(held) => Some(held),
            _ => None,
        })
        .collect();
    assert_eq!(probes, vec![true, true, true]);
}

#[test]
fn an_allowance_decided_before_forget_is_not_kept() {
    let harness = Harness::new();
    let origin = terminal(100);
    let (replies, _) = harness.run_with(&get(240, Some("username"), false), &origin, |_, _| {
        let event = harness.pending();
        let before_forget = harness.allowances.revision();
        harness.allowances.forget_all();
        harness.approvals.window_focus_changed(true);
        harness.clock.advance(Duration::from_secs(1));
        harness
            .approvals
            .decide_as_confirmed(
                CliDecisionInput {
                    approval_id: event.approval_id.clone(),
                    decision: CliDecisionKind::Allow,
                    item_id: None,
                    allow_terminal: Some(true),
                    clear_after_seconds: None,
                },
                before_forget,
                false,
            )
            .expect("allowed");
    });
    assert_eq!(
        replies
            .last()
            .and_then(|reply| reply.value.clone())
            .as_deref(),
        Some("casey@northwind.example")
    );
    let epoch = harness.vault.state.session_epoch();
    assert!(!harness.allowances.covers(&origin, epoch));

    allow_terminal_for_five_minutes(&harness, &origin);
    assert!(harness.allowances.covers(&origin, epoch));
}

#[test]
fn a_decision_after_the_browser_took_the_slot_releases_nothing() {
    let harness = Harness::new();
    let (replies, events) = harness.run_with(
        &get(250, Some("username"), false),
        &terminal(100),
        |_, _| {
            let event = harness.pending();
            let browser = harness.slot.take_for_browser_before_preempting();
            assert_eq!(
                harness.decide(&event, CliDecisionKind::Allow, None, false),
                Err("approvalExpired")
            );
            assert!(harness.slot.held_by_browser());
            drop(browser);
        },
    );
    assert_eq!(error_code(&replies), Some(CliErrorCode::Busy));
    assert_eq!(error_message(&replies).as_deref(), Some(PREEMPTED));
    assert!(events.contains(&"approvalCancelled:preempted".to_string()));
    assert!(!wire(&replies).contains("casey@northwind.example"));
}

#[test]
fn a_preemption_noticed_after_the_wait_still_answers_busy() {
    let harness = Harness::new();
    let browser = BrowserFillState::sharing(harness.slot.clone());
    let epoch = harness.vault.state.session_epoch();
    let host = HookedHost::default();
    *host.on_peer_check.lock().expect("hook") = Some(Box::new(|| {
        let held = browser
            .begin(
                "fill-late",
                browser_origin(),
                epoch,
                ApprovalRequest::Create,
            )
            .expect("the browser goes first");
        browser.revoke(&held.0);
    }));
    let (replies, events) = harness.run_hooked(
        &get(233, Some("username"), false),
        &terminal(100),
        &host,
        || {},
    );
    assert_eq!(error_code(&replies), Some(CliErrorCode::Busy));
    assert_eq!(error_message(&replies).as_deref(), Some(PREEMPTED));
    assert!(events.contains(&"approvalCancelled:preempted".to_string()));
}

#[test]
fn an_unlock_noticed_after_the_deadline_opens_no_approval() {
    let mut harness = Harness::new();
    harness.unlock_timeout = Duration::ZERO;
    harness
        .approvals
        .shorten_approval_timeout(Duration::from_millis(150));
    harness.lock(&harness.effects());
    let host = HookedHost::default();
    *host.on_unlock_request.lock().expect("hook") = Some(Box::new(|| harness.vault.reopen()));
    let (replies, events) = harness.run_hooked(
        &get(234, Some("username"), false),
        &terminal(100),
        &host,
        || {},
    );
    assert_eq!(error_code(&replies), Some(CliErrorCode::Timeout));
    assert!(events.contains(&"unlockEnded:expired".to_string()));
    assert!(!events.contains(&"approvalRequested".to_string()));
}

#[test]
fn an_allowed_request_that_fails_is_not_listed_as_answered() {
    let harness = Harness::new();
    let origin = terminal(100);
    allow_terminal_for_five_minutes(&harness, &origin);
    let epoch = harness.vault.state.session_epoch();

    let replies = harness.run(&get(235, Some("Nothing like it"), false), &origin);
    assert_eq!(error_code(&replies), Some(CliErrorCode::NoField));
    assert!(harness.allowances.list(epoch).requests.is_empty());

    let replies = harness.run(&get(236, Some("username"), false), &origin);
    assert_eq!(error_code(&replies), None);
    assert_eq!(harness.allowances.list(epoch).requests.len(), 1);
}

#[test]
fn an_allowed_terminal_copy_uses_the_clipboard_setting() {
    let harness = Harness::new();
    let origin = terminal(100);
    allow_terminal_for_five_minutes(&harness, &origin);
    assert!(!harness.approvals.set_clear_after_seconds(5));
    assert!(harness.approvals.set_clear_after_seconds(10));

    let host = FakeHost::default();
    let effects = harness.effects();
    harness.serve(&host, &effects, &totp_request(237, true), &origin);
    assert_eq!(
        host.sent().last(),
        Some(&CliReply::copied(&id(237), Some(10)))
    );
    assert!(effects.calls().iter().any(|call| matches!(
        call,
        Effect::CopySecret {
            clear_after_ms: Some(10_000),
            ..
        }
    )));
}

#[test]
fn reading_the_permissions_for_an_older_vault_keeps_a_newer_grant() {
    let clock = FakeClock::new();
    let allowances = TerminalAllowances::with_clock(clock);
    let origin = terminal(100);
    assert!(allowances.grant(&origin, 5, allowances.revision()));
    assert!(allowances.list(4).allowances.is_empty());
    assert!(allowances.covers(&origin, 5));
    assert_eq!(allowances.list(5).allowances.len(), 1);
}

#[test]
fn a_list_larger_than_the_tool_accepts_is_refused_before_any_row_is_sent() {
    let harness = Harness::new();
    harness.vault.seed(|payload| {
        for index in 0..400 {
            let mut entry = VaultEntry::default();
            entry.id = format!("fictional-{index:04}");
            entry.title = format!("Fictional service {index} {}", "x".repeat(300));
            payload.entries.push(entry);
        }
    });
    let frames = list_within(&harness.vault.state, &id(238), MAX_CLI_LIST_BYTES).expect("fits");
    let total: usize = frames
        .iter()
        .map(|frame| frame.to_bytes().expect("encodes").len())
        .sum();
    assert!(total > 100_000);
    let refused = list_within(&harness.vault.state, &id(239), total - 1).expect_err("too large");
    assert_eq!(refused.0, CliErrorCode::TooLarge);
    assert!(refused.1.contains("Sesame window"));
    assert_eq!(
        list_within(&harness.vault.state, &id(239), total)
            .expect("exactly fits")
            .len(),
        frames.len()
    );
}

#[test]
fn a_whole_item_too_large_for_one_frame_says_to_ask_for_one_field() {
    let harness = Harness::new();
    harness.vault.seed(|payload| {
        payload.entries[0].notes = Some("n".repeat(MAX_CLI_REPLY_BYTES));
    });
    let (replies, _) = harness.run_with(&get(241, None, false), &terminal(100), |_, _| {
        harness.allow(false)
    });
    assert_eq!(error_code(&replies), Some(CliErrorCode::TooLarge));
    let message = error_message(&replies).expect("a message");
    assert!(message.contains("one field at a time"));
    assert!(!message.contains("--copy"));
}

#[test]
fn every_field_name_in_a_whole_item_selects_that_field() {
    let harness = Harness::new();
    let origin = terminal(100);
    harness.vault.seed(|payload| {
        payload.entries[0].email = "casey@northwind.example".to_string();
        payload.entries[0].custom_fields = [
            ("Email", "fictional-work@contoso.example"),
            ("PIN", "fictional-first-pin"),
            ("pin", "fictional-second-pin"),
            ("field:0", "fictional-named-like-a-key"),
        ]
        .into_iter()
        .map(|(label, value)| CustomFieldEntry {
            label: label.to_string(),
            value: value.to_string(),
            kind: "text".to_string(),
        })
        .collect();
    });
    let (replies, _) =
        harness.run_with(&get(242, None, false), &origin, |_, _| harness.allow(false));
    let fields = replies
        .last()
        .and_then(|reply| reply.fields.clone())
        .expect("fields");
    for (n, field) in (243..).zip(fields.iter().filter(|field| !field.hidden)) {
        let (replies, _) = harness.run_with(&get(n, Some(&field.name), false), &origin, |_, _| {
            harness.allow(false)
        });
        assert_eq!(
            replies.last().and_then(|reply| reply.value.clone()),
            field.value,
            "{}",
            field.name
        );
    }
    assert!(fields.iter().any(|field| field.name == "email"));
    assert!(fields.iter().any(|field| field.name == "PIN"));
}

#[test]
fn a_decision_turned_down_for_the_browser_keeps_the_clipboard_timeout() {
    let harness = Harness::new();
    let (replies, _) = harness.run_with(
        &get(1, Some("username"), true),
        &terminal(100),
        |host, _| {
            wait_for(host, "approvalRequested");
            let event = harness.pending();
            let browser = harness.slot.take_for_browser_before_preempting();
            harness.approvals.window_focus_changed(true);
            harness.clock.advance(Duration::from_secs(1));
            assert_eq!(
                harness.approvals.decide_as_confirmed(
                    CliDecisionInput {
                        approval_id: event.approval_id.clone(),
                        decision: CliDecisionKind::Allow,
                        item_id: None,
                        allow_terminal: None,
                        clear_after_seconds: Some(60),
                    },
                    harness.allowances.revision(),
                    true,
                ),
                Err("approvalExpired")
            );
            drop(browser);
        },
    );
    assert_eq!(error_code(&replies), Some(CliErrorCode::Busy));
    assert_eq!(harness.approvals.clear_after_seconds(), 30);
}

#[test]
fn an_allow_that_arrives_after_the_terminal_closed_releases_and_grants_nothing() {
    let mut harness = Harness::new();
    harness.poll = Duration::from_secs(5);
    let origin = terminal(100);
    let (replies, events) =
        harness.run_with(&get(2, Some("username"), true), &origin, |host, effects| {
            wait_for(host, "approvalRequested");
            host.gone.store(true, Ordering::SeqCst);
            harness.allow(true);
            let until = Instant::now() + Duration::from_secs(10);
            while !host
                .events()
                .iter()
                .any(|event| event == "approvalCancelled:connectionClosed")
            {
                assert!(
                    Instant::now() < until,
                    "the closed terminal was not noticed"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(!effects
                .calls()
                .iter()
                .any(|call| matches!(call, Effect::CopySecret { .. })));
        });
    assert_eq!(
        replies,
        vec![CliReply::waiting(&id(2), WaitReason::Approval)]
    );
    assert!(events.contains(&"approvalCancelled:connectionClosed".to_string()));
    assert!(!harness
        .allowances
        .covers(&origin, harness.vault.state.session_epoch()));
}

#[test]
fn an_unlock_that_finishes_after_the_deadline_behind_the_session_lock_opens_no_approval() {
    let mut harness = Harness::new();
    harness.unlock_timeout = Duration::from_millis(200);
    harness
        .approvals
        .shorten_approval_timeout(Duration::from_millis(150));
    harness.lock(&harness.effects());
    let (replies, events) = harness.run_with(
        &get(3, Some("username"), false),
        &terminal(100),
        |host, _| {
            wait_for(host, "unlockRequested");
            harness
                .vault
                .reopen_after_holding(Duration::from_millis(500));
        },
    );
    assert_eq!(error_code(&replies), Some(CliErrorCode::Timeout));
    assert!(events.contains(&"unlockEnded:expired".to_string()));
    assert!(!events.contains(&"approvalRequested".to_string()));
}

#[test]
fn a_request_answered_before_forget_is_not_listed_after_it() {
    let clock = FakeClock::new();
    let allowances = TerminalAllowances::with_clock(clock);
    let origin = terminal(100);
    assert!(allowances.grant(&origin, 5, allowances.revision()));
    let revision = allowances.covering_revision(&origin, 5).expect("covered");
    allowances.forget_all();
    allowances.note_request(
        &origin,
        revision,
        super::terminal_allowances::allowed_request("list", None, None),
    );
    assert!(allowances.list(5).requests.is_empty());

    let fresh = allowances.revision();
    allowances.note_request(
        &origin,
        fresh,
        super::terminal_allowances::allowed_request("list", None, None),
    );
    assert_eq!(allowances.list(5).requests.len(), 1);
}

#[test]
fn presence_that_lapses_while_the_approval_is_open_asks_for_the_password_and_keeps_the_request() {
    let harness = Harness::new();
    grant(&harness.vault, &harness.presence);
    let (replies, _) = harness.run_with(
        &get(4, Some("password"), false),
        &terminal(100),
        |host, _| {
            wait_for(host, "approvalRequested");
            let event = harness.pending();
            assert!(!event.needs_presence);
            harness.presence.revoke();
            assert_eq!(
                harness.decide(&event, CliDecisionKind::Allow, None, false),
                Err(super::cli_broker::PRESENCE_NEEDED)
            );
            assert!(harness.approvals.pending_request().is_some());
            grant(&harness.vault, &harness.presence);
            harness
                .decide(&event, CliDecisionKind::Allow, None, false)
                .expect("allowed after the password");
        },
    );
    assert_eq!(replies.last(), Some(&CliReply::value(&id(4), CANARY, true)));
}

#[test]
fn a_list_over_the_budget_sends_no_rows_through_the_request() {
    let mut harness = Harness::new();
    harness.list_budget = Some(64);
    let list = request(5, serde_json::json!({ "type": "list" }));
    let (replies, _) = harness.run_with(&list, &terminal(100), |_, _| harness.allow(false));
    assert!(replies
        .iter()
        .all(|reply| !matches!(reply.reply_type, CliReplyType::Items | CliReplyType::Done)));
    assert_eq!(error_code(&replies), Some(CliErrorCode::TooLarge));
}

fn newest(harness: &Harness) -> super::release_record::ReleaseEntryView {
    record_entries(harness)
        .into_iter()
        .next()
        .expect("a recorded entry")
}

fn assert_terminal(
    entry: &super::release_record::ReleaseEntryView,
    kind: EntryKind,
    outcome: Outcome,
    item: Option<&str>,
) {
    assert_eq!(entry.kind, kind, "{entry:?}");
    assert_eq!(entry.outcome, outcome, "{entry:?}");
    assert_eq!(entry.item_id.as_deref(), item, "{entry:?}");
}

#[test]
fn an_allowed_request_is_recorded_as_a_terminal_read_of_the_item() {
    let harness = Harness::new();
    harness.run_with(&get(40, Some("username"), false), &terminal(100), |_, _| {
        harness.allow(false)
    });
    let entry = newest(&harness);
    assert_terminal(
        &entry,
        EntryKind::TerminalRead,
        Outcome::Released,
        Some("fictional-login"),
    );
    assert_eq!(entry.fields, vec![FieldKind::Username]);
    assert_eq!(entry.host.as_deref(), Some("terminal"));
}

#[test]
fn a_plain_custom_field_read_by_a_terminal_is_recorded_as_a_custom_field() {
    let harness = Harness::new();
    let (replies, _) = harness.run_with(
        &get(43, Some("Member number"), false),
        &terminal(100),
        |_, _| harness.allow(false),
    );
    assert_eq!(
        replies.last(),
        Some(&CliReply::value(&id(43), "fictional-member-4471", false))
    );
    let entry = newest(&harness);
    assert_terminal(
        &entry,
        EntryKind::TerminalRead,
        Outcome::Released,
        Some("fictional-login"),
    );
    assert_eq!(entry.fields, vec![FieldKind::CustomField]);
}

#[test]
fn a_hidden_custom_field_read_by_a_terminal_is_recorded_as_a_hidden_field() {
    let harness = Harness::new();
    grant(&harness.vault, &harness.presence);
    let (replies, _) = harness.run_with(
        &get(44, Some("Security answer"), false),
        &terminal(100),
        |_, _| harness.allow(false),
    );
    assert_eq!(
        replies.last(),
        Some(&CliReply::value(&id(44), &format!("{CANARY}-answer"), true))
    );
    let entry = newest(&harness);
    assert_terminal(
        &entry,
        EntryKind::TerminalRead,
        Outcome::Released,
        Some("fictional-login"),
    );
    assert_eq!(entry.fields, vec![FieldKind::HiddenField]);
}

#[test]
fn a_denied_request_is_recorded_as_a_refusal_of_that_item() {
    let harness = Harness::new();
    harness.run_with(&get(41, Some("password"), false), &terminal(100), |_, _| {
        harness.deny()
    });
    let entry = newest(&harness);
    assert_terminal(
        &entry,
        EntryKind::TerminalRead,
        Outcome::Denied,
        Some("fictional-login"),
    );
    assert_eq!(entry.fields, vec![FieldKind::Password]);
}

#[test]
fn a_dismissed_name_the_vault_lacks_is_recorded_without_the_name() {
    let harness = Harness::new();
    let missing = request(
        42,
        serde_json::json!({ "type": "get", "item": "Fictional chosen text", "field": "password" }),
    );
    harness.run_with(&missing, &terminal(100), |_, _| {
        let event = harness.pending();
        harness
            .decide(&event, CliDecisionKind::Dismiss, None, false)
            .expect("dismissed");
    });
    let entries = record_entries(&harness);
    assert_eq!(entries.len(), 1);
    assert_terminal(&entries[0], EntryKind::TerminalRead, Outcome::NoMatch, None);
    assert!(!format!("{entries:?}").contains("Fictional chosen text"));
}

#[test]
fn an_unanswered_request_is_recorded_as_expired() {
    let harness = Harness::new();
    harness
        .approvals
        .shorten_approval_timeout(Duration::from_millis(150));
    harness.run_with(&get(43, Some("username"), true), &terminal(100), |_, _| {});
    assert_terminal(
        &newest(&harness),
        EntryKind::TerminalCopy,
        Outcome::TimedOut,
        Some("fictional-login"),
    );
}

#[test]
fn a_lock_during_the_approval_is_recorded_as_locked() {
    let harness = Harness::new();
    harness.run_with(
        &request(
            44,
            serde_json::json!({ "type": "totp", "item": "Northwind mail" }),
        ),
        &terminal(100),
        |_, effects| {
            harness.pending();
            harness.lock(effects);
        },
    );
    harness.vault.reopen();
    let entry = newest(&harness);
    assert_eq!(entry.kind, EntryKind::TerminalCode);
    assert_eq!(entry.outcome, Outcome::Locked);
}

#[test]
fn a_lock_during_the_approval_is_recorded_as_locked_even_after_an_unlock() {
    let harness = Harness::new();
    let (refused_tx, refused_rx) = std::sync::mpsc::channel::<()>();
    let (reopened_tx, reopened_rx) = std::sync::mpsc::channel::<()>();
    let pause_side = std::sync::Mutex::new((refused_tx, reopened_rx));
    *harness.vault.state.test_pause.lock().expect("pause") =
        Some(std::sync::Arc::new(move |_, point| {
            if point == "terminalRefused" {
                let side = pause_side.lock().expect("pause side");
                let _ = side.0.send(());
                let _ = side.1.recv_timeout(Duration::from_secs(60));
            }
        }));
    harness.run_with(
        &request(
            46,
            serde_json::json!({ "type": "totp", "item": "Northwind mail" }),
        ),
        &terminal(100),
        |_, effects| {
            harness.pending();
            harness.lock(effects);
            refused_rx
                .recv_timeout(Duration::from_secs(60))
                .expect("the request was refused");
            harness.vault.reopen();
            reopened_tx.send(()).expect("reopened");
        },
    );
    *harness.vault.state.test_pause.lock().expect("pause") = None;
    let entry = newest(&harness);
    assert_eq!(entry.kind, EntryKind::TerminalCode);
    assert_eq!(entry.outcome, Outcome::Locked);
}

#[test]
fn a_request_set_aside_for_the_browser_is_recorded_as_turned_away() {
    let harness = Harness::new();
    let browser = BrowserFillState::sharing(harness.slot.clone());
    let epoch = harness.vault.state.session_epoch();
    let held = browser
        .begin("fill-1", browser_origin(), epoch, ApprovalRequest::Create)
        .expect("a browser approval");
    harness.run_with(&get(45, Some("username"), false), &terminal(100), |_, _| {});
    browser.revoke(&held.0);
    assert_terminal(
        &newest(&harness),
        EntryKind::TerminalRead,
        Outcome::Withdrawn,
        Some("fictional-login"),
    );
}

#[test]
fn a_request_answered_under_an_allowance_names_the_allowance() {
    let harness = Harness::new();
    let origin = terminal(100);
    allow_terminal_for_five_minutes(&harness, &origin);
    harness.run(&get(46, Some("Member number"), false), &origin);
    let entry = newest(&harness);
    assert_terminal(
        &entry,
        EntryKind::TerminalRead,
        Outcome::Released,
        Some("fictional-login"),
    );
    assert_eq!(entry.host.as_deref(), Some("terminal-allowance"));
}

#[test]
fn a_list_is_recorded_once_it_is_sent() {
    let harness = Harness::new();
    harness.run_with(
        &request(47, serde_json::json!({ "type": "list" })),
        &terminal(100),
        |_, _| harness.allow(false),
    );
    let entry = newest(&harness);
    assert_terminal(&entry, EntryKind::TerminalList, Outcome::Released, None);
    assert!(entry.fields.is_empty());
}

#[test]
fn a_closed_terminal_and_a_replayed_request_are_recorded() {
    let harness = Harness::new();
    let origin = terminal(100);
    harness.run_with(&get(48, Some("username"), false), &origin, |host, _| {
        wait_for(host, "approvalRequested");
        host.gone.store(true, Ordering::SeqCst);
    });
    assert_eq!(newest(&harness).outcome, Outcome::ConnectionClosed);
    harness.run(&get(48, Some("username"), false), &origin);
    assert_terminal(
        &newest(&harness),
        EntryKind::TerminalRead,
        Outcome::Replayed,
        None,
    );
}

#[test]
fn requests_turned_away_while_terminals_wait_are_counted_on_one_entry() {
    let harness = Harness::new();
    let origin = terminal(100);
    harness.run_with(&get(49, Some("password"), false), &origin, |_, _| {
        harness.deny()
    });
    for n in 50..80 {
        let replies = harness.run(&get(n, Some("password"), false), &origin);
        assert_eq!(error_message(&replies).as_deref(), Some(COOLING_MESSAGE));
    }
    let entries = record_entries(&harness);
    let waiting: Vec<_> = entries
        .iter()
        .filter(|entry| entry.outcome == Outcome::Busy)
        .collect();
    assert_eq!(waiting.len(), 1, "{entries:?}");
    assert_eq!(waiting[0].item_id, None);

    harness.lock(&harness.effects());
    harness.vault.reopen();
    let waiting: Vec<_> = record_entries(&harness)
        .into_iter()
        .filter(|entry| entry.outcome == Outcome::Busy)
        .collect();
    assert_eq!(waiting.iter().map(|entry| entry.count).sum::<u32>(), 30);
    assert!(waiting.len() <= 2);
}

#[test]
fn terminal_refusals_do_not_count_as_uses_for_a_fill_approval() {
    let harness = Harness::new();
    harness.run_with(&get(81, Some("password"), false), &terminal(100), |_, _| {
        harness.deny()
    });
    harness.clock.advance(COOLING_FIRST);
    harness.run_with(&get(82, Some("username"), false), &terminal(100), |_, _| {
        harness.allow(false)
    });
    let browser = BrowserFillState::sharing(harness.slot.clone());
    let epoch = harness.vault.state.session_epoch();
    let (approval_id, _, _) = browser
        .begin(
            "fill-hint",
            browser_origin(),
            epoch,
            ApprovalRequest::Fill {
                candidate_ids: std::collections::HashSet::from(["fictional-login".to_string()]),
            },
        )
        .expect("a browser approval");
    let hint = super::release_record::release_record_hint_in_state(
        &harness.vault.state,
        &browser,
        &approval_id,
        1_900_000_000,
    )
    .expect("hint")
    .expect("a pending approval");
    assert_eq!(hint.denied_recently, 0);
    assert!(hint.items.iter().all(|item| item.released_here == 0));
    browser.revoke(&approval_id);
}

fn allow_input(event: &CliApprovalRequestEvent, allow_terminal: bool) -> CliDecisionInput {
    CliDecisionInput {
        approval_id: event.approval_id.clone(),
        decision: CliDecisionKind::Allow,
        item_id: None,
        allow_terminal: Some(allow_terminal),
        clear_after_seconds: None,
    }
}

#[test]
fn a_terminal_allow_the_dialog_never_confirmed_is_refused() {
    let harness = Harness::new();
    let effects = harness.effects();
    harness.lock(&effects);
    unlock_for_real(&harness, &effects);
    let (replies, _) = harness.run_with(
        &get(170, Some("password"), false),
        &terminal(100),
        |_, _| {
            let event = harness.pending();
            harness.approvals.window_focus_changed(true);
            harness.clock.advance(Duration::from_secs(1));
            assert_eq!(
                harness.approvals.decide(
                    allow_input(&event, false),
                    harness.allowances.revision(),
                    true
                ),
                Err(crate::application::browser_fill_broker::APPROVAL_NOT_CONFIRMED)
            );
            harness.deny();
        },
    );
    assert!(!wire(&replies).contains(CANARY));
}

#[test]
fn the_terminal_dialog_names_the_item_and_the_grant_and_is_asked_once() {
    let harness = Harness::new();
    let effects = harness.effects();
    harness.lock(&effects);
    unlock_for_real(&harness, &effects);
    let (replies, _) =
        harness.run_with(&get(171, Some("password"), true), &terminal(100), |_, _| {
            let event = harness.pending();
            harness.approvals.window_focus_changed(true);
            harness.clock.advance(Duration::from_secs(1));
            let (claim, prompt) = harness
                .approvals
                .begin_native_confirmation(&allow_input(&event, true), true)
                .expect("dialog")
                .expect("an allow needs the dialog");
            assert_eq!(prompt.action, "Allow");
            assert!(prompt.message.starts_with("Let "), "{}", prompt.message);
            assert!(
                prompt.message.contains(" copy the password of "),
                "{}",
                prompt.message
            );
            assert_eq!(
                harness
                    .approvals
                    .begin_native_confirmation(&allow_input(&event, true), true)
                    .err(),
                Some(crate::application::browser_fill_broker::APPROVAL_BUSY)
            );
            drop(claim);
            harness.deny();
        });
    assert!(!wire(&replies).contains(CANARY));
}

#[test]
fn a_hidden_value_asks_for_the_password_before_the_dialog_opens() {
    let harness = Harness::new();
    let origin = terminal(100);
    let effects = harness.effects();
    harness.lock(&effects);
    let (replies, _) = harness.run_with(
        &get(172, Some("password"), false),
        &origin,
        |host, effects| {
            wait_for(host, "unlockRequested");
            unlock_for_real(&harness, effects);
            let event = harness.pending();
            assert!(event.needs_presence);
            harness.approvals.window_focus_changed(true);
            harness.clock.advance(Duration::from_secs(1));
            assert_eq!(
                harness
                    .approvals
                    .begin_native_confirmation(&allow_input(&event, false), false)
                    .err(),
                Some(super::cli_broker::PRESENCE_NEEDED)
            );
            harness.deny();
        },
    );
    assert!(!wire(&replies).contains(CANARY));
}

impl Harness {
    fn answer_natively(
        &self,
        effects: &FakeEffects<'_>,
        input: CliDecisionInput,
    ) -> Result<ApprovalAnswer, &'static str> {
        self.approvals.window_focus_changed(true);
        self.clock.advance(Duration::from_secs(1));
        resolve_terminal_request_in_state(
            &self.approvals,
            effects,
            input,
            &|| self.allowances.revision(),
            &|| {
                self.presence
                    .require(self.vault.state.session_epoch())
                    .is_ok()
            },
        )
    }
}

#[test]
fn cancelling_the_terminal_dialog_keeps_the_request_waiting() {
    let harness = Harness::new();
    let native = FakeEffects::answering_natively(std::env::temp_dir(), &[false]);
    let (replies, _) = harness.run_with(
        &get(181, Some("username"), false),
        &terminal(100),
        |host, _| {
            let event = harness.pending();
            assert_eq!(
                harness.answer_natively(&native, allow_input(&event, false)),
                Ok(ApprovalAnswer::Waiting)
            );
            assert_eq!(native.native_prompts().len(), 1);
            assert_eq!(
                harness
                    .approvals
                    .pending_request()
                    .map(|pending| pending.approval_id),
                Some(event.approval_id.clone())
            );
            assert!(host
                .sent()
                .iter()
                .all(|reply| reply.error_code().is_none() && reply.value.is_none()));
            harness.deny();
        },
    );
    assert_eq!(error_code(&replies), Some(CliErrorCode::Cancelled));
}

#[test]
fn allowing_again_after_a_terminal_cancel_sends_the_value() {
    let harness = Harness::new();
    let native = FakeEffects::answering_natively(std::env::temp_dir(), &[false, true]);
    let (replies, _) = harness.run_with(
        &get(182, Some("username"), false),
        &terminal(100),
        |_, _| {
            let event = harness.pending();
            assert_eq!(
                harness.answer_natively(&native, allow_input(&event, false)),
                Ok(ApprovalAnswer::Waiting)
            );
            assert_eq!(
                harness.answer_natively(&native, allow_input(&event, false)),
                Ok(ApprovalAnswer::Sent)
            );
        },
    );
    assert_eq!(native.native_prompts().len(), 2);
    assert_eq!(
        replies
            .last()
            .and_then(|reply| reply.value.clone())
            .as_deref(),
        Some("casey@northwind.example")
    );
}

#[test]
fn the_third_unconfirmed_terminal_dialog_denies_the_request() {
    let harness = Harness::new();
    let native = FakeEffects::refusing_natively(std::env::temp_dir());
    let (replies, _) = harness.run_with(
        &get(183, Some("username"), false),
        &terminal(100),
        |_, _| {
            let event = harness.pending();
            for _ in 0..2 {
                assert_eq!(
                    harness.answer_natively(&native, allow_input(&event, false)),
                    Ok(ApprovalAnswer::Waiting)
                );
            }
            assert_eq!(
                harness.answer_natively(&native, allow_input(&event, false)),
                Ok(ApprovalAnswer::Declined)
            );
            assert!(harness.approvals.pending_request().is_none());
        },
    );
    assert_eq!(native.native_prompts().len(), 3);
    assert_eq!(error_code(&replies), Some(CliErrorCode::Cancelled));
}

#[test]
fn a_confirmed_last_terminal_dialog_that_cannot_send_declines_the_request() {
    let harness = Harness::new();
    grant(&harness.vault, &harness.presence);
    let dialogs = std::sync::atomic::AtomicUsize::new(0);
    let lapse = || {
        if dialogs.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 2 {
            harness.presence.revoke();
        }
    };
    let native =
        FakeEffects::answering_natively_while(std::env::temp_dir(), &[false, false, true], &lapse);
    let (replies, _) = harness.run_with(
        &get(186, Some("password"), false),
        &terminal(100),
        |_, _| {
            let event = harness.pending();
            for _ in 0..2 {
                assert_eq!(
                    harness.answer_natively(&native, allow_input(&event, false)),
                    Ok(ApprovalAnswer::Waiting)
                );
            }
            assert_eq!(
                harness.answer_natively(&native, allow_input(&event, false)),
                Ok(ApprovalAnswer::Declined)
            );
            assert!(harness.approvals.pending_request().is_none());
        },
    );
    assert_eq!(native.native_prompts().len(), 3);
    assert_eq!(error_code(&replies), Some(CliErrorCode::Cancelled));
}

#[test]
fn a_confirmed_last_terminal_dialog_still_sends_the_value() {
    let harness = Harness::new();
    let native = FakeEffects::answering_natively(std::env::temp_dir(), &[false, false, true]);
    let (replies, _) = harness.run_with(
        &get(187, Some("username"), false),
        &terminal(100),
        |_, _| {
            let event = harness.pending();
            for _ in 0..2 {
                assert_eq!(
                    harness.answer_natively(&native, allow_input(&event, false)),
                    Ok(ApprovalAnswer::Waiting)
                );
            }
            assert_eq!(
                harness.answer_natively(&native, allow_input(&event, false)),
                Ok(ApprovalAnswer::Sent)
            );
        },
    );
    assert_eq!(native.native_prompts().len(), 3);
    assert_eq!(
        replies
            .last()
            .and_then(|reply| reply.value.clone())
            .as_deref(),
        Some("casey@northwind.example")
    );
}

#[test]
fn the_terminal_broker_opens_no_more_than_three_dialogs_for_one_request() {
    let harness = Harness::new();
    let (replies, _) = harness.run_with(
        &get(184, Some("username"), false),
        &terminal(100),
        |_, _| {
            let event = harness.pending();
            harness.approvals.window_focus_changed(true);
            harness.clock.advance(Duration::from_secs(1));
            let mut last = Vec::new();
            for _ in 0..3 {
                let (claim, _) = harness
                    .approvals
                    .begin_native_confirmation(&allow_input(&event, false), true)
                    .expect("dialog")
                    .expect("an allow needs the dialog");
                last.push(claim.is_last_prompt());
            }
            assert_eq!(last, vec![false, false, true]);
            assert_eq!(
                harness
                    .approvals
                    .begin_native_confirmation(&allow_input(&event, false), true)
                    .err(),
                Some("approvalExpired")
            );
            let mut deny = allow_input(&event, false);
            deny.decision = CliDecisionKind::Deny;
            let native = FakeEffects::answering_natively(std::env::temp_dir(), &[]);
            assert_eq!(
                harness.answer_natively(&native, deny),
                Ok(ApprovalAnswer::Declined)
            );
            assert!(native.native_prompts().is_empty());
        },
    );
    assert_eq!(error_code(&replies), Some(CliErrorCode::Cancelled));
}

#[test]
fn a_terminal_request_that_ends_while_the_dialog_is_open_is_not_left_waiting() {
    let harness = Harness::new();
    let (replies, _) = harness.run_with(
        &get(185, Some("username"), false),
        &terminal(100),
        |_, _| {
            let event = harness.pending();
            let end = || harness.approvals.revoke(&event.approval_id);
            let native = FakeEffects::acting_during_native(std::env::temp_dir(), &end);
            assert_eq!(
                harness.answer_natively(&native, allow_input(&event, false)),
                Err("approvalExpired")
            );
        },
    );
    assert!(replies.iter().all(|reply| reply.value.is_none()));
}

#[test]
fn a_terminal_deny_answers_at_once_without_a_dialog() {
    let harness = Harness::new();
    let native = FakeEffects::answering_natively(std::env::temp_dir(), &[true]);
    let (replies, _) = harness.run_with(
        &get(186, Some("username"), false),
        &terminal(100),
        |_, _| {
            let event = harness.pending();
            let mut input = allow_input(&event, false);
            input.decision = CliDecisionKind::Deny;
            assert_eq!(
                harness.answer_natively(&native, input),
                Ok(ApprovalAnswer::Declined)
            );
        },
    );
    assert!(native.native_prompts().is_empty());
    assert_eq!(error_code(&replies), Some(CliErrorCode::Cancelled));
}
