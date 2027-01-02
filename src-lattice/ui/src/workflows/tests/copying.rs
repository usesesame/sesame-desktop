use super::*;
use crate::approval::{Bridge, Event as Live};
use crate::backend::Stamp;
use crate::window::Window;
use latticeui::ui::{ResetSender, Sender};

const PASSWORD: &str = "fictional-harbor-secret-99";

struct Nearby;

impl Bridge for Nearby {
    fn launch_quick(self: Arc<Self>, _: Stamp, _: bool, _: HashMap<Arc<str>, usize>) -> bool {
        true
    }
    fn bind(&self, _: Sender<Msg>) {}
    fn focus(&self, _: bool) {}
    fn bind_reset(&self, _: ResetSender<Msg>) {}
}

struct Slow {
    window: Window,
    started: mpsc::Receiver<()>,
    resume: mpsc::Sender<()>,
}

impl Slow {
    fn new() -> Self {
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
        let (known, _) = vault_key::security();
        let mut services = known.program.store.connected.data.clone().unwrap();
        services.desktop.row_keys = [("rec-1".into(), 0), ("rec-2".into(), 1)].into();
        window.runtime.program.store.connected.data = Some(services);
        window.event(&Event::Focus(true));
        click(&mut window.runtime, "account-0");
        pump_worker(&mut window.runtime);
        Self {
            window,
            started,
            resume,
        }
    }

    fn copying() -> Self {
        let mut slow = Self::new();
        click(&mut slow.window.runtime, "copy-password");
        slow.started.recv_timeout(Duration::from_secs(5)).unwrap();
        slow
    }

    fn answer(&self) {
        self.resume.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(100));
    }

    fn handle(&mut self) {
        self.window.runtime.advance(Duration::ZERO);
        self.window.runtime.view_mut().update().unwrap();
    }

    fn send(&mut self, message: Msg) {
        self.window.runtime.sender().send(message).unwrap();
        self.handle();
    }

    fn taken(&mut self) -> Vec<String> {
        let requests = self.window.clipboard();
        requests
            .iter()
            .map(|request| match request {
                ClipboardRequest::Copy { text, .. } => {
                    self.window.clipboard_written(true);
                    text.expose().to_owned()
                }
                ClipboardRequest::Paste => "paste".into(),
            })
            .collect()
    }
}

#[test]
fn the_activity_list_waits_for_a_copy() {
    let mut slow = Slow::copying();
    slow.send(Msg::Live(Live::ActivityChanged));
    slow.answer();
    slow.handle();
    assert_eq!(slow.taken(), [PASSWORD]);
    assert!(slow.window.runtime.program.store.peeking.is_none());
    slow.handle();
    assert!(slow.window.runtime.program.store.peeking.is_some());
}

#[test]
fn leaving_sesame_cancels_a_copy_that_was_already_answered() {
    for leaves in [false, true] {
        let mut slow = Slow::copying();
        slow.answer();
        if leaves {
            slow.window.event(&Event::Focus(false));
        }
        slow.handle();
        assert_eq!(slow.taken().is_empty(), leaves);
    }
}

#[test]
fn opening_the_quick_access_window_cancels_a_copy() {
    for answered in [false, true] {
        let mut slow = Slow::copying();
        if answered {
            slow.answer();
        }
        slow.send(Msg::OpenQuick);
        assert!(slow.window.runtime.program.quick.is_none());
        if !answered {
            slow.answer();
        }
        slow.handle();
        assert!(slow.taken().is_empty(), "answered {answered}");
    }
}

#[test]
fn an_approval_that_waited_for_a_refresh_cancels_a_copy() {
    let mut slow = Slow::copying();
    slow.send(Msg::Live(Live::Refresh));
    let (mut offer, _answer) = shown::offer(7);
    offer.sync = false;
    slow.send(Msg::Live(Live::Show(Arc::new(offer))));
    assert!(!slow.window.runtime.program.approval.visible());
    slow.answer();
    slow.handle();
    assert!(slow.window.runtime.program.approval.visible());
    click(&mut slow.window.runtime, "live-decline");
    assert!(!slow.window.runtime.program.approval.visible());
    assert!(slow.taken().is_empty());
}

#[test]
fn searching_cancels_a_copy_from_another_row() {
    for answered in [false, true] {
        for searches in [false, true] {
            let mut slow = Slow::new();
            let rt = &mut slow.window.runtime;
            click(rt, "back");
            home::copy_from_menu(rt, "account-1", "account-copy-password");
            slow.started.recv_timeout(Duration::from_secs(5)).unwrap();
            if answered {
                slow.answer();
                slow.handle();
            }
            if searches {
                type_into(&mut slow.window.runtime, SEARCH_ID, "harbor");
            }
            if !answered {
                slow.answer();
            }
            pump_worker(&mut slow.window.runtime);
            assert_eq!(slow.taken().is_empty(), searches, "answered {answered}");
        }
    }
}
