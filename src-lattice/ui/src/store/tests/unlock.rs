use super::*;
use crate::approval::{Event as Live, Offer, Reply};
use latticeui::platform::session::{HostSession, HostState, Monitor};
use std::sync::atomic::{AtomicBool, Ordering};

struct Adapter {
    revoke: mpsc::Sender<()>,
    events: mpsc::Sender<&'static str>,
    resume: mpsc::Receiver<Result<Snapshot, Failure>>,
}

impl RecordVault for Adapter {
    fn unlock(&mut self, password: Secret, live: &dyn Fn() -> bool) -> Result<Snapshot, Failure> {
        assert!(live());
        if password.expose() != "fictional" {
            self.events.send("denied").unwrap();
            return Err(Failure::Denied);
        }
        drop(password);
        self.events.send("checking").unwrap();
        let reply = self.resume.recv_timeout(Duration::from_secs(5)).unwrap();
        self.events
            .send(if live() { "current" } else { "retired" })
            .unwrap();
        reply
    }

    fn session_revoker(&self) -> Option<Box<dyn Fn() + Send>> {
        let revoke = self.revoke.clone();
        Some(Box::new(move || {
            let _ = revoke.send(());
        }))
    }

    fn lock(&mut self) {
        let _ = self.events.send("locked");
    }

    fn reopen(&mut self) -> Result<Snapshot, Failure> {
        panic!("fixture reopen")
    }

    fn save(
        &mut self,
        _: Draft<String, String>,
        _: Option<Secret>,
        _: &dyn Fn() -> bool,
    ) -> Result<Record, Failure> {
        panic!("unexpected write")
    }

    fn refresh(&mut self) -> Result<Snapshot, Failure> {
        panic!("unexpected refresh")
    }

    fn search(&mut self, _: &str) -> Result<Vec<String>, Failure> {
        panic!("unexpected search")
    }
}

struct Host {
    revoked: mpsc::Receiver<()>,
    session: HostSession,
    events: mpsc::Receiver<&'static str>,
    resume: mpsc::Sender<Result<Snapshot, Failure>>,
}

impl Host {
    fn expect(&self, event: &str) {
        assert_eq!(
            self.events.recv_timeout(Duration::from_secs(5)).unwrap(),
            event
        );
    }

    fn approve(&self) {
        self.resume
            .send(Ok(snapshot(vec![record("Bay", 1)])))
            .unwrap();
    }
}

