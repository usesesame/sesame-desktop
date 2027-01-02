use super::connected::focused;
use super::vault_key::{Held, KeyVault, sent, text};
use super::*;
use crate::approval::{AvailableUpdate, Bridge, Event, UpdateState, UpdateStep};
use crate::backend::*;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
pub(super) struct Host {
    asked: AtomicUsize,
    editing: Mutex<Vec<bool>>,
    update: Mutex<std::sync::Weak<()>>,
}

impl Bridge for Host {
    fn bind(&self, _: latticeui::ui::Sender<Msg>) {}
    fn bind_reset(&self, _: latticeui::ui::ResetSender<Msg>) {}
    fn focus(&self, _: bool) {}
    fn check_updates(self: Arc<Self>, _: u64, token: std::sync::Weak<()>) -> bool {
        *self.update.lock().unwrap() = token;
        true
    }
    fn sync_soon(&self) {
        self.asked.fetch_add(1, Ordering::SeqCst);
    }
    fn editing(&self, editing: bool) {
        self.editing.lock().unwrap().push(editing);
    }
}

pub(super) fn opened(desktop: DesktopServices) -> (TestRt, Arc<Mutex<Held>>, Arc<Host>) {
    let held = Arc::new(Mutex::new(Held {
        desktop,
        ..Default::default()
    }));
    let host = Arc::new(Host::default());
    let broker: Arc<dyn Bridge> = host.clone();
    let mut model =
        Desktop::with_records(false, Snapshot::default(), KeyVault(held.clone())).unwrap();
    model.store.requires_password = true;
    model.quick_host = Some(Arc::downgrade(&broker));
    (make_runtime(model), held, host)
}

fn after_the_first_check(rt: &mut TestRt, held: &Arc<Mutex<Held>>) {
    rt.sender().send(Msg::Live(Event::Refresh)).unwrap();
    pump_worker(rt);
    assert_eq!(sent(held), ["account"]);
}

fn synced(headline: SyncHeadline) -> SyncDetails {
    SyncDetails {
        linked: Some("Desk".into()),
        enrolled: true,
        holds_records: true,
        revision: 4,
        headline: Some(headline),
        ..Default::default()
    }
}

fn headline(label: &str, needs_attention: bool) -> SyncHeadline {
    SyncHeadline {
        label: format!("Synced vault · {label}"),
        tone: if needs_attention {
            SyncTone::Trouble
        } else {
            SyncTone::Fine
        },
        needs_attention,
    }
}

fn tell(rt: &mut TestRt, epoch: u64, details: SyncDetails) {
    rt.sender()
        .send(Msg::Live(Event::Sync(epoch, Box::new(details))))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
}

fn status(rt: &TestRt) -> Option<(String, String)> {
    let doc = &rt.view().doc;
    let button = input::node(rt, "sync-status")?;
    let words = doc
        .descendants(button)
        .into_iter()
        .filter_map(|node| doc.text(node))
        .collect();
    let label = doc.element(button).unwrap().get_attr("aria-label");
    Some((words, label.unwrap().into()))
}

#[test]
fn the_sidebar_follows_sync_and_leads_to_its_settings() {
    let (mut rt, _, host) = opened(DesktopServices::default());
    assert_eq!(status(&rt), None);
    tell(&mut rt, 3, synced(headline("Up to date", false)));
    let fine = Some((
        "SyncUp to date".into(),
        "Synced vault · Up to date. Open Sync settings".into(),
    ));
    assert_eq!(status(&rt), fine);
    tell(&mut rt, 2, synced(headline("From an old session", false)));
    assert_eq!(status(&rt), fine);
    tell(
        &mut rt,
        3,
        synced(headline("Payment did not go through", true)),
    );
    let trouble = Some((
        "SyncPayment did not go through".into(),
        "Synced vault · Payment did not go through. Open Sync settings".into(),
    ));
    assert_eq!(status(&rt), trouble);
    click(&mut rt, "sync-status");
    assert_eq!(rt.program.page, Some(Page::Settings));
    assert!(input::node(&rt, "sync-run").is_some());
    assert_eq!(host.asked.load(Ordering::SeqCst), 1);
}

