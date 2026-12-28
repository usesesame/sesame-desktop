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
    assert_eq!(alert(&rt).as_deref(), Some("Sesame will skip this website"));
    keys(&mut rt, "excluded-site", "ab");
    for wait in [9, 1] {
        rt.advance(Duration::from_secs(wait));
        rt.view_mut().update().unwrap();
    }
    assert_eq!(alert(&rt), None);
    keys(&mut rt, "excluded-site", "cd");
    assert_eq!(rt.program.store.connected.site, "abcd");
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
fn the_pressed_shortcut_fills_its_own_field_instead_of_opening_quick_access() {
    use crate::approval::Event;
    for (editing, focused, opens) in [
        (true, true, false),
        (false, true, true),
        (true, false, true),
    ] {
        let (mut rt, _, _) = opened(unlinked());
        open(&mut rt, "settings-tab-general");
        rt.program.integrations.shell.shortcut_editing = editing;
        rt.program.integrations.shell.shortcut_input = "Ctrl+Shift+K".into();
        rt.program.integrations.shell.shortcut_error = Some("Fictional refusal.");
        for event in [Event::Focus(focused), Event::ShortcutPressed] {
            rt.sender().send(Msg::Live(event)).unwrap();
        }
        refresh_view(&mut rt);
        assert_eq!(rt.program.quick.is_some(), opens);
        if !opens {
            let shell = &rt.program.integrations.shell;
            assert_eq!(shell.shortcut_input, shell.quick_access_shortcut);
            assert!(!page(&rt).contains("Fictional refusal."));
            assert!(shell.shortcut_editing);
        }
    }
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

pub(super) fn refresh_view(rt: &mut TestRt) {
    rt.sender()
        .send(Msg::TitleBar(rt.program.title_bar))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
}

fn enter(rt: &mut TestRt, id: &str, value: &str) {
    type_secret(rt, id, value);
    let node = input::node(rt, id);
    assert!(node.is_some(), "missing {id}");
    rt.view_mut().focus(node, true);
    send_key(rt, Key::Enter);
}

#[test]
fn enter_saves_a_small_form_like_its_button() {
    let mut rt = make_runtime(Desktop::overview(false, true, 4));
    open(&mut rt, "settings-tab-security");
    click(&mut rt, "open-pin");
    enter(&mut rt, "settings-pin-input", "135790");
    assert!(rt.program.workflows.security_prefs.pin_enabled);
    assert!(input::node(&rt, "settings-pin-input").is_none());

    click(&mut rt, "open-change-password");
    type_secret(&mut rt, "change-pass-current", "fictional");
    type_secret(&mut rt, "change-pass-next", "fictional-next-pass");
    enter(&mut rt, "change-pass-confirm", "fictional-next-pass");
    assert!(input::node(&rt, "change-pass-confirm").is_none());

    click(&mut rt, "nav-authenticator");
    let before = rt.program.totp_count();
    click(&mut rt, "totp-show-form");
    type_into(&mut rt, "totp-issuer", "Acme");
    type_into(&mut rt, "totp-account", "alex@acme.test");
    enter(&mut rt, "totp-secret", "JBSWY3DPEHPK3PXP");
    assert_eq!(rt.program.totp_count(), before + 1);
}

#[test]
fn enter_confirms_a_new_device_but_never_leaves_sync() {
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
    pump_worker(&mut rt);
    super::vault_key::sent(&held);
    click(&mut rt, "sync-leave");
    enter(&mut rt, "sync-proof", "fictional");
    pump_worker(&mut rt);
    assert!(super::vault_key::sent(&held).is_empty());
    assert!(input::node(&rt, "sync-submit").is_some());
    click(&mut rt, "sync-cancel");
    click(&mut rt, "sync-add");
    enter(&mut rt, "sync-proof", "fictional");
    pump_worker(&mut rt);
    assert_eq!(super::vault_key::sent(&held).len(), 1);
}
