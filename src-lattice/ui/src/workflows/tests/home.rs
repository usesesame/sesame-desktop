use super::{typing::refresh_view, *};
use crate::{HomeSection, backend::*, remembered::Remembered};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering};

type Saved = Rc<RefCell<Vec<String>>>;

fn remembering(home: &[&str]) -> (TestRt, Saved) {
    let saved = Saved::default();
    let seen = saved.clone();
    let choice = Remembered {
        home: home.iter().map(ToString::to_string).collect(),
        ..Default::default()
    };
    let model = Desktop::scene(false, true, "list").remembering(choice, move |choice| {
        *seen.borrow_mut() = choice.home.clone()
    });
    (make_runtime(model), saved)
}

fn sections(rt: &TestRt) -> Vec<&'static str> {
    let doc = &rt.view().doc;
    let shown = [
        ("home-favourites", "favourites"),
        ("home-health", "health"),
        ("home-recent", "recent"),
        ("home-folders", "folders"),
        ("home-types", "types"),
    ];
    doc.descendants(doc.root())
        .into_iter()
        .filter_map(|node| {
            let element = doc.element(node)?;
            let found = shown.iter().find(|(class, _)| element.has_class(class))?;
            Some(found.1)
        })
        .collect()
}

#[test]
fn the_home_page_keeps_the_chosen_sections_and_their_order() {
    let (mut rt, saved) = remembering(&[]);
    assert_eq!(sections(&rt), ["favourites", "health", "recent", "folders"]);
    click(&mut rt, "edit-home");
    click(&mut rt, "home-show-health");
    click(&mut rt, "home-show-types");
    click(&mut rt, "home-up-folders");
    let kept = saved.borrow().clone();
    let order = ["favourites", "-health", "recent", "folders", "types"];
    assert_eq!(kept[..5], order);
    assert_eq!(sections(&rt), ["folders", "favourites", "recent", "types"]);

    let words: Vec<&str> = kept.iter().map(String::as_str).collect();
    let (rt, _) = remembering(&words);
    assert_eq!(sections(&rt), ["folders", "favourites", "recent", "types"]);

    let (mut rt, saved) = remembering(&["favourites", "-health", "folders", "recent", "types"]);
    assert_eq!(sections(&rt), ["favourites", "folders", "recent", "types"]);
    click(&mut rt, "edit-home");
    click(&mut rt, "home-reset");
    assert!(saved.borrow().is_empty());
    assert_eq!(sections(&rt), ["favourites", "health", "recent", "folders"]);
}

#[test]
fn an_unknown_or_repeated_section_is_left_out_of_the_layout() {
    let layout = crate::HomeLayout::from_saved(["recent", "weather", "-recent", "-types", ""]);
    assert_eq!(
        layout.saved(),
        ["recent", "-types", "favourites", "health", "folders"]
    );
}

#[test]
fn sections_change_only_while_the_page_is_being_edited() {
    let (mut rt, saved) = remembering(&[]);
    let hide = |rt: &mut TestRt| {
        let message = crate::HomeMsg::Toggle(crate::HomeSection::Recent);
        rt.program.home_message(message, &mut Context::default());
    };
    hide(&mut rt);
    assert!(saved.borrow().is_empty());
    click(&mut rt, "edit-home");
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    assert!(!rt.program.home.editing);
    hide(&mut rt);
    assert!(saved.borrow().is_empty());

    let (mut rt, saved) = remembering(&[]);
    click(&mut rt, "edit-home");
    hide(&mut rt);
    assert_eq!(saved.borrow()[2], "-recent");
}

#[test]
fn making_the_list_wider_keeps_the_page_open_for_editing() {
    let mut rt = Application::new(Desktop::scene(false, true, "list")).into_runtime(
        stylist(crate::load().sheet, 1120., 760., false),
        latticeui::layout::FixedAdvance,
    );
    rt.view_mut().update().unwrap();
    click(&mut rt, "edit-home");
    let divider = input::node(&rt, "list-resizer").unwrap();
    let bounds = rt.view().visible_bounds(divider).unwrap();
    let (x, y) = (bounds.x + bounds.width / 2., bounds.y + 40.);
    let button = |pressed| Event::PointerButton {
        button: Button::Left,
        pressed,
    };
    let over = |x| Event::PointerMoved { x, y };
    let before = rt.program.list_width;
    for event in [over(x), button(true), over(x + 30.), button(false)] {
        input::dispatch(&mut rt, &event);
        refresh_view(&mut rt);
    }
    assert_eq!(rt.program.list_width, before + 30);
    assert!(rt.program.home.editing);
    click(&mut rt, "nav-history");
    assert!(!rt.program.home.editing);
}

#[test]
fn a_card_on_the_page_copies_its_password_without_opening_the_item() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    let key = rt
        .program
        .logins
        .iter()
        .position(|login| login.favourite && !login.deleted && login.has_password);
    let key = key.unwrap();
    let title = rt.program.logins[key].title.clone();
    let button = {
        let doc = &rt.view().doc;
        let label = format!("Copy password for {title}");
        doc.descendants(doc.root()).into_iter().find(|&node| {
            let element = doc.element(node);
            element.is_some_and(|e| e.get_attr("aria-label") == Some(label.as_str()))
        })
    };
    rt.apply(vec![Action::Click(button.unwrap())]);
    let requests = rt.clipboard();
    let [ClipboardRequest::Copy { text, .. }] = requests.as_slice() else {
        panic!("{} clipboard requests", requests.len());
    };
    assert!(text.expose() == crate::program::demo_password(&rt.program.logins[key]).expose());
    assert!(!rt.program.list.detail);

    assert!(rt.program.on_home(key));
    let elsewhere = rt.program.logins.iter().enumerate();
    let elsewhere = elsewhere
        .filter(|(_, login)| login.has_password && !login.deleted)
        .find(|(key, _)| !rt.program.on_home(*key));
    assert!(elsewhere.is_some());
    click(&mut rt, "nav-trash");
    assert!(!rt.program.on_home(key));
}

