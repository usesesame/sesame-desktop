use super::*;
use crate::shell_bridge::{DesktopShell, LastUse};
use crate::workflows::WorkflowMsg;
use crate::workflows::tests::{alert, screen_text};
use latticeui::view::Action;
use std::time::Duration;

type TestRt = Runtime<Desktop, latticeui::layout::FixedAdvance>;

fn make_runtime(model: Desktop) -> TestRt {
    let mut rt = Application::new(model).into_runtime(
        stylist(Stylesheet::parse(""), 1120., 760., false),
        latticeui::layout::FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    rt
}

fn click(rt: &mut TestRt, id: &str) {
    rt.view_mut().update().unwrap();
    let node = input::node(rt, id).unwrap_or_else(|| panic!("missing node id `{id}`"));
    rt.apply(vec![Action::Click(node)]);
    rt.view_mut().update().unwrap();
}

fn type_into(rt: &mut TestRt, id: &str, text: &str) {
    rt.view_mut().update().unwrap();
    let node = input::node(rt, id).unwrap_or_else(|| panic!("missing node id `{id}`"));
    rt.view_mut().focus(Some(node), true);
    let mut value = Secret::with_capacity(text.len());
    value.push_str(text);
    rt.apply(vec![Action::Input {
        target: node,
        value,
    }]);
    rt.view_mut().update().unwrap();
}

struct Never;

impl LastUse for Never {
    fn last_use(&mut self) -> Option<std::time::Instant> {
        None
    }
}

#[test]
fn settings_promise_a_shortcut_only_when_the_desktop_gave_it_keys() {
    use crate::approval::{Event, ShortcutAnswer};
    let advice = "This desktop sets its own keys. Add one that runs sesame --quick-access.";
    let taken = "Something else already uses those keys. Choose another shortcut.";
    let label = || "Ctrl+Alt+K".to_owned();
    for (answer, shown) in [
        (ShortcutAnswer::Ready(label()), [true, false, false]),
        (ShortcutAnswer::NoKeys(label()), [false, true, false]),
        (
            ShortcutAnswer::Taken {
                old_keys_work: false,
            },
            [false, false, true],
        ),
    ] {
        let shell = DesktopShell::installed("/usr/bin/sesame".into(), false, Never).unwrap();
        let page = Desktop::scene(false, true, "settings-general").with_shell_host(shell);
        let mut rt = make_runtime(page);
        let answer = Msg::Live(Event::Shortcut(answer));
        rt.sender().send(answer).unwrap();
        rt.advance(Duration::ZERO);
        rt.view_mut().update().unwrap();
        let said = ["Ctrl+Alt+K opens quick access", advice, taken];
        assert_eq!(said.map(|text| screen_text(&rt, text)), shown);
        assert_eq!(screen_text(&rt, "K"), shown[0]);
        for page in [Page::Vault, Page::Settings] {
            rt.sender().send(Msg::Navigate(page)).unwrap();
            rt.advance(Duration::ZERO);
            rt.view_mut().update().unwrap();
        }
        assert_eq!(
            [advice, taken].map(|text| screen_text(&rt, text)),
            shown[1..]
        );
        assert_eq!(screen_text(&rt, "Ctrl"), shown[0]);
        rt.sender()
            .send(Msg::Live(Event::Shortcut(ShortcutAnswer::Ready(label()))))
            .unwrap();
        rt.advance(Duration::ZERO);
        rt.view_mut().update().unwrap();
        assert!(screen_text(&rt, "Ctrl+Alt+K opens quick access"));
        assert!(!screen_text(&rt, taken) && !screen_text(&rt, advice));
    }
}

#[test]
fn settings_name_the_program_that_is_really_running() {
    use crate::approval::{Event, ShortcutAnswer};
    let image = "/home/reader/Sesame.AppImage";
    for (shell, advice) in [
        (
            DesktopShell::installed(image.into(), false, Never),
            "This desktop sets its own keys. Add one that runs /home/reader/Sesame.AppImage --quick-access.",
        ),
        (
            DesktopShell::trial("app.usesesame.advice-test", false, Never),
            "This desktop sets its own keys.",
        ),
    ] {
        let page = Desktop::scene(false, true, "settings-general").with_shell_host(shell.unwrap());
        let mut rt = make_runtime(page);
        let answer = ShortcutAnswer::NoKeys("Ctrl+Alt+K".into());
        rt.sender()
            .send(Msg::Live(Event::Shortcut(answer)))
            .unwrap();
        rt.advance(Duration::ZERO);
        rt.view_mut().update().unwrap();
        assert!(screen_text(&rt, advice));
    }
}

#[test]
fn refused_keys_leave_the_working_ones_on_the_page_and_in_memory() {
    use crate::approval::{Event, ShortcutAnswer};
    let taken = "Something else already uses those keys. Choose another shortcut.";
    let declined = "Your desktop didn't accept those keys. The old ones still work.";
    for (answer, said) in [
        (
            ShortcutAnswer::Taken {
                old_keys_work: true,
            },
            taken,
        ),
        (ShortcutAnswer::Declined, declined),
    ] {
        let mut rt = make_runtime(Desktop::scene(false, true, "settings-general"));
        let before = rt.program.integrations.shell.quick_access_shortcut.clone();
        rt.sender()
            .send(Msg::Live(Event::Shortcut(answer)))
            .unwrap();
        rt.advance(Duration::ZERO);
        rt.view_mut().update().unwrap();
        assert!(screen_text(&rt, said) && screen_text(&rt, "Ctrl"));
        assert_eq!(rt.program.integrations.shell.quick_access_shortcut, before);
    }
}

#[test]
fn settings_say_what_closing_does_when_the_desktop_shows_no_tray() {
    use crate::{approval::Event, shell_bridge::ShellHost};
    use latticeui::platform::shell::{ShellCapabilities, capabilities};
    struct Tray;
    impl ShellHost for Tray {
        fn capabilities(&self) -> ShellCapabilities {
            ShellCapabilities {
                system_tray: true,
                autostart: true,
                ..capabilities()
            }
        }
        fn registers_in_background(&self) -> bool {
            true
        }
        fn always_starts_minimized(&self) -> bool {
            true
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
    struct Vault;
    impl backend::RecordVault for Vault {
        fn save(
            &mut self,
            _: backend::Draft<String, String>,
            _: Option<Secret>,
            _: &dyn Fn() -> bool,
        ) -> Result<backend::Record, backend::Failure> {
            Err(backend::Failure::Unsupported)
        }
        fn refresh(&mut self) -> Result<backend::Snapshot, backend::Failure> {
            Ok(backend::Snapshot::default())
        }
        fn search(&mut self, _: &str) -> Result<Vec<String>, backend::Failure> {
            Ok(Vec::new())
        }
        fn lock(&mut self) {}
    }
    let desktop = Desktop::with_records(false, backend::Snapshot::default(), Vault)
        .unwrap()
        .with_shell_host(Tray);
    let mut rt = make_runtime(desktop);
    rt.program.page = Some(crate::Page::Settings);
    rt.program.workflows.settings_tab = SettingsTab::General;
    let on = Msg::Live(Event::Tray(true, true));
    rt.sender().send(on).unwrap();
    for shown in [true, false, true] {
        let told = Msg::Live(Event::TrayShown(shown));
        rt.sender().send(told).unwrap();
        rt.advance(Duration::ZERO);
        rt.view_mut().update().unwrap();
        for (text, expected) in [
            ("Closing the window keeps Sesame running.", shown),
            ("Sesame opens in the tray, locked.", shown),
            (
                "This desktop shows no tray, so closing the window quits Sesame.",
                !shown,
            ),
            ("Sesame opens minimized and locked.", !shown),
        ] {
            assert_eq!(screen_text(&rt, text), expected, "{text}");
        }
    }
}

fn button_text(rt: &TestRt, id: &str) -> String {
    let doc = &rt.view().doc;
    let node = input::node(rt, id).unwrap_or_else(|| panic!("missing node id `{id}`"));
    doc.descendants(node)
        .into_iter()
        .filter_map(|node| doc.text(node))
        .collect()
}

fn settle_button(rt: &mut TestRt) {
    rt.advance(Duration::from_secs(2));
    rt.view_mut().update().unwrap();
}

#[test]
fn the_link_button_says_connected_before_it_offers_to_disconnect() {
    let mut rt = make_runtime(Desktop::scene(false, true, "settings-account"));
    click(&mut rt, "account-link-default");
    let account = &rt.program.integrations.account;
    assert!(account.linked && !account.is_custom_server);
    assert_eq!(account.server_url, "https://sesame.local");
    assert_eq!(button_text(&rt, "account-disconnect"), "Connected");
    click(&mut rt, "account-disconnect");
    assert!(rt.program.integrations.account.linked);
    settle_button(&mut rt);
    assert_eq!(button_text(&rt, "account-disconnect"), "Disconnect");
    click(&mut rt, "account-disconnect");
    assert!(!rt.program.integrations.account.linked);
    assert_eq!(button_text(&rt, "account-link-default"), "Link account");
}

#[test]
fn account_linking_custom_server_validation_and_disconnect() {
    let mut rt = make_runtime(Desktop::scene(false, true, "settings-account"));
    assert!(!rt.program.integrations.account.linked);

    for bad in [
        "http://vault.example",
        "https://user:pass@vault.example",
        "https://vault.example/extra/path",
        r"https://vault.example\path",
        "https://vault.example:+443",
        "https://vault.example:notaport",
        "https://vault.example:0",
        "https://vault.example\n",
        "https://.vault.example",
        "https://vault..example",
    ] {
        type_into(&mut rt, "account-custom-server", bad);
        click(&mut rt, "account-inspect-custom");
        assert!(
            rt.program.integrations.account.error.is_some(),
            "expected error for {bad:?}"
        );
        assert!(rt.program.integrations.account.inspected_server.is_none());
        assert!(input::node(&rt, "account-link-custom").is_none());
        rt.program
            .handle_integration(IntegrationMsg::AccountLinkCustom, &mut Context::default());
        assert!(
            rt.program.integrations.account.error.is_some(),
            "expected link error for {bad:?}"
        );
        assert!(!rt.program.integrations.account.linked, "{bad:?}");
    }

    type_into(
        &mut rt,
        "account-custom-server",
        "https://vault.example:8443/",
    );
    click(&mut rt, "account-inspect-custom");
    assert_eq!(
        rt.program.integrations.account.inspected_server.as_deref(),
        Some("https://vault.example:8443")
    );
    type_into(&mut rt, "account-custom-server", "http://evil.example");
    assert!(rt.program.integrations.account.inspected_server.is_none());
    assert!(input::node(&rt, "account-link-custom").is_none());

    type_into(&mut rt, "account-custom-server", "https://vault.example");
    click(&mut rt, "account-inspect-custom");
    click(&mut rt, "account-link-custom");
    assert!(rt.program.integrations.account.linked);
    assert!(rt.program.integrations.account.is_custom_server);
    assert_eq!(
        rt.program.integrations.account.server_url,
        "https://vault.example"
    );

    let mut cx = Context::default();
    rt.program
        .handle_integration(IntegrationMsg::SyncGeneratePairing, &mut cx);
    rt.program
        .handle_integration(IntegrationMsg::SyncPrepareKeyRotation, &mut cx);
    assert!(rt.program.integrations.sync.pairing_code.is_some());
    assert!(matches!(
        rt.program.integrations.sync.key_rotation,
        KeyRotationStage::Prepared { .. }
    ));

    settle_button(&mut rt);
    click(&mut rt, "account-disconnect");
    assert!(!rt.program.integrations.account.linked);
    assert!(!rt.program.integrations.sync.enabled);
    assert!(rt.program.integrations.sync.pairing_code.is_none());
    assert!(matches!(
        rt.program.integrations.sync.key_rotation,
        KeyRotationStage::Idle
    ));
}

#[test]
fn browser_pairing_approvals_never_save_pending_changes_and_lock_cancel() {
    let mut model = Desktop::scene(false, true, "settings-browser");
    model.integrations.browser.installed = false;
    let mut rt = make_runtime(model);
    assert!(!rt.program.integrations.browser.installed);
    click(&mut rt, "browser-repair");
    assert!(rt.program.integrations.browser.installed);

    click(&mut rt, "browser-toggle-pair");
    assert!(rt.program.integrations.browser.paired);

    type_into(&mut rt, "browser-never-save-input", "javascript:alert(1)");
    click(&mut rt, "browser-add-never-save");
    assert!(rt.program.integrations.browser.error.is_some());

    type_into(&mut rt, "browser-never-save-input", "https://bank.example");
    click(&mut rt, "browser-add-never-save");
    assert!(
        rt.program
            .integrations
            .browser
            .never_save_sites
            .iter()
            .any(|s| s == "https://bank.example")
    );
    click(&mut rt, "browser-remove-never-save-1");
    assert!(
        !rt.program
            .integrations
            .browser
            .never_save_sites
            .iter()
            .any(|s| s == "https://bank.example")
    );

    let mut cx = Context::default();
    rt.program.handle_integration(
        IntegrationMsg::BrowserRequestApproval(
            BrowserApprovalKind::LoginFill,
            "javascript:alert(1)".into(),
            "Bad origin".into(),
        ),
        &mut cx,
    );
    assert!(rt.program.integrations.browser.pending_approval.is_none());

    let cases = [
        (
            BrowserApprovalKind::LoginFill,
            "https://github.com",
            "Fill GitHub",
            ApprovalDecision::Approve,
        ),
        (
            BrowserApprovalKind::IdentityFill,
            "https://forms.example",
            "Fill Identity",
            ApprovalDecision::Approve,
        ),
        (
            BrowserApprovalKind::CardFill,
            "https://shop.example",
            "Fill Card",
            ApprovalDecision::Decline,
        ),
        (
            BrowserApprovalKind::TotpFill,
            "https://github.com",
            "Fill TOTP",
            ApprovalDecision::Approve,
        ),
        (
            BrowserApprovalKind::SaveLogin,
            "https://newsite.example",
            "Save login",
            ApprovalDecision::NeverSave,
        ),
        (
            BrowserApprovalKind::ChangeLogin,
            "https://harbor.example",
            "Update login",
            ApprovalDecision::Approve,
        ),
        (
            BrowserApprovalKind::CreateLogin,
            "https://portal.example",
            "Create login",
            ApprovalDecision::Decline,
        ),
        (
            BrowserApprovalKind::Unlock,
            "https://unlock.example",
            "Unlock vault for browser",
            ApprovalDecision::Approve,
        ),
    ];

    for (kind, origin, summary, decision) in cases {
        let mut cx = Context::default();
        rt.program.handle_integration(
            IntegrationMsg::BrowserRequestApproval(kind, origin.into(), summary.into()),
            &mut cx,
        );
        rt.view_mut().update().unwrap();
        let pending_id = rt
            .program
            .integrations
            .browser
            .pending_approval
            .as_ref()
            .unwrap()
            .id;

        rt.sender()
            .send(Msg::Workflow(WorkflowMsg::Integration(
                IntegrationMsg::BrowserResolveApproval(pending_id, ApprovalDecision::Approve),
            )))
            .unwrap();
        rt.advance(Duration::ZERO);
        assert!(rt.program.integrations.browser.pending_approval.is_some());

        rt.sender().send(Msg::Navigate(Page::Tools)).unwrap();
        rt.advance(Duration::ZERO);
        assert_eq!(rt.program.page(), Some(Page::Settings));

        let mut stale_cx = Context::default();
        rt.program.handle_integration(
            IntegrationMsg::BrowserResolveApproval(pending_id + 999, ApprovalDecision::Approve),
            &mut stale_cx,
        );
        assert!(rt.program.integrations.browser.pending_approval.is_some());

        assert!(crate::workflows::tests::screen_text(
            &rt,
            &kind.question(origin.split_once("://").unwrap().1)
        ));
        match decision {
            ApprovalDecision::Approve => click(&mut rt, "approval-approve"),
            ApprovalDecision::Decline => click(&mut rt, "approval-decline"),
            ApprovalDecision::NeverSave => click(&mut rt, "approval-never-save"),
        }
        assert!(rt.program.integrations.browser.pending_approval.is_none());
    }
    assert!(
        rt.program
            .integrations
            .browser
            .never_save_sites
            .iter()
            .any(|s| s == "https://newsite.example")
    );
    assert_eq!(rt.program.integrations.browser.resolved_count, 8);

    let mut cx = Context::default();
    rt.program.handle_integration(
        IntegrationMsg::BrowserRequestApproval(
            BrowserApprovalKind::LoginFill,
            "https://never-fill.example".into(),
            "Login fill should not add never-save".into(),
        ),
        &mut cx,
    );
    let fill_id = rt
        .program
        .integrations
        .browser
        .pending_approval
        .as_ref()
        .unwrap()
        .id;
    rt.program.handle_integration(
        IntegrationMsg::BrowserResolveApproval(fill_id, ApprovalDecision::NeverSave),
        &mut cx,
    );
    assert!(
        !rt.program
            .integrations
            .browser
            .never_save_sites
            .iter()
            .any(|s| s == "https://never-fill.example")
    );
    assert!(
        rt.program
            .integrations
            .browser
            .notice
            .as_deref()
            .is_some_and(|n| n.starts_with("Declined"))
    );

    let mut cx = Context::default();
    rt.program.handle_integration(
        IntegrationMsg::BrowserRequestApproval(
            BrowserApprovalKind::LoginFill,
            "https://locked.example".into(),
            "Should cancel on lock".into(),
        ),
        &mut cx,
    );
    rt.view_mut().update().unwrap();
    assert!(rt.program.integrations.has_active_approval());
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.page().is_none());
    assert!(!rt.program.integrations.has_active_approval());

    let mut rt2 = make_runtime(Desktop::scene(false, true, "settings-browser"));
    assert_eq!(rt2.program.integrations.browser.pending_changes.len(), 1);
    click(&mut rt2, "browser-keep-change-1");
    assert!(rt2.program.integrations.browser.pending_changes.is_empty());

    let mut rt3 = make_runtime(Desktop::scene(false, true, "settings-browser"));
    click(&mut rt3, "browser-goback-change-1");
    assert!(rt3.program.integrations.browser.pending_changes.is_empty());

    click(&mut rt3, "browser-toggle-pair");
    click(&mut rt3, "browser-toggle-pair");
    assert!(!rt3.program.integrations.browser.paired);
}

#[test]
fn aliases_and_terminal_approval_wipe_and_clamping() {
    let mut rt = make_runtime(Desktop::scene(false, true, "settings-extras"));

    click(&mut rt, "alias-toggle");
    type_into(&mut rt, "alias-endpoint", "http://insecure.example");
    type_into(&mut rt, "alias-token", "tok-fictional-001");
    click(&mut rt, "alias-save");
    assert!(!rt.program.integrations.aliases.configured);
    assert!(rt.program.integrations.aliases.error.is_some());

    type_into(&mut rt, "alias-endpoint", "https://alias.example");
    type_into(&mut rt, "alias-token", "tok-fictional-001");
    click(&mut rt, "alias-save");
    assert!(rt.program.integrations.aliases.configured);
    assert!(rt.program.integrations.aliases.token_input.is_empty());
    assert_eq!(
        rt.program.integrations.aliases.saved_token.expose(),
        "tok-fictional-001"
    );

    rt.program.integrations.aliases.fail_next_create = true;
    type_into(&mut rt, "alias-draft-label", "Newsletter");
    click(&mut rt, "alias-create");
    assert!(rt.program.integrations.aliases.error.is_some());
    assert_eq!(rt.program.integrations.aliases.draft_label, "Newsletter");
    assert!(rt.program.integrations.aliases.created_aliases.is_empty());

    click(&mut rt, "alias-create");
    assert_eq!(rt.program.integrations.aliases.created_aliases.len(), 1);
    assert!(rt.program.integrations.aliases.draft_label.is_empty());

    click(&mut rt, "alias-remove");
    assert!(!rt.program.integrations.aliases.configured);
    assert!(rt.program.integrations.aliases.saved_token.is_empty());

    click(&mut rt, "alias-toggle");
    type_into(&mut rt, "alias-endpoint", "https://alias.example");
    type_into(&mut rt, "alias-token", "tok-fictional-002");
    click(&mut rt, "alias-save");
    assert!(rt.program.integrations.aliases.configured);

    let mut cx = Context::default();
    rt.program
        .integrations
        .terminal
        .permissions
        .push(TerminalPermission {
            id: "sample".into(),
            label: "Example terminal".into(),
            scope: "Read-only field copy".into(),
        });
    rt.program
        .handle_integration(IntegrationMsg::TerminalClipboardSecs(5), &mut cx);
    assert_eq!(rt.program.integrations.terminal.clipboard_clear_secs, 10);
    rt.program
        .handle_integration(IntegrationMsg::TerminalClipboardSecs(999), &mut cx);
    assert_eq!(rt.program.integrations.terminal.clipboard_clear_secs, 120);

    rt.program.handle_integration(
        IntegrationMsg::TerminalEnqueue("sesame get github".into(), "GitHub".into()),
        &mut cx,
    );
    rt.view_mut().update().unwrap();
    assert!(rt.program.integrations.has_active_approval());
    let req_id = rt
        .program
        .integrations
        .terminal
        .pending_request
        .as_ref()
        .unwrap()
        .id;
    rt.sender()
        .send(Msg::Workflow(WorkflowMsg::Integration(
            IntegrationMsg::TerminalResolve(req_id, true),
        )))
        .unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.integrations.terminal.pending_request.is_some());

    click(&mut rt, "approval-approve");
    assert!(rt.program.integrations.terminal.pending_request.is_none());
    assert_eq!(rt.program.integrations.terminal.permissions.len(), 2);

    let mut deny_cx = Context::default();
    rt.program.handle_integration(
        IntegrationMsg::TerminalEnqueue("sesame get secret".into(), "Harbor Bank".into()),
        &mut deny_cx,
    );
    let deny_id = rt
        .program
        .integrations
        .terminal
        .pending_request
        .as_ref()
        .unwrap()
        .id;
    rt.sender()
        .send(Msg::Workflow(WorkflowMsg::Integration(
            IntegrationMsg::TerminalResolve(deny_id, true),
        )))
        .unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.integrations.terminal.pending_request.is_some());
    click(&mut rt, "approval-decline");
    assert!(rt.program.integrations.terminal.pending_request.is_none());
    assert_eq!(rt.program.integrations.terminal.permissions.len(), 2);

    let first_perm_id = rt.program.integrations.terminal.permissions[0].id.clone();
    click(&mut rt, &format!("terminal-revoke-{first_perm_id}"));
    assert_eq!(rt.program.integrations.terminal.permissions.len(), 1);
    click(&mut rt, "terminal-forget-all");
    assert!(rt.program.integrations.terminal.permissions.is_empty());

    let mut cx = Context::default();
    rt.program.handle_integration(
        IntegrationMsg::TerminalEnqueue("sesame copy bank".into(), "Harbor Bank".into()),
        &mut cx,
    );
    rt.view_mut().update().unwrap();
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.program.integrations.terminal.pending_request.is_none());
    assert!(rt.program.integrations.aliases.saved_token.is_empty());
    assert!(rt.program.integrations.aliases.token_input.is_empty());
    assert!(!rt.program.integrations.aliases.configured);
}

