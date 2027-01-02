use super::*;
use latticeui::dom::NodeRef;
use latticeui::style::cascade::Styled;

fn styled(scene: &str, still: bool) -> TestRt {
    let mut style = stylist(crate::assets::load().sheet, 1120., 690., false);
    style.env.reduced_motion = still;
    let mut rt = Application::new(Desktop::scene(false, true, scene))
        .into_runtime(style, latticeui::layout::FixedAdvance);
    settle(&mut rt);
    wait(&mut rt);
    rt
}

fn settle(rt: &mut TestRt) {
    crate::marks::settle(rt);
    rt.view_mut().update().unwrap();
}

fn wait(rt: &mut TestRt) {
    rt.advance(Duration::from_secs(1));
    settle(rt);
}

fn press(rt: &mut TestRt, id: &str) {
    click(rt, id);
    settle(rt);
}

fn attr<'a>(rt: &'a TestRt, node: usize, name: &str) -> Option<&'a str> {
    let element = rt.view().doc.element(node)?;
    let found = element.attrs.iter().find(|(known, _)| known == name)?;
    Some(&found.1)
}

fn marked(rt: &TestRt, name: &str) -> Vec<usize> {
    let doc = &rt.view().doc;
    doc.descendants(doc.root())
        .into_iter()
        .filter(|&node| attr(rt, node, name).is_some())
        .collect()
}

fn marks(rt: &TestRt) -> usize {
    [
        "data-flow",
        "data-slide",
        "data-fresh",
        "data-enter",
        "data-pick",
    ]
    .map(|name| marked(rt, name).len())
    .iter()
    .sum()
}

fn only(rt: &TestRt, class: &str) -> NodeRef {
    let found = vault_nodes(rt, class);
    assert_eq!(found.len(), 1, "{class}");
    rt.view().doc.handle(found[0]).unwrap()
}

fn syncing(still: bool) -> TestRt {
    let mut rt = styled("settings-sync", still);
    rt.program.integrations.sync.enabled = true;
    rt.program.integrations.sync.server_offers_sync = true;
    rt.program.integrations.account.linked = true;
    press(&mut rt, "settings-tab-general");
    press(&mut rt, "settings-tab-sync");
    wait(&mut rt);
    rt
}

#[test]
fn a_form_slides_out_of_its_card_and_back() {
    let mut rt = syncing(false);
    assert_eq!(marks(&rt), 0);
    press(&mut rt, "sync-enter-code");
    let form = marked(&rt, "data-fresh");
    let code = input::node(&rt, "sync-join-code").unwrap();
    assert!(
        form.iter()
            .any(|&node| rt.view().doc.descendants(node).contains(&code))
    );
    assert!(!marked(&rt, "data-flow").is_empty());
    wait(&mut rt);
    assert_eq!(marks(&rt), 0);

    press(&mut rt, "sync-approve-pairing");
    assert!(input::node(&rt, "sync-join-error").is_some());
    assert!(!marked(&rt, "data-flow").is_empty());
    wait(&mut rt);
    press(&mut rt, "sync-enter-code");
    assert!(input::node(&rt, "sync-join-code").is_none());
    assert!(!marked(&rt, "data-flow").is_empty());
}

#[test]
fn less_motion_leaves_every_card_still() {
    let mut rt = syncing(true);
    press(&mut rt, "sync-enter-code");
    assert!(input::node(&rt, "sync-join-code").is_some());
    assert_eq!(marks(&rt), 0);
    press(&mut rt, "nav-vault");
    press(&mut rt, "filter");
    wait(&mut rt);
    press(&mut rt, "filter-1");
    assert_eq!(marks(&rt), 0);
}

#[test]
fn the_history_title_and_tabs_stay_while_their_page_changes() {
    let mut rt = styled("list", false);
    press(&mut rt, "nav-history");
    let title = only(&rt, "view-header");
    let page = only(&rt, "page-body");
    press(&mut rt, "nav-activity");
    assert_eq!(rt.program.page(), Some(Page::Activity));
    assert!(only(&rt, "view-header") == title);
    assert!(only(&rt, "page-body") != page);
    press(&mut rt, "history-versions");
    assert!(only(&rt, "view-header") == title);
}