#[test]
fn hiding_a_section_stops_copies_from_it() {
    let (mut rt, _) = remembering(&[]);
    let key = rt
        .program
        .logins
        .iter()
        .enumerate()
        .position(|(key, login)| login.favourite && rt.program.on_home(key))
        .unwrap();
    click(&mut rt, "edit-home");
    for section in ["favourites", "health", "recent"] {
        click(&mut rt, &format!("home-show-{section}"));
    }
    assert!(!rt.program.on_home(key));
    assert!(input::node(&rt, &format!("pass-{key}")).is_none());
}

#[test]
fn a_dragged_section_lands_where_it_was_dropped() {
    let (mut rt, saved) = remembering(&[]);
    let place = |rt: &mut TestRt, section, (x, y): (usize, usize)| {
        for message in [crate::HomeMsg::Place(section, x, y), crate::HomeMsg::Drop] {
            rt.program.home_message(message, &mut Context::default());
        }
        refresh_view(rt);
    };
    rt.program.room = 1_280.;
    place(&mut rt, HomeSection::Folders, (0, 0));
    assert!(saved.borrow().is_empty());
    click(&mut rt, "edit-home");
    place(&mut rt, HomeSection::Folders, (0, 0));
    assert_eq!(sections(&rt), ["folders", "favourites", "health", "recent"]);
    let kept = saved.borrow().clone();
    assert_eq!(
        kept[..5],
        ["favourites", "health", "recent", "folders", "-types"]
    );
    assert_eq!(kept[5], "mid-folders-am");
    assert!(kept[5..].iter().all(|word| word.starts_with("mid-")));

    rt.program.room = 2_100.;
    refresh_view(&mut rt);
    place(&mut rt, HomeSection::Health, (0, 0));
    let kept = saved.borrow().clone();
    assert!(kept.contains(&"wide-health-ae".to_owned()), "{kept:?}");
    assert!(kept.contains(&"wide-favourites-ei".to_owned()), "{kept:?}");
    assert!(kept.contains(&"mid-folders-am".to_owned()), "{kept:?}");

    let words: Vec<&str> = kept.iter().map(String::as_str).collect();
    let (again, _) = remembering(&words);
    assert_eq!(again.program.home.layout, rt.program.home.layout);
}

#[test]
fn item_types_show_by_default_only_with_room_and_something_to_sort() {
    let shown = |room: f32, kinds: usize| {
        let mut model = Desktop::scene(false, true, "list");
        model.room = room;
        let items = Rc::make_mut(&mut model.logins);
        for item in items.iter_mut().take(kinds) {
            Rc::make_mut(item).kind = RecordKind::SecureNote;
        }
        sections(&make_runtime(model)).contains(&"types")
    };
    assert!(shown(2_100., 2));
    assert!(!shown(2_100., 0));
    assert!(!shown(1_280., 2));
}

#[test]
fn a_search_without_a_match_can_become_a_new_login() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    type_into(&mut rt, SEARCH_ID, "Tide Bakery");
    click(&mut rt, "add-searched");
    let field = input::node(&rt, "login-title").unwrap();
    let doc = &rt.view().doc;
    assert_eq!(
        doc.element(field).unwrap().get_attr("value"),
        Some("Tide Bakery")
    );
    type_into(&mut rt, "login-url", "tide.example");
    type_into(&mut rt, "login-username", "alex");
    type_secret(&mut rt, "login-password", "fictional");
    click(&mut rt, "save-login");
    rt.advance(Duration::from_millis(40));
    assert!(
        rt.program
            .logins
            .iter()
            .any(|login| login.title == "Tide Bakery")
    );
}

#[test]
fn a_chosen_item_can_be_left_out_from_the_panel_beside_the_list() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    for id in ["select", "check-0", "check-1"] {
        click(&mut rt, id);
    }
    let title = rt.program.logins[0].title.clone();
    let doc = &rt.view().doc;
    let label = format!("Leave out {title}");
    let button = doc.descendants(doc.root()).into_iter().find(|&node| {
        let element = doc.element(node);
        element.is_some_and(|e| e.get_attr("aria-label") == Some(label.as_str()))
    });
    rt.apply(vec![Action::Click(button.unwrap())]);
    rt.view_mut().update().unwrap();
    assert_eq!(vault_nodes(&rt, "chosen-row").len(), 1);
    let selection = rt.program.bulk.as_ref().unwrap().selection.keys();
    assert!(!selection.contains(&0) && selection.contains(&1));
}

