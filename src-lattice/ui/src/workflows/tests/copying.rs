use super::*;
use crate::approval::{Bridge, ClipboardJob, Event as Live};
use crate::backend::Stamp;
use crate::window::Window;
use latticeui::ui::{ResetSender, Sender};
use std::sync::atomic::AtomicBool;

const PASSWORD: &str = "fictional-harbor-secret-99";
const NOTES: &str = "Primary console";

struct Nearby(bool);

impl Bridge for Nearby {
    fn launch_quick(self: Arc<Self>, _: Stamp, _: bool, _: HashMap<Arc<str>, usize>) -> bool {
        self.0
    }
    fn bind(&self, _: Sender<Msg>) {}
    fn focus(&self, _: bool) {}
    fn bind_reset(&self, _: ResetSender<Msg>) {}
}

struct Slow {
    window: Window,
    resume: mpsc::Sender<()>,
}

fn password_on_its_way(button: &str) -> Slow {
    let (mut window, started, resume) = slow_vault();
    click(&mut window.runtime, "account-0");
    click(&mut window.runtime, button);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    Slow { window, resume }
}

fn slow_vault() -> (Window, mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (vault, snap, state) = CapableVault::new();
    let (started_tx, started) = mpsc::channel();
    let (resume, resume_rx) = mpsc::channel();
    {
        let mut state = state.lock().unwrap();
        state.require_presence = false;
        state.pause_release = Some((started_tx, resume_rx));
    }
    let style = stylist(Stylesheet::parse(""), 1120., 760., false);
    let mut window = Application::new(Desktop::with_records(false, snap, vault).unwrap())
        .window(style, latticeui::text::SystemText::new());
    window.bind_broker(Arc::new(Nearby(false)));
    window.event(&Event::Focus(true));
    window.runtime.advance(Duration::ZERO);
    (window, started, resume)
}

fn job(value: &str, from_quick_access: bool) -> (Msg, mpsc::Receiver<bool>) {
    let (reply, answer) = mpsc::sync_channel(4);
    let job = ClipboardJob {
        value: value.into(),
        lifetime: Duration::from_secs(30),
        expires: None,
        from_quick_access,
        active: AtomicBool::new(true),
        reply,
    };
    (Msg::Live(Live::Clipboard(Arc::new(job))), answer)
}

fn send<M: latticeui::layout::TextMeasure>(rt: &mut Runtime<Desktop, M>, message: Msg) {
    rt.sender().send(message).unwrap();
    rt.advance(Duration::ZERO);
}

impl Slow {
    fn arrive(&mut self) {
        self.resume.send(()).unwrap();
        pump_worker(&mut self.window.runtime);
    }

    fn taken(&mut self) -> Vec<String> {
        self.write(true)
    }

    fn write(&mut self, success: bool) -> Vec<String> {
        let requests = self.window.clipboard();
        requests
            .iter()
            .map(|request| match request {
                ClipboardRequest::Copy { text, .. } => {
                    self.window.clipboard_written(success);
                    text.expose().to_owned()
                }
                ClipboardRequest::Paste => "paste".into(),
            })
            .collect()
    }

    fn step(&mut self, step: &str) {
        let rt = &mut self.window.runtime;
        match step {
            "tab" => {
                self.window.event(&Event::Key(KeyEvent {
                    key: Key::Tab,
                    pressed: true,
                    repeat: false,
                    text: None,
                    modifiers: Modifiers::default(),
                }));
            }
            "another app" => {
                self.window.event(&Event::Focus(false));
            }
            "another app and back" => {
                self.window.event(&Event::Focus(false));
                self.window.event(&Event::Focus(true));
            }
            "another answer" => {
                let answer = worker::ReplyMessage(u64::MAX, Err(Failure::Conflict));
                send(rt, Msg::Finished(answer));
            }
            "fresh list" => send(rt, Msg::Refresh),
            "lock" => send(rt, Msg::Lock),
            "quit" => send(rt, Msg::Live(Live::Quit)),
            "time to lock" => {
                let (limit, _) = rt.program.idle_reset().unwrap();
                rt.advance(limit);
            }
            "approval" => {
                let (offer, _answer) = shown::offer(7);
                send(rt, Msg::Live(Live::Show(Arc::new(offer))));
            }
            "a reveal ends" => {
                let expiry = rt.program.workflows.revealed.expiry;
                send(rt, Msg::Workflow(WorkflowMsg::HideRevealed(expiry)));
            }
            "quick access here" => send(rt, Msg::OpenQuick),
            "quick access window" => {
                let (known, _) = vault_key::security();
                rt.program.store.connected.data = known.program.store.connected.data.clone();
                self.window.bind_broker(Arc::new(Nearby(true)));
                send(&mut self.window.runtime, Msg::OpenQuick);
                assert!(self.window.runtime.program.quick.is_none());
                self.window.event(&Event::Focus(false));
            }
            "look at another item" => {
                click(rt, "account-1");
                click(rt, "account-0");
            }
            id => click(rt, id),
        }
    }