#[test]
fn sync_pairing_key_rotation_fork_resolution_and_reset_confirmation() {
    let mut rt = make_runtime(Desktop::scene(false, true, "settings-sync"));

    assert!(input::node(&rt, "sync-generate-pairing").is_none());
    assert!(input::node(&rt, "sync-enable").is_none());
    click(&mut rt, "sync-open-account");
    click(&mut rt, "account-link-default");
    click(&mut rt, "settings-tab-sync");
    rt.program.integrations.sync.server_offers_sync = false;
    click(&mut rt, "sync-enable");
    assert!(!rt.program.integrations.sync.enabled);
    assert!(rt.program.integrations.sync.error.is_some());

    rt.program.integrations.sync.server_offers_sync = true;
    click(&mut rt, "sync-enable");
    assert!(rt.program.integrations.sync.enabled);
    assert_eq!(rt.program.integrations.sync.sync_count, 1);

    click(&mut rt, "sync-now");
    assert_eq!(rt.program.integrations.sync.sync_count, 2);

    click(&mut rt, "sync-disable");
    assert!(!rt.program.integrations.sync.enabled);
    click(&mut rt, "sync-enable");
    assert!(rt.program.integrations.sync.enabled);

    click(&mut rt, "sync-generate-pairing");
    assert!(rt.program.integrations.sync.pairing_code.is_some());
    rt.program.integrations.sync.error = Some("Invalid code");
    click(&mut rt, "sync-cancel-pairing");
    assert!(rt.program.integrations.sync.error.is_none());
    assert!(rt.program.integrations.sync.pairing_code.is_none());

    let enter = |rt: &mut TestRt, code: &str| {
        assert!(input::node(rt, "sync-join-code").is_none());
        click(rt, "sync-enter-code");
        type_into(rt, "sync-join-code", code);
        click(rt, "sync-approve-pairing");
    };
    enter(&mut rt, "SHORT");
    assert!(rt.program.integrations.sync.error.is_some());
    assert_eq!(rt.program.integrations.sync.devices.len(), 2);
    click(&mut rt, "sync-enter-code");
    assert!(rt.program.integrations.sync.error.is_none());
    assert!(rt.program.integrations.sync.join_code_input.is_empty());

    enter(&mut rt, "ABCD-EFGH-1234-5678");
    enter(&mut rt, "WXYZ-MNOP-9876-5432");
    assert_eq!(rt.program.integrations.sync.devices.len(), 4);
    assert!(rt.program.integrations.sync.join_code_input.is_empty());

    click(&mut rt, "sync-remove-dev-3");
    assert_eq!(rt.program.integrations.sync.devices.len(), 3);
    enter(&mut rt, "QWER-TYUI-1111-2222");
    assert!(
        rt.program
            .integrations
            .sync
            .devices
            .iter()
            .any(|d| d.id == "dev-5")
    );
    click(&mut rt, "sync-remove-dev-4");
    assert!(
        rt.program
            .integrations
            .sync
            .devices
            .iter()
            .any(|d| d.id == "dev-5")
    );
    click(&mut rt, "sync-remove-dev-5");
    assert_eq!(rt.program.integrations.sync.devices.len(), 2);

    click(&mut rt, "sync-upgrade-dev-laptop");
    assert_eq!(
        rt.program
            .integrations
            .sync
            .devices
            .iter()
            .find(|d| d.id == "dev-laptop")
            .unwrap()
            .key_version,
        2
    );

    let initial_kit = rt
        .program
        .workflows
        .security_prefs
        .recovery_kit
        .expose()
        .to_owned();
    click(&mut rt, "sync-prepare-rotation");
    assert!(matches!(
        rt.program.integrations.sync.key_rotation,
        KeyRotationStage::Prepared { .. }
    ));
    click(&mut rt, "sync-cancel-rotation");
    assert!(matches!(
        rt.program.integrations.sync.key_rotation,
        KeyRotationStage::Idle
    ));
    assert_eq!(
        rt.program.workflows.security_prefs.recovery_kit.expose(),
        initial_kit
    );

    click(&mut rt, "sync-prepare-rotation");
    click(&mut rt, "sync-confirm-rotation");
    assert!(matches!(
        rt.program.integrations.sync.key_rotation,
        KeyRotationStage::Idle
    ));
    assert_ne!(
        rt.program.workflows.security_prefs.recovery_kit.expose(),
        initial_kit
    );

    click(&mut rt, "settings-tab-about");
    click(&mut rt, "sync-check-fork");
    assert!(rt.program.integrations.sync.fork_detected);
    let count_before = rt.program.integrations.sync.sync_count;
    assert!(input::node(&rt, "sync-now").is_none());
    rt.program
        .handle_integration(IntegrationMsg::SyncNow, &mut Context::default());
    assert_eq!(rt.program.integrations.sync.sync_count, count_before);
    assert!(rt.program.integrations.sync.error.is_some());
    rt.view_mut().update().unwrap();

    click(&mut rt, "sync-resolve-local");
    assert!(!rt.program.integrations.sync.fork_detected);
    assert_eq!(rt.program.integrations.sync.conflict_backups.len(), 1);
    let backup_id = rt.program.integrations.sync.conflict_backups[0].id.clone();
    click(&mut rt, &format!("sync-restore-backup-{backup_id}"));
    assert!(rt.program.integrations.sync.conflict_backups[0].restored);

    click(&mut rt, "sync-request-reset");
    assert!(rt.program.integrations.sync.reset_confirm);
    click(&mut rt, "sync-cancel-reset");
    assert!(!rt.program.integrations.sync.reset_confirm);
    assert!(rt.program.integrations.sync.enabled);

    click(&mut rt, "sync-generate-pairing");
    click(&mut rt, "sync-prepare-rotation");
    click(&mut rt, "sync-request-reset");
    click(&mut rt, "sync-confirm-reset");
    assert!(!rt.program.integrations.sync.enabled);
    assert_eq!(rt.program.integrations.sync.devices.len(), 1);
    assert!(rt.program.integrations.sync.pairing_code.is_none());
    assert!(matches!(
        rt.program.integrations.sync.key_rotation,
        KeyRotationStage::Idle
    ));
}