#[test]
fn quick_access_copies_the_chosen_login_with_the_usual_keys() {
    let copy = |shift: bool, alt: bool, repeat: bool| {
        let (vault, snap, state) = CapableVault::new();
        state.lock().unwrap().require_presence = false;
        let mut rt = make_runtime(Desktop::with_records(false, snap, vault).unwrap());
        pump_worker(&mut rt);
        let focus = crate::approval::Event::Focus(true);
        rt.sender().send(Msg::Live(focus)).unwrap();
        rt.sender().send(Msg::OpenQuick).unwrap();
        rt.advance(Duration::ZERO);
        refresh_view(&mut rt);
        let first = rt.program.quick.as_ref().unwrap().hits[0];
        let field = input::node(&rt, "quick-search");
        rt.view_mut().focus(field, true);
        crate::dispatch(
            &mut rt,
            &Event::Key(KeyEvent {
                key: Key::Char('c'),
                pressed: true,
                repeat,
                text: None,
                modifiers: Modifiers {
                    ctrl: true,
                    shift,
                    alt,
                    ..Default::default()
                },
            }),
        );
        pump_worker(&mut rt);
        let copied = rt
            .clipboard()
            .into_iter()
            .find_map(|request| match request {
                ClipboardRequest::Copy { text, .. } => Some(text.expose().to_owned()),
                _ => None,
            });
        let username = rt.program.logins[first].username.clone();
        (copied, username, rt.program.quick.is_some())
    };
    let (copied, username, open) = copy(true, false, false);
    assert_eq!(copied, Some(username));
    assert!(!open);
    let (copied, username, open) = copy(false, false, false);
    assert!(copied.is_some_and(|password| !password.is_empty() && password != username));
    assert!(!open);
    for (alt, repeat) in [(true, false), (false, true)] {
        let (copied, _, open) = copy(false, alt, repeat);
        assert_eq!(copied, None);
        assert!(open);
    }
}

#[test]
fn start_fixing_opens_the_first_login_that_needs_a_look() {
    let mut rt = make_runtime(Desktop::scene(false, true, "security"));
    assert!(rt.program.findings() > 0);
    click(&mut rt, "start-fixing");
    assert!(rt.program.list.detail);
    let opened = rt.program.list.selected.unwrap();
    assert!(rt.program.list.fix.is_some());
    assert!(!rt.program.logins[opened].deleted);
}

#[test]
fn a_search_shows_its_first_result_and_marks_it_in_the_list() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    assert_eq!(rt.program.previewed(), None);
    type_into(&mut rt, SEARCH_ID, "go");
    let shown = rt.program.previewed().unwrap();
    assert!(!rt.program.list.detail);
    let row = input::node(&rt, &format!("account-{shown}")).unwrap();
    let row = rt.view().doc.element(row).unwrap();
    assert_eq!(row.get_attr("aria-current"), Some("true"));
    click(&mut rt, "open-top-result");
    assert_eq!(rt.program.list.selected, Some(shown));
    assert!(rt.program.list.detail);
    assert_eq!(rt.program.previewed(), None);
}

#[test]
fn a_folder_narrows_home_until_it_is_left() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    let all = rt.program.shown_indices().len();
    assert!(input::node(&rt, "leave-scope").is_none());
    click(&mut rt, "home-folder-0");
    assert!(rt.program.shown_indices().len() < all);
    click(&mut rt, "leave-scope");
    assert_eq!(rt.program.shown_indices().len(), all);
    assert!(input::node(&rt, "leave-scope").is_none());
}

#[test]
fn copy_buttons_on_a_home_row_never_cover_its_text() {
    let mut rt = small_window();
    let within = |rt: &TestRt, row: latticeui::dom::NodeId, class: &str| {
        let view = rt.view();
        let found = view.doc.descendants(row).into_iter().find(|&node| {
            view.doc
                .element(node)
                .is_some_and(|element| element.has_class(class))
        });
        found.and_then(|node| view.visible_bounds(node))
    };
    let rows: Vec<_> = {
        let doc = &rt.view().doc;
        let all = doc.descendants(doc.root()).into_iter();
        all.filter(|&node| doc.element(node).is_some_and(|e| e.has_class("home-row")))
            .collect()
    };
    let mut measured = 0;
    for row in rows {
        let Some(bounds) = rt.view().visible_bounds(row) else {
            continue;
        };
        let (x, y) = (bounds.x + 20., bounds.y + bounds.height / 2.);
        crate::dispatch(&mut rt, &Event::PointerMoved { x, y });
        rt.view_mut().update().unwrap();
        let Some(copies) = within(&rt, row, "card-copies") else {
            continue;
        };
        let text = within(&rt, row, "home-row-text").unwrap();
        assert!(text.x + text.width <= copies.x, "{text:?} {copies:?}");
        measured += 1;
    }
    assert!(measured >= 4, "{measured}");
}

fn wait(rt: &mut TestRt, millis: u64) {
    rt.advance(std::time::Duration::from_millis(millis));
    refresh_view(rt);
}

fn part(rt: &TestRt, class: &str) -> Option<String> {
    let doc = &rt.view().doc;
    let node = vault_nodes(rt, class).into_iter().next()?;
    Some(
        doc.descendants(node)
            .into_iter()
            .filter_map(|node| doc.text(node))
            .collect(),
    )
}

fn copy_from_home(rt: &mut TestRt) -> String {
    let named = |rt: &TestRt, node| {
        let label = rt.view().doc.element(node).unwrap().get_attr("aria-label");
        label.unwrap_or_default().to_owned()
    };
    let (copy, label) = vault_nodes(rt, "card-copy")
        .into_iter()
        .map(|node| (node, named(rt, node)))
        .find(|(_, label)| label.starts_with("Copy password for "))
        .unwrap();
    rt.apply(vec![latticeui::view::Action::Click(copy)]);
    refresh_view(rt);
    label.trim_start_matches("Copy password for ").to_owned()
}

