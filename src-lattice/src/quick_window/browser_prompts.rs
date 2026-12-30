use super::{approvals::*, *};
use crate::tests::{test_profile::*, test_window::*};
use sesame_app::browser_protocol::{BrowserRequest, BrowserResponse};
use sesame_native_ui::Window as NativeWindow;
use std::{
    sync::atomic::{AtomicBool, AtomicUsize},
    thread::{Scope, ScopedJoinHandle},
};

const SITE: &str = "https://orchard.example.com";

fn request(kind: &str) -> BrowserRequest {
    static SERIAL: AtomicUsize = AtomicUsize::new(0);
    let making = matches!(kind, "change" | "create");
    let mut request: BrowserRequest = serde_json::from_value(serde_json::json!({
        "version": if making { 9 } else { 5 },
        "type": kind,
        "requestId": format!("{kind}-{}", SERIAL.fetch_add(1, Ordering::Relaxed)),
        "origin": SITE,
    }))
    .unwrap();
    if making {
        request.style = Some("characters".into());
        request.size = Some(20);
    }
    request
}

fn text_under(window: &NativeWindow, node: latticeui::dom::NodeId) -> String {
    let doc = &window.runtime.view().doc;
    doc.descendants(node)
        .into_iter()
        .filter_map(|node| doc.text(node))
        .collect::<Vec<_>>()
        .join(" ")
}

fn text_of(window: &NativeWindow, id: &str) -> String {
    text_under(
        window,
        node(window, id).unwrap_or_else(|| panic!("missing {id}")),
    )
}

fn prompt_text(window: &NativeWindow) -> String {
    let doc = &window.runtime.view().doc;
    let mut node = node(window, "live-heading").expect("a prompt");
    while !doc.element(node).is_some_and(|element| {
        element
            .classes
            .iter()
            .any(|class| &**class == "approval-modal")
    }) {
        node = doc.parent(node).expect("the prompt frame");
    }
    text_under(window, node)
}

fn send<'scope>(
    scope: &'scope Scope<'scope, '_>,
    core: &'scope HostCore,
    connected: &'scope AtomicBool,
    mut request: BrowserRequest,
) -> ScopedJoinHandle<'scope, BrowserResponse> {
    scope.spawn(move || {
        let epoch = core.state.session_epoch();
        core.dispatch_browser(&mut request, &|| connected.load(Ordering::Acquire), epoch)
    })
}

fn approve(window: &mut NativeWindow) {
    let first = text_of(window, "live-heading");
    allow(window);
    wait_for(window, |w| {
        node(w, "live-heading").is_some() && text_of(w, "live-heading") != first
    });
    allow(window);
}

fn shown(window: &mut NativeWindow) {
    wait_for(window, |w| node(w, "live-decline").is_some());
}