#[test]
fn shell_prefs_shortcut_validation_external_urls_and_updates() {
    let mut rt = make_runtime(Desktop::scene(false, true, "settings-general"));
    click(&mut rt, "shell-toggle-tray");
    assert!(!rt.program.integrations.shell.tray_enabled);
    click(&mut rt, "shell-toggle-autostart");
    assert!(rt.program.integrations.shell.autostart_enabled);
    click(&mut rt, "shell-toggle-minimized");
    assert!(rt.program.integrations.shell.start_minimized);
    click(&mut rt, "shell-edit-shortcut");

    for bad in [
        "S",
        "Shift+A",
        "Ctrl+L",
        "Ctrl+K",
        "Ctrl+J",
        "Ctrl+T",
        "Super+L",
        "Super+K",
        "Super+J",
        "Alt+F4",
        "Ctrl+C",
        "Ctrl+A+B",
        "Ctrl+Escape",
    ] {
        type_into(&mut rt, "shell-shortcut-input", bad);
        click(&mut rt, "shell-apply-shortcut");
        assert!(
            rt.program.integrations.shell.shortcut_error.is_some(),
            "expected shortcut rejection for {bad}"
        );
        assert_eq!(
            rt.program.integrations.shell.quick_access_shortcut,
            DEFAULT_QUICK_ACCESS_SHORTCUT
        );
    }

    type_into(&mut rt, "shell-shortcut-input", "ctrl+shift+p");
    click(&mut rt, "shell-apply-shortcut");
    assert_eq!(
        rt.program.integrations.shell.quick_access_shortcut,
        "Ctrl+Shift+P"
    );

    let mut about_rt = make_runtime(Desktop::scene(false, true, "settings-about"));
    click(&mut about_rt, "about-source");
    assert_eq!(
        about_rt
            .program
            .integrations
            .about
            .last_opened_url
            .as_deref(),
        Some("https://github.com/usesesame/sesame-desktop")
    );
    let mut cx = Context::default();
    for bad_url in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "data:text/html,hi",
        "https://user:pass@example.test",
        r"https://example.test\bad",
        "https://example.test/bad\nline",
    ] {
        about_rt
            .program
            .handle_integration(IntegrationMsg::OpenExternalUrl(bad_url.into()), &mut cx);
        assert!(
            about_rt.program.integrations.about.link_error.is_some(),
            "expected URL rejection for {bad_url}"
        );
    }
    about_rt.program.handle_integration(
        IntegrationMsg::OpenExternalUrl("http://intranet.example:8080/status".into()),
        &mut cx,
    );
    assert_eq!(
        about_rt
            .program
            .integrations
            .about
            .last_opened_url
            .as_deref(),
        Some("http://intranet.example:8080/status")
    );
    assert!(about_rt.program.integrations.about.link_error.is_none());

    if cfg!(target_os = "linux") {
        assert_eq!(
            about_rt.program.integrations.about.update_status,
            UpdateStatus::UnsupportedOnLinux
        );
    }
    let mut upd_model = Desktop::scene(false, true, "settings-about");
    upd_model.integrations.about.updates_supported = true;
    upd_model.integrations.about.update_status = UpdateStatus::Idle;
    let mut upd_rt = make_runtime(upd_model);
    click(&mut upd_rt, "about-check-update");
    assert_eq!(
        upd_rt.program.integrations.about.update_status,
        UpdateStatus::UpToDate
    );
    assert!(input::node(&upd_rt, "about-cancel-update").is_none());
    upd_rt
        .program
        .handle_integration(IntegrationMsg::UpdateCancel, &mut Context::default());
    assert_eq!(
        upd_rt.program.integrations.about.update_status,
        UpdateStatus::Cancelled
    );

    let mut detail_rt = make_runtime(Desktop::scene(false, true, "detail"));
    click(&mut detail_rt, "open-website");
    assert_eq!(
        detail_rt
            .program
            .integrations
            .about
            .last_opened_url
            .as_deref(),
        Some("https://google.com")
    );

    let mut port_model = Desktop::scene(false, true, "detail");
    Rc::make_mut(&mut Rc::make_mut(&mut port_model.logins)[1]).site = "vault.example:8443".into();
    let mut port_rt = make_runtime(port_model);
    click(&mut port_rt, "open-website");
    assert_eq!(
        port_rt
            .program
            .integrations
            .about
            .last_opened_url
            .as_deref(),
        Some("https://vault.example:8443")
    );
    assert_eq!(alert(&port_rt), None);

    let mut local_model = Desktop::scene(false, true, "detail");
    Rc::make_mut(&mut Rc::make_mut(&mut local_model.logins)[1]).site =
        "localhost:8080/login".into();
    let mut local_rt = make_runtime(local_model);
    click(&mut local_rt, "open-website");
    assert_eq!(
        local_rt
            .program
            .integrations
            .about
            .last_opened_url
            .as_deref(),
        Some("https://localhost:8080/login")
    );

    let mut bad_model = Desktop::scene(false, true, "detail");
    Rc::make_mut(&mut Rc::make_mut(&mut bad_model.logins)[1]).site = "javascript:alert(1)".into();
    let mut bad_rt = make_runtime(bad_model);
    click(&mut bad_rt, "open-website");
    assert!(bad_rt.program.integrations.about.link_error.is_some());
    assert!(alert(&bad_rt).is_some());

    bad_rt.sender().send(Msg::Navigate(Page::Settings)).unwrap();
    bad_rt.advance(Duration::ZERO);
    assert!(bad_rt.program.integrations.about.link_error.is_none());

    let mut open_login_rt = make_runtime(Desktop::scene(false, true, "security"));
    open_login_rt.program.integrations.about.link_error = Some("stale link error");
    open_login_rt.view_mut().update().unwrap();
    let doc = &open_login_rt.view().doc;
    let open_node = doc
        .descendants(doc.root())
        .into_iter()
        .find(|&n| doc.element(n).is_some_and(|e| e.has_class("checkup-login")))
        .expect("expected checkup-login button");
    open_login_rt.apply(vec![Action::Click(open_node)]);
    assert!(
        open_login_rt
            .program
            .integrations
            .about
            .link_error
            .is_none()
    );
    assert!(open_login_rt.program.detail_open());
}