    fn quick_access(&mut self) -> mpsc::Receiver<bool> {
        let (job, answer) = job("fictional-quick-value", true);
        send(&mut self.window.runtime, job);
        answer
    }
}

#[test]
fn moving_on_cancels_a_waiting_copy() {
    for (button, value) in [
        ("copy-password", PASSWORD),
        ("copy-username", "alex@harbor.test"),
    ] {
        for (step, kept) in [
            ("tab", true),
            ("item-more", true),
            ("another answer", true),
            ("fresh list", true),
            ("a reveal ends", true),
            ("account-1", false),
            ("look at another item", false),
            ("back", false),
            ("edit-login", false),
            ("quick access here", false),
            ("quick access window", false),
            ("approval", false),
            ("another app", false),
            ("another app and back", false),
            ("lock", false),
            ("time to lock", false),
            ("quit", false),
        ] {
            for arrived in [false, true] {
                let mut slow = password_on_its_way(button);
                if arrived {
                    slow.arrive();
                }
                slow.step(step);
                if !arrived {
                    slow.arrive();
                }
                let expected: &[&str] = if kept { &[value] } else { &[] };
                assert_eq!(
                    slow.taken(),
                    expected,
                    "{button}, {step}, arrived {arrived}"
                );
                slow.window.runtime.advance(Duration::ZERO);
                let said = slow.window.runtime.program.toasts.text().is_some();
                assert_eq!(said, kept, "{button}, {step}, arrived {arrived}");
                assert!(slow.taken().is_empty());
            }
        }
    }
}

#[test]
fn only_the_newest_copy_reaches_the_clipboard() {
    for arrived in [false, true] {
        let mut slow = password_on_its_way("copy-password");
        if arrived {
            slow.arrive();
        }
        slow.step("copy-notes");
        if !arrived {
            slow.arrive();
        }
        assert_eq!(slow.taken(), [NOTES]);

        slow.step("copy-notes");
        slow.step("copy-password");
        pump_worker(&mut slow.window.runtime);
        assert_eq!(slow.taken(), [PASSWORD]);
    }
}

#[test]
fn a_quick_access_copy_replaces_a_waiting_one_and_survives_moving_on() {
    for arrived in [false, true] {
        for (step, kept) in [
            ("another app", true),
            ("another answer", true),
            ("back", true),
            ("copy-notes", false),
            ("approval", false),
            ("lock", false),
        ] {
            let mut slow = password_on_its_way("copy-password");
            if arrived {
                slow.arrive();
            }
            let answer = slow.quick_access();
            slow.step(step);
            if !arrived {
                slow.arrive();
            }
            let expected: &[&str] = match step {
                "copy-notes" => &[NOTES],
                "approval" | "lock" => &[],
                _ => &["fictional-quick-value"],
            };
            assert_eq!(slow.taken(), expected, "{step}, arrived {arrived}");
            assert_eq!(answer.try_recv(), Ok(kept), "{step}, arrived {arrived}");
        }
    }
}

