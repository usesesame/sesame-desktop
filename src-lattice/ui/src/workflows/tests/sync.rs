use super::vault_key::{Held, KeyVault, sent, text};
use super::*;
use crate::approval::{Bridge, Event};
use crate::backend::*;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
pub(super) struct Host {
    asked: AtomicUsize,
    editing: Mutex<Vec<bool>>,
}

impl Bridge for Host {
    fn bind(&self, _: latticeui::ui::Sender<Msg>) {}
    fn bind_reset(&self, _: latticeui::ui::ResetSender<Msg>) {}
    fn focus(&self, _: bool) {}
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

fn chrome(rt: &TestRt) -> String {
    let doc = &rt.view().doc;
    let bar = doc
        .descendants(doc.root())
        .into_iter()
        .find(|&node| {
            doc.element(node)
                .is_some_and(|el| el.has_class("chrome-context"))
        })
        .unwrap();
    doc.descendants(bar)
        .into_iter()
        .filter_map(|node| doc.text(node))
        .collect()
}

#[test]
fn the_title_bar_follows_sync_and_leads_to_its_settings() {
    let (mut rt, _, host) = opened(DesktopServices::default());
    assert_eq!(chrome(&rt), "Local vault");
    tell(&mut rt, 3, synced(headline("Up to date", false)));
    assert_eq!(chrome(&rt), "Synced vault · Up to date");
    assert!(input::node(&rt, "chrome-sync").is_none());
    tell(&mut rt, 2, synced(headline("From an old session", false)));
    assert_eq!(chrome(&rt), "Synced vault · Up to date");
    tell(
        &mut rt,
        3,
        synced(headline("Payment did not go through", true)),
    );
    click(&mut rt, "chrome-sync");
    assert_eq!(rt.program.page, Some(Page::Settings));
    assert!(input::node(&rt, "sync-run").is_some());
    assert_eq!(host.asked.load(Ordering::SeqCst), 1);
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

#[test]
fn a_waiting_terminal_and_an_update_show_on_the_unlock_screen() {
    let (mut rt, _, _) = opened(DesktopServices::default());
    rt.sender()
        .send(Msg::Live(Event::UpdateReady("9.9.9".into())))
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert!(text(&rt, "sidebar-update").contains("9.9.9"));
    click(&mut rt, "sidebar-update");
    assert_eq!(rt.program.page, Some(Page::Settings));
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