#[test]
fn shell_events_and_shell_host_bridge_enforce_lock_and_round2_followups() {
    use crate::shell_bridge::ShellHost;
    use latticeui::platform::App;
    use latticeui::platform::shell::{ShellCapabilities, ShellEvent};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct MockShellLog {
        opened_urls: Vec<String>,
        autostart_calls: Vec<(bool, bool)>,
        shortcuts: Vec<String>,
        fail_next: bool,
    }
    struct MockShellHost(Arc<Mutex<MockShellLog>>);
    impl ShellHost for MockShellHost {
        fn capabilities(&self) -> ShellCapabilities {
            ShellCapabilities {
                external_url: true,
                file_dialogs: true,
                single_instance: true,
                autostart: true,
                system_tray: true,
                global_shortcuts: true,
                minimized_startup: true,
            }
        }
        fn open_external_url(
            &mut self,
            url: &str,
            _: Box<dyn Fn() -> bool + Send>,
        ) -> Result<(), String> {
            let mut log = self.0.lock().unwrap();
            if log.fail_next {
                log.fail_next = false;
                return Err("browser unavailable".into());
            }
            log.opened_urls.push(url.to_owned());
            Ok(())
        }
        fn set_autostart(&mut self, enabled: bool, start_minimized: bool) -> Result<(), String> {
            let mut log = self.0.lock().unwrap();
            if log.fail_next {
                log.fail_next = false;
                return Err("autostart unavailable".into());
            }
            log.autostart_calls.push((enabled, start_minimized));
            Ok(())
        }
        fn apply_quick_access_shortcut(&mut self, canonical: &str) -> Result<(), String> {
            let mut log = self.0.lock().unwrap();
            if log.fail_next {
                log.fail_next = false;
                return Err("shortcut conflict".into());
            }
            log.shortcuts.push(canonical.to_owned());
            Ok(())
        }
    }

    let style = stylist(Stylesheet::parse(""), 1120., 760., false);
    let mut win = Application::new(Desktop::scene(false, true, "settings-extras"))
        .window(style, SystemText::new());
    assert_eq!(win.runtime.program.page(), Some(Page::Settings));

    let quick_reply = win.event(&Event::Shell(ShellEvent::QuickAccess));
    assert!(quick_reply.redraw);
    assert_eq!(win.runtime.program.page(), Some(Page::Vault));

    let lock_reply = win.event(&Event::Shell(ShellEvent::TrayLock));
    assert!(lock_reply.redraw);
    assert!(!lock_reply.close);
    assert!(win.runtime.program.page().is_none());

    let locked_quick = win.event(&Event::Shell(ShellEvent::QuickAccess));
    assert!(locked_quick.redraw);
    assert!(win.runtime.program.page().is_none());

    let locked_activate = win.event(&Event::Shell(ShellEvent::Activate));
    assert!(locked_activate.redraw);
    assert!(win.runtime.program.page().is_none());

    let quit_reply = win.event(&Event::Shell(ShellEvent::TrayQuit));
    assert!(quit_reply.close);
    assert!(win.runtime.program.page().is_none());

    let unlocked_style = stylist(Stylesheet::parse(""), 1120., 760., false);
    let mut unlocked_win = Application::new(Desktop::scene(false, true, "settings-extras"))
        .window(unlocked_style, SystemText::new());
    assert!(unlocked_win.runtime.program.page().is_some());
    let unlocked_quit = unlocked_win.event(&Event::Shell(ShellEvent::TrayQuit));
    assert!(unlocked_quit.close);
    assert!(unlocked_win.runtime.program.page().is_none());

    let log = Arc::new(Mutex::new(MockShellLog::default()));
    let model =
        Desktop::scene(false, true, "settings-general").with_shell_host(MockShellHost(log.clone()));
    let mut rt = make_runtime(model);
    click(&mut rt, "shell-toggle-autostart");
    assert!(rt.program.integrations.shell.autostart_enabled);
    click(&mut rt, "shell-toggle-minimized");
    assert!(rt.program.integrations.shell.start_minimized);
    click(&mut rt, "shell-edit-shortcut");
    type_into(&mut rt, "shell-shortcut-input", "ctrl+alt+q");
    click(&mut rt, "shell-apply-shortcut");
    assert_eq!(
        rt.program.integrations.shell.quick_access_shortcut,
        "Ctrl+Alt+Q"
    );

    log.lock().unwrap().fail_next = true;
    click(&mut rt, "shell-toggle-autostart");
    assert!(rt.program.integrations.shell.autostart_enabled);
    assert!(rt.program.integrations.shell.shortcut_error.is_some());

    let mut cx = Context::default();
    rt.program.handle_integration(
        IntegrationMsg::OpenExternalUrl("https://usesesame.com".into()),
        &mut cx,
    );
    let captured = log.lock().unwrap();
    assert_eq!(captured.opened_urls, vec!["https://usesesame.com"]);
    assert_eq!(captured.autostart_calls, vec![(true, false), (true, true)]);
    assert_eq!(captured.shortcuts, vec!["Ctrl+Alt+Q"]);
    drop(captured);

    struct DummyVault;
    impl backend::RecordVault for DummyVault {
        fn save(
            &mut self,
            _: backend::Draft<String, String>,
            _: Option<Secret>,
            _: &dyn Fn() -> bool,
        ) -> Result<backend::Record, backend::Failure> {
            Err(backend::Failure::Unsupported)
        }
        fn refresh(&mut self) -> Result<backend::Snapshot, backend::Failure> {
            Ok(backend::Snapshot::default())
        }
        fn search(&mut self, _: &str) -> Result<Vec<String>, backend::Failure> {
            Ok(Vec::new())
        }
        fn lock(&mut self) {}
    }

    let mut attached_rt = make_runtime(
        Desktop::with_records(false, backend::Snapshot::default(), DummyVault).unwrap(),
    );
    let mut acx = Context::default();
    attached_rt
        .program
        .handle_integration(IntegrationMsg::ShellToggleTray, &mut acx);
    assert!(attached_rt.program.integrations.shell.tray_enabled);
    assert!(
        attached_rt
            .program
            .integrations
            .shell
            .shortcut_error
            .is_some()
    );
    attached_rt
        .program
        .handle_integration(IntegrationMsg::TerminalClipboardSecs(60), &mut acx);
    assert_eq!(
        attached_rt
            .program
            .integrations
            .terminal
            .clipboard_clear_secs,
        30
    );
    attached_rt.program.handle_integration(
        IntegrationMsg::OpenExternalUrl("https://usesesame.com".into()),
        &mut acx,
    );
    assert!(
        attached_rt
            .program
            .integrations
            .about
            .last_opened_url
            .is_none()
    );
    assert!(attached_rt.program.integrations.about.checking.is_none());
    assert!(
        attached_rt
            .program
            .integrations
            .about
            .update_message
            .is_none()
    );
    click(&mut attached_rt, "nav-settings");
    click(&mut attached_rt, "settings-tab-about");
    assert!(crate::input::node(&attached_rt, "about-check-update").is_none());
    attached_rt
        .program
        .handle_integration(IntegrationMsg::UpdateCheck, &mut cx);
    assert!(attached_rt.program.integrations.about.checking.is_none());
}

