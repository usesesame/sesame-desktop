use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use super::browser_fill::{
    ApprovalDecision, BrowserFillRequestEvent, NormalizedOrigin, SaveKind, APPROVAL_TOO_SOON,
};
use super::browser_fill_broker::{
    ApprovalEvent, ApprovalRequest, BrowserFillState, Clock, FocusDelay, ACTIVATE_MIN_INTERVAL,
    APPROVAL_FOCUS_DELAY, APPROVAL_TIMEOUT,
};
use super::logins::reveal_login_secret_in_state;
use crate::release::{ReleasePresence, PRESENCE_REQUIRED};
use crate::test_support::TestVault;

pub use focus_delay_tests::{let_delay_pass, state_with_clock, FakeClock};

#[cfg(test)]
mod approval_tests {
    use super::*;

    fn origin(value: &str) -> NormalizedOrigin {
        NormalizedOrigin::from_request(value).expect("origin")
    }

    fn ids(values: &[&str]) -> HashSet<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    fn begin_fill(
        state: &BrowserFillState,
        request_id: &str,
        epoch: u64,
    ) -> (String, std::sync::mpsc::Receiver<ApprovalDecision>) {
        let (approval_id, _, receiver) = state
            .begin(
                request_id,
                origin("https://example.test"),
                epoch,
                ApprovalRequest::Fill {
                    candidate_ids: ids(&["login-a"]),
                },
            )
            .expect("begin");
        (approval_id, receiver)
    }

    fn begin_card(
        state: &BrowserFillState,
        request_id: &str,
    ) -> (String, std::sync::mpsc::Receiver<ApprovalDecision>) {
        let (approval_id, _, receiver) = state
            .begin(
                request_id,
                origin("https://checkout.example.test"),
                7,
                ApprovalRequest::Card {
                    candidate_ids: ids(&["card-a"]),
                },
            )
            .expect("begin card");
        (approval_id, receiver)
    }

    #[test]
    fn a_card_approval_is_consumed_and_cannot_be_replayed() {
        let (state, clock) = state_with_clock();
        let (approval_id, receiver) = begin_card(&state, "card-request-1");
        let_delay_pass(&state, &clock);

        state
            .decide_as_confirmed(
                &approval_id,
                ApprovalDecision::Selected("card-a".to_string()),
            )
            .expect("approve card");
        assert!(
            matches!(receiver.recv(), Ok(ApprovalDecision::Selected(card_id)) if card_id == "card-a")
        );
        assert!(state.pending_card_request().is_none());
        assert!(matches!(
            state.begin(
                "card-request-1",
                origin("https://checkout.example.test"),
                7,
                ApprovalRequest::Card {
                    candidate_ids: ids(&["card-a"]),
                },
            ),
            Err("staleRequest")
        ));
    }

    #[test]
    fn a_card_not_offered_for_approval_is_never_released() {
        let (state, clock) = state_with_clock();
        let (approval_id, receiver) = begin_card(&state, "card-request-2");
        let_delay_pass(&state, &clock);

        assert_eq!(
            state.decide_as_confirmed(
                &approval_id,
                ApprovalDecision::Selected("card-b".to_string()),
            ),
            Err("selectionNotOffered")
        );
        assert!(matches!(
            receiver.recv(),
            Ok(ApprovalDecision::InvalidSelection)
        ));
        assert!(state.pending_card_request().is_none());
    }

    #[test]
    fn a_second_prompt_is_refused_while_one_waits() {
        let state = BrowserFillState::default();
        let (_approval_id, _receiver) = begin_fill(&state, "req-1", 7);

        assert!(matches!(
            state.begin(
                "req-2",
                origin("https://example.test"),
                7,
                ApprovalRequest::Save {
                    kind: SaveKind::New,
                    title: "Fictional".to_string(),
                    username: String::new(),
                    password: zeroize::Zeroizing::new(String::new()),
                    candidates: Vec::new(),
                },
            ),
            Err("approvalUnavailable")
        ));
        assert!(matches!(
            state.begin(
                "req-1",
                origin("https://example.test"),
                7,
                ApprovalRequest::Card {
                    candidate_ids: ids(&["card-a"]),
                },
            ),
            Err("staleRequest")
        ));
    }

    #[test]
    fn a_stale_or_replayed_decision_is_refused() {
        let state = BrowserFillState::default();
        let (approval_id, _receiver) = begin_fill(&state, "req-1", 7);

        assert_eq!(
            state.decide_as_confirmed("not-the-approval", ApprovalDecision::Denied),
            Err("approvalExpired")
        );
        assert!(state
            .decide_as_confirmed(&approval_id, ApprovalDecision::Denied)
            .is_ok());
        assert_eq!(
            state.decide_as_confirmed(&approval_id, ApprovalDecision::Denied),
            Err("approvalExpired")
        );
    }

    #[test]
    fn a_decision_for_a_different_approval_id_is_refused_and_leaves_the_binding() {
        let (state, clock) = state_with_clock();
        let (approval_id, receiver) = begin_fill(&state, "req-1", 7);
        let_delay_pass(&state, &clock);

        assert_eq!(
            state.decide_as_confirmed(
                "different-approval",
                ApprovalDecision::Selected("login-a".to_string()),
            ),
            Err("approvalExpired")
        );
        assert!(state.is_bound(&approval_id, "req-1", &origin("https://example.test"), 7));
        assert!(receiver.try_recv().is_err());

        assert!(state
            .decide_as_confirmed(&approval_id, ApprovalDecision::Denied)
            .is_ok());
        assert!(matches!(receiver.try_recv(), Ok(ApprovalDecision::Denied)));
    }