#[test]
fn copying_from_home_names_the_item_and_says_when_it_clears() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    let title = copy_from_home(&mut rt);
    assert_eq!(alert(&rt), None);
    finish_copy(&mut rt);
    assert_eq!(alert(&rt), Some(format!("{title} password copied")));
    let words = part(&rt, "toast").unwrap();
    assert!(words.contains("Clears in 30 s"), "{words}");
    wait(&mut rt, 7000);
    wait(&mut rt, 300);
    assert!(vault_nodes(&rt, "toast").is_empty());
}

#[test]
fn a_new_folder_is_listed_and_confirmed() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    let before = vault_nodes(&rt, "place-tile").len();
    click(&mut rt, "manage-folders");
    type_into(&mut rt, "folder-name-input", "Travel");
    click(&mut rt, "create-folder");
    assert_eq!(alert(&rt).as_deref(), Some("Travel folder created"));
    assert_eq!(vault_nodes(&rt, "place-tile").len(), before + 1);
    assert!(input::node(&rt, "folder-name-input").is_none());
    click(&mut rt, "manage-folders");
    type_into(&mut rt, "folder-name-input", "travel");
    click(&mut rt, "create-folder");
    assert_eq!(vault_nodes(&rt, "place-tile").len(), before + 1);
}

#[test]
fn a_deleted_sample_comes_back_from_the_alert() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    let before = rt.program.shown_count();
    click(&mut rt, "account-0");
    click(&mut rt, "item-more");
    click(&mut rt, "account-delete");
    click(&mut rt, "delete-confirm");
    assert_eq!(alert(&rt).as_deref(), Some("Moved to Trash"));
    assert_eq!(rt.program.shown_count(), before - 1);
    click(&mut rt, "undo-delete");
    assert_eq!(rt.program.shown_count(), before);
    assert!(input::node(&rt, "undo-delete").is_none());
}

#[test]
fn vault_leads_home_and_no_row_stays_marked() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    click(&mut rt, "account-0");
    assert_eq!(vault_nodes(&rt, "selected").len(), 1);
    click(&mut rt, "nav-vault");
    assert!(!rt.program.detail_open());
    assert!(input::node(&rt, "edit-home").is_some());
    click(&mut rt, "account-0");
    click(&mut rt, "back");
    assert!(input::node(&rt, "edit-home").is_some());
    assert!(vault_nodes(&rt, "selected").is_empty());
}

#[test]
fn an_alert_never_outlives_the_lock() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    copy_from_home(&mut rt);
    finish_copy(&mut rt);
    assert!(alert(&rt).is_some());
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(std::time::Duration::ZERO);
    refresh_view(&mut rt);
    assert!(rt.program.page().is_none());
    assert!(vault_nodes(&rt, "toast").is_empty());
}

#[derive(Clone, Copy, PartialEq)]
enum Needs {
    Nothing,
    Card(CardEnds),
    SecondStep,
    NewPassword,
}

