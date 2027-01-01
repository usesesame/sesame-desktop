use super::*;
use crate::approval::Event as Live;
use crate::shell_bridge::{DesktopShell, LastUse, ShellHost};
use latticeui::platform::shell::{ShellCapabilities, capabilities};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

const LIMIT: Duration = Duration::from_secs(300);

#[derive(Clone, Default)]
struct Asked(Arc<AtomicUsize>);

impl Asked {
    fn times(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

impl ShellHost for Asked {
    fn capabilities(&self) -> ShellCapabilities {
        capabilities()
    }
    fn ask_last_use(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
    fn open_external_url(
        &mut self,
        _: &str,
        _: Box<dyn Fn() -> bool + Send>,
    ) -> Result<(), String> {
        Ok(())
    }
    fn set_autostart(&mut self, _: bool, _: bool) -> Result<(), String> {
        Ok(())
    }
    fn apply_quick_access_shortcut(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

fn unused_for(rt: &mut TestRt, idle: Duration) {
    let used = Instant::now().checked_sub(idle).unwrap();
    rt.program.idle.stop();
    rt.program.idle.active(used);
}

fn check(rt: &mut TestRt) {
    let (_, message) = rt.program.plan_idle_warning(Instant::now()).unwrap();
    rt.sender().send(message).unwrap();
    rt.advance(Duration::ZERO);
}

fn answer(rt: &mut TestRt, at: Instant) {
    rt.sender().send(Msg::Live(Live::LastUse(at))).unwrap();
    rt.advance(Duration::ZERO);
}

fn warns(rt: &TestRt) -> bool {
    rt.program.idle_alert().is_some()
}

#[test]
fn use_of_the_computer_moves_the_warning_and_the_lock_together() {
    let asked = Asked::default();
    let mut rt = make_runtime(Desktop::overview(false, true, 3).with_shell_host(asked.clone()));
    let origin = rt.view().origin();
    unused_for(&mut rt, Duration::from_secs(120));
    check(&mut rt);
    assert_eq!((asked.times(), warns(&rt)), (0, false));
    unused_for(&mut rt, Duration::from_secs(269));
    check(&mut rt);
    assert_eq!((asked.times(), warns(&rt)), (1, false));
    unused_for(&mut rt, Duration::from_secs(280));
    check(&mut rt);
    assert_eq!((asked.times(), warns(&rt)), (2, true));

    rt.program.idle.stop();
    rt.program.idle.active(origin);
    assert!(!rt.advance(Duration::from_secs(280)).session_reset);
    answer(&mut rt, origin + Duration::from_secs(200));
    assert!(!warns(&rt));
    assert!(!rt.advance(Duration::from_secs(219)).session_reset);
    assert!(rt.advance(Duration::from_secs(1)).session_reset);
    assert!(rt.program.page.is_none());
}

#[test]
fn reading_a_list_with_the_wheel_or_a_finger_ends_the_warning() {
    let (dx, dy) = (0.0, 40.0);
    let touch = Event::TouchDown {
        id: 1,
        x: 500.0,
        y: 400.0,
    };
    for turn in [Event::Wheel { dx, dy }, Event::Scroll { dx, dy }, touch] {
        let mut rt = make_runtime(Desktop::overview(false, true, 3));
        assert!(!rt.advance(Duration::from_secs(280)).session_reset);
        unused_for(&mut rt, Duration::from_secs(280));
        check(&mut rt);
        assert!(warns(&rt));
        let moved = Event::PointerMoved { x: 500.0, y: 400.0 };
        input::dispatch(&mut rt, &moved);
        assert!(warns(&rt), "moving the pointer is not use");
        for still in [
            Event::Wheel { dx: 0., dy: 0. },
            Event::Scroll { dx: 0., dy: 0. },
        ] {
            input::dispatch(&mut rt, &still);
            assert!(warns(&rt), "{still:?} is not use");
        }
        input::dispatch(&mut rt, &turn);
        assert!(!warns(&rt), "{turn:?} left the warning up");
        assert!(!rt.advance(LIMIT - Duration::from_secs(1)).session_reset);
        assert!(rt.advance(Duration::from_secs(1)).session_reset);
    }
}

#[test]
fn without_an_answer_the_vault_locks_on_time() {
    let asked = Asked::default();
    let mut rt = make_runtime(Desktop::overview(false, true, 3).with_shell_host(asked));
    let origin = rt.view().origin();
    answer(&mut rt, origin.checked_sub(Duration::from_secs(5)).unwrap());
    assert!(!rt.advance(LIMIT - Duration::from_secs(1)).session_reset);
    assert!(rt.advance(Duration::from_secs(1)).session_reset);
    assert!(rt.program.page.is_none());
    answer(&mut rt, origin + LIMIT);
    assert!(rt.program.page.is_none());
}

#[test]
fn use_of_the_computer_never_keeps_a_typed_pin() {
    let asked = Asked::default();
    let (vault, _, _) = CapableVault::new();
    let locked = Desktop::locked_records(false, vault).with_shell_host(asked.clone());
    let (mut rt, _host) = make_monitored_runtime(locked);
    let origin = rt.view().origin();
    click(&mut rt, "unlock-method-pin");
    type_secret(&mut rt, "unlock-pin", "123");
    assert!(!rt.program.workflows.unlock_pin.is_empty());
    rt.program.idle.active(origin);
    rt.advance(Duration::from_secs(200));
    answer(&mut rt, origin + Duration::from_secs(200));
    assert!(rt.advance(Duration::from_secs(100)).session_reset);
    assert!(rt.program.workflows.unlock_pin.is_empty());
    assert_eq!(asked.times(), 0);
}

struct Slow(mpsc::Receiver<Option<Instant>>, mpsc::Sender<()>);

impl LastUse for Slow {
    fn last_use(&mut self) -> Option<Instant> {
        let _ = self.1.send(());
        self.0.recv().ok().flatten()
    }
}

#[test]
fn a_system_that_hangs_holds_up_nothing_and_its_late_answer_still_counts() {
    let (reply, replies) = mpsc::channel();
    let (began, begins) = mpsc::channel();
    let mut shell =
        DesktopShell::trial("app.usesesame.idle-test", false, Slow(replies, began)).unwrap();
    let (done, asked) = mpsc::channel();
    std::thread::spawn(move || {
        for _ in 0..50 {
            shell.ask_last_use();
        }
        let _ = done.send(shell);
    });
    let shell = asked
        .recv_timeout(Duration::from_secs(5))
        .expect("asking waited for the answer");
    begins.recv_timeout(Duration::from_secs(5)).unwrap();
    let mut rt = make_runtime(Desktop::overview(false, true, 3).with_shell_host(shell));
    let sender = rt.sender();
    rt.program.shell_host.as_mut().unwrap().bind(sender);
    rt.program.shell_host.as_mut().unwrap().ask_last_use();
    let origin = rt.view().origin();
    rt.advance(Duration::from_secs(200));
    reply.send(None).unwrap();
    begins.recv_timeout(Duration::from_secs(5)).unwrap();
    reply.send(Some(origin + Duration::from_secs(90))).unwrap();
    let limit = Instant::now() + Duration::from_secs(5);
    rt.program.idle.stop();
    rt.program.idle.active(origin);
    while rt
        .task_deadline()
        .is_none_or(|at| at > rt.view().origin() + Duration::from_secs(200))
    {
        assert!(Instant::now() < limit, "the answer never arrived");
        std::thread::yield_now();
    }
    rt.advance(Duration::ZERO);
    assert!(!rt.advance(Duration::from_secs(189)).session_reset);
    assert!(rt.advance(Duration::from_secs(1)).session_reset);
    assert!(begins.try_recv().is_err());
}
