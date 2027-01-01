use super::sync::opened;
use super::vault_key::{sent, text};
use super::*;
use crate::approval::Event;
use crate::backend::*;

pub(super) fn server() -> OwnServer {
    OwnServer {
        address: "https://sync.example.test".into(),
        name: "Harbor server".into(),
        fingerprint: "ab".repeat(32),
    }
}

pub(super) fn unlinked() -> DesktopServices {
    DesktopServices {
        sync: Some(SyncDetails::default()),
        ..Default::default()
    }
}

pub(super) fn linked(server: Option<OwnServer>) -> DesktopServices {
    DesktopServices {
        sync: Some(SyncDetails {
            linked: Some("Desk".into()),
            server,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn answer(rt: &mut TestRt, epoch: u64, view: AccountView) {
    rt.sender()
        .send(Msg::Live(Event::Account(epoch, Box::new(view))))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
}

pub(super) fn refresh(rt: &mut TestRt) {
    rt.sender()
        .send(Msg::Service(
            u64::MAX,
            crate::connected::ServiceAction::Cancel,
        ))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
}

pub(super) fn page(rt: &TestRt) -> String {
    let doc = &rt.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .filter_map(|node| doc.text(node))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn open(rt: &mut TestRt, tab: &str) {
    click(rt, "nav-settings");
    click(rt, tab);
    pump_worker(rt);
}

#[test]
fn an_own_server_is_checked_before_the_code_and_password_are_sent() {
    let (mut rt, held, _) = opened(unlinked());
    open(&mut rt, "settings-tab-account");
    assert!(sent(&held).is_empty());
    click(&mut rt, "server-pair");
    assert!(input::node(&rt, "sync-code").is_none());
    click(&mut rt, "server-check");
    pump_worker(&mut rt);
    assert!(sent(&held).is_empty());
    type_into(&mut rt, "sync-address", "https://sync.example.test");
    type_into(&mut rt, "sync-code", "a-typed-code");
    click(&mut rt, "server-check");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["inspect"]);
    assert_eq!(
        alert(&rt).as_deref(),
        Some("Sesame could not reach that server")
    );
    assert!(input::node(&rt, "sync-proof").is_none());

    held.lock().unwrap().check = Some(ServerCheck {
        server: server(),
        fingerprint_in_link: false,
        plain_http: false,
    });
    click(&mut rt, "server-check");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["inspect"]);
    let shown = page(&rt);
    for part in [
        "Harbor server",
        "https://sync.example.test",
        "abababab abababab",
        "Your link had no fingerprint.",
    ] {
        assert!(shown.contains(part), "{part} is missing from {shown}");
    }
    click(&mut rt, "sync-submit");
    pump_worker(&mut rt);
    assert!(sent(&held).is_empty());
    type_into(&mut rt, "sync-proof", "fictional");
    click(&mut rt, "sync-submit");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["pair", "account"]);
    assert!(input::node(&rt, "sync-unlink").is_some());
    assert!(input::node(&rt, "sync-link").is_none());
}

#[test]
fn the_account_page_shows_the_plan_and_ignores_an_answer_from_an_old_session() {
    let (mut rt, held, _) = opened(linked(None));
    open(&mut rt, "settings-tab-account");
    assert_eq!(sent(&held), ["account"]);
    assert_eq!(text(&rt, "account-state"), "Checking…");
    let plan = PlanLine {
        title: "Sesame Sync, yearly".into(),
        detail: "Renews on 1 January 2027.".into(),
        action: Some(PlanAction {
            label: "Manage plan",
            url: "https://site.example.test/account/billing".into(),
        }),
        payment_due: false,
    };
    let good = AccountView {
        label: "Connected",
        name: Some("alex".into()),
        plan: Some(plan.clone()),
        ..Default::default()
    };
    answer(&mut rt, 2, good.clone());
    assert!(!page(&rt).contains("Renews on"));
    pump_worker(&mut rt);
    answer(&mut rt, 3, good.clone());
    assert_eq!(text(&rt, "account-state"), "Connected");
    assert!(page(&rt).contains("Renews on 1 January 2027."));
    assert!(input::node(&rt, "plan-action").is_some());
    assert!(input::node(&rt, "account-retry").is_none());

    rt.program.store.account.asking = Some(u64::MAX);
    answer(&mut rt, 3, good.clone());
    rt.program
        .account_asked(Ok(crate::worker::ResultData::Started));
    refresh(&mut rt);
    assert_eq!(text(&rt, "account-state"), "Connected");

    answer(
        &mut rt,
        3,
        AccountView {
            sync_off: true,
            plan: Some(PlanLine {
                action: None,
                ..plan
            }),
            ..good
        },
    );
    assert!(input::node(&rt, "plan-action").is_none());
    assert!(page(&rt).contains("Sync isn't available for this account yet."));

    answer(
        &mut rt,
        3,
        AccountView {
            health: AccountHealth::Waiting,
            label: "Offline",
            detail: "Sesame could not reach the account service.".into(),
            ..Default::default()
        },
    );
    sent(&held);
    click(&mut rt, "account-retry");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["account"]);
}

#[test]
fn a_report_is_shown_before_it_can_be_saved_or_sent() {
    let (mut rt, held, _) = opened(DesktopServices {
        diagnostics: Some(3),
        ..Default::default()
    });
    held.lock().unwrap().report = Some(Report {
        id: "report-1".into(),
        text: "{\"events\": []}".into(),
        left_out: 2,
        link: ReportLink::OwnServer,
        can_send: true,
    });
    open(&mut rt, "settings-tab-data");
    click(&mut rt, "diagnostics-export");
    pump_worker(&mut rt);
    assert_eq!(text(&rt, "report-text"), "{\"events\": []}");
    assert!(page(&rt).contains("Sesame left out 2 lines"));
    assert!(input::node(&rt, "report-send").is_none());
    click(&mut rt, "report-save");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["save-report"]);
    assert!(page(&rt).contains("Sesame saved the report as sesame-diagnostics.json"));

    click(&mut rt, "report-offer");
    assert!(page(&rt).contains("not to your own server"));
    held.lock().unwrap().refuse = Some(Failure::Said("Support is not reachable.".into()));
    click(&mut rt, "report-send");
    pump_worker(&mut rt);
    assert_eq!(alert(&rt).as_deref(), Some("Support is not reachable"));
    click(&mut rt, "report-send");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["send-report"]);
    assert_eq!(text(&rt, "report-code"), "SD-ABCDE-12345");
    assert!(input::node(&rt, "report-send").is_none());
    click(&mut rt, "report-close");
    assert!(input::node(&rt, "report-code").is_none());
}