#[test]
fn a_new_list_brings_every_row_and_all_of_home_in_again() {
    let mut rt = styled("list", false);
    let list = only(&rt, "entry-list");
    let home = only(&rt, "vault-idle");
    press(&mut rt, "filter");
    wait(&mut rt);
    press(&mut rt, "filter-1");
    assert!(only(&rt, "entry-list") != list);
    assert!(only(&rt, "vault-idle") != home);
    let rows = vault_nodes(&rt, "entry-row");
    assert!(!rows.is_empty());
    assert_eq!(marked(&rt, "data-enter").len(), rows.len());
    wait(&mut rt);
    assert_eq!(marks(&rt), 0);

    let list = only(&rt, "entry-list");
    press(&mut rt, "account-1");
    assert!(only(&rt, "entry-list") == list);
    assert!(marked(&rt, "data-enter").is_empty());
}

#[test]
fn an_error_alert_can_be_closed_and_takes_its_error_along() {
    let mut rt = make_runtime(Desktop::scene(false, true, "settings-about"));
    rt.program.integrations.about.link_error = Some("The browser didn't open.");
    typing::refresh_view(&mut rt);
    assert_eq!(alert(&rt).as_deref(), Some("The browser didn't open"));
    let shown = vault_nodes(&rt, "toast")[0];
    assert_eq!(attr(&rt, shown, "role"), Some("alert"));
    click(&mut rt, "close-alert");
    assert!(rt.program.integrations.about.link_error.is_none());
    rt.advance(Duration::from_secs(1));
    rt.view_mut().update().unwrap();
    assert_eq!(alert(&rt), None);
}

#[test]
fn a_pairing_error_stays_beside_its_code() {
    let mut rt = syncing(false);
    press(&mut rt, "sync-enter-code");
    press(&mut rt, "sync-approve-pairing");
    assert!(screen_text(&rt, "Enter the code from your other device."));
    assert_eq!(alert(&rt), None);
    type_secret(&mut rt, "sync-join-code", "SHORT");
    press(&mut rt, "sync-approve-pairing");
    assert!(screen_text(&rt, "This code isn't complete."));
    assert_eq!(alert(&rt), None);
    let code = input::node(&rt, "sync-join-code");
    assert_eq!(rt.view().focused(), code);
}

#[test]
fn a_copied_code_marks_only_its_own_card() {
    let mut rt = make_runtime(Desktop::scene(false, true, "authenticator"));
    click(&mut rt, "totp-copy-1");
    assert!(vault_nodes(&rt, "copied").is_empty());
    rt.sender()
        .send(rt.program.copy.result(true).unwrap())
        .unwrap();
    rt.advance(Duration::ZERO);
    rt.view_mut().update().unwrap();
    let copied = vault_nodes(&rt, "copied");
    assert_eq!(copied.len(), 1);
    let card = input::node(&rt, "totp-copy-1").unwrap();
    assert!(rt.view().doc.descendants(card).contains(&copied[0]));
}

#[test]
fn about_links_to_the_licence() {
    let mut rt = make_runtime(Desktop::scene(false, true, "settings-about"));
    click(&mut rt, "about-licence");
    assert_eq!(
        rt.program.integrations.about.last_opened_url.as_deref(),
        Some("https://github.com/usesesame/sesame-desktop/blob/main/LICENSE")
    );
}

#[test]
fn a_running_code_keeps_a_held_press_and_an_open_menu() {
    use latticeui::platform::{Button, Event};
    let mut rt = styled("list", false);
    click(&mut rt, "nav-authenticator");
    let hold = |rt: &mut TestRt, pressed| {
        let button = Button::Left;
        crate::dispatch(rt, &Event::PointerButton { button, pressed });
        rt.view_mut().update().unwrap();
    };
    let tick = |rt: &mut TestRt| {
        let before = rt.program.workflows.auth.now_secs;
        rt.advance(Duration::from_secs(1));
        rt.view_mut().update().unwrap();
        assert!(rt.program.workflows.auth.now_secs > before);
    };
    click(&mut rt, "nav-more");
    tick(&mut rt);
    assert_eq!(rt.program.list.menu, Some(VaultMenu::More));

    let target = input::node(&rt, "nav-tools").unwrap();
    let layout = &rt.view().frame().unwrap().layout;
    let area = layout.get(target).unwrap().border_box;
    let (x, y) = (area.x + area.width / 2., area.y + area.height / 2.);
    crate::dispatch(&mut rt, &Event::PointerMoved { x, y });
    hold(&mut rt, true);
    tick(&mut rt);
    hold(&mut rt, false);
    assert_eq!(rt.program.page(), Some(Page::Tools));
}