struct Remembering {
    used: Vec<(&'static str, u32)>,
    needs: Needs,
    revision: u64,
    orchard_used_elsewhere: Arc<AtomicU32>,
}

impl Remembering {
    fn stamp(&self) -> Stamp {
        Stamp {
            epoch: 3,
            revision: self.revision,
        }
    }
}

impl RecordVault for Remembering {
    fn capabilities(&self) -> VaultCapabilities {
        VaultCapabilities {
            secret_release: true,
            extended_records: true,
            bulk_and_favourite: true,
            ..Default::default()
        }
    }
    fn services(&self) -> Result<Option<Services>, Failure> {
        let extra = |&(id, used): &(&str, u32)| {
            let card = match self.needs {
                Needs::Card(ends) if id == "Studio" => Some(ends),
                _ => None,
            };
            let extra = ItemExtra {
                card,
                used,
                ..Default::default()
            };
            (id.to_owned(), extra)
        };
        let named = |needs| {
            let id = (self.needs == needs).then(|| "Studio".to_owned());
            id.into_iter().collect::<Vec<_>>()
        };
        Ok(Some(Services {
            desktop: DesktopServices {
                extras: self.used.iter().map(extra).collect(),
                good_logins: self.used.len(),
                two_factor: named(Needs::SecondStep),
                breach: BreachSummary {
                    findings: named(Needs::NewPassword)
                        .into_iter()
                        .map(|id| (id, 3))
                        .collect(),
                    ..Default::default()
                },
                ..Default::default()
            },
            pending: None,
            terminal_requests: vec![],
            backups: None,
            verified: None,
            stamp: self.stamp(),
            history: vec![],
            trash: vec![],
            excluded: vec![],
            alias_domain: String::new(),
            name_site: false,
            provider: None,
            terminals: vec![],
        }))
    }
    fn change(
        &mut self,
        at: Stamp,
        change: Change,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        assert!(live() && at == self.stamp());
        let Change::RecordUse(id, UseKind::Field) = change else {
            return Err(Failure::Unsupported);
        };
        let latest = self.used.iter().map(|kept| kept.1).max().unwrap();
        let kept = self.used.iter_mut().find(|kept| kept.0 == id).unwrap();
        kept.1 = (current_unix_secs() as u32).max(latest + 1);
        self.revision += 1;
        Ok(())
    }
    fn release_secret(
        &mut self,
        id: &str,
        _: u64,
        _: SecretField,
        _: ReleaseKind,
        _: Option<Secret>,
        _: &dyn Fn() -> bool,
    ) -> Result<Secret, Failure> {
        Ok(Secret::from(format!("fictional password of {id}")))
    }
    fn refresh(&mut self) -> Result<Snapshot, Failure> {
        let elsewhere = self.orchard_used_elsewhere.load(Ordering::Relaxed);
        for kept in self.used.iter_mut().filter(|kept| kept.0 == "Orchard") {
            kept.1 = kept.1.max(elsewhere);
        }
        let record = |&(id, _): &(&str, u32)| Record {
            id: id.into(),
            row: Row {
                has_password: true,
                favourite: false,
                revision: self.revision,
                fields: Fields {
                    options: Some(Box::default()),
                    name: id.into(),
                    website: format!("{}.test", id.to_lowercase()),
                    username: "alex@example.test".into(),
                    folder: None,
                    tags: String::new(),
                    notes: String::new(),
                },
            },
        };
        Ok(Snapshot {
            folders: vec![],
            records: self.used.iter().map(record).collect(),
        })
    }
    fn save(
        &mut self,
        _: Draft<String, String>,
        _: Option<Secret>,
        _: &dyn Fn() -> bool,
    ) -> Result<Record, Failure> {
        Err(Failure::Unsupported)
    }
    fn search(&mut self, _: &str) -> Result<Vec<String>, Failure> {
        Ok(vec![])
    }
    fn lock(&mut self) {}
}

fn remembering_use(used: [u32; 3], needs: Needs) -> TestRt {
    remembering_use_elsewhere(used, needs, Arc::default())
}

fn remembering_use_elsewhere(
    used: [u32; 3],
    needs: Needs,
    orchard_used_elsewhere: Arc<AtomicU32>,
) -> TestRt {
    let names = ["Harbor", "Studio", "Orchard"];
    let mut vault = Remembering {
        used: names.into_iter().zip(used).collect(),
        needs,
        revision: 1,
        orchard_used_elsewhere,
    };
    let rows = vault.refresh().unwrap();
    make_runtime(Desktop::with_records(false, rows, vault).unwrap())
}

fn recent_copies(rt: &TestRt) -> Vec<(usize, String)> {
    copies_in(rt, "home-recent")
}

fn copies_in(rt: &TestRt, card: &str) -> Vec<(usize, String)> {
    let doc = &rt.view().doc;
    let section = vault_nodes(rt, card)[0];
    doc.descendants(section)
        .into_iter()
        .filter_map(|node| {
            let label = doc.element(node)?.get_attr("aria-label")?;
            Some((node, label.strip_prefix("Copy password for ")?.to_owned()))
        })
        .collect()
}

fn recent_names(rt: &TestRt) -> Vec<String> {
    recent_copies(rt)
        .into_iter()
        .map(|(_, name)| name)
        .collect()
}

fn copied_password(rt: &mut TestRt) -> String {
    pump_worker(rt);
    let requests = rt.clipboard();
    let [ClipboardRequest::Copy { text, .. }] = requests.as_slice() else {
        panic!("{} clipboard requests", requests.len());
    };
    let text = text.expose().to_owned();
    finish_copy(rt);
    pump_worker(rt);
    text
}

fn copy_from_menu(rt: &mut TestRt, row: &str, action: &str) {
    let node = input::node(rt, row).unwrap();
    rt.view_mut().scroll_into_view(node);
    rt.view_mut().focus(Some(node), true);
    crate::dispatch(
        rt,
        &Event::Key(KeyEvent {
            key: Key::F10,
            pressed: true,
            repeat: false,
            text: None,
            modifiers: Modifiers {
                shift: true,
                ..Default::default()
            },
        }),
    );
    click(rt, action);
}

#[test]
fn opening_the_breach_check_drops_a_password_still_on_its_way() {
    let now = current_unix_secs() as u32;
    let mut rt = remembering_use([now - 300, now - 200, now - 100], Needs::Nothing);
    click(&mut rt, "nav-vault");
    click(&mut rt, "account-0");
    pump_worker(&mut rt);
    click(&mut rt, "copy-password");
    click(&mut rt, "check-breach");
    pump_worker(&mut rt);
    assert!(rt.clipboard().is_empty());
}

#[test]
fn copying_twice_from_the_same_recent_row_copies_the_same_login() {
    let ago = |hours: u32| current_unix_secs() as u32 - hours * 3_600;
    let from_row = |rt: &mut TestRt| {
        let second = recent_copies(rt)[1].0;
        rt.apply(vec![Action::Click(second)]);
    };
    let from_menu = |rt: &mut TestRt| copy_from_menu(rt, "used-1", "account-copy-password");
    let ways: [&dyn Fn(&mut TestRt); 2] = [&from_row, &from_menu];
    for first in ways {
        let mut rt = remembering_use([ago(1), ago(2), ago(3)], Needs::Nothing);
        pump_worker(&mut rt);
        assert_eq!(recent_names(&rt), ["Harbor", "Studio", "Orchard"]);
        for copy in [first, &from_row] {
            copy(&mut rt);
            assert_eq!(copied_password(&mut rt), "fictional password of Studio");
            assert!(rt.program.logins[1].used > ago(1));
            assert_eq!(recent_names(&rt), ["Harbor", "Studio", "Orchard"]);
        }
        click(&mut rt, "nav-trash");
        click(&mut rt, "nav-vault");
        assert_eq!(recent_names(&rt), ["Studio", "Harbor", "Orchard"]);
    }
}

#[test]
fn recent_keeps_its_rows_still_for_logins_that_were_never_used() {
    let mut rt = remembering_use([0; 3], Needs::Nothing);
    pump_worker(&mut rt);
    for (row, name) in [("account-0", "Harbor"), ("account-1", "Studio")] {
        copy_from_menu(&mut rt, row, "account-copy-password");
        let copied = copied_password(&mut rt);
        assert_eq!(copied, format!("fictional password of {name}"));
    }
    assert_eq!(recent_names(&rt), ["Harbor", "Studio"]);
    for row in [1, 0, 1, 1] {
        let (button, name) = recent_copies(&rt).swap_remove(row);
        rt.apply(vec![Action::Click(button)]);
        let copied = copied_password(&mut rt);
        assert_eq!(copied, format!("fictional password of {name}"));
        assert_eq!(recent_names(&rt), ["Harbor", "Studio"]);
    }
    click(&mut rt, "nav-trash");
    click(&mut rt, "nav-vault");
    assert_eq!(recent_names(&rt), ["Studio", "Harbor"]);
}

#[test]
fn a_use_that_is_saved_late_does_not_move_the_rows_of_recent() {
    let ago = |hours: u32| current_unix_secs() as u32 - hours * 3_600;
    let mut rt = remembering_use([ago(1), ago(2), ago(3)], Needs::Nothing);
    pump_worker(&mut rt);
    let late = Msg::Item(ItemMsg::Used("Orchard".into(), UseKind::Field, 0));
    rt.sender().send(late).unwrap();
    pump_worker(&mut rt);
    assert!(rt.program.logins[2].used > ago(1));
    assert_eq!(recent_names(&rt), ["Harbor", "Studio", "Orchard"]);
    click(&mut rt, "nav-trash");
    click(&mut rt, "nav-vault");
    assert_eq!(recent_names(&rt), ["Orchard", "Harbor", "Studio"]);
}

#[test]
fn a_use_on_another_device_does_not_move_the_rows_of_recent() {
    let ago = |hours: u32| current_unix_secs() as u32 - hours * 3_600;
    let elsewhere = Arc::<AtomicU32>::default();
    let used = [ago(1), ago(2), ago(3)];
    let mut rt = remembering_use_elsewhere(used, Needs::Nothing, elsewhere.clone());
    pump_worker(&mut rt);
    elsewhere.store(ago(0), Ordering::Relaxed);
    rt.sender().send(Msg::Refresh).unwrap();
    pump_worker(&mut rt);
    assert!(rt.program.logins[2].used > ago(1));
    assert_eq!(recent_names(&rt), ["Harbor", "Studio", "Orchard"]);
    click(&mut rt, "nav-trash");
    click(&mut rt, "nav-vault");
    assert_eq!(recent_names(&rt), ["Orchard", "Harbor", "Studio"]);
}

#[test]
fn a_first_use_elsewhere_joins_a_filtered_recent_below_the_rows_on_screen() {
    let ago = |hours: u32| current_unix_secs() as u32 - hours * 3_600;
    let elsewhere = Arc::<AtomicU32>::default();
    let used = [ago(1), ago(2), 0];
    let mut rt = remembering_use_elsewhere(used, Needs::Nothing, elsewhere.clone());
    pump_worker(&mut rt);
    click(&mut rt, "account-2");
    click(&mut rt, "back");
    assert_eq!(recent_names(&rt), ["Orchard", "Harbor", "Studio"]);
    let filter = Msg::Collection(Collection::Recent);
    rt.sender().send(filter).unwrap();
    pump_worker(&mut rt);
    assert_eq!(recent_names(&rt), ["Harbor", "Studio"]);
    elsewhere.store(ago(0), Ordering::Relaxed);
    rt.sender().send(Msg::Refresh).unwrap();
    pump_worker(&mut rt);
    assert!(rt.program.logins[2].used > ago(1));
    assert_eq!(recent_names(&rt)[..2], ["Harbor", "Studio"]);
    click(&mut rt, "nav-trash");
    click(&mut rt, "nav-vault");
    assert_eq!(recent_names(&rt)[0], "Orchard");
}

#[test]
fn a_breach_check_adds_logins_below_the_rows_of_recent() {
    let ago = |hours: u32| current_unix_secs() as u32 - hours * 3_600;
    let mut rt = remembering_use([ago(1), ago(2), ago(3)], Needs::NewPassword);
    pump_worker(&mut rt);
    rt.sender().send(Msg::ShowFlagged).unwrap();
    pump_worker(&mut rt);
    assert_eq!(recent_names(&rt), ["Studio"]);
    finish_breach_check(&mut rt, &["Harbor", "Studio"]);
    assert_eq!(recent_names(&rt), ["Studio", "Harbor"]);
}

#[test]
fn a_breach_check_adds_logins_below_the_rows_that_need_a_look() {
    let mut rt = remembering_use([0; 3], Needs::NewPassword);
    pump_worker(&mut rt);
    let due = |rt: &TestRt| -> Vec<String> {
        let rows = copies_in(rt, "home-health").into_iter();
        rows.map(|(_, name)| name).collect()
    };
    assert_eq!(due(&rt), ["Studio"]);
    finish_breach_check(&mut rt, &["Harbor", "Studio"]);
    assert_eq!(due(&rt), ["Studio", "Harbor"]);
    rt.sender().send(Msg::Refresh).unwrap();
    pump_worker(&mut rt);
    assert_eq!(due(&rt)[0], "Studio");
    finish_breach_check(&mut rt, &["Harbor", "Studio"]);
    assert_eq!(due(&rt), ["Studio", "Harbor"]);
    finish_breach_check(&mut rt, &["Harbor", "Orchard", "Studio"]);
    assert_eq!(due(&rt), ["Studio", "Harbor", "Orchard"]);
    finish_breach_check(&mut rt, &["Orchard", "Studio"]);
    assert_eq!(due(&rt), ["Studio", "Orchard"]);
    finish_breach_check(&mut rt, &["Harbor", "Orchard", "Studio"]);
    assert_eq!(due(&rt), ["Studio", "Orchard", "Harbor"]);
    click(&mut rt, "nav-trash");
    click(&mut rt, "nav-vault");
    assert_eq!(due(&rt), ["Harbor", "Studio", "Orchard"]);
}

fn finish_breach_check(rt: &mut TestRt, found: &[&str]) {
    let epoch = rt
        .program
        .store
        .connected
        .data
        .as_ref()
        .unwrap()
        .stamp
        .epoch;
    let report = BreachSummary {
        finished: true,
        findings: found.iter().map(|&id| (id.into(), 3)).collect(),
        ..Default::default()
    };
    let finished = crate::approval::Event::ScanFinished(epoch, report);
    rt.sender().send(Msg::Live(finished)).unwrap();
    pump_worker(rt);
}

#[test]
fn home_agrees_with_security_about_what_needs_attention() {
    for (needs, verdict) in [
        (Needs::Nothing, "No issues found"),
        (Needs::Card(CardEnds::Expired), "A few things to check"),
        (Needs::Card(CardEnds::Soon), "A few things to check"),
        (Needs::SecondStep, "A few things to check"),
        (Needs::NewPassword, "1 login needs a look"),
    ] {
        let mut rt = remembering_use([0; 3], needs);
        pump_worker(&mut rt);
        assert!(screen_text(&rt, verdict), "{verdict} on Home");
        click(&mut rt, "open-security");
        assert!(screen_text(&rt, verdict), "{verdict} in Security");
    }
}

#[test]
fn home_mentions_an_expired_card_in_a_vault_without_logins() {
    let mut rt = remembering_use([0; 3], Needs::Card(CardEnds::Expired));
    pump_worker(&mut rt);
    for item in std::rc::Rc::make_mut(&mut rt.program.logins) {
        std::rc::Rc::make_mut(item).kind = RecordKind::Card;
    }
    refresh_view(&mut rt);
    assert!(screen_text(&rt, "A few things to check"));
    click(&mut rt, "open-security");
    assert!(screen_text(&rt, "A few things to check"));
}

#[test]
fn recent_says_how_long_ago_an_item_was_opened() {
    let start = current_unix_secs();
    HELD_CLOCK.set(Some(start));
    let mut rt = remembering_use([0; 3], Needs::Nothing);
    pump_worker(&mut rt);
    click(&mut rt, "account-1");
    click(&mut rt, "back");
    assert_eq!(part(&rt, "home-when").unwrap(), "Now");
    for (minutes, words) in [(3, "3 min ago"), (125, "2 h ago")] {
        HELD_CLOCK.set(Some(start + minutes * 60));
        rt.advance(std::time::Duration::from_secs(60));
        rt.view_mut().update().unwrap();
        assert_eq!(part(&rt, "home-when").unwrap(), words);
    }
    HELD_CLOCK.set(None);
}

#[test]
fn a_wide_home_opens_a_type_that_holds_no_favourite() {
    let mut rt = make_runtime(Desktop::scene(false, true, "home"));
    rt.program.room = 2300.;
    for login in std::rc::Rc::make_mut(&mut rt.program.logins) {
        std::rc::Rc::make_mut(login).favourite = false;
    }
    let kind = RecordKind::Login;
    rt.sender().send(Msg::KindFilter(Some(kind))).unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    assert!(rt.program.roomy());
    let shown: Vec<_> = (0..rt.program.logins.len())
        .filter(|&key| rt.program.on_home(key))
        .collect();
    assert!(!shown.is_empty());
    assert!(shown.iter().all(|&key| rt.program.logins[key].kind == kind));
}

fn card(rt: &TestRt, section: HomeSection) -> (usize, usize, usize, usize) {
    let plan = rt.program.plan();
    let card = plan.cards.iter().find(|card| card.section == section);
    let card = card.unwrap();
    (card.x, card.y, card.wide, card.tall)
}

fn drawn(rt: &TestRt, section: &str) -> latticeui::layout::Rect {
    let slot = input::node(rt, &format!("home-slot-{section}")).unwrap();
    rt.view()
        .frame()
        .unwrap()
        .layout
        .get(slot)
        .unwrap()
        .border_box
}

#[test]
fn every_section_fits_its_place_in_windows_of_any_width() {
    for width in [980., 1_120., 1_360., 1_700., 2_560.] {
        let mut rt = make_runtime(Desktop::scene(false, true, "list"));
        input::dispatch(
            &mut rt,
            &Event::Resized {
                width,
                height: 1_300.,
                scale: 1.,
            },
        );
        refresh_view(&mut rt);
        click(&mut rt, "edit-home");
        if input::node(&rt, "home-show-types").is_some() && !sections(&rt).contains(&"types") {
            click(&mut rt, "home-show-types");
        }
        for section in ["favourites", "health", "recent", "folders", "types"] {
            let slot = drawn(&rt, section);
            let view = rt.view();
            let layout = &view.frame().unwrap().layout;
            let node = input::node(&rt, &format!("home-slot-{section}")).unwrap();
            for inside in view.doc.descendants(node) {
                let parts = ["pass", "home-row", "place-tile", "home-verdict"];
                let part = view
                    .doc
                    .element(inside)
                    .is_some_and(|element| parts.iter().any(|part| element.has_class(part)));
                if !part {
                    continue;
                }
                let area = layout.get(inside).unwrap().border_box;
                assert!(
                    area.y + area.height <= slot.y + slot.height + 1.
                        && area.x + area.width <= slot.x + slot.width + 1.,
                    "{section} at {width}: {area:?} in {slot:?}"
                );
            }
        }
    }
}

#[test]
fn a_section_can_be_made_smaller_and_larger_with_the_keyboard() {
    let (mut rt, saved) = remembering(&[]);
    rt.program.room = 2_100.;
    click(&mut rt, "edit-home");
    let (.., wide, tall) = card(&rt, HomeSection::Recent);
    let press = |rt: &mut TestRt, key: Key| {
        let handle = input::node(rt, "home-size-recent").unwrap();
        rt.view_mut().focus(Some(handle), true);
        crate::dispatch(
            rt,
            &Event::Key(KeyEvent {
                key,
                pressed: true,
                repeat: false,
                text: None,
                modifiers: Modifiers::default(),
            }),
        );
        refresh_view(rt);
    };
    press(&mut rt, Key::Left);
    press(&mut rt, Key::Up);
    let (x, _, narrower, shorter) = card(&rt, HomeSection::Recent);
    assert_eq!((x, narrower, shorter), (0, wide - 1, tall - 1));
    let word = |wide: usize, tall: usize| {
        let letter = |at: usize| char::from(b'a' + at as u8);
        format!("wide-recent-a{}{}", letter(wide), letter(tall))
    };
    assert!(saved.borrow().contains(&word(wide - 1, tall - 1)));
    press(&mut rt, Key::Right);
    press(&mut rt, Key::Down);
    assert_eq!(card(&rt, HomeSection::Recent).2, wide);
    for _ in 0..30 {
        press(&mut rt, Key::Up);
        press(&mut rt, Key::Left);
    }
    let (_, _, narrow, short) = card(&rt, HomeSection::Recent);
    assert_eq!((narrow, short), (rt.program.sheet().least(), 2));
    assert!(!vault_nodes(&rt, "home-recent").is_empty());
}

#[test]
fn a_press_on_the_corner_steps_through_the_sizes() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    rt.program.room = 2_100.;
    click(&mut rt, "edit-home");
    let mut seen = vec![card(&rt, HomeSection::Folders).2];
    for _ in 0..6 {
        click(&mut rt, "home-size-folders");
        let wide = card(&rt, HomeSection::Folders).2;
        if seen.contains(&wide) {
            break;
        }
        seen.push(wide);
    }
    seen.sort_unstable();
    assert_eq!(seen.last(), Some(&12));
    assert!(seen.len() >= 4, "{seen:?}");
}