#[test]
fn a_narrow_window_shows_sync_only_when_something_is_wrong() {
    let sheet = |width| {
        let styles = latticeui::css::sheet::Stylesheet::parse(&crate::assets::styles());
        crate::stylist(styles, width, 800., false)
    };
    let (mut rt, _, _) = opened(DesktopServices::default());
    let shown = |rt: &TestRt, id: &str| {
        input::node(rt, id)
            .and_then(|button| rt.view().visible_bounds(button))
            .is_some_and(|b| b.width > 30.)
    };
    let marked = |rt: &TestRt| {
        let doc = &rt.view().doc;
        let more = input::node(rt, "nav-more").unwrap();
        let mark = vault_nodes(rt, "nav-attention")
            .into_iter()
            .any(|mark| doc.descendants(more).contains(&mark));
        let named = doc.element(more).unwrap().get_attr("aria-label");
        assert_eq!(named == Some("More, Sync needs a look"), mark);
        mark
    };
    for (width, sidebar) in [(1280., true), (820., true), (390., false)] {
        rt.view_mut().stylist = sheet(width);
        tell(&mut rt, 3, synced(headline("Up to date", false)));
        assert_eq!(shown(&rt, "sync-status"), sidebar, "{width}");
        assert_eq!(shown(&rt, "nav-more"), !sidebar, "{width}");
        assert!(!marked(&rt), "{width}");
        for needs_attention in [false, true] {
            let mut trouble = headline("Offline, will retry", needs_attention);
            trouble.tone = SyncTone::Trouble;
            tell(&mut rt, 3, synced(trouble));
            assert_eq!(shown(&rt, "sync-status"), sidebar, "{width}");
            assert!(marked(&rt), "{width}");
        }
    }
    click(&mut rt, "nav-more");
    assert!(shown(&rt, "more-sync"));
    assert!(screen_text(&rt, "Sync: Offline, will retry"));
    click(&mut rt, "more-sync");
    assert_eq!(rt.program.page, Some(Page::Settings));
    assert_eq!(rt.program.workflows.settings_tab, SettingsTab::Sync);
}

#[test]
fn a_new_conflict_opens_the_comparison_once() {
    let (mut rt, held, _) = opened(DesktopServices {
        sync: Some(synced(headline("Up to date", false))),
        ..Default::default()
    });
    after_the_first_check(&mut rt, &held);
    let conflict = |revision| SyncDetails {
        conflict: Some(revision),
        ..synced(headline("Two devices changed this vault", true))
    };
    tell(&mut rt, 3, conflict(8));
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["resolve"]);
    tell(&mut rt, 3, conflict(8));
    pump_worker(&mut rt);
    assert!(sent(&held).is_empty());
    tell(&mut rt, 3, synced(headline("Up to date", false)));
    tell(&mut rt, 3, conflict(9));
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["resolve"]);
}

#[test]
fn a_conflict_waits_while_someone_is_typing() {
    let (mut rt, held, host) = opened(DesktopServices {
        sync: Some(synced(headline("Up to date", false))),
        ..Default::default()
    });
    after_the_first_check(&mut rt, &held);
    click(&mut rt, "add-item");
    click(&mut rt, "add-login");
    assert_eq!(*host.editing.lock().unwrap(), [true]);
    tell(
        &mut rt,
        3,
        SyncDetails {
            conflict: Some(8),
            ..synced(headline("Two devices changed this vault", true))
        },
    );
    assert!(sent(&held).is_empty());
    assert!(rt.program.editing());
    click(&mut rt, "cancel-login");
    assert_eq!(*host.editing.lock().unwrap(), [true, false]);
}

#[test]
fn an_open_note_draft_counts_as_editing() {
    let (mut rt, _, host) = opened(DesktopServices::default());
    rt.program.workflows.revealed.dirty = true;
    tell(&mut rt, 3, synced(headline("Up to date", false)));
    assert_eq!(*host.editing.lock().unwrap(), [true]);
    rt.program.workflows.revealed.clear(None);
    tell(&mut rt, 3, synced(headline("Up to date", false)));
    assert_eq!(*host.editing.lock().unwrap(), [true, false]);
}

#[test]
fn an_older_vault_blocks_everything_but_keep_and_lock() {
    let (mut rt, held, _) = opened(DesktopServices {
        rollback: Some((4, 24)),
        ..Default::default()
    });
    assert!(input::node(&rt, "older-keep").is_some());
    click(&mut rt, "nav-settings");
    assert_eq!(rt.program.page, Some(Page::Vault));
    click(&mut rt, "older-keep");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["keep"]);
    assert!(input::node(&rt, "older-keep").is_none());
    let (mut rt, _, _) = opened(DesktopServices {
        rollback: Some((4, 24)),
        ..Default::default()
    });
    click(&mut rt, "older-lock");
    assert_eq!(rt.program.page, None);
}