fn style(rt: &TestRt, node: usize) -> &str {
    let element = rt.view().doc.element(node).unwrap();
    element.inline_style.as_deref().unwrap_or_default()
}

fn animations(rt: &TestRt, node: usize) -> Vec<String> {
    let styles = &rt.view().frame().unwrap().styles;
    let motion = &styles.style(node).unwrap().motion;
    motion.animation_name.iter().flatten().cloned().collect()
}

fn node_in(rt: &TestRt, node: usize, tag: &str) -> bool {
    let doc = &rt.view().doc;
    let mut ups = doc.ancestors(node);
    ups.any(|up| doc.element(up).is_some_and(|element| element.tag == tag))
}

fn slot(rt: &TestRt, section: &str) -> usize {
    input::node(rt, &format!("home-slot-{section}")).unwrap()
}

fn sections(rt: &TestRt) -> Vec<String> {
    vault_nodes(rt, "home-slot")
        .into_iter()
        .filter_map(|node| attr(rt, node, "data-section").map(str::to_owned))
        .collect()
}

fn hopping(rt: &TestRt) -> Vec<String> {
    vault_nodes(rt, "home-slot")
        .into_iter()
        .filter(|&node| style(rt, node).contains("/*hop*/"))
        .filter_map(|node| attr(rt, node, "data-section").map(str::to_owned))
        .collect()
}

fn middle(rt: &TestRt, section: &str) -> (f32, f32) {
    let layout = &rt.view().frame().unwrap().layout;
    let area = layout.get(slot(rt, section)).unwrap().border_box;
    (area.x + area.width / 2., area.y + area.height / 2.)
}

fn point(rt: &mut TestRt, (x, y): (f32, f32)) {
    crate::dispatch(rt, &Event::PointerMoved { x, y });
    settle(rt);
}

fn button(rt: &mut TestRt, pressed: bool) {
    let button = latticeui::platform::Button::Left;
    crate::dispatch(rt, &Event::PointerButton { button, pressed });
    settle(rt);
}

#[test]
fn a_card_that_grew_never_plays_its_entrance_again() {
    let mut rt = styled("list", false);
    press(&mut rt, "select");
    wait(&mut rt);
    press(&mut rt, "check-0");
    wait(&mut rt);
    let chosen = only(&rt, "chosen-list");
    press(&mut rt, "check-1");
    let list = rt.view().doc.resolve(chosen).unwrap();
    assert!(attr(&rt, list, "data-flow").is_some());
    wait(&mut rt);
    assert!(only(&rt, "chosen-list") == chosen);
    assert_eq!(marks(&rt), 0);
    assert!(animations(&rt, list).is_empty());
    press(&mut rt, "check-2");
    assert!(animations(&rt, list)[0].starts_with("flow-"));
    wait(&mut rt);
    assert!(animations(&rt, list).is_empty());
}

#[test]
fn selecting_moves_every_row_aside_and_back() {
    let mut rt = styled("list", false);
    let rows = vault_nodes(&rt, "entry-row");
    press(&mut rt, "select");
    assert_eq!(vault_nodes(&rt, "entry-row"), rows);
    for &row in &rows {
        assert_eq!(attr(&rt, row, "data-pick"), Some("in"));
    }
    wait(&mut rt);
    assert_eq!(marks(&rt), 0);
    press(&mut rt, "select");
    assert_eq!(attr(&rt, rows[0], "data-pick"), Some("out"));
    wait(&mut rt);
    assert_eq!(marks(&rt), 0);
}

#[test]
fn leaving_an_unchanged_home_page_moves_nothing() {
    let mut rt = styled("list", false);
    let page = only(&rt, "vault-idle");
    let cards = |rt: &TestRt| {
        let doc = &rt.view().doc;
        let slots = vault_nodes(rt, "home-slot");
        let cards = slots.into_iter().map(|slot| {
            let card = doc.element_children(slot).last().unwrap();
            (doc.handle(card), animations(rt, card))
        });
        cards.collect::<Vec<_>>()
    };
    let before = cards(&rt);
    assert!(before.iter().any(|(_, names)| !names.is_empty()));
    for _ in 0..2 {
        press(&mut rt, "edit-home");
        assert!(cards(&rt) == before);
        assert!(hopping(&rt).is_empty());
        wait(&mut rt);
    }
    assert!(!rt.program.home.editing);
    assert!(only(&rt, "vault-idle") == page);
}

