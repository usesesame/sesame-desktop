use super::last_use::{ComputerUse, MUTTER, MUTTER_PATH, ticks_between};
use super::login_session_tests::TestBus;
use sesame_native_ui::shell_bridge::LastUse;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use zbus::blocking::{Connection, connection::Builder};

struct Mutter(Arc<AtomicU64>);

#[zbus::interface(name = "org.gnome.Mutter.IdleMonitor")]
impl Mutter {
    #[zbus(name = "GetIdletime")]
    fn idle(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

struct Plasma(Arc<AtomicUsize>);

#[zbus::interface(name = "org.freedesktop.ScreenSaver")]
impl Plasma {
    #[zbus(name = "GetSessionIdleTime")]
    fn idle(&self) -> u32 {
        self.0.fetch_add(1, Ordering::SeqCst);
        0
    }
}

fn desktop<I: zbus::object_server::Interface>(
    bus: &TestBus,
    name: &'static str,
    path: &str,
    service: I,
) -> Connection {
    Builder::address(bus.address())
        .unwrap()
        .serve_at(path, service)
        .unwrap()
        .name(name)
        .unwrap()
        .build()
        .unwrap()
}

fn asking(bus: &TestBus) -> ComputerUse {
    let address = bus.address().to_owned();
    ComputerUse::on(move || Builder::address(address.as_str()), || None)
}

#[test]
fn another_desktop_is_asked_only_when_gnome_has_no_answer() {
    let bus = TestBus::with_logind([]);
    let address = bus.address().to_owned();
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = asked.clone();
    let mut input = ComputerUse::on(
        move || Builder::address(address.as_str()),
        move || {
            counted.fetch_add(1, Ordering::SeqCst);
            Some(Duration::from_secs(40))
        },
    );
    let before = Instant::now();
    let used = input.last_use().unwrap();
    assert!(used >= before - Duration::from_secs(40));
    assert!(used <= Instant::now() - Duration::from_secs(40));
    let _gnome = desktop(
        &bus,
        MUTTER,
        MUTTER_PATH,
        Mutter(Arc::new(AtomicU64::new(0))),
    );
    assert!(input.last_use().unwrap() >= before);
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[test]
fn gnome_says_when_the_computer_was_last_used() {
    let bus = TestBus::with_logind([]);
    let idle = Arc::new(AtomicU64::new(90_000));
    let gnome = desktop(&bus, MUTTER, MUTTER_PATH, Mutter(idle.clone()));
    let mut input = asking(&bus);
    let before = Instant::now();
    let used = input.last_use().unwrap();
    assert!(used >= before - Duration::from_secs(90));
    assert!(used <= Instant::now() - Duration::from_secs(90));
    idle.store(u64::MAX, Ordering::SeqCst);
    assert!(input.last_use().is_none_or(|used| used < before));
    drop(gnome);
    idle.store(0, Ordering::SeqCst);
    assert_eq!(input.last_use(), None);
    let _back = desktop(&bus, MUTTER, MUTTER_PATH, Mutter(idle));
    assert!(input.last_use().unwrap() >= before);
}

struct Hung(Mutex<mpsc::Receiver<()>>);

#[zbus::interface(name = "org.gnome.Mutter.IdleMonitor")]
impl Hung {
    #[zbus(name = "GetIdletime")]
    fn idle(&self) -> u64 {
        let _ = self.0.lock().unwrap().recv();
        0
    }
}

#[test]
fn a_gnome_that_hangs_is_given_up_on() {
    let bus = TestBus::with_logind([]);
    let (release, held) = mpsc::channel();
    let _gnome = desktop(&bus, MUTTER, MUTTER_PATH, Hung(Mutex::new(held)));
    let (answer, answers) = mpsc::channel();
    let mut input = asking(&bus);
    std::thread::spawn(move || answer.send(input.last_use()));
    let answered = answers.recv_timeout(Duration::from_secs(5));
    drop(release);
    assert_eq!(answered, Ok(None));
}

#[test]
fn a_desktop_that_counts_in_other_units_is_never_asked() {
    let bus = TestBus::with_logind([]);
    let asked = Arc::new(AtomicUsize::new(0));
    let _plasma = desktop(
        &bus,
        "org.freedesktop.ScreenSaver",
        "/ScreenSaver",
        Plasma(asked.clone()),
    );
    assert_eq!(asking(&bus).last_use(), None);
    assert_eq!(asked.load(Ordering::SeqCst), 0);
}

#[test]
fn a_session_bus_that_is_gone_gives_no_answer() {
    let bus = TestBus::with_logind([]);
    let mut input = asking(&bus);
    drop(bus);
    assert_eq!(input.last_use(), None);
}

#[test]
fn the_windows_counter_may_start_over_in_between() {
    assert_eq!(ticks_between(1_000, 91_000), Duration::from_secs(90));
    assert_eq!(ticks_between(u32::MAX - 999, 4_000), Duration::from_secs(5));
}