#[test]
fn a_device_that_cannot_sync_offers_to_turn_sync_off() {
    let (mut rt, held, _) = opened(DesktopServices {
        sync: Some(SyncDetails {
            linked: Some("Desk".into()),
            holds_records: true,
            older_keys: true,
            forget: Some("This device uses older Sync keys that this version cannot open."),
            ..Default::default()
        }),
        ..Default::default()
    });
    after_the_first_check(&mut rt, &held);
    click(&mut rt, "nav-settings");
    click(&mut rt, "settings-tab-sync");
    for missing in ["sync-run", "sync-create", "sync-join", "sync-add"] {
        assert!(input::node(&rt, missing).is_none(), "{missing}");
    }
    assert!(input::node(&rt, "sync-again").is_some());
    click(&mut rt, "sync-forget");
    click(&mut rt, "sync-submit");
    assert!(sent(&held).is_empty());
    type_into(&mut rt, "sync-proof", "fictional");
    click(&mut rt, "sync-submit");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["off"]);
}

fn waiting_update(state: UpdateState) -> Event {
    Event::UpdateReady(AvailableUpdate {
        version: "9.9.9".into(),
        state,
    })
}

#[test]
fn an_update_sesame_cannot_install_says_where_to_get_it() {
    let (mut rt, _, _) = opened(DesktopServices::default());
    rt.sender()
        .send(Msg::Live(waiting_update(UpdateState::ByHand)))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    click(&mut rt, "sidebar-update");
    assert!(screen_text(
        &rt,
        "Sesame 9.9.9 is available. Get it where you downloaded Sesame, or through your package manager."
    ));
    assert_eq!(text(&rt, "about-check-update"), "Check for updates");
}

fn tell_update(rt: &mut TestRt, state: UpdateState) {
    rt.sender().send(Msg::Live(waiting_update(state))).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
}

#[test]
fn an_installed_update_asks_to_reopen_sesame_until_it_is_quit() {
    for (browser_waits, reopen) in [
        (
            false,
            "Sesame 9.9.9 is installed. Quit and reopen Sesame to use it.",
        ),
        (
            true,
            "Sesame 9.9.9 is installed. Quit and reopen Sesame to use it and to reconnect your browser.",
        ),
    ] {
        let (mut rt, _, host) = opened(DesktopServices::default());
        tell_update(&mut rt, UpdateState::Installable);
        click(&mut rt, "sidebar-update");
        click(&mut rt, "about-check-update");
        let token = host.update.lock().unwrap().clone();
        tell_update(&mut rt, UpdateState::Installed { browser_waits });
        assert!(screen_text(&rt, reopen));
        for late in [
            Event::UpdateResult(token, "Update cancelled.".into()),
            waiting_update(UpdateState::Installable),
        ] {
            rt.sender().send(Msg::Live(late)).unwrap();
            rt.advance(Duration::ZERO);
            rt.view_mut().update().unwrap();
            assert!(screen_text(&rt, reopen));
            assert!(input::node(&rt, "about-check-update").is_none());
            assert_eq!(text(&rt, "sidebar-update"), "Sesame 9.9.9 is installed");
        }
        rt.sender().send(Msg::Lock).unwrap();
        rt.advance(Duration::ZERO);
        pump_worker(&mut rt);
        rt.view_mut().update().unwrap();
        assert!(screen_text(&rt, reopen));
    }
}

#[test]
fn what_cannot_reach_sesame_after_an_update_says_to_reopen_it() {
    use backend::BrowserProblem::Files;
    for (browser_waits, pairing) in [(false, None), (true, None), (true, Some("fictional"))] {
        let (mut rt, _, _) = opened(DesktopServices {
            browser_unseen: true,
            browser_ready: true,
            browser_problem: Some(Files),
            pairing: pairing.map(Into::into),
            cli_ready: true,
            ..Default::default()
        });
        super::account::keep_a_login(&mut rt);
        assert!(input::node(&rt, "first-browser").is_some());
        tell_update(&mut rt, UpdateState::Installed { browser_waits });
        let offered = |rt: &TestRt, id| input::node(rt, id).is_some();
        assert_eq!(offered(&rt, "first-browser"), !browser_waits);
        click(&mut rt, "nav-settings");
        click(&mut rt, "settings-tab-browser");
        for id in ["browser-repair", "get-extension", "pair-start"] {
            assert_eq!(offered(&rt, id), !browser_waits, "{id}");
        }
        assert!(!offered(&rt, "pair-stop"));
        let reconnect = "Quit and reopen Sesame to connect a browser.";
        assert_eq!(screen_text(&rt, reconnect), browser_waits);
        click(&mut rt, "settings-tab-extras");
        assert!(screen_text(&rt, "Quit and reopen Sesame to use it again."));
    }
}