#[test]
fn round1_regressions_attached_guards_reveal_timer_during_modal_and_retirement() {
    struct DummyVault;
    impl backend::RecordVault for DummyVault {
        fn save(
            &mut self,
            _: backend::Draft<String, String>,
            _: Option<Secret>,
            _: &dyn Fn() -> bool,
        ) -> Result<backend::Record, backend::Failure> {
            Err(backend::Failure::Unsupported)
        }
        fn refresh(&mut self) -> Result<backend::Snapshot, backend::Failure> {
            Ok(backend::Snapshot::default())
        }
        fn search(&mut self, _: &str) -> Result<Vec<String>, backend::Failure> {
            Ok(Vec::new())
        }
        fn lock(&mut self) {}
    }

    let attached = Desktop::with_records(false, backend::Snapshot::default(), DummyVault).unwrap();
    assert!(attached.integrations.sync.devices.is_empty());
    assert!(attached.integrations.browser.never_save_sites.is_empty());
    assert!(attached.integrations.browser.pending_changes.is_empty());
    assert!(attached.integrations.terminal.permissions.is_empty());
    assert!(!attached.integrations.browser.installed);
    assert!(!attached.integrations.terminal.enabled);

    let mut attached_rt = make_runtime(attached);
    let orig_kit = attached_rt
        .program
        .workflows
        .security_prefs
        .recovery_kit
        .expose()
        .to_owned();
    let mut cx = Context::default();
    attached_rt
        .program
        .handle_integration(IntegrationMsg::AccountLinkDefault, &mut cx);
    assert!(!attached_rt.program.integrations.account.linked);
    assert!(attached_rt.program.integrations.account.error.is_some());

    attached_rt
        .program
        .handle_integration(IntegrationMsg::SyncPrepareKeyRotation, &mut cx);
    attached_rt
        .program
        .handle_integration(IntegrationMsg::SyncConfirmKeyRotation, &mut cx);
    assert_eq!(
        attached_rt
            .program
            .workflows
            .security_prefs
            .recovery_kit
            .expose(),
        orig_kit
    );
    assert!(attached_rt.program.integrations.sync.error.is_some());

    attached_rt
        .program
        .handle_integration(IntegrationMsg::BrowserRepair, &mut cx);
    assert!(!attached_rt.program.integrations.browser.installed);
    assert!(attached_rt.program.integrations.browser.error.is_some());

    attached_rt
        .program
        .handle_integration(IntegrationMsg::AliasSave, &mut cx);
    assert!(!attached_rt.program.integrations.aliases.configured);
    assert!(attached_rt.program.integrations.aliases.error.is_some());

    attached_rt
        .program
        .handle_integration(IntegrationMsg::UpdateCheck, &mut cx);
    assert!(attached_rt.program.integrations.about.checking.is_none());
    assert!(
        attached_rt
            .program
            .integrations
            .about
            .update_message
            .is_none()
    );
    click(&mut attached_rt, "nav-settings");
    click(&mut attached_rt, "settings-tab-about");
    assert!(crate::input::node(&attached_rt, "about-check-update").is_none());
    attached_rt
        .program
        .handle_integration(IntegrationMsg::UpdateCheck, &mut cx);
    assert!(attached_rt.program.integrations.about.checking.is_none());

    attached_rt.program.document_retired();
    assert!(!attached_rt.program.integrations.has_active_approval());
    assert!(
        attached_rt
            .program
            .integrations
            .aliases
            .saved_token
            .is_empty()
    );

    let mut reveal_rt = make_runtime(Desktop::scene(false, true, "detail"));
    click(&mut reveal_rt, "reveal-password");
    assert!(reveal_rt.program.has_revealed_secret());
    reveal_rt.program.trigger_sample_browser_approval();
    reveal_rt.view_mut().update().unwrap();
    assert!(reveal_rt.program.integrations.has_active_approval());
    reveal_rt.advance(workflows::REVEAL_TIMEOUT + Duration::from_secs(1));
    assert!(!reveal_rt.program.has_revealed_secret());
    click(&mut reveal_rt, "approval-decline");
    assert!(!reveal_rt.program.integrations.has_active_approval());
    assert!(!reveal_rt.program.has_revealed_secret());

    let mut retire_rt = make_runtime(Desktop::scene(false, true, "settings-extras"));
    click(&mut retire_rt, "alias-toggle");
    type_into(&mut retire_rt, "alias-endpoint", "https://alias.example");
    type_into(&mut retire_rt, "alias-token", "tok-retire-999");
    click(&mut retire_rt, "alias-save");
    retire_rt.program.trigger_sample_browser_approval();
    retire_rt.program.document_retired();
    assert!(
        retire_rt
            .program
            .integrations
            .aliases
            .saved_token
            .is_empty()
    );
    assert!(!retire_rt.program.integrations.aliases.configured);
    assert!(!retire_rt.program.integrations.has_active_approval());
}