#[test]
fn opening_an_item_cancels_a_copy_from_another_row() {
    for arrived in [false, true] {
        for (steps, kept) in [(&[][..], true), (&["account-0"], false)] {
            let (mut window, started, resume) = slow_vault();
            click(&mut window.runtime, "account-0");
            click(&mut window.runtime, "back");
            home::copy_from_menu(&mut window.runtime, "account-1", "account-copy-password");
            started.recv_timeout(Duration::from_secs(5)).unwrap();
            let mut slow = Slow { window, resume };
            if arrived {
                slow.arrive();
            }
            for step in steps {
                slow.step(step);
            }
            if !arrived {
                slow.arrive();
            }
            let expected: &[&str] = if kept {
                &["fictional-studio-secret-88"]
            } else {
                &[]
            };
            assert_eq!(slow.taken(), expected, "{steps:?}, arrived {arrived}");
        }
    }
}

#[test]
fn a_terminal_copy_needs_sesame_in_front() {
    for (from_quick_access, leaves, arrived, kept) in [
        (false, false, false, true),
        (false, true, false, false),
        (false, true, true, false),
        (true, true, false, true),
        (true, true, true, true),
    ] {
        let (mut window, _, resume) = slow_vault();
        window.event(&Event::Focus(false));
        window.runtime.advance(Duration::ZERO);
        window.event(&Event::Focus(true));
        let (job, answer) = job("fictional-terminal-value", from_quick_access);
        window.runtime.sender().send(job).unwrap();
        if arrived {
            window.runtime.advance(Duration::ZERO);
        }
        if leaves {
            window.event(&Event::Focus(false));
        }
        if !arrived {
            window.runtime.advance(Duration::ZERO);
        }
        let taken = Slow { window, resume }.taken();
        assert_eq!(taken.len(), usize::from(kept));
        assert_eq!(answer.try_recv(), Ok(kept));
    }
}

#[test]
fn changing_the_master_password_cancels_a_terminal_copy() {
    let (mut rt, _held) = vault_key::security();
    rt.program.approval.focused = true;
    let (job, answer) = job("fictional-terminal-value", false);
    send(&mut rt, job);
    assert!(rt.program.copy.ready());
    click(&mut rt, "change-master-password");
    assert!(rt.clipboard().is_empty());
    assert_eq!(answer.try_recv(), Ok(false));
}

#[test]
fn a_wiped_recovery_kit_never_reaches_the_clipboard() {
    for leaves in [false, true] {
        let (mut rt, _host, started, release) = paused_sign_in(true);
        click(&mut rt, "setup-start");
        for id in ["setup-password", "setup-confirm"] {
            type_secret(&mut rt, id, "fictional-orchard-valley-393");
        }
        click(&mut rt, "setup-create");
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        release.send(()).unwrap();
        pump_worker(&mut rt);
        let saved = input::node(&rt, "setup-saved").unwrap();
        rt.view_mut().focus(Some(saved), true);
        setup_copy_key(&mut rt, true);
        if leaves {
            send_key(&mut rt, Key::Enter);
            assert!(rt.program.workflows.setup.recovery_kit.is_empty());
        }
        assert_eq!(rt.clipboard().len(), usize::from(!leaves));
    }
}

#[test]
fn a_failed_copy_says_so_and_can_be_tried_again() {
    let mut slow = password_on_its_way("copy-password");
    slow.arrive();
    assert_eq!(slow.write(false), [PASSWORD]);
    slow.window.runtime.advance(Duration::ZERO);
    let said = slow.window.runtime.program.toasts.text();
    assert_eq!(said.as_deref(), Some("Couldn't copy. Try again"));
    let answer = slow.quick_access();
    assert_eq!(slow.write(false), ["fictional-quick-value"]);
    assert_eq!(answer.try_recv(), Ok(false));
    slow.step("copy-password");
    pump_worker(&mut slow.window.runtime);
    assert_eq!(slow.taken(), [PASSWORD]);
}

#[test]
fn a_paste_goes_through_beside_a_copy() {
    let mut slow = password_on_its_way("copy-password");
    slow.arrive();
    let search = input::node(&slow.window.runtime, SEARCH_ID).unwrap();
    slow.window.runtime.view_mut().focus(Some(search), true);
    slow.window.event(&Event::Key(KeyEvent {
        key: Key::Char('v'),
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Modifiers {
            ctrl: true,
            ..Default::default()
        },
    }));
    let mut taken = slow.taken();
    taken.sort();
    assert_eq!(taken, [PASSWORD, "paste"]);
}