#[test]
fn a_report_from_a_build_without_a_support_address_can_only_be_saved() {
    let (mut rt, held, _) = opened(DesktopServices {
        diagnostics: Some(1),
        ..Default::default()
    });
    held.lock().unwrap().report = Some(Report {
        id: "report-1".into(),
        text: "{}".into(),
        left_out: 0,
        link: ReportLink::Anonymous,
        can_send: false,
    });
    open(&mut rt, "settings-tab-data");
    click(&mut rt, "diagnostics-export");
    pump_worker(&mut rt);
    assert!(input::node(&rt, "report-save").is_some());
    for missing in ["report-send", "report-offer"] {
        assert!(input::node(&rt, missing).is_none(), "{missing}");
    }
}

#[test]
fn first_steps_lead_to_the_browser_once_there_is_something_to_fill() {
    let services = |paired, ready| DesktopServices {
        browser_unseen: true,
        browser_paired: paired,
        browser_ready: ready,
        ..unlinked()
    };
    let (mut rt, held, _) = opened(services(false, true));
    assert!(input::node(&rt, "first-browser").is_none());
    keep(&mut rt, backend::RecordKind::SecureNote);
    assert!(input::node(&rt, "first-browser").is_none());
    keep_a_login(&mut rt);
    assert!(input::node(&rt, "first-browser").is_some());
    click(&mut rt, "first-browser");
    assert_eq!(rt.program.workflows.settings_tab, SettingsTab::Browser);
    assert!(input::node(&rt, "get-extension").is_some());
    assert!(input::node(&rt, "browser-forget").is_none());
    click(&mut rt, "nav-vault");
    click(&mut rt, "skip-browser");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["browser-step"]);
    keep_a_login(&mut rt);
    assert!(input::node(&rt, "first-browser").is_none());

    for (paired, ready) in [(true, true), (false, false)] {
        let (mut rt, _, _) = opened(services(paired, ready));
        keep_a_login(&mut rt);
        assert!(input::node(&rt, "first-browser").is_none());
    }
    let (mut rt, _, _) = opened(services(true, true));
    open(&mut rt, "settings-tab-browser");
    assert!(input::node(&rt, "get-extension").is_none());
    assert!(input::node(&rt, "browser-forget").is_some());
}

pub(super) fn keep_a_login(rt: &mut TestRt) {
    keep(rt, backend::RecordKind::Login);
}

fn keep(rt: &mut TestRt, kind: backend::RecordKind) {
    rt.program.logins = Rc::new(vec![Rc::new(Login {
        kind,
        title: "Harbor".into(),
        ..Default::default()
    })]);
    rt.program.refresh_shown();
    refresh(rt);
}