    #[test]
    fn an_expired_approval_refuses_every_step() {
        let state = BrowserFillState::default();
        let (approval_id, _receiver) = begin_fill(&state, "req-1", 7);
        state.expire_pending();

        assert_eq!(
            state.decide_as_confirmed(&approval_id, ApprovalDecision::Denied),
            Err("approvalExpired")
        );
        assert!(state.save_payload_if_bound(&approval_id).is_none());
        assert!(state.pending_fill_request().is_none());
    }

    #[test]
    fn an_expired_save_approval_returns_no_payload() {
        let state = BrowserFillState::default();
        let (approval_id, _, _receiver) = state
            .begin(
                "save-1",
                origin("https://example.test"),
                7,
                ApprovalRequest::Save {
                    kind: SaveKind::New,
                    title: "Fictional".to_string(),
                    username: "casey".to_string(),
                    password: Zeroizing::new("fictional-secret".to_string()),
                    candidates: Vec::new(),
                },
            )
            .expect("begin save");
        state.expire_pending();

        assert!(state.save_payload_if_bound(&approval_id).is_none());
        assert!(state.pending_save_request().is_none());
        assert_eq!(
            state.decide_as_confirmed(&approval_id, ApprovalDecision::Saved),
            Err("approvalExpired")
        );
    }

    #[test]
    fn cancelling_wakes_the_waiter_and_clears_the_binding() {
        let state = BrowserFillState::default();
        let (approval_id, receiver) = begin_fill(&state, "req-1", 7);

        state.cancel_pending();

        assert!(matches!(receiver.recv(), Ok(ApprovalDecision::Denied)));
        assert!(!state.is_bound(&approval_id, "req-1", &origin("https://example.test"), 7));
    }

    #[test]
    fn a_binding_requires_the_same_request_origin_and_epoch() {
        let state = BrowserFillState::default();
        let (approval_id, _receiver) = begin_fill(&state, "req-1", 7);

        assert!(state.is_bound(&approval_id, "req-1", &origin("https://example.test"), 7));
        assert!(!state.is_bound(&approval_id, "req-2", &origin("https://example.test"), 7));
        assert!(!state.is_bound(&approval_id, "req-1", &origin("https://other.test"), 7));
        assert!(!state.is_bound(&approval_id, "req-1", &origin("https://example.test"), 8));
    }

    #[test]
    fn a_save_payload_is_only_returned_for_its_own_pending_save() {
        let state = BrowserFillState::default();
        let (approval_id, _, _receiver) = state
            .begin(
                "save-1",
                origin("https://example.test"),
                7,
                ApprovalRequest::Save {
                    kind: SaveKind::Update,
                    title: "Fictional".to_string(),
                    username: "casey".to_string(),
                    password: zeroize::Zeroizing::new("fictional-secret".to_string()),
                    candidates: Vec::new(),
                },
            )
            .expect("begin save");

        assert!(state.save_payload_if_bound(&approval_id).is_none());
        state.confirm_for_tests(
            &approval_id,
            crate::application::browser_fill_broker::ConfirmedChoice::Save(None),
        );
        let payload = state.save_payload_if_bound(&approval_id).expect("payload");
        assert_eq!(payload.password.as_str(), "fictional-secret");
        assert_eq!(payload.kind, SaveKind::Update);
        assert!(state.save_payload_if_bound("not-the-approval").is_none());

        state
            .decide_as_confirmed(&approval_id, ApprovalDecision::Saved)
            .expect("decide");
        assert!(state.save_payload_if_bound(&approval_id).is_none());
    }

    #[test]
    fn a_published_prompt_is_readable_until_it_is_decided() {
        let state = BrowserFillState::default();
        let (approval_id, _receiver) = begin_fill(&state, "req-1", 7);
        assert!(state.pending_fill_request().is_none());

        let event = BrowserFillRequestEvent {
            approval_id: approval_id.clone(),
            origin: "https://example.test".to_string(),
            hostname: "example.test".to_string(),
            candidates: Vec::new(),
            expires_in_seconds: APPROVAL_TIMEOUT.as_secs(),
            expires_at_unix_ms: 0,
        };
        state
            .publish(&approval_id, ApprovalEvent::Fill(event))
            .expect("publish");
        assert!(state.pending_fill_request().is_some());
        assert!(state.pending_save_request().is_none());

        state
            .decide_as_confirmed(&approval_id, ApprovalDecision::Denied)
            .expect("decide");
        assert!(state.pending_fill_request().is_none());
    }
}

#[cfg(test)]
mod activation_tests {
    use super::*;

    #[test]
    fn activation_raises_are_rate_limited_to_one_per_interval() {
        let state = BrowserFillState::default();
        let now = Instant::now();

        assert!(state.note_activation(now));
        assert!(!state.note_activation(now));
        assert!(!state.note_activation(now + ACTIVATE_MIN_INTERVAL - Duration::from_millis(1)));
        assert!(state.note_activation(now + ACTIVATE_MIN_INTERVAL));
    }
}

#[cfg(test)]
mod focus_delay_tests {
    use super::*;

    pub struct FakeClock {
        now: Mutex<Instant>,
    }

    impl FakeClock {
        pub fn new() -> Arc<Self> {
            Arc::new(Self {
                now: Mutex::new(Instant::now()),
            })
        }

        pub fn advance(&self, by: Duration) {
            *self.now.lock().expect("clock") += by;
        }
    }

    impl Clock for FakeClock {
        fn now(&self) -> Instant {
            *self.now.lock().expect("clock")
        }
    }

    pub fn state_with_clock() -> (BrowserFillState, Arc<FakeClock>) {
        let clock = FakeClock::new();
        (BrowserFillState::with_clock(clock.clone()), clock)
    }

    pub fn let_delay_pass(state: &BrowserFillState, clock: &FakeClock) {
        state.window_focus_changed(true);
        clock.advance(APPROVAL_FOCUS_DELAY);
    }