fn start_locked(state: HostState) -> (Test, Host) {
    let (monitor, session) = Monitor::from_host(state);
    let (revoke, revoked) = mpsc::channel();
    let (events, rx) = mpsc::channel();
    let (tx, resume) = mpsc::channel();
    let mut rt = Application::locked_records(
        false,
        Adapter {
            revoke,
            events,
            resume,
        },
        monitor,
    )
    .into_runtime(
        stylist(Stylesheet::parse(""), 1100., 800., false),
        FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    let host = Host {
        revoked,
        session,
        events: rx,
        resume: tx,
    };
    host.expect("locked");
    (rt, host)
}

fn assert_closed(rt: &Test) {
    assert!(rt.program.page.is_none() && rt.program.store.folders.is_none());
    assert_eq!(rt.program.entry_count(), 0);
    assert!(rt.program.unlock.password.is_empty());
    let field = input::node(rt, PASSWORD_ID).unwrap();
    assert_eq!(rt.view().focused(), Some(field));
    assert!(rt.view().field(field).is_none_or(|f| f.value().is_empty()));
}

fn type_password(rt: &mut Test, text: &str) {
    for ch in text.chars() {
        dispatch(
            rt,
            &Event::Key(KeyEvent {
                key: Key::Char(ch),
                pressed: true,
                repeat: false,
                text: Some(ch.to_string().into()),
                modifiers: Default::default(),
            }),
        );
    }
}

fn enter(rt: &mut Test) {
    dispatch(
        rt,
        &Event::Key(KeyEvent {
            key: Key::Enter,
            pressed: true,
            repeat: false,
            text: None,
            modifiers: Default::default(),
        }),
    );
    rt.view_mut().update().unwrap();
}

fn submit(rt: &mut Test, host: &Host) {
    type_password(rt, "fictional");
    enter(rt);
    host.expect("checking");
    assert!(rt.program.unlock.password.is_empty());
    assert!(input::node(rt, PASSWORD_ID).is_none());
    assert_eq!(rt.view().focused(), input::node(rt, "cancel-unlock"));
    assert!(rt.program.store.unlocking());
}

#[test]
fn only_live_input_can_unlock_and_lock_requires_a_fresh_password() {
    let (mut rt, host) = start_locked(HostState::Active);
    assert_closed(&rt);
    for msg in [
        Msg::Password("fictional".into()),
        Msg::Unlock,
        Msg::Reopen,
        Msg::Refresh,
    ] {
        rt.sender().send(msg).unwrap();
    }
    settle(&mut rt);
    assert_closed(&rt);
    enter(&mut rt);
    assert_eq!(
        rt.program.unlock.error.as_deref(),
        Some("Enter your master password.")
    );
    type_password(&mut rt, "incorrect");
    click(&mut rt, "unlock-vault");
    host.expect("denied");
    host.expect("locked");
    settle(&mut rt);
    assert_closed(&rt);
    assert_eq!(
        rt.program.unlock.error.as_deref(),
        Some("Check your master password and try again.")
    );
    submit(&mut rt, &host);
    rt.sender().send(Msg::Unlock).unwrap();
    rt.advance(Duration::ZERO);
    host.approve();
    host.expect("current");
    settle(&mut rt);
    assert_eq!(rt.program.entry_count(), 1);
    assert_eq!(rt.program.page, Some(Page::Vault));
    assert_eq!(rt.view().focused(), input::node(&rt, SEARCH_ID));
    click(&mut rt, "account-0");
    click(&mut rt, "edit-login");
    let old = rt.sender();
    old.send(Msg::Lock).unwrap();
    assert!(rt.advance(Duration::ZERO).session_reset);
    host.expect("locked");
    assert_closed(&rt);
    assert!(!rt.program.editing() && old.send(Msg::Unlock).is_err());
    enter(&mut rt);
    assert_closed(&rt);
    submit(&mut rt, &host);
    host.approve();
    host.expect("current");
    settle(&mut rt);
    assert_eq!(rt.program.entry_count(), 1);
    drop(rt);
    host.expect("locked");
}

#[test]
fn invalid_snapshot_and_unavailable_host_leave_an_empty_retry() {
    let (mut rt, host) = start_locked(HostState::Active);
    for response in [
        Ok(snapshot(vec![record("Bay", 1), record("Bay", 2)])),
        Ok(snapshot(vec![filed("Bay", "missing")])),
        Err(Failure::Busy),
        Err(Failure::Storage),
    ] {
        submit(&mut rt, &host);
        host.resume.send(response).unwrap();
        host.expect("current");
        host.expect("locked");
        settle(&mut rt);
        assert_closed(&rt);
        assert!(rt.program.unlock.error.is_some());
    }
}

#[test]
fn host_revocation_discards_success_even_before_the_window_pumps() {
    let (mut rt, mut host) = start_locked(HostState::Active);
    submit(&mut rt, &host);
    host.session.notify(HostState::Blocked);
    host.session.notify(HostState::Active);
    host.approve();
    host.expect("retired");
    host.expect("locked");
    assert!(rt.program.store.unlocking());
    assert!(rt.advance(Duration::ZERO).session_reset);
    assert_closed(&rt);
}

#[test]
fn cancel_during_authentication_retires_the_request() {
    let (mut rt, host) = start_locked(HostState::Active);
    submit(&mut rt, &host);
    let old = rt.sender();
    click(&mut rt, "cancel-unlock");
    assert_closed(&rt);
    assert!(old.send(Msg::Unlock).is_err());
    host.revoked.try_recv().unwrap();
    host.approve();
    host.expect("retired");
    host.expect("locked");
    settle(&mut rt);
    assert_closed(&rt);
}

#[test]
fn blocked_session_never_sends_input_to_the_host() {
    let (mut rt, mut host) = start_locked(HostState::Blocked);
    rt.advance(Duration::ZERO);
    type_password(&mut rt, "fictional");
    enter(&mut rt);
    assert!(rt.program.unlock.password.is_empty() && !rt.program.store.unlocking());
    host.session.notify(HostState::Active);
    rt.advance(Duration::ZERO);
    assert_closed(&rt);
    drop(rt);
    assert!(host.events.try_iter().all(|e| e == "locked"));
}

#[test]
fn idle_lock_wipes_unsubmitted_input_and_revokes_a_pending_check() {
    let (mut rt, host) = start_locked(HostState::Active);
    type_password(&mut rt, "fictional");
    assert!(!rt.program.unlock.password.is_empty());
    assert!(rt.advance(Duration::from_secs(300)).session_reset);
    assert_closed(&rt);
    host.expect("locked");
    submit(&mut rt, &host);
    assert!(rt.advance(Duration::from_secs(300)).session_reset);
    assert_closed(&rt);
    host.approve();
    host.expect("retired");
    host.expect("locked");
}

#[test]
fn shutdown_revokes_an_in_flight_check() {
    let (mut rt, host) = start_locked(HostState::Active);
    submit(&mut rt, &host);
    rt.shutdown();
    host.revoked.try_recv().unwrap();
    host.approve();
    host.expect("retired");
    host.expect("locked");
    assert!(!rt.program.store.unlocking());
    assert_eq!(rt.program.entry_count(), 0);
}

#[test]
fn a_double_click_submits_once_and_a_queued_success_cannot_cross_lock() {
    let (mut rt, mut host) = start_locked(HostState::Active);
    type_password(&mut rt, "fictional");
    let button = input::node(&rt, "unlock-vault").unwrap();
    rt.apply(vec![Action::Click(button), Action::Click(button)]);
    host.expect("checking");
    host.approve();
    host.expect("current");
    let deadline = Instant::now() + Duration::from_secs(5);
    while rt.task_deadline().is_none_or(|at| at > Instant::now()) {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    host.session.notify(HostState::Blocked);
    host.session.notify(HostState::Active);
    assert!(rt.advance(Duration::ZERO).session_reset);
    host.expect("locked");
    assert_closed(&rt);
    submit(&mut rt, &host);
    host.approve();
    host.expect("current");
    settle(&mut rt);
    assert_eq!(rt.program.entry_count(), 1);
}

#[test]
fn a_missing_worker_permit_discards_the_password() {
    let (mut rt, host) = start_locked(HostState::Active);
    rt.program.store.worker.as_mut().unwrap().gate = None;
    type_password(&mut rt, "fictional");
    enter(&mut rt);
    assert_closed(&rt);
    assert!(rt.program.unlock.error.is_some());
    drop(rt);
    assert!(host.events.try_iter().all(|e| e == "locked"));
}

#[test]
fn an_adapter_without_authentication_cannot_use_its_fixture_reopen() {
    let (monitor, _host) = Monitor::from_host(HostState::Active);
    let mut rt = Application::locked_records(
        false,
        Fixture {
            snapshots: VecDeque::new(),
            writes: mpsc::channel().0,
            response: None,
        },
        monitor,
    )
    .into_runtime(
        stylist(Stylesheet::parse(""), 1100., 800., false),
        FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    type_password(&mut rt, "fictional");
    enter(&mut rt);
    settle(&mut rt);
    assert_closed(&rt);
    assert_eq!(
        rt.program.unlock.error.as_deref(),
        Some("Sesame couldn't open the vault. Try again.")
    );
}

#[test]
fn unified_empty_unlock_focuses_the_import_action() {
    let (mut rt, host) = start_locked(HostState::Active);
    submit(&mut rt, &host);
    host.resume.send(Ok(snapshot(vec![]))).unwrap();
    host.expect("current");
    settle(&mut rt);
    let import = input::node(&rt, "empty-import").unwrap();
    assert_eq!(rt.view().focused(), Some(import));
    let add = input::node(&rt, "add-login").unwrap();
    rt.view_mut().focus(Some(add), true);
    enter(&mut rt);
    assert!(rt.program.editing());
}

fn ask(rt: &mut Test, id: u64) -> (Arc<Offer>, mpsc::Receiver<Reply>) {
    let (reply, answer) = mpsc::sync_channel(1);
    let offer = Arc::new(Offer {
        id,
        title: "A fictional terminal wants a code".into(),
        detail: String::new(),
        origin: String::new(),
        caution: String::new(),
        choices: vec![],
        entry: None,
        extra: None,
        ends: None,
        proof: false,
        sync: false,
        decline: "Decline",
        display: None,
        remember: None,
        active: AtomicBool::new(true),
        reply,
    });
    let show = Msg::Live(Live::Show(offer.clone()));
    rt.sender().send(show).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    (offer, answer)
}

fn asks(rt: &Test) -> bool {
    input::node(rt, "live-decline").is_some()
}

#[test]
fn a_request_that_arrives_while_the_vault_opens_is_asked_once_it_is_open() {
    let (mut rt, host) = start_locked(HostState::Active);
    submit(&mut rt, &host);
    let (_offer, answer) = ask(&mut rt, 1);
    let (ended, gone) = ask(&mut rt, 2);
    assert!(!asks(&rt) && answer.try_recv().is_err() && gone.try_recv().is_err());
    ended.active.store(false, Ordering::Release);
    host.approve();
    host.expect("current");
    settle(&mut rt);
    assert_eq!(rt.program.page, Some(Page::Vault));
    assert!(asks(&rt) && answer.try_recv().is_err());
    click(&mut rt, "live-decline");
    assert!(matches!(answer.try_recv(), Ok(Reply::Declined)));
    settle(&mut rt);
    assert!(!asks(&rt) && gone.try_recv().is_err());
}

#[test]
fn a_locked_vault_refuses_requests_and_a_failed_or_cancelled_unlock_keeps_none() {
    let refused = |answer: &mpsc::Receiver<Reply>| {
        assert!(matches!(answer.try_recv(), Ok(Reply::Unavailable)));
    };
    let (mut rt, host) = start_locked(HostState::Active);
    refused(&ask(&mut rt, 1).1);
    submit(&mut rt, &host);
    let (_offer, failed) = ask(&mut rt, 2);
    host.resume.send(Err(Failure::Busy)).unwrap();
    host.expect("current");
    host.expect("locked");
    settle(&mut rt);
    assert_closed(&rt);
    refused(&failed);
    submit(&mut rt, &host);
    let (_offer, cancelled) = ask(&mut rt, 3);
    click(&mut rt, "cancel-unlock");
    refused(&cancelled);
    assert!(!asks(&rt));
}
