use super::approvals::*;
use crate::{
    host::LatticeVaultHost,
    tests::{test_profile::*, test_window::*},
};
use latticeui::platform::{App, Event, Key, KeyEvent, Modifiers};
use sesame_native_ui::{
    Window as NativeWindow,
    backend::{Draft, Fields, Password, RecordVault},
};
use std::{
    io::{Read, Write},
    time::{Duration, Instant},
};

const DESK: &str = "SESAME_NATIVE_SYNC_DESK";

fn page(window: &NativeWindow) -> String {
    let doc = &window.runtime.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .filter_map(|node| doc.text(node))
        .collect::<Vec<_>>()
        .join(" ")
}

fn has(id: &str) -> impl Fn(&NativeWindow) -> bool {
    move |window| node(window, id).is_some()
}

fn turn(window: &mut NativeWindow) {
    window.runtime.advance(Duration::from_millis(5));
    window.runtime.view_mut().update().unwrap();
}

fn press_lock_shortcut(window: &mut NativeWindow) {
    window.event(&Event::Key(KeyEvent {
        key: Key::Char('l'),
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
    }));
    turn(window);
}

#[track_caller]
fn both(
    first: &mut NativeWindow,
    second: &mut NativeWindow,
    ready: impl Fn(&NativeWindow, &NativeWindow) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !ready(first, second) {
        assert!(
            Instant::now() < deadline,
            "the devices did not finish\nfirst: {}\nsecond: {}",
            page(first),
            page(second)
        );
        std::thread::sleep(Duration::from_millis(5));
        turn(first);
        turn(second);
    }
}

#[track_caller]
fn until(window: &mut NativeWindow, ready: impl Fn(&NativeWindow) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !ready(window) {
        assert!(Instant::now() < deadline, "still showing: {}", page(window));
        std::thread::sleep(Duration::from_millis(5));
        turn(window);
    }
}

fn new_pairing_link() -> String {
    let desk = std::env::var(DESK).expect("the pairing desk");
    let mut stream = std::net::TcpStream::connect(desk).unwrap();
    stream.write_all(b"GET / HTTP/1.0\r\n\r\n").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, link) = answer.split_once("\r\n\r\n").unwrap();
    assert!(head.contains(" 200 "), "{head}");
    link.to_owned()
}

fn pair(device: &mut Opened) {
    let window = &mut device.window;
    click(window, "nav-settings");
    click(window, "settings-tab-account");
    click(window, "server-pair");
    enter(window, "sync-address", &new_pairing_link());
    click(window, "server-check");
    until(window, has("sync-proof"));
    enter(window, "sync-proof", &device.password);
    click(window, "sync-submit");
    until(window, |w| page(w).contains("Connected"));
    click(window, "settings-tab-sync");
}

fn submit(device: &mut Opened, open: &str) {
    press(&mut device.window, open, has("sync-proof"));
    if node(&device.window, "sync-label").is_some() {
        enter(&mut device.window, "sync-label", "Fictional desktop");
    }
    enter(&mut device.window, "sync-proof", &device.password);
}

fn names(device: &Opened) -> Vec<String> {
    let mut names: Vec<_> = LatticeVaultHost::new(device.core.clone())
        .refresh()
        .unwrap()
        .records
        .into_iter()
        .map(|record| record.row.fields.name)
        .collect();
    names.sort();
    names
}

fn add(device: &mut Opened, name: &str) {
    LatticeVaultHost::new(device.core.clone())
        .save(
            Draft {
                target: None,
                changes: Default::default(),
                fields: Fields {
                    name: name.into(),
                    ..Default::default()
                },
                password: Password::Create(latticeui::secret::Secret::new()),
            },
            None,
            &|| true,
        )
        .unwrap();
    device
        .window
        .runtime
        .sender()
        .send(sesame_native_ui::Msg::Live(
            sesame_native_ui::approval::Event::Refresh,
        ))
        .unwrap();
    until(&mut device.window, |w| {
        page(w).contains("Local changes since revision")
    });
}