    fn delay_with_clock() -> (FocusDelay, Arc<FakeClock>) {
        let clock = FakeClock::new();
        (FocusDelay::new(clock.clone()), clock)
    }

    const JUST_UNDER: Duration = Duration::from_millis(749);

    #[test]
    fn an_unfocused_window_is_never_ready() {
        let (mut delay, clock) = delay_with_clock();
        delay.approval_shown();
        clock.advance(Duration::from_secs(60));

        assert!(!delay.is_ready());
        assert_eq!(delay.remaining(), APPROVAL_FOCUS_DELAY);
    }

    #[test]
    fn the_delay_is_not_over_until_the_full_time_has_passed_in_focus() {
        let (mut delay, clock) = delay_with_clock();
        delay.window_focus_changed(true);
        delay.approval_shown();

        clock.advance(JUST_UNDER);
        assert!(!delay.is_ready());
        clock.advance(Duration::from_millis(1));
        assert!(delay.is_ready());
    }

    #[test]
    fn losing_focus_restarts_the_delay_from_zero() {
        let (mut delay, clock) = delay_with_clock();
        delay.window_focus_changed(true);
        delay.approval_shown();
        clock.advance(JUST_UNDER);

        delay.window_focus_changed(false);
        clock.advance(Duration::from_secs(10));
        delay.window_focus_changed(true);
        clock.advance(JUST_UNDER);
        assert!(!delay.is_ready());
        clock.advance(Duration::from_millis(1));
        assert!(delay.is_ready());
    }

    #[test]
    fn time_spent_unfocused_does_not_count() {
        let (mut delay, clock) = delay_with_clock();
        delay.approval_shown();
        clock.advance(Duration::from_secs(5));
        delay.window_focus_changed(true);
        clock.advance(Duration::from_millis(200));

        assert_eq!(delay.remaining(), Duration::from_millis(550));
    }

    #[test]
    fn a_repeated_focus_event_does_not_restart_the_delay() {
        let (mut delay, clock) = delay_with_clock();
        delay.window_focus_changed(true);
        delay.approval_shown();
        clock.advance(Duration::from_millis(500));
        delay.window_focus_changed(true);
        clock.advance(Duration::from_millis(250));

        assert!(delay.is_ready());
    }

    #[test]
    fn a_new_approval_in_a_focused_window_starts_its_own_delay() {
        let (mut delay, clock) = delay_with_clock();
        delay.window_focus_changed(true);
        clock.advance(Duration::from_secs(30));
        delay.approval_shown();

        assert!(!delay.is_ready());
        clock.advance(APPROVAL_FOCUS_DELAY);
        assert!(delay.is_ready());
    }
}

#[cfg(test)]
mod approval_delay_tests {
    use super::*;

    const JUST_UNDER: Duration = Duration::from_millis(749);

    fn origin(value: &str) -> NormalizedOrigin {
        NormalizedOrigin::from_request(value).expect("origin")
    }

    fn begin_fill(
        state: &BrowserFillState,
        request_id: &str,
    ) -> (String, std::sync::mpsc::Receiver<ApprovalDecision>) {
        let (approval_id, _, receiver) = state
            .begin(
                request_id,
                origin("https://example.test"),
                7,
                ApprovalRequest::Fill {
                    candidate_ids: HashSet::from(["login-a".to_string()]),
                },
            )
            .expect("begin");
        state
            .publish(
                &approval_id,
                ApprovalEvent::Fill(crate::application::browser_fill::BrowserFillRequestEvent {
                    approval_id: approval_id.clone(),
                    origin: "https://example.test".to_string(),
                    hostname: "example.test".to_string(),
                    candidates: vec![crate::application::browser_fill::BrowserFillCandidate {
                        id: "login-a".to_string(),
                        title: "Example".to_string(),
                        username: "fictional-user".to_string(),
                        email: String::new(),
                        saved_origin: "https://example.test".to_string(),
                        match_kind: "exact",
                    }],
                    expires_in_seconds: 60,
                    expires_at_unix_ms: 0,
                }),
            )
            .expect("published");
        (approval_id, receiver)
    }