#[test]
fn every_section_can_be_drawn_at_every_size() {
    for width in [1_120., 2_560.] {
        let mut rt = make_runtime(Desktop::scene(false, true, "list"));
        input::dispatch(
            &mut rt,
            &Event::Resized {
                width,
                height: 1_300.,
                scale: 1.,
            },
        );
        refresh_view(&mut rt);
        click(&mut rt, "edit-home");
        if input::node(&rt, "home-show-types").is_some() {
            click(&mut rt, "home-show-types");
        }
        let mut slim = 0;
        for section in HomeSection::ALL {
            for wide in [12, 6, 4, 2, 1] {
                for tall in [24, 5, 3, 2, 1] {
                    let size = crate::HomeMsg::Size(section, wide, tall);
                    rt.program.home_message(size, &mut Context::default());
                    refresh_view(&mut rt);
                    slim += vault_nodes(&rt, "slim").len();
                }
            }
            assert!(input::node(&rt, &format!("home-slot-{}", section.id())).is_some());
        }
        assert!(slim > 0, "no tile was ever too low for its icons");
    }
}

#[test]
fn a_smaller_favourites_section_keeps_every_card() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    rt.program.room = 2_100.;
    click(&mut rt, "edit-home");
    let logins = rt.program.logins.iter();
    let picked = logins.filter(|item| item.favourite && !item.deleted);
    let picked = picked.count();
    for (wide, tall) in [(2, 3), (4, 1), (4, 2), (6, 1), (12, 1), (12, 6)] {
        let size = crate::HomeMsg::Size(HomeSection::Favourites, wide, tall);
        rt.program.home_message(size, &mut Context::default());
        refresh_view(&mut rt);
        assert_eq!(vault_nodes(&rt, "pass").len(), picked, "{wide} by {tall}");
    }
}

#[test]
fn a_layout_made_in_a_large_window_returns_after_a_small_one() {
    let mut rt = make_runtime(Desktop::scene(false, true, "list"));
    let resize = |rt: &mut TestRt, width: f32| {
        input::dispatch(
            rt,
            &Event::Resized {
                width,
                height: 1_300.,
                scale: 1.,
            },
        );
        refresh_view(rt);
    };
    resize(&mut rt, 2_560.);
    click(&mut rt, "edit-home");
    for (section, x, y) in [(HomeSection::Folders, 0, 0), (HomeSection::Health, 4, 0)] {
        let message = crate::HomeMsg::Place(section, x, y);
        rt.program.home_message(message, &mut Context::default());
        refresh_view(&mut rt);
    }
    let made = rt.program.plan().cards;
    for width in [1_360., 1_000., 1_700.] {
        resize(&mut rt, width);
        let plan = rt.program.plan();
        let least = plan.sheet.least();
        assert!(plan.cards.iter().all(|card| card.wide >= least), "{width}");
        assert_eq!(plan.cards.len(), made.len());
    }
    resize(&mut rt, 2_560.);
    assert_eq!(rt.program.plan().cards, made);
}