#[test]
fn a_moved_section_hops_past_the_others_and_settles() {
    let mut rt = styled("list", false);
    press(&mut rt, "edit-home");
    wait(&mut rt);
    assert_eq!(sections(&rt)[..2], ["favourites", "health"]);
    press(&mut rt, "home-down-favourites");
    assert_eq!(sections(&rt)[..3], ["health", "recent", "favourites"]);
    let moved = hopping(&rt);
    assert!(moved.contains(&"favourites".to_owned()));
    assert!(moved.contains(&"health".to_owned()));
    let lead = slot(&rt, "favourites");
    assert!(attr(&rt, lead, "data-lead").is_some());
    assert!(style(&rt, lead).contains("translate(0px,-"));
    wait(&mut rt);
    assert!(hopping(&rt).is_empty());
    assert!(attr(&rt, lead, "data-lead").is_none());

    press(&mut rt, "home-show-favourites");
    assert!(!hopping(&rt).is_empty());
    wait(&mut rt);
    press(&mut rt, "home-reset");
    assert!(!hopping(&rt).is_empty());
    wait(&mut rt);
    for card in vault_nodes(&rt, "home-card") {
        assert!(!style(&rt, card).contains("/*hop*/"));
    }

    press(&mut rt, "home-down-favourites");
    wait(&mut rt);
    let still = |rt: &TestRt| {
        let mut cards = vault_nodes(rt, "home-card");
        cards.extend(vault_nodes(rt, "home-favourites"));
        cards
            .into_iter()
            .all(|card| animations(rt, card).is_empty())
    };
    assert!(still(&rt));
    press(&mut rt, "edit-home");
    assert!(!rt.program.home.editing);
    assert!(still(&rt));
    assert!(hopping(&rt).is_empty());
}

#[test]
fn a_held_section_follows_the_pointer_and_the_others_make_room() {
    let mut rt = styled("list", false);
    press(&mut rt, "edit-home");
    wait(&mut rt);
    let before = sections(&rt);
    let last = before.last().unwrap().clone();
    let from = middle(&rt, &last);
    point(&mut rt, from);
    button(&mut rt, true);
    let held = slot(&rt, &last);
    assert!(style(&rt, held).contains("translate(0px,0px)"));
    point(&mut rt, (from.0, from.1 - 9.));
    assert!(style(&rt, held).contains("translate(0px,-9px)"));
    assert_eq!(sections(&rt), before);

    let to = middle(&rt, "favourites");
    for step in 1..=20 {
        let part = step as f32 / 20.;
        point(
            &mut rt,
            (
                from.0 + (to.0 - from.0) * part,
                from.1 + (to.1 - from.1) * part,
            ),
        );
    }
    assert_eq!(sections(&rt)[0], last);
    assert!(hopping(&rt).contains(&"favourites".to_owned()));
    let after = sections(&rt);
    wait(&mut rt);
    assert_eq!(hopping(&rt), std::slice::from_ref(&last));

    button(&mut rt, false);
    assert!(style(&rt, slot(&rt, &last)).contains("animation:hop-"));
    wait(&mut rt);
    assert!(hopping(&rt).is_empty());
    assert_eq!(sections(&rt), after);
}

#[test]
fn the_dots_between_the_arrows_pick_the_section_up() {
    let mut rt = styled("list", false);
    press(&mut rt, "edit-home");
    wait(&mut rt);
    let dots = vault_nodes(&rt, "home-dots")
        .into_iter()
        .find(|&dots| {
            rt.view()
                .doc
                .ancestors(dots)
                .any(|up| up == slot(&rt, "recent"))
        })
        .unwrap();
    let area = rt
        .view()
        .frame()
        .unwrap()
        .layout
        .get(dots)
        .unwrap()
        .border_box;
    let at = (area.x + area.width / 2., area.y + area.height / 2.);
    let before = areas(&rt);
    point(&mut rt, at);
    button(&mut rt, true);
    point(&mut rt, (at.0, at.1 + 300.));
    assert!(style(&rt, slot(&rt, "recent")).contains("/*hop*/"));
    button(&mut rt, false);
    wait(&mut rt);
    assert_ne!(areas(&rt), before);
}