#[test]
fn all_integration_views_render_at_desktop_and_phone_in_light_and_dark() {
    use latticeui::raster::Canvas;
    use latticeui::style::value::Rgba;

    let scenes = [
        "settings-account",
        "settings-sync",
        "settings-browser",
        "settings-extras",
        "settings-about",
        "browser-approval",
    ];
    let sizes = [(1120usize, 760usize), (390usize, 800usize)];
    let out_dir = std::env::var_os("SESAME_RENDER_OUT").map(std::path::PathBuf::from);

    if let Some(out) = out_dir {
        std::fs::create_dir_all(&out).unwrap();
        for scene in scenes {
            for dark in [false, true] {
                for (w, h) in sizes {
                    let loaded = crate::load();
                    let model = Desktop::scene(dark, w > 960, scene);
                    let sheet = crate::stylist(loaded.sheet, w as f32, h as f32, dark);
                    let mut rt = Runtime::new(model, sheet, loaded.text);
                    crate::start(&mut rt);
                    let bg = if dark {
                        Rgba::new(0.08, 0.08, 0.09, 1.0)
                    } else {
                        Rgba::WHITE
                    };
                    let mut canvas = Canvas::new(w, h, 1.0, bg);
                    let _ = rt.view_mut().draw(&mut canvas);
                    rt.advance(Duration::from_secs(2));
                    let _ = rt.view_mut().draw(&mut canvas);
                    let theme = if dark { "dark" } else { "light" };
                    let tag = if w > 960 { "desktop" } else { "phone" };
                    let path = out.join(format!("{scene}-{tag}-{theme}.ppm"));
                    let mut bytes = Vec::with_capacity(32 + w * h * 3);
                    bytes.extend_from_slice(format!("P6\n{w} {h}\n255\n").as_bytes());
                    for y in 0..h {
                        for x in 0..w {
                            let [r, g, b, _] = canvas.pixel(x, y);
                            bytes.push(r);
                            bytes.push(g);
                            bytes.push(b);
                        }
                    }
                    std::fs::write(&path, bytes).unwrap();
                }
            }
        }
        return;
    }

    for scene in scenes {
        for dark in [false, true] {
            for (w, h) in sizes {
                let model = Desktop::scene(dark, w > 960, scene);
                let sheet = Stylesheet::parse(include_str!("../../design/base.css"));
                let stylist = crate::stylist(sheet, w as f32, h as f32, dark);
                let mut rt =
                    Application::new(model).into_runtime(stylist, latticeui::layout::FixedAdvance);
                let mut canvas = Canvas::new(w, h, 1.0, Rgba::WHITE);
                let areas = rt.view_mut().draw(&mut canvas);
                assert!(!areas.is_empty(), "empty draw for {scene} {w}x{h}");
            }
        }
    }
}