#[test]
fn first_steps_offer_a_pin_and_then_explain_sync_once() {
    let (mut rt, held, _) = opened(DesktopServices {
        sync_unseen: true,
        ..unlinked()
    });
    rt.program.store.new_vault = true;
    refresh(&mut rt);
    assert!(input::node(&rt, "first-pin").is_none());
    keep(&mut rt, backend::RecordKind::SecureNote);
    assert!(input::node(&rt, "first-pin").is_some());
    keep_a_login(&mut rt);
    refresh(&mut rt);
    assert!(input::node(&rt, "first-pin").is_some());
    assert!(input::node(&rt, "keep-sync-off").is_none());
    click(&mut rt, "skip-pin");
    assert!(input::node(&rt, "first-pin").is_none());
    assert!(page(&rt).contains("Sync has not had an independent security review."));
    click(&mut rt, "keep-sync-off");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["notice"]);
    assert!(input::node(&rt, "keep-sync-off").is_none());

    let (rt, _, _) = opened(DesktopServices {
        sync_unseen: true,
        ..linked(None)
    });
    assert!(input::node(&rt, "keep-sync-off").is_none());
}

#[test]
fn setup_opens_with_a_welcome_and_can_go_straight_to_a_backup() {
    let mut rt = make_runtime(Desktop::setup(false));
    rt.program.workflows.setup.stage = SetupStage::Welcome;
    refresh(&mut rt);
    assert!(input::node(&rt, "setup-password").is_none());
    assert!(input::node(&rt, "setup-restore-mode").is_some());
    click(&mut rt, "setup-start");
    assert!(input::node(&rt, "setup-password").is_some());
}

#[test]
fn a_late_payment_marks_settings_before_anyone_opens_them() {
    let (mut rt, held, _) = opened(linked(None));
    refresh(&mut rt);
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["account"]);
    let view = |payment_due| AccountView {
        label: "Connected",
        plan: Some(PlanLine {
            payment_due,
            ..Default::default()
        }),
        ..Default::default()
    };
    answer(&mut rt, 3, view(false));
    let label = |rt: &TestRt| {
        let node = input::node(rt, "nav-settings").unwrap();
        let element = rt.view().doc.element(node).unwrap();
        element.get_attr("aria-label").unwrap().to_string()
    };
    assert_eq!(label(&rt), "Settings");
    answer(&mut rt, 3, view(true));
    assert_eq!(label(&rt), "Settings, needs attention");
    refresh(&mut rt);
    pump_worker(&mut rt);
    assert!(sent(&held).is_empty());
    click(&mut rt, "nav-settings");
    assert!(text(&rt, "settings-tab-account").contains("needs attention"));
    assert!(!text(&rt, "settings-tab-sync").contains("needs attention"));
}

#[test]
fn an_older_device_needs_a_refusal_and_a_choice_first() {
    let (mut rt, held, _) = opened(DesktopServices {
        sync: Some(SyncDetails {
            linked: Some("Desk".into()),
            enrolled: true,
            holds_records: true,
            ..Default::default()
        }),
        ..Default::default()
    });
    open(&mut rt, "settings-tab-sync");
    click(&mut rt, "sync-add");
    assert!(input::node(&rt, "sync-allow-older").is_none());
    type_into(&mut rt, "sync-proof", "fictional");
    held.lock().unwrap().refuse = Some(Failure::Said(
        "This device only supports the older key exchange.".into(),
    ));
    click(&mut rt, "sync-submit");
    pump_worker(&mut rt);
    assert!(sent(&held).iter().all(|label| *label != "add-older"));
    click(&mut rt, "sync-allow-older");
    click(&mut rt, "sync-allow-older");
    type_into(&mut rt, "sync-proof", "fictional");
    click(&mut rt, "sync-allow-older");
    click(&mut rt, "sync-submit");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["add-older"]);
    click(&mut rt, "sync-add");
    assert!(input::node(&rt, "sync-allow-older").is_none());
}

#[test]
fn another_alias_service_needs_its_own_token() {
    let (mut rt, held, _) = opened(DesktopServices::default());
    held.lock().unwrap().provider = Some(Provider::SimpleLogin);
    rt.sender().send(Msg::Live(Event::Refresh)).unwrap();
    pump_worker(&mut rt);
    open(&mut rt, "settings-tab-extras");
    assert!(page(&rt).contains("revoke the token at SimpleLogin"));
    click(&mut rt, "alias-edit");
    click(&mut rt, "alias-switch");
    click(&mut rt, "alias-save");
    pump_worker(&mut rt);
    assert!(sent(&held).is_empty());
    type_secret(&mut rt, "alias-token", "a-new-token");
    click(&mut rt, "alias-save");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["alias"]);
    assert!(page(&rt).contains("revoke the token at addy.io"));
}

#[test]
fn a_quiet_check_that_failed_is_repeated_when_the_page_opens() {
    let (mut rt, held, _) = opened(linked(None));
    held.lock().unwrap().refuse = Some(Failure::Storage);
    refresh(&mut rt);
    pump_worker(&mut rt);
    refresh(&mut rt);
    pump_worker(&mut rt);
    assert!(sent(&held).is_empty());
    open(&mut rt, "settings-tab-account");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["account"]);
}