#[track_caller]
fn press(window: &mut NativeWindow, id: &str, done: impl Fn(&NativeWindow) -> bool) {
    until(window, has(id));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done(window) {
        assert!(
            Instant::now() < deadline,
            "{id} did nothing: {}",
            page(window)
        );
        if node(window, id).is_some() {
            click(window, id);
        }
        turn(window);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn waiting(window: &NativeWindow) -> bool {
    let page = page(window);
    ["Contacting the server…", "Saving changes…"]
        .iter()
        .any(|text| page.contains(text))
}

fn sync(device: &mut Opened) {
    press(&mut device.window, "sync-run", waiting);
    until(&mut device.window, |w| !waiting(w));
}

fn keep_the_new_kit(device: &mut Opened) {
    let window = &mut device.window;
    until(window, has("key-saved"));
    click(window, "key-saved");
    click(window, "key-done");
    until(window, |w| node(w, "key-saved").is_none());
}

#[test]
#[ignore = "needs tools/run-native-sync-station.mjs, which serves pairing links for a real Sesame server at SESAME_NATIVE_SYNC_DESK"]
fn two_desktops_sync_and_settle_a_conflict_through_the_real_server() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet_with(&[DESK], &["--ignored"]) {
        return;
    }
    let folders = [TempDataDir::new("first"), TempDataDir::new("second")];
    let mut first = unlocked_window(&folders[0]);
    let mut second = unlocked_window(&folders[1]);

    pair(&mut first);
    pair(&mut second);
    submit(&mut first, "sync-create");
    click(&mut first.window, "sync-kit-saved");
    click(&mut first.window, "sync-submit");
    until(&mut first.window, has("sync-add"));
    add(&mut first, "Harbor");
    sync(&mut first);
    until(&mut first.window, |w| {
        page(w).contains("Last synced revision")
    });

    submit(&mut first, "sync-add");
    click(&mut first.window, "sync-submit");
    until(&mut first.window, has("live-code"));
    let code = {
        let doc = &first.window.runtime.view().doc;
        let shown = doc
            .element(node(&first.window, "live-code").unwrap())
            .unwrap();
        shown
            .secret
            .as_ref()
            .expect("the pairing code")
            .expose()
            .to_owned()
    };
    submit(&mut second, "sync-join");
    enter(&mut second.window, "sync-code", &code);
    allow(&mut first.window);
    click(&mut second.window, "sync-submit");
    both(&mut first.window, &mut second.window, |a, _| {
        node(a, "live-choice-0").is_some() && node(a, "live-code").is_none()
    });
    allow(&mut first.window);
    both(&mut first.window, &mut second.window, |_, b| {
        node(b, "key-saved").is_some()
    });
    keep_the_new_kit(&mut second);
    assert_eq!(names(&second), ["Harbor", "Orchard"]);

    add(&mut second, "From the second");
    sync(&mut second);
    until(&mut second.window, |w| {
        page(w).contains("Last synced revision")
    });
    sync(&mut first);
    assert!(names(&first).contains(&"From the second".to_owned()));

    add(&mut first, "Kept change");
    add(&mut second, "Other change");
    sync(&mut first);
    until(&mut first.window, |w| {
        page(w).contains("Last synced revision")
    });
    sync(&mut second);
    until(&mut second.window, has("sync-resolve"));
    assert!(names(&second).contains(&"Other change".to_owned()));
    press(&mut second.window, "sync-resolve", waiting);
    until(&mut second.window, has("live-proof"));
    enter(&mut second.window, "live-proof", &second.password);
    std::thread::sleep(Duration::from_millis(780));
    second.window.runtime.advance(Duration::from_millis(780));
    click(&mut second.window, "live-choice-1");
    until(&mut second.window, |w| {
        node(w, "live-proof").is_none() && page(w).contains("Last synced revision")
    });
    assert_eq!(names(&second), names(&first));
    assert!(names(&second).contains(&"Kept change".to_owned()));
    until(&mut second.window, has("sync-copies"));
    press(&mut second.window, "sync-copies", waiting);
    until(&mut second.window, has("sync-copy-1"));

    until(&mut first.window, has("sync-devices"));
    press(&mut first.window, "sync-devices", waiting);
    until(&mut first.window, has("remove-device-2"));
    submit(&mut first, "remove-device-2");
    click(&mut first.window, "sync-submit");
    until(&mut first.window, has("live-choice-0"));
    press_lock_shortcut(&mut first.window);
    assert!(node(&first.window, "live-code").is_some());
    allow(&mut first.window);
    until(&mut first.window, |w| !waiting(w));
    sync(&mut second);
    until(&mut second.window, has("sync-forget"));
    assert_eq!(names(&second), names(&first));
}