#[test]
fn moving_a_section_leaves_the_styles_inside_every_card_alone() {
    let mut rt = styled("list", false);
    press(&mut rt, "edit-home");
    wait(&mut rt);
    let inside = |rt: &TestRt| {
        let doc = &rt.view().doc;
        let styles = &rt.view().frame().unwrap().styles;
        let cards = vault_nodes(rt, "home-slot").into_iter();
        let parts = cards.flat_map(|slot| {
            let within = doc.descendants(slot).into_iter();
            within.filter(move |&node| doc.ancestors(node).take(2).all(|up| up != slot))
        });
        parts
            .filter(|&node| node_in(rt, node, "section"))
            .map(|node| (doc.handle(node), styles.styles[node].clone().unwrap()))
            .collect::<Vec<_>>()
    };
    let same = |rt: &TestRt, before: &[(Option<NodeRef>, Styled)]| {
        let now = inside(rt);
        before.iter().all(|(node, style)| {
            let (_, shown) = now.iter().find(|(known, _)| known == node).unwrap();
            style.custom == shown.custom
        })
    };
    let last = sections(&rt).last().unwrap().clone();
    let (from, to) = (middle(&rt, &last), middle(&rt, "favourites"));
    let before = inside(&rt);
    assert!(before.len() > 20);
    point(&mut rt, from);
    button(&mut rt, true);
    assert!(same(&rt, &before));
    point(&mut rt, to);
    assert!(!hopping(&rt).is_empty());
    assert!(same(&rt, &before));
    button(&mut rt, false);
    assert!(same(&rt, &before));
}

#[test]
fn reset_is_offered_only_while_something_differs() {
    let mut rt = styled("list", true);
    let offered = |rt: &TestRt| input::node(rt, "home-reset").is_some();
    press(&mut rt, "edit-home");
    let from = middle(&rt, "favourites");
    point(&mut rt, from);
    button(&mut rt, true);
    button(&mut rt, false);
    assert!(!offered(&rt));
    press(&mut rt, "home-down-favourites");
    assert!(offered(&rt));
    press(&mut rt, "home-up-favourites");
    assert!(!offered(&rt));
    press(&mut rt, "home-show-health");
    assert!(offered(&rt));
    press(&mut rt, "home-show-health");
    assert!(!offered(&rt));
    assert!(rt.program.home.layout.saved().is_empty());
}

fn areas(rt: &TestRt) -> Vec<String> {
    vault_nodes(rt, "home-slot")
        .into_iter()
        .filter_map(|node| {
            let section = attr(rt, node, "data-section")?;
            let area = attr(rt, node, "data-area")?;
            Some(format!("{section} {area}"))
        })
        .collect()
}

fn carried(rt: &mut TestRt, from: (f32, f32), to: (f32, f32), steps: u16) -> Vec<Vec<String>> {
    let mut seen = vec![areas(rt)];
    point(rt, from);
    button(rt, true);
    for step in 1..=steps {
        let part = f32::from(step) / f32::from(steps);
        let along = |from: f32, to: f32| from + (to - from) * part;
        point(rt, (along(from.0, to.0), along(from.1, to.1)));
        let now = areas(rt);
        if seen.last() != Some(&now) {
            seen.push(now);
        }
    }
    button(rt, false);
    wait(rt);
    seen
}

#[test]
fn a_section_lands_under_the_pointer_at_any_speed_and_never_flickers() {
    let mut landed = Vec::new();
    for steps in [4, 24, 90] {
        let mut rt = styled("list", false);
        press(&mut rt, "edit-home");
        wait(&mut rt);
        let (from, to) = (middle(&rt, "health"), middle(&rt, "recent"));
        let seen = carried(&mut rt, from, to, steps);
        for (at, areas) in seen.iter().enumerate() {
            assert!(!seen[..at].contains(areas), "in {steps}: {seen:?}");
        }
        assert_eq!(sections(&rt)[1..3], ["recent", "health"]);
        landed.push(areas(&rt));
    }
    assert!(landed.iter().all(|areas| *areas == landed[0]), "{landed:?}");
}