    fn approve(
        state: &BrowserFillState,
        approval_id: &str,
        decision: ApprovalDecision,
    ) -> Result<(), &'static str> {
        if let ApprovalDecision::Selected(id) = &decision {
            let (claim, _) = state.begin_native_confirmation(
                approval_id,
                crate::application::browser_fill_broker::ConfirmedChoice::Selected(id.clone()),
            )?;
            assert!(claim.confirm());
        }
        state.decide(approval_id, decision)
    }

    fn select(login_id: &str) -> ApprovalDecision {
        ApprovalDecision::Selected(login_id.to_string())
    }

    fn focused_state() -> (BrowserFillState, Arc<FakeClock>) {
        let (state, clock) = state_with_clock();
        state.window_focus_changed(true);
        (state, clock)
    }

    #[test]
    fn an_approval_right_after_focus_is_rejected_and_the_prompt_stays_open() {
        let (state, clock) = focused_state();
        let (approval_id, receiver) = begin_fill(&state, "request-1");
        clock.advance(JUST_UNDER);

        assert_eq!(
            approve(&state, &approval_id, select("login-a")),
            Err(APPROVAL_TOO_SOON)
        );
        assert!(receiver.try_recv().is_err());

        clock.advance(Duration::from_millis(1));
        assert!(approve(&state, &approval_id, select("login-a")).is_ok());
        assert!(matches!(
            receiver.try_recv(),
            Ok(ApprovalDecision::Selected(login_id)) if login_id == "login-a"
        ));
    }

    #[test]
    fn an_approval_that_comes_too_soon_is_refused_and_keeps_its_binding() {
        let (state, clock) = focused_state();
        let (approval_id, receiver) = begin_fill(&state, "request-1");
        clock.advance(JUST_UNDER);

        assert_eq!(
            approve(&state, &approval_id, select("login-a")),
            Err(APPROVAL_TOO_SOON)
        );
        assert!(state.is_bound(
            &approval_id,
            "request-1",
            &origin("https://example.test"),
            7
        ));
        assert!(receiver.try_recv().is_err());

        clock.advance(Duration::from_millis(1));
        assert!(approve(&state, &approval_id, select("login-a")).is_ok());
    }

    #[test]
    fn a_focus_loss_restarts_the_delay_for_a_pending_approval() {
        let (state, clock) = focused_state();
        let (approval_id, _receiver) = begin_fill(&state, "request-1");
        clock.advance(JUST_UNDER);

        state.window_focus_changed(false);
        clock.advance(Duration::from_secs(5));
        assert_eq!(
            approve(&state, &approval_id, select("login-a")),
            Err(APPROVAL_TOO_SOON)
        );

        state.window_focus_changed(true);
        clock.advance(JUST_UNDER);
        assert_eq!(
            approve(&state, &approval_id, select("login-a")),
            Err(APPROVAL_TOO_SOON)
        );
        clock.advance(Duration::from_millis(1));
        assert!(approve(&state, &approval_id, select("login-a")).is_ok());
    }

    #[test]
    fn an_approval_while_the_window_is_unfocused_is_rejected() {
        let (state, clock) = state_with_clock();
        let (approval_id, _receiver) = begin_fill(&state, "request-1");
        clock.advance(Duration::from_secs(20));

        assert_eq!(
            approve(&state, &approval_id, select("login-a")),
            Err(APPROVAL_TOO_SOON)
        );
    }

    #[test]
    fn a_stale_approval_id_is_reported_as_expired_not_as_too_soon() {
        let (state, _clock) = focused_state();
        let (approval_id, receiver) = begin_fill(&state, "request-1");

        assert_eq!(
            state.decide("not-the-approval", select("login-a")),
            Err("approvalExpired")
        );
        assert_eq!(state.require_ready("not-the-approval"), Ok(()));
        assert!(receiver.try_recv().is_err());
        assert!(state.decide(&approval_id, ApprovalDecision::Denied).is_ok());
    }

    #[test]
    fn a_repeated_approval_is_rejected_after_the_first_one_is_used() {
        let (state, clock) = state_with_clock();
        let (approval_id, receiver) = begin_fill(&state, "request-1");
        let_delay_pass(&state, &clock);

        assert!(approve(&state, &approval_id, select("login-a")).is_ok());
        assert!(receiver.try_recv().is_ok());
        assert_eq!(
            approve(&state, &approval_id, select("login-a")),
            Err("approvalExpired")
        );
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn declining_is_allowed_at_any_time() {
        let (state, _clock) = state_with_clock();
        let (approval_id, receiver) = begin_fill(&state, "request-1");

        assert!(state.decide(&approval_id, ApprovalDecision::Denied).is_ok());
        assert!(matches!(receiver.try_recv(), Ok(ApprovalDecision::Denied)));
    }

    #[test]
    fn a_selection_that_is_not_offered_does_not_end_the_prompt_before_the_delay() {
        let (state, clock) = focused_state();
        let (approval_id, receiver) = begin_fill(&state, "request-1");
        clock.advance(JUST_UNDER);

        assert_eq!(
            approve(&state, &approval_id, select("login-b")),
            Err(APPROVAL_TOO_SOON)
        );
        assert!(receiver.try_recv().is_err());
        assert_eq!(state.require_ready(&approval_id), Err(APPROVAL_TOO_SOON));
        clock.advance(Duration::from_millis(1));
        assert_eq!(
            approve(&state, &approval_id, select("login-b")),
            Err("selectionNotOffered")
        );
    }

    #[test]
    fn a_save_approval_is_checked_before_the_vault_is_written() {
        let (state, clock) = focused_state();
        let (approval_id, _receiver) = begin_fill(&state, "request-1");
        clock.advance(JUST_UNDER);

        assert_eq!(state.require_ready(&approval_id), Err(APPROVAL_TOO_SOON));
        clock.advance(Duration::from_millis(1));
        assert_eq!(state.require_ready(&approval_id), Ok(()));
        assert!(state
            .decide_as_confirmed(&approval_id, ApprovalDecision::Saved)
            .is_ok());
    }

    #[test]
    fn a_save_commit_is_not_undone_by_a_focus_loss_after_the_check() {
        let (state, clock) = focused_state();
        let (approval_id, receiver) = begin_fill(&state, "request-1");
        clock.advance(APPROVAL_FOCUS_DELAY);
        assert_eq!(state.require_ready(&approval_id), Ok(()));

        state.window_focus_changed(false);
        assert!(state
            .decide_as_confirmed(&approval_id, ApprovalDecision::Saved)
            .is_ok());
        assert!(matches!(receiver.try_recv(), Ok(ApprovalDecision::Saved)));
    }

    #[test]
    fn the_next_approval_gets_its_own_delay() {
        let (state, clock) = focused_state();
        let (first, _receiver) = begin_fill(&state, "request-1");
        clock.advance(APPROVAL_FOCUS_DELAY);
        assert!(approve(&state, &first, select("login-a")).is_ok());

        let (second, _receiver) = begin_fill(&state, "request-2");
        assert_eq!(
            approve(&state, &second, select("login-a")),
            Err(APPROVAL_TOO_SOON)
        );
        assert!(state.approval_wait() > Duration::ZERO);
    }

    #[test]
    fn the_reported_wait_shrinks_with_time_in_focus() {
        let (state, clock) = focused_state();
        let (_approval_id, _receiver) = begin_fill(&state, "request-1");
        clock.advance(Duration::from_millis(250));

        assert_eq!(state.approval_wait(), Duration::from_millis(500));
    }
}

