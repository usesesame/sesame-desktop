use super::*;
use crate::setup_tests::open_window;
use crate::test_profile::{TempDataDir, fictional_password};
use crate::test_window::{click, enter, wait_for};
use latticeui::platform::session::HostState;
use sesame_app::application::browser_replies::{self, BrowserReply};
use sesame_app::application::lifecycle;
use sesame_app::browser_protocol::BrowserRequest;
use sesame_native_ui::Window;
use std::collections::HashMap;
use std::net::TcpListener;

const FICTIONAL_TOKEN: &str = "fictional-test-bridge-token-0001";

fn read(root: &str, variables: &[(&str, &str)]) -> Result<Test, String> {
    let variables: HashMap<_, _> = variables.iter().copied().collect();
    Test::read(
        [OsString::from(format!("{ROOT}{root}"))].into_iter(),
        |name| variables.get(name).map(|value| (*value).to_owned()),
    )
}

fn app(folder: &TempDataDir) -> App {
    App::new(HostCore::new(AppPaths::from_data_dir(folder.0.clone())))
}

fn call(app: &mut App, command: &str, args: Value) -> Answer {
    let answer = app.answer(&json!({ "id": 7, "command": command, "args": args }).to_string());
    assert_eq!(answer["id"], 7);
    if answer["ok"] == true {
        Ok(answer["value"].clone())
    } else {
        Err(answer["error"].as_str().unwrap().to_owned())
    }
}

#[test]
fn the_test_build_opens_only_for_a_test_with_its_own_folder() {
    let folder = TempDataDir::new("bridge-start");
    let root = folder.0.to_str().unwrap();
    let good = [(PORT, "41999"), (TOKEN, FICTIONAL_TOKEN)];
    let test = read(root, &good).unwrap();
    assert_eq!(test.paths().unwrap().data_dir(), folder.0);

    let missing = folder.0.join("missing");
    let short = "a".repeat(31);
    let long = "a".repeat(129);
    for (root, variables) in [
        (root, vec![]),
        (root, vec![good[0]]),
        (root, vec![good[1]]),
        (root, vec![(PORT, "0"), good[1]]),
        (root, vec![(PORT, "70000"), good[1]]),
        (root, vec![good[0], (TOKEN, "")]),
        (root, vec![good[0], (TOKEN, &short)]),
        (root, vec![good[0], (TOKEN, &long)]),
        (
            root,
            vec![good[0], (TOKEN, "fictional token with spaces and / in it")],
        ),
        ("", good.to_vec()),
        ("relative", good.to_vec()),
        (missing.to_str().unwrap(), good.to_vec()),
    ] {
        assert_eq!(
            read(root, &variables).unwrap_err(),
            NOT_FOR_USE,
            "{root} {variables:?}"
        );
    }
    let twice = || [root, root].map(|root| OsString::from(format!("{ROOT}{root}")));
    let variable = |name: &str| {
        good.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
    };
    assert_eq!(
        Test::read(twice().into_iter(), variable).unwrap_err(),
        NOT_FOR_USE
    );
    assert_eq!(
        Test::read(std::iter::empty(), variable).unwrap_err(),
        NOT_FOR_USE
    );
}

#[test]
fn the_test_build_never_opens_the_installed_profile() {
    let installed = AppPaths::installed().unwrap();
    let test = Test {
        port: 1,
        token: FICTIONAL_TOKEN.into(),
        root: installed.data_dir().to_owned(),
    };
    assert!(test.paths().is_err());
}