#[test]
fn a_waiting_terminal_and_an_update_show_on_the_unlock_screen() {
    let (mut rt, _, _) = opened(DesktopServices::default());
    rt.sender()
        .send(Msg::Live(waiting_update(UpdateState::Installable)))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert_eq!(text(&rt, "sidebar-update"), "Sesame 9.9.9 is available");
    click(&mut rt, "sidebar-update");
    assert_eq!(rt.program.page, Some(Page::Settings));
    assert!(screen_text(&rt, "Sesame 9.9.9 is available."));
    assert_eq!(text(&rt, "about-check-update"), "Install update");
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    pump_worker(&mut rt);
    rt.sender()
        .send(Msg::Live(Event::Waiting(Some(
            "A terminal wants a code.".into(),
        ))))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert_eq!(text(&rt, "unlock-waiting"), "A terminal wants a code.");
}

#[test]
fn a_request_that_comes_and_goes_never_interrupts_typing_on_the_unlock_screen() {
    for (method, field) in [
        ("unlock-method-password", crate::PASSWORD_ID),
        ("unlock-method-recovery", "unlock-recovery"),
    ] {
        let (mut rt, _, _) = opened(DesktopServices::default());
        rt.sender().send(Msg::Lock).unwrap();
        rt.advance(Duration::ZERO);
        pump_worker(&mut rt);
        rt.view_mut().update().unwrap();
        if input::node(&rt, method).is_some() {
            click(&mut rt, method);
        }
        let waiting = |rt: &mut TestRt, reason: Option<&str>| {
            let event = Event::Waiting(reason.map(Into::into));
            rt.sender().send(Msg::Live(event)).unwrap();
            rt.advance(Duration::ZERO);
            rt.view_mut().update().unwrap();
        };
        type_on(&mut rt, "abc");
        waiting(&mut rt, Some("A terminal wants a code."));
        assert_eq!(text(&rt, "unlock-waiting"), "A terminal wants a code.");
        type_on(&mut rt, "def");
        waiting(&mut rt, None);
        type_on(&mut rt, "ghi");
        assert_eq!(focused(&rt), Some(field));
        let typed = [
            &rt.program.unlock.password,
            &rt.program.workflows.unlock_recovery,
        ];
        assert_eq!(typed.map(Secret::expose).concat(), "abcdefghi");
    }
}

#[test]
fn a_sync_problem_never_interrupts_typing_in_a_sync_form() {
    let fine = SyncDetails {
        linked: Some("Desk".into()),
        ..Default::default()
    };
    let (mut rt, held, _) = opened(DesktopServices {
        sync: Some(fine.clone()),
        ..Default::default()
    });
    after_the_first_check(&mut rt, &held);
    click(&mut rt, "nav-settings");
    click(&mut rt, "settings-tab-sync");
    click(&mut rt, "sync-create");
    assert_eq!(focused(&rt), Some("sync-label"));
    let before = rt.program.store.connected.sync_label.clone();
    type_on(&mut rt, "abc");
    let offline = "Sesame couldn't reach the server.";
    tell(
        &mut rt,
        3,
        SyncDetails {
            problem: Some(offline.into()),
            ..fine.clone()
        },
    );
    assert!(screen_text(&rt, offline));
    type_on(&mut rt, "def");
    tell(&mut rt, 3, fine);
    assert!(!screen_text(&rt, offline));
    type_on(&mut rt, "ghi");
    assert_eq!(focused(&rt), Some("sync-label"));
    let label = &rt.program.store.connected.sync_label;
    assert_eq!(*label, format!("{before}abcdefghi"));
}

fn type_on(rt: &mut TestRt, letters: &str) {
    for letter in letters.chars() {
        rt.event(&latticeui::platform::Event::Key(KeyEvent {
            key: Key::Char(letter),
            pressed: true,
            repeat: false,
            text: Some(letter.to_string().into()),
            modifiers: Modifiers::default(),
        }));
        rt.view_mut().update().unwrap();
    }
}

