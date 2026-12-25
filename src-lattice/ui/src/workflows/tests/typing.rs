use super::account::{linked, open, page, unlinked};
use super::sync::opened;
use super::vault_key::text;
use super::*;
use crate::backend::*;

fn keys(rt: &mut TestRt, id: &str, typed: &str) {
    let node = input::node(rt, id).unwrap_or_else(|| panic!("missing {id}"));
    rt.view_mut().focus(Some(node), true);
    for letter in typed.chars() {
        rt.event(&Event::Key(KeyEvent {
            key: Key::Char(letter),
            pressed: true,
            repeat: false,
            text: Some(letter.to_string().into()),
            modifiers: Modifiers::default(),
        }));
        rt.view_mut().update().unwrap();
    }
    assert_eq!(rt.view().focused(), input::node(rt, id), "{id}");
}

#[test]
fn typing_goes_on_after_a_browser_page_message_clears() {
    let (mut rt, _, _) = opened(unlinked());
    open(&mut rt, "settings-tab-browser");
    rt.program.store.connected.success = Some("Sesame will skip this website.".into());
    refresh_view(&mut rt);
    assert!(input::node(&rt, "service-success").is_some());
    keys(&mut rt, "excluded-site", "abcd");
    assert_eq!(rt.program.store.connected.site, "abcd");
    assert!(input::node(&rt, "service-success").is_none());
}

#[test]
fn typing_goes_on_after_a_refused_device_message_clears() {
    let (mut rt, held, _) = opened(DesktopServices {
        sync: Some(SyncDetails {
            linked: Some("Desk".into()),
            enrolled: true,
            holds_records: true,
            ..Default::default()
        }),
        ..linked(None)
    });
    open(&mut rt, "settings-tab-sync");
    click(&mut rt, "sync-add");
    held.lock().unwrap().refuse = Some(Failure::Said(
        "This device only supports the older key exchange.".into(),
    ));
    type_secret(&mut rt, "sync-proof", "fictional");
    click(&mut rt, "sync-submit");
    pump_worker(&mut rt);
    assert!(text(&rt, "service-error").contains("older key exchange"));
    keys(&mut rt, "sync-proof", "abcd");
    assert_eq!(rt.program.store.connected.proof.expose(), "abcd");
}

#[test]
fn typing_goes_on_after_a_pin_message_clears() {
    let (mut rt, _host, _, _) = paused_sign_in(false);
    type_secret(&mut rt, PASSWORD_ID, "fictional");
    click(&mut rt, "unlock-vault");
    pump_worker(&mut rt);
    open(&mut rt, "settings-tab-security");
    click(&mut rt, "open-pin");
    click(&mut rt, "save-device-pin");
    assert_eq!(text(&rt, "device-error"), "Enter your master password.");
    keys(&mut rt, "device-password", "abcd");
    let device = &rt.program.workflows.security_prefs.device;
    assert_eq!(device.password.expose(), "abcd");
    assert!(input::node(&rt, "device-error").is_none());
}

#[test]
fn typing_goes_on_after_a_refused_shortcut_message_clears() {
    let (mut rt, _, _) = opened(unlinked());
    open(&mut rt, "settings-tab-general");
    rt.program.integrations.shell.shortcut_editing = true;
    rt.program.integrations.shell.notice = Some("Fictional notice.".into());
    rt.program.integrations.shell.shortcut_error = Some("Fictional refusal.");
    refresh_view(&mut rt);
    assert!(page(&rt).contains("Fictional refusal."));
    keys(&mut rt, "shell-shortcut-input", "a");
    assert!(!page(&rt).contains("Fictional refusal."));
    rt.program.integrations.shell.notice = None;
    let before = rt.view().focused();
    refresh_view(&mut rt);
    assert_eq!(rt.view().focused(), before);
}

#[test]
fn a_vault_notice_leaves_the_open_item_in_place() {
    let (vault, snap, _) = CapableVault::new();
    let (mut rt, _host) =
        make_monitored_runtime(Desktop::with_records(false, snap, vault).unwrap());
    click(&mut rt, "account-0");
    let before = input::node(&rt, "edit-login");
    assert!(before.is_some());
    for notice in [Some("Fictional notice."), None] {
        rt.program.store.notice = notice;
        refresh_view(&mut rt);
        assert_eq!(page(&rt).contains("Fictional notice."), notice.is_some());
        assert_eq!(input::node(&rt, "edit-login"), before);
    }
}

fn refresh_view(rt: &mut TestRt) {
    rt.sender()
        .send(Msg::TitleBar(rt.program.title_bar))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
}