#[test]
fn the_bridge_saves_reads_changes_and_deletes_a_login() {
    let folder = TempDataDir::new("bridge-journey");
    let mut app = app(&folder);
    let password = fictional_password();
    let unlock = json!({ "request": { "masterPassword": password } });
    assert_eq!(
        call(&mut app, "get_vault_status", json!({})).unwrap()["exists"],
        false
    );
    call(&mut app, "create_vault", unlock.clone()).unwrap();
    let login = |id: Value, secret: &str| json!({ "input": { "id": id, "title": "Northwind mail", "url": "https://northwind.example/sign-in", "username": "ada.lovelace.example", "password": secret } });
    let saved = call(&mut app, "save_login", login(Value::Null, "fictional-one")).unwrap();
    let id = json!({ "id": saved["id"] });

    call(&mut app, "lock_vault", json!({})).unwrap();
    assert_eq!(
        call(&mut app, "get_vault_status", json!({})).unwrap()["unlocked"],
        false
    );
    assert!(call(&mut app, "get_login_card", id.clone()).is_err());
    assert!(
        call(
            &mut app,
            "unlock_vault",
            json!({ "request": { "masterPassword": "fictional wrong password" } })
        )
        .is_err()
    );
    assert_eq!(
        call(&mut app, "unlock_vault", unlock.clone()).unwrap()["entries"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        call(&mut app, "get_login_card", id.clone()).unwrap()["username"],
        "ada.lovelace.example"
    );
    call(&mut app, "grant_presence", json!({ "secret": password })).unwrap();
    assert_eq!(
        call(&mut app, "reveal_login_secret", id.clone()).unwrap(),
        "fictional-one"
    );

    let edited = call(
        &mut app,
        "save_login",
        login(saved["id"].clone(), "fictional-two"),
    )
    .unwrap();
    assert_eq!(edited["id"], saved["id"]);
    assert_eq!(
        call(&mut app, "reveal_login_secret", id.clone()).unwrap(),
        "fictional-two"
    );
    call(&mut app, "delete_login", id.clone()).unwrap();
    assert!(
        call(&mut app, "get_login_card", id)
            .unwrap_err()
            .contains("no longer exists")
    );
}

#[test]
fn a_lock_through_the_bridge_does_not_make_the_window_lock_again() {
    let folder = TempDataDir::new("bridge-lock");
    let (mut window, _session, core) = open_window(&folder, true);
    let mut app = App::new(core);
    let unlock = json!({ "request": { "masterPassword": fictional_password() } });
    call(&mut app, "create_vault", unlock.clone()).unwrap();
    for _ in 0..2 {
        call(&mut app, "lock_vault", json!({})).unwrap();
        assert!(!window.runtime.advance(Duration::ZERO).session_reset);
        call(&mut app, "unlock_vault", unlock.clone()).unwrap();
    }
}

#[test]
fn every_other_lock_still_reaches_the_window_next_to_the_bridge() {
    let folder = TempDataDir::new("bridge-window-lock");
    let password = fictional_password();
    let unlock = json!({ "request": { "masterPassword": password } });
    call(&mut app(&folder), "create_vault", unlock.clone()).unwrap();

    let (mut window, mut session, core) = open_window(&folder, false);
    let mut app = App::new(core.clone());
    let sign_in = |window: &mut Window| {
        core.bind_reset_sender(window.runtime.reset_sender());
        window.runtime.view_mut().update().unwrap();
        enter(window, "master-password", &password);
        click(window, "unlock-vault");
        wait_for(window, |w| w.runtime.program.page().is_some());
    };
    let cleared = |window: &mut Window, after: &str| {
        assert!(
            window.runtime.advance(Duration::ZERO).session_reset,
            "{after}"
        );
        assert!(window.runtime.program.page().is_none());
    };

    call(&mut app, "unlock_vault", unlock.clone()).unwrap();
    session.notify(HostState::Blocked);
    cleared(&mut window, "the computer locked");
    wait_for(&mut window, |_| {
        core.state.session.lock().unwrap().is_none() && !core.state.has_closed()
    });
    session.notify(HostState::Active);
    window.runtime.advance(Duration::ZERO);

    call(&mut app, "unlock_vault", unlock.clone()).unwrap();
    sign_in(&mut window);
    call(&mut app, "lock_vault", json!({})).unwrap();
    cleared(
        &mut window,
        "the bridge locked after the window signed in to its session",
    );

    sign_in(&mut window);
    call(&mut app, "unlock_vault", unlock).unwrap();
    call(&mut app, "lock_vault", json!({})).unwrap();
    cleared(
        &mut window,
        "the bridge locked after it unlocked an open session",
    );

    sign_in(&mut window);
    lifecycle::lock_and_notify(&core.state, core.as_ref()).unwrap();
    cleared(&mut window, "the app locked");
}

#[test]
fn the_bridge_refuses_what_it_does_not_know_or_cannot_read() {
    let folder = TempDataDir::new("bridge-refusals");
    let mut app = app(&folder);
    for command in [
        "",
        "export_vault_json",
        "desktop_e2e_webview_features",
        "Create_Vault",
    ] {
        assert!(
            call(&mut app, command, json!({}))
                .unwrap_err()
                .contains("knows no command"),
            "{command}"
        );
    }
    for (command, args) in [
        ("create_vault", json!({})),
        (
            "create_vault",
            json!({ "request": { "masterPassword": 7 } }),
        ),
        (
            "save_login",
            json!({ "input": { "title": "Northwind mail" } }),
        ),
        ("restore_backup", json!({ "request": "fictional" })),
        ("wdio_issue_file_choice", json!({ "path": null })),
    ] {
        assert!(call(&mut app, command, args).is_err(), "{command}");
    }
    let unreadable = app.answer("{");
    assert_eq!(unreadable["ok"], false);
    assert!(!folder.0.join("vault.sesame").exists());
}

#[test]
fn the_bridge_shows_which_browser_request_waits_and_opens_nothing_else() {
    let folder = TempDataDir::new("bridge-browser");
    let mut app = app(&folder);
    let start = json!({ "action": "start" });
    assert!(call(&mut app, "manage_browser_pairing", start.clone()).is_err());
    call(
        &mut app,
        "create_vault",
        json!({ "request": { "masterPassword": fictional_password() } }),
    )
    .unwrap();
    for action in ["forget", "status", "cancel:1", ""] {
        assert!(
            call(
                &mut app,
                "manage_browser_pairing",
                json!({ "action": action })
            )
            .unwrap_err()
            .contains("only opens pairing"),
            "{action}"
        );
    }
    assert!(call(&mut app, "manage_browser_pairing", start).is_err());

    let site = "http://127.0.0.1:41000";
    let login = json!({ "input": { "title": "Northwind mail", "url": format!("{site}/login"), "username": "ada.lovelace.example", "password": "fictional-one" } });
    let saved = call(&mut app, "save_login", login).unwrap();
    let waiting = |app: &mut App| {
        ["fill", "save", "create", "unlock"]
            .map(|kind| call(app, &format!("get_pending_browser_{kind}"), json!({})).unwrap())
    };
    assert_eq!(waiting(&mut app), [const { Value::Null }; 4]);

    let core = app.core.clone();
    let request: BrowserRequest = serde_json::from_value(
        json!({ "version": 5, "type": "fill", "requestId": "bridge-1", "origin": site }),
    )
    .unwrap();
    let reply = browser_replies::fill_response_at_epoch(
        &core.state,
        &core.approvals,
        core.as_ref(),
        &request,
        core.state.session_epoch(),
    );
    assert!(matches!(reply, BrowserReply::Approval(_)));
    let [fill, save, create, unlock] = waiting(&mut app);
    assert_eq!(fill["origin"], site);
    assert_eq!(fill["candidates"][0]["id"], saved["id"]);
    assert_eq!(fill["candidates"][0]["savedOrigin"], site);
    assert!(!fill.to_string().contains("fictional-one"));
    assert_eq!([save, create, unlock], [const { Value::Null }; 3]);

    let wait = core.approvals.begin_unlock_wait("orchard.example".into());
    assert_eq!(waiting(&mut app)[3], "orchard.example");
    core.approvals.end_unlock_wait(wait.unwrap());
    assert_eq!(waiting(&mut app)[3], Value::Null);
}

fn is_whole(request: &str) -> bool {
    request.split_once("\r\n\r\n").is_some_and(|(head, body)| {
        let expected = head
            .lines()
            .find_map(|line| line.strip_prefix("Content-Length: "))
            .unwrap();
        body.len() == expected.parse::<usize>().unwrap()
    })
}

#[test]
fn the_bridge_asks_one_local_address_with_its_token_until_the_runner_leaves() {
    let folder = TempDataDir::new("bridge-exchange");
    let runner = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let test = Test {
        port: runner.local_addr().unwrap().port(),
        token: FICTIONAL_TOKEN.into(),
        root: folder.0.clone(),
    };
    let answers = [
        "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n".to_owned(),
        format!(
            "HTTP/1.1 200 OK\r\n\r\n{}",
            json!({ "id": 3, "command": "get_vault_status", "args": {} })
        ),
        "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n".to_owned(),
        "HTTP/1.1 404 Not Found\r\n\r\n".to_owned(),
    ];
    let served = std::thread::spawn(move || {
        answers.map(|answer| {
            let (mut stream, _) = runner.accept().unwrap();
            let mut request = String::new();
            let mut piece = [0; 4096];
            while !is_whole(&request) {
                let length = stream.read(&mut piece).unwrap();
                request.push_str(std::str::from_utf8(&piece[..length]).unwrap());
            }
            stream.write_all(answer.as_bytes()).unwrap();
            request
        })
    });
    let closed = test.serve(&mut app(&folder)).unwrap_err();
    assert!(closed.to_string().contains("refused"), "{closed}");
    let [first, second, result, last] = served.join().unwrap();
    for poll in [first, second, last] {
        assert!(
            poll.starts_with(&format!("GET /{FICTIONAL_TOKEN}/next HTTP/1.1\r\n")),
            "{poll}"
        );
    }
    assert!(result.starts_with(&format!("POST /{FICTIONAL_TOKEN}/result HTTP/1.1\r\n")));
}