#[test]
fn a_dragged_corner_resizes_the_section_and_its_neighbour_gives_way() {
    let mut rt = styled("list", false);
    press(&mut rt, "edit-home");
    wait(&mut rt);
    let layout = &rt.view().frame().unwrap().layout;
    let handle = input::node(&rt, "home-size-health").unwrap();
    let area = layout.get(handle).unwrap().border_box;
    let health = layout.get(slot(&rt, "health")).unwrap().border_box;
    let recent = layout.get(slot(&rt, "recent")).unwrap().border_box;
    let from = (area.x + area.width / 2., area.y + area.height / 2.);
    let least = rt.program.sheet().least();
    let seen = carried(&mut rt, from, (from.0 + 700., from.1), 50);
    assert!(seen.len() > 1, "{seen:?}");
    let layout = &rt.view().frame().unwrap().layout;
    let now = |section: &str| layout.get(slot(&rt, section)).unwrap().border_box;
    assert!(now("health").width > health.width);
    let plan = rt.program.plan();
    let wide = |section: HomeSection| {
        let card = plan.cards.iter().find(|card| card.section == section);
        card.unwrap().wide
    };
    if now("recent").y == recent.y {
        assert!(now("recent").width < recent.width);
        assert!(wide(HomeSection::Recent) >= least);
    } else {
        assert!(now("recent").y > recent.y);
    }
    assert!(hopping(&rt).is_empty());
}

#[test]
fn a_section_carried_past_the_edge_stays_in_sight() {
    for (across, down) in [(-900., 0.), (900., 0.), (0., -900.), (0., 2_000.)] {
        let mut rt = styled("list", false);
        press(&mut rt, "edit-home");
        wait(&mut rt);
        let board = rt.program.hops.board().unwrap();
        let from = middle(&rt, "health");
        point(&mut rt, from);
        button(&mut rt, true);
        for step in 1..=20 {
            let part = step as f32 / 20.;
            point(&mut rt, (from.0 + across * part, from.1 + down * part));
        }
        let held = rt.program.home_drag.held().unwrap().clone();
        let slot = slot(&rt, "health");
        let at = crate::hop::on_page(rt.view(), slot, held.pointer).unwrap();
        let spot = held.spot(at);
        assert!(spot.x > board.x - 24.);
        assert!(spot.x + spot.width < board.x + board.width + 24.);
        assert!(spot.y > board.y - 24.);
        assert!(spot.y < board.y + board.height + 24.);
        button(&mut rt, false);
        wait(&mut rt);
        assert!(hopping(&rt).is_empty());
    }
}

#[test]
fn letting_go_of_a_resized_section_does_not_count_as_a_press() {
    let mut rt = styled("list", false);
    press(&mut rt, "edit-home");
    wait(&mut rt);
    let handle = input::node(&rt, "home-size-folders").unwrap();
    let area = rt.view().frame().unwrap().layout.get(handle).unwrap();
    let area = area.border_box;
    let from = (area.x + area.width / 2., area.y + area.height / 2.);
    carried(&mut rt, from, (from.0 - 24., from.1 + 160.), 12);
    let plan = rt.program.plan();
    let folders = plan
        .cards
        .iter()
        .find(|card| card.section == HomeSection::Folders)
        .unwrap();
    assert_eq!(folders.wide, 12);
    assert!(folders.chosen.is_some());
}

#[test]
fn a_drag_that_is_cut_off_puts_the_section_back_in_place() {
    for cut in [Event::Focus(false), Event::TouchCancel] {
        let mut rt = styled("list", false);
        press(&mut rt, "edit-home");
        wait(&mut rt);
        let before = sections(&rt);
        let from = middle(&rt, "favourites");
        point(&mut rt, from);
        button(&mut rt, true);
        point(&mut rt, (from.0 + 40., from.1 + 6.));
        assert_eq!(hopping(&rt), ["favourites"]);
        crate::dispatch(&mut rt, &cut);
        settle(&mut rt);
        wait(&mut rt);
        assert!(hopping(&rt).is_empty());
        assert_eq!(sections(&rt), before);
        point(&mut rt, (from.0 + 90., from.1 + 60.));
        assert!(hopping(&rt).is_empty());
    }
}

#[test]
fn less_motion_moves_sections_at_once_but_still_follows_the_pointer() {
    let mut rt = styled("list", true);
    press(&mut rt, "edit-home");
    press(&mut rt, "home-down-favourites");
    assert_eq!(sections(&rt)[..3], ["health", "recent", "favourites"]);
    assert!(hopping(&rt).is_empty());
    let from = middle(&rt, "favourites");
    point(&mut rt, from);
    button(&mut rt, true);
    point(&mut rt, (from.0, from.1 - 30.));
    assert!(style(&rt, slot(&rt, "favourites")).contains("translate(0px,-30px)"));
    button(&mut rt, false);
    assert!(hopping(&rt).is_empty());
}