#[test]
fn an_update_shows_progress_and_the_last_confirmation() {
    use crate::approval::UpdateProgress;
    let (mut rt, _, host) = opened(DesktopServices::default());
    let live = |rt: &mut TestRt, event| {
        rt.sender().send(Msg::Live(event)).unwrap();
        rt.advance(Duration::ZERO);
        rt.view_mut().update().unwrap();
    };
    let progress = |percent| UpdateProgress {
        version: "9.9.9".into(),
        step: UpdateStep::Downloading(percent),
    };
    click(&mut rt, "nav-settings");
    click(&mut rt, "settings-tab-about");
    assert!(input::node(&rt, "update-confirmed").is_none());
    live(&mut rt, Event::UpdateConfirmed("24 Dec 2026, 09:41".into()));
    assert_eq!(
        text(&rt, "update-confirmed"),
        "The newest release was last confirmed on 24 Dec 2026, 09:41."
    );
    click(&mut rt, "about-check-update");
    let token = host.update.lock().unwrap().clone();
    let other = Arc::new(());
    live(
        &mut rt,
        Event::UpdateProgress(Arc::downgrade(&other), progress(10)),
    );
    assert!(screen_text(&rt, "Checking for updates…"));
    live(&mut rt, Event::UpdateProgress(token.clone(), progress(42)));
    assert!(screen_text(&rt, "Downloading Sesame 9.9.9, 42%."));
    let stamp = &mut rt.program.store.connected.data.as_mut().unwrap().stamp;
    stamp.epoch += 1;
    live(
        &mut rt,
        Event::UpdateResult(token, "Fictional refusal.".into()),
    );
    assert!(screen_text(&rt, "Fictional refusal."));
    click(&mut rt, "about-check-update");
    let token = host.update.lock().unwrap().clone();
    live(&mut rt, Event::UpdateProgress(token.clone(), progress(42)));
    click(&mut rt, "about-cancel-update");
    live(&mut rt, Event::UpdateProgress(token, progress(43)));
    assert!(screen_text(&rt, "Update check cancelled."));
}

#[test]
fn an_update_that_is_being_installed_cannot_be_cancelled() {
    use crate::approval::UpdateProgress;
    let (mut rt, _, host) = opened(DesktopServices::default());
    click(&mut rt, "nav-settings");
    click(&mut rt, "settings-tab-about");
    click(&mut rt, "about-check-update");
    assert!(input::node(&rt, "about-cancel-update").is_some());
    let token = host.update.lock().unwrap().clone();
    let progress = UpdateProgress {
        version: "9.9.9".into(),
        step: UpdateStep::Installing,
    };
    rt.sender()
        .send(Msg::Live(Event::UpdateProgress(token, progress)))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert!(screen_text(&rt, "Installing Sesame 9.9.9…"));
    assert!(input::node(&rt, "about-cancel-update").is_none());
}

#[test]
fn an_update_is_either_cancelled_or_installed() {
    let (mut rt, _, host) = opened(DesktopServices::default());
    click(&mut rt, "nav-settings");
    click(&mut rt, "settings-tab-about");
    click(&mut rt, "about-check-update");
    let token = host.update.lock().unwrap().clone();
    let installing = token.upgrade().unwrap();
    click(&mut rt, "about-cancel-update");
    assert!(!screen_text(&rt, "Update check cancelled."));
    assert!(rt.program.integrations.about.waits_for(&token));
    drop(installing);
    click(&mut rt, "about-cancel-update");
    assert!(screen_text(&rt, "Update check cancelled."));
    assert!(token.upgrade().is_none());
}

#[test]
fn keyboard_focus_returns_to_the_update_button_when_its_dialog_closes() {
    let (mut rt, _, host) = opened(DesktopServices::default());
    let live = |rt: &mut TestRt, event| {
        rt.sender().send(Msg::Live(event)).unwrap();
        rt.advance(Duration::ZERO);
        rt.view_mut().update().unwrap();
    };
    click(&mut rt, "nav-settings");
    click(&mut rt, "settings-tab-about");
    let button = input::node(&rt, "about-check-update");
    rt.view_mut().focus(button, true);
    click(&mut rt, "about-check-update");
    let token = host.update.lock().unwrap().clone();
    let (offer, _answer) = super::shown::offer(7);
    live(&mut rt, Event::Show(Arc::new(offer)));
    assert_eq!(focused(&rt), Some("live-decline"));
    click(&mut rt, "live-decline");
    assert_eq!(focused(&rt), Some("about-check-update"));
    click(&mut rt, "about-check-update");
    assert!(std::sync::Weak::ptr_eq(
        &token,
        &host.update.lock().unwrap()
    ));
    live(
        &mut rt,
        Event::UpdateResult(token, "Update check cancelled.".into()),
    );
    assert_eq!(focused(&rt), Some("about-check-update"));
}

