use super::*;
use crate::approval::{Bridge, ClipboardJob, Event as Live};
use crate::window::Window;
use latticeui::ui::{ResetSender, Sender};
use std::sync::atomic::AtomicBool;

const PASSWORD: &str = "fictional-harbor-secret-99";
const NOTES: &str = "Primary console";

struct Nearby;

impl Bridge for Nearby {
    fn bind(&self, _: Sender<Msg>) {}
    fn focus(&self, _: bool) {}
    fn bind_reset(&self, _: ResetSender<Msg>) {}
}

struct Slow {
    window: Window,
    resume: mpsc::Sender<()>,
}

fn password_on_its_way(button: &str) -> Slow {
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
    window.bind_broker(Arc::new(Nearby));
    window.event(&Event::Focus(true));
    click(&mut window.runtime, "account-0");
    click(&mut window.runtime, button);
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    Slow { window, resume }
}

impl Slow {
    fn arrive(&mut self) {
        self.resume.send(()).unwrap();
        pump_worker(&mut self.window.runtime);
    }

    fn taken(&mut self) -> Vec<String> {
        let requests = self.window.clipboard();
        requests
            .iter()
            .map(|request| {
                self.window.clipboard_written(true);
                match request {
                    ClipboardRequest::Copy { text, .. } => text.expose().to_owned(),
                    ClipboardRequest::Paste => "paste".into(),
                }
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
            "another answer" => {
                let answer = worker::ReplyMessage(u64::MAX, Err(Failure::Conflict));
                rt.sender().send(Msg::Finished(answer)).unwrap();
                rt.advance(Duration::ZERO);
            }
            "fresh list" | "lock" => {
                let message = if step == "lock" {
                    Msg::Lock
                } else {
                    Msg::Refresh
                };
                rt.sender().send(message).unwrap();
                rt.advance(Duration::ZERO);
            }
            id => click(rt, id),
        }
    }

    fn quick_access(&mut self) -> mpsc::Receiver<bool> {
        let (reply, answer) = mpsc::sync_channel(4);
        let job = ClipboardJob {
            value: "fictional-quick-value".into(),
            lifetime: Duration::from_secs(30),
            expires: None,
            from_quick_access: true,
            active: AtomicBool::new(true),
            reply,
        };
        let job = Msg::Live(Live::Clipboard(Arc::new(job)));
        self.window.runtime.sender().send(job).unwrap();
        self.window.runtime.advance(Duration::ZERO);
        answer
    }
}

#[test]
fn only_moving_on_cancels_a_waiting_copy() {
    for (button, value) in [
        ("copy-password", PASSWORD),
        ("copy-username", "alex@harbor.test"),
    ] {
        for (step, kept) in [
            ("tab", true),
            ("item-more", true),
            ("another answer", true),
            ("fresh list", true),
            ("account-1", false),
            ("back", false),
            ("another app", false),
            ("lock", false),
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
                "lock" => &[],
                _ => &["fictional-quick-value"],
            };
            assert_eq!(slow.taken(), expected, "{step}, arrived {arrived}");
            assert_eq!(answer.try_recv(), Ok(kept), "{step}, arrived {arrived}");
        }
    }
}