#[test]
fn revealing_a_login_secret_still_needs_presence_in_strict_mode() {
    let vault = TestVault::with_login("login-a", "https://northwind.example");
    let presence = ReleasePresence::default();
    presence.set_strict_secret_presence(true);

    assert_eq!(
        reveal_login_secret_in_state(&vault.state, &presence, "login-a"),
        Err(PRESENCE_REQUIRED.to_string())
    );
}

#[cfg(test)]
mod native_approval_tests {
    use super::*;
    use crate::application::browser_fill::{
        resolve_browser_fill_in_state, ApprovalAnswer, ApprovalKind, BrowserFillCandidate,
        APPROVAL_BUSY_MESSAGE,
    };
    use crate::application::browser_fill_broker::{
        prompt_text, ConfirmedChoice, NativePrompt, APPROVAL_BUSY, APPROVAL_NOT_CONFIRMED,
        NATIVE_PROMPTS_PER_APPROVAL,
    };
    use crate::application::tests::{Effect, FakeEffects};

    fn ready_fill(
        title: &str,
        username: &str,
    ) -> (
        BrowserFillState,
        String,
        std::sync::mpsc::Receiver<ApprovalDecision>,
    ) {
        let (state, clock) = state_with_clock();
        let (approval_id, _, receiver) = state
            .begin(
                "request-native",
                NormalizedOrigin::from_request("https://northwind.example").expect("origin"),
                7,
                ApprovalRequest::Fill {
                    candidate_ids: HashSet::from(["login-a".to_string()]),
                },
            )
            .expect("begin");
        state
            .publish(
                &approval_id,
                ApprovalEvent::Fill(BrowserFillRequestEvent {
                    approval_id: approval_id.clone(),
                    origin: "https://northwind.example".to_string(),
                    hostname: "northwind.example".to_string(),
                    candidates: vec![BrowserFillCandidate {
                        id: "login-a".to_string(),
                        title: title.to_string(),
                        username: username.to_string(),
                        email: String::new(),
                        saved_origin: "https://northwind.example".to_string(),
                        match_kind: "exact",
                    }],
                    expires_in_seconds: 60,
                    expires_at_unix_ms: 0,
                }),
            )
            .expect("published");
        let_delay_pass(&state, &clock);
        (state, approval_id, receiver)
    }

