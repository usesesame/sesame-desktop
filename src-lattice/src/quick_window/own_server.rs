use super::approvals::*;
use crate::tests::{test_profile::*, test_window::*};
use sesame_app::network::test_server::{FakeSesame, Reply, TestServer};
use sesame_native_ui::Window as NativeWindow;

const CODE: &str = "abcdefghijklmnopqrstuvwxyzABCDEF-_0123456789";

fn page(window: &NativeWindow) -> String {
    let doc = &window.runtime.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .filter_map(|node| doc.text(node))
        .collect::<Vec<_>>()
        .join(" ")
}

fn pair(window: &mut NativeWindow, link: &str, password: &str) {
    click(window, "server-pair");
    enter(window, "sync-address", link);
    assert!(node(window, "sync-code").is_none());
    click(window, "server-check");
    wait_for(window, |w| node(w, "sync-proof").is_some());
    enter(window, "sync-proof", password);
    click(window, "sync-submit");
}

#[test]
fn a_desktop_pairs_with_an_own_server_and_disconnects_when_it_is_gone() {
    #[cfg(target_os = "linux")]
    if run_in_test_wallet() {
        return;
    }
    let dir = TempDataDir::new("own-server");
    let Opened {
        mut window,
        session: _session,
        password,
        ..
    } = unlocked_window(&dir);
    let fake = FakeSesame::new(7);
    let answer = fake.handler();
    let server = TestServer::start(move |request| match request.path.as_str() {
        "/v1/desktop/heartbeat" => Reply::bytes(204, Vec::new()),
        "/v1/desktop/status" => Reply::json(
            200,
            &serde_json::json!({
                "connected": true,
                "device": { "deviceId": "device-1", "deviceName": "Linux desktop" },
                "syncAvailable": false,
                "browserHelperAvailable": false,
            }),
        ),
        _ => answer(request),
    });
    let connection = dir.0.join("service-connection.json");
    let link = |fingerprint: &str| format!("{}/pair#code={CODE}&fp={fingerprint}", server.base());

    click(&mut window, "nav-settings");
    click(&mut window, "settings-tab-account");
    click(&mut window, "server-pair");
    enter(&mut window, "sync-address", &link(&"0".repeat(64)));
    click(&mut window, "server-check");
    wait_for(&mut window, |w| {
        node(w, "sync-cancel").is_some() && page(w).contains("fingerprint")
    });
    assert!(node(&window, "sync-proof").is_none());
    assert!(!server.paths().iter().any(|path| path == "/v1/desktop/link"));
    click(&mut window, "sync-cancel");

    pair(&mut window, &link(&fake.fingerprint()), "not the password");
    wait_for(&mut window, |w| {
        page(w).contains("Check your master password and try again.")
    });
    assert!(!connection.exists());
    assert!(!server.paths().iter().any(|path| path == "/v1/desktop/link"));

    pair(&mut window, &link(&fake.fingerprint()), &password);
    wait_for(&mut window, |w| page(w).contains("Connected"));
    let shown = page(&window);
    for part in ["Home server", "Sync is off on this server.", &server.base()] {
        assert!(shown.contains(part), "{part} is missing from {shown}");
    }
    let saved = std::fs::read_to_string(&connection).unwrap();
    assert!(!saved.contains("fictional-device-token") && !saved.contains(CODE));
    let posted = server
        .requests()
        .into_iter()
        .find(|request| request.path == "/v1/desktop/link")
        .unwrap();
    assert!(!String::from_utf8_lossy(&posted.body).contains(password.as_str()));

    drop(server);
    click(&mut window, "sync-unlink");
    enter(&mut window, "sync-proof", &password);
    click(&mut window, "sync-submit");
    wait_for(&mut window, |w| node(w, "server-pair").is_some());
    assert!(page(&window).contains("Revoke it in the server console."));
    assert!(!connection.exists());
}