#[test]
fn browser_prompts_explain_each_request_and_report_how_it_ended() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("browser-prompts");
    let Opened {
        core,
        mut window,
        session: _session,
        ..
    } = unlocked_window(&dir);
    let connected = AtomicBool::new(true);
    let core = &*core;
    std::thread::scope(|scope| {
        let reply = send(scope, core, &connected, request("fill"));
        shown(&mut window);
        let text = prompt_text(&window);
        for part in [
            "Fill Orchard?",
            SITE,
            "Orchard",
            "reader@example.invalid",
            "No record of filling this here since",
            "Fill login",
            "Ready in a moment",
            "Not now",
        ] {
            assert!(text.contains(part), "{part} is missing from {text}");
        }
        let first = text_of(&window, "live-heading");
        allow(&mut window);
        wait_for(&mut window, |w| {
            node(w, "live-heading").is_some() && text_of(w, "live-heading") != first
        });
        click(&mut window, "live-decline");
        wait_for(&mut window, |w| {
            node(w, "live-heading").is_some() && text_of(w, "live-heading") == first
        });
        approve(&mut window);
        let reply = reply.join().unwrap();
        assert_eq!(
            reply.password.as_deref(),
            Some("fictional-orchard-password")
        );

        let reply = send(scope, core, &connected, request("fill"));
        shown(&mut window);
        assert!(prompt_text(&window).contains("Filled here 1 time, last on"));
        click(&mut window, "live-decline");
        let reply = reply.join().unwrap();
        assert!(reply.password.is_none());
        assert_eq!(reply.reason.as_deref(), Some("approvalDeclined"));

        let reply = send(scope, core, &connected, request("fill"));
        shown(&mut window);
        assert!(prompt_text(&window).contains("You denied a request from this site on"));
        connected.store(false, Ordering::Release);
        wait_for(&mut window, |w| node(w, "live-decline").is_none());
        assert_eq!(
            reply.join().unwrap().reason.as_deref(),
            Some("staleRequest")
        );
        connected.store(true, Ordering::Release);

        click(&mut window, "add-item");
        wait_for(&mut window, |w| node(w, "add-login").is_some());
        click(&mut window, "add-login");
        wait_for(&mut window, |w| node(w, "cancel-login").is_some());
        let reply = send(scope, core, &connected, request("fill"));
        for _ in 0..20 {
            window.runtime.advance(Duration::from_millis(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        window.runtime.view_mut().update().unwrap();
        assert!(node(&window, "live-decline").is_none());
        assert!(!reply.is_finished());
        click(&mut window, "cancel-login");
        shown(&mut window);
        approve(&mut window);
        assert!(reply.join().unwrap().password.is_some());
    });
}

#[test]
fn saving_creating_and_changing_logins_from_the_browser_can_be_undone() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("browser-changes");
    let Opened {
        core,
        mut window,
        session: _session,
        ..
    } = unlocked_window(&dir);
    let connected = AtomicBool::new(true);
    let core = &*core;
    let password = |title: &str| {
        let session = core.state.session.lock().unwrap();
        session
            .as_ref()
            .unwrap()
            .open_payload()
            .unwrap()
            .entries
            .iter()
            .find(|entry| entry.title.contains(title))
            .map(|entry| entry.password.clone())
    };
    std::thread::scope(|scope| {
        let reply = send(scope, core, &connected, request("change"));
        shown(&mut window);
        assert!(prompt_text(&window).contains("Change the password for orchard.example.com?"));
        approve(&mut window);
        let reply = reply.join().unwrap();
        let fresh = reply.new_password.clone().expect("a new password");
        assert_eq!(password("Orchard"), Some(fresh));
        core.bridge.send(Event::Refresh);
        wait_for(&mut window, |w| node(w, "browser-undo-0").is_some());
        click(&mut window, "browser-undo-0");
        wait_for(&mut window, |w| node(w, "browser-undo-0").is_none());
        assert_eq!(
            password("Orchard").as_deref(),
            Some("fictional-orchard-password")
        );

        let mut asked = request("create");
        asked.origin = Some("https://harbor.example.com".into());
        let reply = send(scope, core, &connected, asked);
        shown(&mut window);
        enter(&mut window, "live-text", "bad\u{200b}name");
        allow(&mut window);
        wait_for(&mut window, |w| node(w, "live-caution").is_some());
        assert!(text_of(&window, "live-caution").contains("without control characters"));
        enter(&mut window, "live-text", "sailor@example.invalid");
        approve(&mut window);
        let reply = reply.join().unwrap();
        assert_eq!(reply.username.as_deref(), Some("sailor@example.invalid"));
        assert!(reply.password.is_some());
        assert_eq!(password("harbor"), reply.password.clone());
        core.bridge.send(Event::Refresh);
        wait_for(&mut window, |w| node(w, "browser-keep-0").is_some());
        click(&mut window, "browser-keep-0");
        wait_for(&mut window, |w| node(w, "browser-keep-0").is_none());
        assert!(password("harbor").is_some());

        let save = || {
            let mut asked = request("save");
            asked.version = 1;
            asked.origin = Some("https://meadow.example.com".into());
            asked.username = Some("gardener".into());
            asked.password = Some("fictional-meadow-password".into());
            asked.title = Some("Meadow".into());
            asked.kind = Some("new".into());
            asked
        };
        let reply = send(scope, core, &connected, save());
        shown(&mut window);
        assert!(prompt_text(&window).contains("gardener"));
        std::thread::sleep(Duration::from_millis(780));
        window.runtime.advance(Duration::from_millis(780));
        click(&mut window, "live-extra");
        assert_ne!(reply.join().unwrap().saved, Some(true));
        assert_eq!(password("Meadow"), None);
        let again = send(scope, core, &connected, save());
        wait_for(&mut window, |_| again.is_finished());
        assert!(node(&window, "live-decline").is_none());
        assert_eq!(password("Meadow"), None);
    });
}

fn passkey_request(kind: &str, verify: bool) -> BrowserRequest {
    let mut asked = request(kind);
    asked.version = 11;
    let mut passkey = serde_json::json!({
        "rpId": "orchard.example.com",
        "challenge": "A".repeat(43),
        "verify": verify,
        "credentials": [],
    });
    if kind == "passkey-create" {
        passkey["userHandle"] = "ZmljdGlvbmFs".into();
        passkey["username"] = "reader@example.invalid".into();
        passkey["displayName"] = "Fictional Reader".into();
    }
    asked.passkey = Some(serde_json::from_value(passkey).unwrap());
    asked
}

#[test]
fn a_passkey_is_created_and_used_only_after_the_window_allows_it() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("browser-passkeys");
    let Opened {
        core,
        mut window,
        session: _session,
        password,
        ..
    } = unlocked_window(&dir);
    let connected = AtomicBool::new(true);
    let core = &*core;
    let passkeys = || {
        let session = core.state.session.lock().unwrap();
        let payload = session.as_ref().unwrap().open_payload().unwrap();
        payload
            .entries
            .iter()
            .map(|entry| entry.passkeys.len())
            .sum::<usize>()
    };
    std::thread::scope(|scope| {
        let reply = send(
            scope,
            core,
            &connected,
            passkey_request("passkey-use", false),
        );
        assert_eq!(reply.join().unwrap().reason.as_deref(), Some("noMatch"));

        core.presence.revoke();
        let reply = send(
            scope,
            core,
            &connected,
            passkey_request("passkey-create", true),
        );
        wait_for(&mut window, |w| node(w, "live-proof").is_some());
        let text = prompt_text(&window);
        for part in [
            "Create a passkey for orchard.example.com?",
            SITE,
            "Orchard",
            "New login",
            "Master password",
            "Create passkey",
            "Not now",
        ] {
            assert!(text.contains(part), "{part} is missing from {text}");
        }
        enter(&mut window, "live-proof", "fictional wrong password");
        allow(&mut window);
        wait_for(&mut window, |w| node(w, "live-caution").is_some());
        assert_eq!(passkeys(), 0);
        enter(&mut window, "live-proof", password.as_str());
        approve(&mut window);
        let reply = reply.join().unwrap();
        assert_eq!(reply.message_type, "passkey-created");
        assert_eq!(passkeys(), 1);

        core.presence
            .grant_with_password_in(&core.state, &password)
            .unwrap();
        let reply = send(
            scope,
            core,
            &connected,
            passkey_request("passkey-use", true),
        );
        shown(&mut window);
        assert!(node(&window, "live-proof").is_none());
        core.presence.revoke();
        allow(&mut window);
        wait_for(&mut window, |w| node(w, "live-proof").is_some());
        click(&mut window, "live-decline");
        assert!(reply.join().unwrap().passkey.is_none());

        core.presence
            .grant_with_password_in(&core.state, &password)
            .unwrap();
        let reply = send(
            scope,
            core,
            &connected,
            passkey_request("passkey-use", true),
        );
        shown(&mut window);
        let first = text_of(&window, "live-heading");
        allow(&mut window);
        wait_for(&mut window, |w| {
            node(w, "live-heading").is_some() && text_of(w, "live-heading") != first
        });
        core.presence.revoke();
        allow(&mut window);
        assert!(reply.join().unwrap().passkey.is_none());

        let reply = send(
            scope,
            core,
            &connected,
            passkey_request("passkey-use", false),
        );
        shown(&mut window);
        assert!(node(&window, "live-proof").is_none());
        let text = prompt_text(&window);
        for part in [
            "Sign in to orchard.example.com?",
            "reader@example.invalid",
            "Sign in",
        ] {
            assert!(text.contains(part), "{part} is missing from {text}");
        }
        assert!(!text.contains("Created "), "{text}");
        approve(&mut window);
        assert_eq!(reply.join().unwrap().message_type, "passkey-used");

        let reply = send(
            scope,
            core,
            &connected,
            passkey_request("passkey-use", false),
        );
        shown(&mut window);
        click(&mut window, "live-decline");
        assert_eq!(
            reply.join().unwrap().reason.as_deref(),
            Some("approvalDeclined")
        );
        wait_for(&mut window, |w| node(w, "live-decline").is_none());

        let reply = send(
            scope,
            core,
            &connected,
            passkey_request("passkey-create", false),
        );
        shown(&mut window);
        approve(&mut window);
        assert_eq!(reply.join().unwrap().message_type, "passkey-created");
        assert_eq!(passkeys(), 2);
        wait_for(&mut window, |w| node(w, "live-decline").is_none());

        let reply = send(
            scope,
            core,
            &connected,
            passkey_request("passkey-use", false),
        );
        shown(&mut window);
        let text = prompt_text(&window);
        assert_eq!(text.matches("Created ").count(), 2, "{text}");
        connected.store(false, Ordering::Release);
        assert!(reply.join().unwrap().passkey.is_none());
        wait_for(&mut window, |w| node(w, "live-decline").is_none());
        assert_eq!(passkeys(), 2);
    });
}

#[test]
fn a_locked_window_names_the_waiting_website() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("browser-waiting");
    let Opened {
        core,
        mut window,
        session: _session,
        ..
    } = unlocked_window(&dir);
    window
        .runtime
        .sender()
        .send(sesame_native_ui::Msg::Lock)
        .unwrap();
    window.runtime.advance(Duration::ZERO);
    window.bind_broker(core.clone());
    focused(&mut window, true);
    wait_for_lock(&mut window, &core);
    let connected = AtomicBool::new(true);
    let core = &*core;
    std::thread::scope(|scope| {
        let reply = send(scope, core, &connected, request("fill"));
        wait_for(&mut window, |w| node(w, "unlock-waiting").is_some());
        assert_eq!(
            text_of(&window, "unlock-waiting"),
            "Unlock to continue for orchard.example.com."
        );
        connected.store(false, Ordering::Release);
        assert!(reply.join().unwrap().password.is_none());
        wait_for(&mut window, |w| node(w, "unlock-waiting").is_none());
    });
}

fn wait_for_lock(window: &mut NativeWindow, core: &HostCore) {
    wait_for(window, |_| core.state.session.lock().unwrap().is_none());
}