#[test]
fn recent_activity_opens_to_its_full_height_and_closes_again() {
    for still in [false, true] {
        let mut rt = styled("settings-data", still);
        rt.program.workflows.data.diagnostics_count = 7;
        press(&mut rt, "settings-tab-general");
        press(&mut rt, "settings-tab-data");
        wait(&mut rt);
        let height = |rt: &TestRt| {
            let layout = &rt.view().frame().unwrap().layout;
            let body = rt.view().doc.resolve(only(rt, "reveal")).unwrap();
            layout.get(body).unwrap().border_box.height
        };
        assert_eq!(height(&rt), 0.);
        press(&mut rt, "recent-diagnostics");
        wait(&mut rt);
        assert!(height(&rt) > 60.);
        press(&mut rt, "recent-diagnostics");
        wait(&mut rt);
        assert_eq!(height(&rt), 0.);
    }
}

#[test]
fn exported_text_shows_under_its_row_and_copies_in_one_press() {
    let mut rt = styled("settings-data", false);
    press(&mut rt, "export-json");
    let shown = input::node(&rt, "data-export-output").unwrap();
    assert!(only_open(&rt, shown));
    let text = rt.program.workflows.data.last_export.clone().unwrap();
    assert!(text.lines().count() > 20);
    press(&mut rt, "copy-data-export-output");
    let requests = rt.clipboard();
    let [
        ClipboardRequest::Copy {
            text: copied,
            sensitive: true,
            clear_after: Some(_),
            ..
        },
    ] = requests.as_slice()
    else {
        panic!("{} clipboard requests", requests.len());
    };
    assert!(copied.expose() == text);

    press(&mut rt, "export-json");
    wait(&mut rt);
    let shown = input::node(&rt, "data-export-output").unwrap();
    assert!(!only_open(&rt, shown));
    assert_eq!(rt.view().focused(), input::node(&rt, "export-json"));

    press(&mut rt, "export-csv");
    let shown = input::node(&rt, "data-export-output").unwrap();
    assert!(only_open(&rt, shown));
    let csv = rt.program.workflows.data.last_export.clone().unwrap();
    assert!(csv.starts_with("name,website"));

    press(&mut rt, "nav-vault");
    assert!(rt.program.workflows.data.last_export.is_none());
    press(&mut rt, "nav-settings");
    press(&mut rt, "settings-tab-data");
    assert!(input::node(&rt, "data-export-output").is_none());
}

fn only_open(rt: &TestRt, inside: usize) -> bool {
    let doc = &rt.view().doc;
    doc.ancestors(inside)
        .filter_map(|up| doc.element(up))
        .any(|element| element.has_class("reveal") && element.has_class("open"))
}

fn redraw(rt: &mut TestRt) {
    let same = Msg::TitleBar(rt.program.title_bar);
    rt.sender().send(same).unwrap();
    rt.advance(Duration::ZERO);
    settle(rt);
}

#[test]
fn a_redraw_in_the_middle_of_a_motion_neither_stops_nor_restarts_it() {
    let height = |rt: &TestRt, node: usize| {
        let layout = &rt.view().frame().unwrap().layout;
        layout.get(node).unwrap().border_box.height
    };
    let mut rt = styled("list", false);
    press(&mut rt, "select");
    press(&mut rt, "check-0");
    wait(&mut rt);
    let list = vault_nodes(&rt, "chosen-list")[0];
    let short = height(&rt, list);
    press(&mut rt, "check-1");
    rt.advance(Duration::from_millis(60));
    settle(&mut rt);
    let growing = height(&rt, list);
    redraw(&mut rt);
    assert_eq!(height(&rt, list), growing);
    wait(&mut rt);
    let tall = height(&rt, list);
    assert!(short + 1. < growing && growing + 1. < tall);
    redraw(&mut rt);
    assert!(animations(&rt, list).is_empty());

    let mut rt = styled("list", false);
    press(&mut rt, "edit-home");
    wait(&mut rt);
    press(&mut rt, "home-down-favourites");
    let lead = slot(&rt, "favourites");
    let running = (style(&rt, lead).to_owned(), animations(&rt, lead));
    assert!(!running.1.is_empty());
    rt.advance(Duration::from_millis(60));
    redraw(&mut rt);
    assert_eq!(
        (style(&rt, lead).to_owned(), animations(&rt, lead)),
        running
    );
    wait(&mut rt);
    redraw(&mut rt);
    assert!(hopping(&rt).is_empty());
    let card = vault_nodes(&rt, "home-favourites")[0];
    assert!(animations(&rt, card).is_empty());
}