    fn effects() -> FakeEffects<'static> {
        FakeEffects::new(std::env::temp_dir())
    }

    #[test]
    fn an_approval_from_the_window_asks_natively_before_anything_is_sent() {
        let (state, approval_id, receiver) = ready_fill("Northwind", "fictional-user");
        let effects = effects();
        assert_eq!(
            resolve_browser_fill_in_state(
                &state,
                &effects,
                &approval_id,
                Some("login-a".to_string())
            ),
            Ok(ApprovalAnswer::Sent)
        );
        assert_eq!(
            effects.native_prompts(),
            vec![NativePrompt {
                title: "Fill a login".to_string(),
                message: "Fill Northwind as fictional-user on northwind.example? Sesame gives the browser this login's password.".to_string(),
                action: "Fill".to_string(),
            }]
        );
        assert!(
            matches!(receiver.try_recv(), Ok(ApprovalDecision::Selected(id)) if id == "login-a")
        );
    }

    fn fill(
        state: &BrowserFillState,
        effects: &FakeEffects,
        approval_id: &str,
    ) -> Result<ApprovalAnswer, String> {
        resolve_browser_fill_in_state(state, effects, approval_id, Some("login-a".to_string()))
    }

    fn declined(effects: &FakeEffects, approval_id: &str) -> bool {
        effects
            .calls()
            .contains(&Effect::EmitBrowserApprovalCancelled {
                kind: ApprovalKind::Fill,
                approval_id: approval_id.to_string(),
                reason: "denied",
            })
    }

    #[test]
    fn cancelling_the_native_dialog_keeps_the_request_waiting() {
        let (state, approval_id, receiver) = ready_fill("Northwind", "fictional-user");
        let effects = FakeEffects::refusing_natively(std::env::temp_dir());
        assert_eq!(
            fill(&state, &effects, &approval_id),
            Ok(ApprovalAnswer::Waiting)
        );
        assert!(receiver.try_recv().is_err());
        assert!(state.is_open(&approval_id));
        assert!(!declined(&effects, &approval_id));
        assert!(effects.calls().is_empty());
    }

    #[test]
    fn approving_again_after_a_native_cancel_sends_the_login() {
        let (state, approval_id, receiver) = ready_fill("Northwind", "fictional-user");
        let effects = FakeEffects::answering_natively(std::env::temp_dir(), &[false, true]);
        assert_eq!(
            fill(&state, &effects, &approval_id),
            Ok(ApprovalAnswer::Waiting)
        );
        assert_eq!(
            fill(&state, &effects, &approval_id),
            Ok(ApprovalAnswer::Sent)
        );
        assert_eq!(effects.native_prompts().len(), 2);
        assert!(
            matches!(receiver.try_recv(), Ok(ApprovalDecision::Selected(id)) if id == "login-a")
        );
    }

    #[test]
    fn the_third_unconfirmed_dialog_declines_the_request() {
        let (state, approval_id, receiver) = ready_fill("Northwind", "fictional-user");
        let effects = FakeEffects::refusing_natively(std::env::temp_dir());
        assert_eq!(
            fill(&state, &effects, &approval_id),
            Ok(ApprovalAnswer::Waiting)
        );
        assert_eq!(
            fill(&state, &effects, &approval_id),
            Ok(ApprovalAnswer::Waiting)
        );
        assert!(!declined(&effects, &approval_id));
        assert_eq!(
            fill(&state, &effects, &approval_id),
            Ok(ApprovalAnswer::Declined)
        );
        assert!(matches!(receiver.try_recv(), Ok(ApprovalDecision::Denied)));
        assert!(declined(&effects, &approval_id));
        assert_eq!(effects.native_prompts().len(), 3);
        assert!(fill(&state, &effects, &approval_id).is_err());
        assert_eq!(effects.native_prompts().len(), 3);
    }

    #[test]
    fn the_window_declines_at_once_without_a_dialog() {
        let (state, approval_id, receiver) = ready_fill("Northwind", "fictional-user");
        let effects = effects();
        assert_eq!(
            resolve_browser_fill_in_state(&state, &effects, &approval_id, None),
            Ok(ApprovalAnswer::Declined)
        );
        assert!(effects.native_prompts().is_empty());
        assert!(matches!(receiver.try_recv(), Ok(ApprovalDecision::Denied)));
    }

    #[test]
    fn a_request_that_ends_while_the_dialog_is_open_is_not_left_waiting() {
        let (state, approval_id, receiver) = ready_fill("Northwind", "fictional-user");
        let end = || state.cancel_pending();
        let effects = FakeEffects::acting_during_native(std::env::temp_dir(), &end);
        let answer = fill(&state, &effects, &approval_id);
        assert!(answer.is_err(), "{answer:?}");
        assert!(matches!(receiver.try_recv(), Ok(ApprovalDecision::Denied)));
        assert!(effects
            .calls()
            .contains(&Effect::EmitBrowserApprovalCancelled {
                kind: ApprovalKind::Fill,
                approval_id: approval_id.clone(),
                reason: "expired",
            }));
    }

    #[test]
    fn a_request_that_expires_while_the_dialog_is_open_is_not_left_waiting() {
        let (state, approval_id, _receiver) = ready_fill("Northwind", "fictional-user");
        let end = || state.expire_pending();
        let effects = FakeEffects::acting_during_native(std::env::temp_dir(), &end);
        let answer = fill(&state, &effects, &approval_id);
        assert!(answer.is_err(), "{answer:?}");
        assert!(!state.is_open(&approval_id));
    }

    #[test]
    fn the_broker_opens_no_more_than_three_dialogs_for_one_request() {
        let (state, approval_id, _receiver) = ready_fill("Northwind", "fictional-user");
        let choice = || ConfirmedChoice::Selected("login-a".to_string());
        let mut last = Vec::new();
        for _ in 0..NATIVE_PROMPTS_PER_APPROVAL {
            let (claim, _) = state
                .begin_native_confirmation(&approval_id, choice())
                .expect("dialog");
            last.push(claim.is_last_prompt());
        }
        assert_eq!(last, vec![false, false, true]);
        assert_eq!(
            state
                .begin_native_confirmation(&approval_id, choice())
                .err(),
            Some("approvalExpired")
        );
    }

    #[test]
    fn the_broker_refuses_an_approval_the_dialog_never_confirmed() {
        let (state, approval_id, receiver) = ready_fill("Northwind", "fictional-user");
        assert_eq!(
            state.decide(
                &approval_id,
                ApprovalDecision::Selected("login-a".to_string())
            ),
            Err(APPROVAL_NOT_CONFIRMED)
        );
        assert!(receiver.try_recv().is_err());
        assert_eq!(state.decide(&approval_id, ApprovalDecision::Denied), Ok(()));
    }

    #[test]
    fn a_held_save_is_withheld_until_the_dialog_confirms_it() {
        let (state, clock) = state_with_clock();
        let (approval_id, _, _receiver) = state
            .begin(
                "save-native",
                NormalizedOrigin::from_request("https://northwind.example").expect("origin"),
                7,
                ApprovalRequest::Save {
                    kind: SaveKind::New,
                    title: "Northwind".to_string(),
                    username: "fictional-user".to_string(),
                    password: Zeroizing::new("fictional-secret".to_string()),
                    candidates: Vec::new(),
                },
            )
            .expect("begin");
        let_delay_pass(&state, &clock);
        assert!(state.save_payload_if_bound(&approval_id).is_none());
        assert_eq!(
            state.decide(&approval_id, ApprovalDecision::Saved),
            Err(APPROVAL_NOT_CONFIRMED)
        );
    }

    #[test]
    fn a_second_approval_while_the_dialog_is_open_is_refused() {
        let (state, approval_id, _receiver) = ready_fill("Northwind", "fictional-user");
        let (claim, _) = state
            .begin_native_confirmation(
                &approval_id,
                crate::application::browser_fill_broker::ConfirmedChoice::Selected(
                    "login-a".to_string(),
                ),
            )
            .expect("first dialog");
        assert_eq!(
            state
                .begin_native_confirmation(
                    &approval_id,
                    crate::application::browser_fill_broker::ConfirmedChoice::Selected(
                        "login-a".to_string()
                    )
                )
                .err(),
            Some(APPROVAL_BUSY)
        );
        assert_eq!(
            resolve_browser_fill_in_state(
                &state,
                &effects(),
                &approval_id,
                Some("login-a".to_string())
            ),
            Err(APPROVAL_BUSY_MESSAGE.to_string())
        );
        assert_eq!(
            state.decide(
                &approval_id,
                ApprovalDecision::Selected("login-a".to_string())
            ),
            Err(APPROVAL_BUSY)
        );
        drop(claim);
        assert!(state
            .begin_native_confirmation(
                &approval_id,
                crate::application::browser_fill_broker::ConfirmedChoice::Selected(
                    "login-a".to_string()
                )
            )
            .is_ok());
    }

    #[test]
    fn a_request_withdrawn_while_the_dialog_is_open_releases_nothing() {
        let (state, approval_id, receiver) = ready_fill("Northwind", "fictional-user");
        let (claim, _) = state
            .begin_native_confirmation(
                &approval_id,
                crate::application::browser_fill_broker::ConfirmedChoice::Selected(
                    "login-a".to_string(),
                ),
            )
            .expect("dialog");
        state.cancel_pending();
        assert!(!claim.confirm());
        assert!(matches!(receiver.try_recv(), Ok(ApprovalDecision::Denied)));
        assert_eq!(
            state.decide(
                &approval_id,
                ApprovalDecision::Selected("login-a".to_string())
            ),
            Err("approvalExpired")
        );
    }

    #[test]
    fn a_selection_the_request_did_not_offer_opens_no_dialog() {
        let (state, approval_id, receiver) = ready_fill("Northwind", "fictional-user");
        let effects = effects();
        assert!(resolve_browser_fill_in_state(
            &state,
            &effects,
            &approval_id,
            Some("login-b".to_string())
        )
        .is_err());
        assert!(effects.native_prompts().is_empty());
        assert!(matches!(
            receiver.try_recv(),
            Ok(ApprovalDecision::InvalidSelection)
        ));
    }

    #[test]
    fn a_confirmed_approval_is_not_refused_for_the_focus_the_dialog_took() {
        let (state, approval_id, receiver) = ready_fill("Northwind", "fictional-user");
        let (claim, _) = state
            .begin_native_confirmation(
                &approval_id,
                crate::application::browser_fill_broker::ConfirmedChoice::Selected(
                    "login-a".to_string(),
                ),
            )
            .expect("dialog");
        state.window_focus_changed(false);
        state.window_focus_changed(true);
        assert!(claim.confirm());
        assert_eq!(
            state.decide(
                &approval_id,
                ApprovalDecision::Selected("login-a".to_string())
            ),
            Ok(())
        );
        assert!(matches!(
            receiver.try_recv(),
            Ok(ApprovalDecision::Selected(_))
        ));
    }

    #[test]
    fn the_dialog_cannot_be_requested_before_the_focus_delay() {
        let (state, _clock) = state_with_clock();
        state.window_focus_changed(true);
        let (approval_id, _, _receiver) = state
            .begin(
                "request-early",
                NormalizedOrigin::from_request("https://northwind.example").expect("origin"),
                7,
                ApprovalRequest::Fill {
                    candidate_ids: HashSet::from(["login-a".to_string()]),
                },
            )
            .expect("begin");
        assert_eq!(
            state
                .begin_native_confirmation(
                    &approval_id,
                    crate::application::browser_fill_broker::ConfirmedChoice::Selected(
                        "login-a".to_string()
                    )
                )
                .err(),
            Some(APPROVAL_TOO_SOON)
        );
    }

    #[test]
    fn website_text_cannot_reshape_the_dialog() {
        assert_eq!(
            prompt_text("North\u{0}wind\n\u{1b}[31mBank\t"),
            "North wind [31mBank"
        );
        let long = "a".repeat(500);
        let shortened = prompt_text(&long);
        assert_eq!(shortened.chars().count(), 121);
        assert!(shortened.ends_with('…'));
        let (state, approval_id, _receiver) = ready_fill("Bank\r\nApprove now", "");
        let (_claim, prompt) = state
            .begin_native_confirmation(
                &approval_id,
                crate::application::browser_fill_broker::ConfirmedChoice::Selected(
                    "login-a".to_string(),
                ),
            )
            .expect("dialog");
        assert_eq!(
            prompt.message,
            "Fill Bank Approve now on northwind.example? Sesame gives the browser this login's password."
        );
        assert!(!prompt.message.contains('\n'));
    }

    #[test]
    fn a_confirmation_only_allows_the_decision_it_confirmed() {
        let (state, approval_id, receiver) = ready_fill("Northwind", "fictional-user");
        let (claim, _) = state
            .begin_native_confirmation(
                &approval_id,
                ConfirmedChoice::Selected("login-a".to_string()),
            )
            .expect("dialog");
        assert!(claim.confirm());
        assert_eq!(
            state.decide(&approval_id, ApprovalDecision::Create(None)),
            Err(APPROVAL_NOT_CONFIRMED)
        );
        assert_eq!(
            state.decide(&approval_id, ApprovalDecision::Saved),
            Err(APPROVAL_NOT_CONFIRMED)
        );
        assert!(receiver.try_recv().is_err());
        assert_eq!(
            state.decide(
                &approval_id,
                ApprovalDecision::Selected("login-a".to_string())
            ),
            Err(APPROVAL_NOT_CONFIRMED)
        );
        let (again, _) = state
            .begin_native_confirmation(
                &approval_id,
                ConfirmedChoice::Selected("login-a".to_string()),
            )
            .expect("a refused decision lets the person be asked again");
        assert!(again.confirm());
        assert_eq!(
            state.decide(
                &approval_id,
                ApprovalDecision::Selected("login-a".to_string())
            ),
            Ok(())
        );
        assert!(matches!(
            receiver.try_recv(),
            Ok(ApprovalDecision::Selected(_))
        ));
    }

    #[test]
    fn a_confirmed_request_cannot_open_a_second_dialog_before_it_is_decided() {
        let (state, approval_id, _receiver) = ready_fill("Northwind", "fictional-user");
        let (claim, _) = state
            .begin_native_confirmation(
                &approval_id,
                ConfirmedChoice::Selected("login-a".to_string()),
            )
            .expect("dialog");
        assert!(claim.confirm());
        assert_eq!(
            state
                .begin_native_confirmation(
                    &approval_id,
                    ConfirmedChoice::Selected("login-a".to_string()),
                )
                .err(),
            Some(APPROVAL_BUSY)
        );
    }

    #[test]
    fn the_dialog_knows_when_its_request_stops_waiting() {
        let (state, approval_id, _receiver) = ready_fill("Northwind", "fictional-user");
        assert!(!state.is_waiting_for_confirmation(&approval_id));
        let (claim, _) = state
            .begin_native_confirmation(
                &approval_id,
                ConfirmedChoice::Selected("login-a".to_string()),
            )
            .expect("dialog");
        assert!(state.is_waiting_for_confirmation(&approval_id));
        state.cancel_pending();
        assert!(!state.is_waiting_for_confirmation(&approval_id));
        drop(claim);
    }

    #[test]
    fn the_fill_prompt_warns_about_a_login_saved_for_another_address() {
        let (state, clock) = state_with_clock();
        let (approval_id, _, _receiver) = state
            .begin(
                "request-site",
                NormalizedOrigin::from_request("https://shop.northwind.example").expect("origin"),
                7,
                ApprovalRequest::Fill {
                    candidate_ids: HashSet::from(["login-a".to_string()]),
                },
            )
            .expect("begin");
        state
            .publish(
                &approval_id,
                ApprovalEvent::Fill(BrowserFillRequestEvent {
                    approval_id: approval_id.clone(),
                    origin: "https://shop.northwind.example".to_string(),
                    hostname: "shop.northwind.example".to_string(),
                    candidates: vec![BrowserFillCandidate {
                        id: "login-a".to_string(),
                        title: "Northwind".to_string(),
                        username: "fictional-user".to_string(),
                        email: String::new(),
                        saved_origin: "https://northwind.example".to_string(),
                        match_kind: "site",
                    }],
                    expires_in_seconds: 60,
                    expires_at_unix_ms: 0,
                }),
            )
            .expect("published");
        let_delay_pass(&state, &clock);
        let (_claim, prompt) = state
            .begin_native_confirmation(
                &approval_id,
                ConfirmedChoice::Selected("login-a".to_string()),
            )
            .expect("dialog");
        assert!(prompt.message.ends_with(
            " This login was saved for https://northwind.example, not for this exact address."
        ));
    }

    fn candidate(match_kind: &'static str) -> BrowserFillCandidate {
        BrowserFillCandidate {
            id: "login-a".to_string(),
            title: "Northwind".to_string(),
            username: "fictional-user".to_string(),
            email: String::new(),
            saved_origin: "https://north\u{202E}wind.example".to_string(),
            match_kind,
        }
    }

    fn replace_prompt(match_kind: &'static str) -> String {
        let event =
            ApprovalEvent::Save(crate::application::browser_fill::BrowserSaveRequestEvent {
                approval_id: "save-site".to_string(),
                origin: "https://shop.northwind.example".to_string(),
                hostname: "shop.northwind.example".to_string(),
                kind: "update",
                title: "Northwind".to_string(),
                username: "fictional-user".to_string(),
                candidates: vec![candidate(match_kind)],
                expires_in_seconds: 60,
                expires_at_unix_ms: 0,
            });
        NativePrompt::for_request(&event, Some("login-a"))
            .expect("prompt")
            .message
    }

    #[test]
    fn the_replace_prompt_warns_about_a_login_saved_for_another_address() {
        for match_kind in ["site", "wwwAlias"] {
            assert_eq!(
                replace_prompt(match_kind),
                "Replace the saved password of Northwind as fictional-user with the one from shop.northwind.example? This login was saved for https://northwind.example, not for this exact address."
            );
        }
        assert_eq!(
            replace_prompt("exact"),
            "Replace the saved password of Northwind as fictional-user with the one from shop.northwind.example?"
        );
    }

    #[test]
    fn the_one_time_code_prompt_warns_about_a_login_saved_for_another_address() {
        let totp = |match_kind: &'static str| {
            let event =
                ApprovalEvent::Totp(crate::application::browser_fill::BrowserTotpRequestEvent {
                    approval_id: "totp-site".to_string(),
                    origin: "https://shop.northwind.example".to_string(),
                    hostname: "shop.northwind.example".to_string(),
                    candidates: vec![crate::application::browser_fill::TotpFillCandidate {
                        id: "login-a".to_string(),
                        title: "Northwind".to_string(),
                        username: "fictional-user".to_string(),
                        saved_origin: "https://northwind.example".to_string(),
                        match_kind,
                    }],
                    expires_in_seconds: 60,
                    expires_at_unix_ms: 0,
                });
            NativePrompt::for_request(&event, Some("login-a"))
                .expect("prompt")
                .message
        };
        assert!(totp("site").ends_with(
            "? This login was saved for https://northwind.example, not for this exact address."
        ));
        assert!(!totp("exact").contains("This login was saved for"));
    }

    #[test]
    fn the_change_prompt_warns_about_a_login_saved_for_another_address() {
        let change = |match_kind: &'static str| {
            let event = ApprovalEvent::Change(
                crate::application::browser_fill::BrowserChangeRequestEvent {
                    approval_id: "change-site".to_string(),
                    origin: "https://shop.northwind.example".to_string(),
                    hostname: "shop.northwind.example".to_string(),
                    candidates: vec![crate::application::browser_fill::BrowserFillCandidate {
                        id: "login-a".to_string(),
                        title: "Northwind".to_string(),
                        username: "fictional-user".to_string(),
                        email: String::new(),
                        saved_origin: "https://northwind.example".to_string(),
                        match_kind,
                    }],
                    unconfirmed: Vec::new(),
                    expires_in_seconds: 60,
                    expires_at_unix_ms: 0,
                },
            );
            NativePrompt::for_request(&event, Some("login-a"))
                .expect("prompt")
                .message
        };
        assert!(change("wwwAlias").ends_with(
            "keeps the current one in history. This login was saved for https://northwind.example, not for this exact address."
        ));
        assert!(change("exact").ends_with("keeps the current one in history."));
    }

    #[test]
    fn invisible_direction_and_zero_width_characters_are_removed() {
        assert_eq!(
            prompt_text("North\u{202E}wind\u{200B} Bank\u{2066}"),
            "North wind Bank"
        );
    }
}