#[test]
fn the_demo_shows_what_sync_is_doing() {
    let mut rt = make_runtime(Desktop::scene(false, true, "settings-sync"));
    assert_eq!(status(&rt), None);
    click(&mut rt, "sync-open-account");
    click(&mut rt, "account-link-default");
    assert_eq!(status(&rt), None);
    click(&mut rt, "settings-tab-sync");
    click(&mut rt, "sync-enable");
    let said = |rt: &TestRt| status(rt).unwrap().0;
    assert_eq!(said(&rt), "SyncUp to date");

    click(&mut rt, "nav-vault");
    assert_eq!(said(&rt), "SyncUp to date");
    click(&mut rt, "sync-status");
    assert_eq!(rt.program.page, Some(Page::Settings));
    click(&mut rt, "settings-tab-about");
    click(&mut rt, "sync-check-fork");
    assert_eq!(said(&rt), "SyncTwo devices changed this vault");
    assert!(input::node(&rt, "sync-fork-panel").is_some());
    click(&mut rt, "sync-resolve-local");
    assert_eq!(said(&rt), "SyncUp to date");
    click(&mut rt, "sync-disable");
    assert_eq!(status(&rt), None);
}

#[test]
fn setting_up_sync_waits_until_the_recovery_kit_is_saved() {
    let (mut rt, held, _) = opened(DesktopServices {
        sync: Some(SyncDetails {
            linked: Some("Desk".into()),
            ..Default::default()
        }),
        ..Default::default()
    });
    after_the_first_check(&mut rt, &held);
    click(&mut rt, "nav-settings");
    click(&mut rt, "settings-tab-sync");
    click(&mut rt, "sync-create");
    assert!(screen_text(
        &rt,
        "Keep a backup too. Only a device that already syncs can add another, so Sync can't help if you lose them all."
    ));
    type_into(&mut rt, "sync-proof", "fictional");
    send_key(&mut rt, Key::Enter);
    pump_worker(&mut rt);
    assert!(sent(&held).is_empty());
    assert_eq!(focused(&rt), Some("sync-kit-saved"));
    click(&mut rt, "sync-kit-saved");
    click(&mut rt, "sync-cancel");
    click(&mut rt, "sync-create");
    type_into(&mut rt, "sync-proof", "fictional");
    send_key(&mut rt, Key::Enter);
    pump_worker(&mut rt);
    assert!(sent(&held).is_empty());
    click(&mut rt, "sync-kit-saved");
    click(&mut rt, "sync-submit");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["create"]);
}

#[test]
fn a_copy_from_before_joining_cannot_be_restored() {
    let copy = |name: &str, restorable| SyncCopy {
        name: name.into(),
        description: format!("{name} · 4 items"),
        restorable,
    };
    let (mut rt, held, _) = opened(DesktopServices {
        sync: Some(SyncDetails {
            linked: Some("Desk".into()),
            enrolled: true,
            holds_records: true,
            copies: Some(vec![copy("before", false), copy("conflict", true)]),
            ..Default::default()
        }),
        ..Default::default()
    });
    after_the_first_check(&mut rt, &held);
    click(&mut rt, "nav-settings");
    click(&mut rt, "settings-tab-sync");
    assert!(input::node(&rt, "sync-copy-0").is_none());
    assert!(screen_text(
        &rt,
        "Opens with your password or kit from then. It can't replace the synced vault."
    ));
    let serial = rt.program.store.connected.serial;
    let open = crate::connected::ServiceAction::SyncForm(SyncAction::RestoreCopy(0));
    rt.sender().send(Msg::Service(serial, open)).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert!(input::node(&rt, "sync-submit").is_none());
    click(&mut rt, "nav-vault");
    click(&mut rt, "nav-settings");
    click(&mut rt, "settings-tab-sync");
    click(&mut rt, "sync-copy-1");
    type_into(&mut rt, "sync-proof", "fictional");
    click(&mut rt, "sync-submit");
    pump_worker(&mut rt);
    assert_eq!(sent(&held), ["restore-copy"]);
}