#[test]
fn a_scrolled_home_page_stays_put_while_a_section_is_held() {
    let mut rt = styled("list", false);
    press(&mut rt, "edit-home");
    press(&mut rt, "home-down-favourites");
    wait(&mut rt);
    let last = sections(&rt).last().unwrap().clone();
    let held = slot(&rt, &last);
    let scroller = {
        let view = rt.view();
        let mut ups = view.doc.ancestors(held);
        ups.find(|up| {
            view.scrollers()
                .iter()
                .any(|s| s.node == *up && s.max.1 > 30.)
        })
        .unwrap()
    };
    rt.view_mut().scroll_to(scroller, 0., 30.);
    settle(&mut rt);
    let at = middle(&rt, &last);
    point(&mut rt, (at.0, at.1 - 60.));
    button(&mut rt, true);
    assert_eq!(rt.view().scroll_offset(scroller).1, 30.);
    assert!(style(&rt, held).contains("translate(0px,0px)"));
    for step in 1..=30 {
        point(&mut rt, (at.0, at.1 - 60. - step as f32 * 10.));
        rt.advance(Duration::from_millis(20));
        settle(&mut rt);
        assert_eq!(rt.view().scroll_offset(scroller).1, 30., "step {step}");
    }
}

fn words(rt: &TestRt, inside: usize) -> String {
    let doc = &rt.view().doc;
    doc.descendants(inside)
        .into_iter()
        .filter_map(|node| doc.text(node))
        .collect::<Vec<_>>()
        .join("\n")
}

fn lock(rt: &mut TestRt) {
    rt.sender().send(Msg::Lock).unwrap();
    rt.advance(Duration::ZERO);
    settle(rt);
}

fn unlock(rt: &mut TestRt) {
    type_into(rt, crate::PASSWORD_ID, "fictional");
    press(rt, "unlock-vault");
}

#[test]
fn the_door_closes_over_empty_surfaces_when_the_vault_locks() {
    let mut rt = styled("list", false);
    let names: Vec<String> = rt
        .program
        .logins
        .iter()
        .map(|login| login.title.to_string())
        .collect();
    let root = rt.view().doc.root();
    assert!(names.iter().all(|name| words(&rt, root).contains(name)));

    lock(&mut rt);
    let shown = words(&rt, root);
    assert!(names.iter().all(|name| !shown.contains(name)), "{shown}");
    let room = vault_nodes(&rt, "closing-room")[0];
    assert_eq!(words(&rt, room), "");
    let motion = |class| animations(&rt, vault_nodes(&rt, class)[0]);
    assert_eq!(motion("closing-door"), ["door-close"]);
    assert!(motion("door-key").is_empty());
    assert_eq!(rt.view().focused(), input::node(&rt, crate::PASSWORD_ID));
}

#[test]
fn the_door_closes_once_for_each_lock() {
    let mut rt = styled("locked", false);
    assert!(vault_nodes(&rt, "closing-door").is_empty());
    unlock(&mut rt);
    assert!(rt.program.page().is_some());

    lock(&mut rt);
    let door = vault_nodes(&rt, "closing-door");
    assert_eq!(door.len(), 1);
    lock(&mut rt);
    press(&mut rt, "unlock-vault");
    assert!(rt.program.unlock.error.is_some());
    assert_eq!(vault_nodes(&rt, "closing-door"), door);

    unlock(&mut rt);
    assert!(rt.program.page().is_some());
    assert!(vault_nodes(&rt, "closing-door").is_empty());
}

#[test]
fn a_wrong_password_leaves_the_closed_door_alone() {
    let (vault, _, _) = CapableVault::new();
    let (mut rt, _host) = make_monitored_runtime(Desktop::locked_records(false, vault));
    let attempt = |rt: &mut TestRt, password: &str| {
        type_into(rt, crate::PASSWORD_ID, password);
        click(rt, "unlock-vault");
        assert!(input::node(rt, "cancel-unlock").is_some());
    };
    attempt(&mut rt, "correct-horse-master-pass");
    pump_worker(&mut rt);
    assert!(rt.program.page().is_some());
    lock(&mut rt);
    let door = vault_nodes(&rt, "closing-door");
    assert_eq!(door.len(), 1);
    attempt(&mut rt, "not the password");
    assert_eq!(vault_nodes(&rt, "closing-door"), door);
    pump_worker(&mut rt);
    assert!(input::node(&rt, "unlock-error").is_some());
    assert_eq!(vault_nodes(&rt, "closing-door"), door);
}
