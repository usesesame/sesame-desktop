use super::*;
use latticeui::platform::AccessAction;

pub(super) fn node<M: TextMeasure>(rt: &Runtime<Desktop, M>, id: &str) -> Option<usize> {
    let doc = &rt.view().doc;
    doc.descendants(doc.root()).into_iter().find(|&n| {
        doc.element(n)
            .is_some_and(|el| el.id.as_deref() == Some(id))
    })
}

pub(super) fn vault_shortcut(key: &KeyEvent, page: Option<Page>) -> Option<Msg> {
    if !key.pressed || key.repeat || key.modifiers.alt {
        return None;
    }
    let chord = key.modifiers.ctrl || key.modifiers.logo;
    match key.key {
        Key::Char('n' | 'N') if chord && !key.modifiers.shift && page.is_some() => {
            Some(Msg::NewLogin)
        }
        Key::Char('k' | 'K') if chord => Some(Msg::ShellQuickAccess),
        Key::Char('/') if !chord => Some(Msg::ShellQuickAccess),
        Key::Char('f' | 'F') if chord && page == Some(Page::Vault) => Some(Msg::FocusSearch),
        Key::Char(letter) if chord && page == Some(Page::Vault) => {
            let shift = key.modifiers.shift;
            let shortcut = match letter.to_ascii_lowercase() {
                'c' if shift => Shortcut::CopyUsername,
                'c' => Shortcut::CopySecret,
                't' if !shift => Shortcut::CopyCode,
                'o' if !shift => Shortcut::OpenSite,
                'e' if !shift => Shortcut::Edit,
                _ => return None,
            };
            Some(Msg::Item(ItemMsg::Press(shortcut)))
        }
        _ => None,
    }
}

fn text_selected<M: TextMeasure>(rt: &Runtime<Desktop, M>) -> bool {
    let field = rt.view().focused().and_then(|node| rt.view().field(node));
    field.is_some_and(|text| {
        let (from, to) = text.selection();
        from != to
    })
}

pub fn dispatch<M: TextMeasure>(rt: &mut Runtime<Desktop, M>, event: &Event) -> Reply {
    match event {
        Event::Modifiers(m) => rt.program.shift_click = m.shift,
        Event::Focus(_) => rt.program.shift_click = false,
        _ => {}
    }
    let focused = rt
        .view()
        .focused()
        .and_then(|n| rt.view().doc.element(n))
        .and_then(|el| el.id.as_deref());
    let editing = rt.program.editing() || matches!(focused, Some(SEARCH_ID | "tag-name"));
    if !editing
        && rt.program.bulk.is_some()
        && rt.program.list.menu.is_none()
        && matches!(event,Event::Key(e) if e.pressed && !e.repeat && (e.modifiers.ctrl || e.modifiers.logo) && !e.modifiers.alt && matches!(e.key,Key::Char('a'|'A')))
        && let Some(n) = node(rt, "select-all")
    {
        return rt.apply(vec![latticeui::view::Action::Click(n)]);
    }
    if let Event::Key(key) = event
        && rt.program.can_focus_search()
    {
        let typing = rt
            .view()
            .focused()
            .and_then(|n| rt.view().doc.element(n))
            .is_some_and(latticeui::field::is_text_field);
        let from_search = focused == Some(SEARCH_ID) && (key.modifiers.ctrl || key.modifiers.logo);
        let shown = rt
            .program
            .previewed()
            .filter(|_| from_search && !text_selected(rt));
        let row = focused.and_then(|id| {
            id.strip_prefix("account-")
                .or_else(|| id.strip_prefix("check-"))?
                .parse()
                .ok()
        });
        if let Some(action) = vault_shortcut(key, rt.program.page)
            && (!typing || from_search && (shown.is_some() || !matches!(action, Msg::Item(_))))
            && let Some(target) = node(rt, "nav-vault")
        {
            rt.program.items.row = row.or(shown);
            return rt.apply(vec![latticeui::view::Action::Key {
                target: Some(target),
                event: key.clone(),
            }]);
        }
    }
    if let Event::Key(key) = event
        && matches!(key.key, Key::Char('c' | 'C'))
        && crate::copies(key)
        && focused == Some("quick-search")
        && let Some(field) = rt.view().focused()
        && !text_selected(rt)
    {
        return rt.apply(vec![latticeui::view::Action::Key {
            target: Some(field),
            event: key.clone(),
        }]);
    }
    let resize_focus = if matches!(event, Event::Resized { .. }) {
        focused.and_then(|id| {
            id.strip_prefix("account-")
                .or_else(|| id.strip_prefix("check-"))?
                .parse::<usize>()
                .ok()
        })
    } else {
        None
    };
    let pointer = matches!(
        event,
        Event::PointerButton {
            button: latticeui::platform::Button::Left,
            pressed: false
        } | Event::TouchUp { .. }
    );
    let visible = !pointer
        && (resize_focus.is_none()
            || rt.view().focused().is_some_and(|n| {
                rt.view()
                    .doc
                    .state(n)
                    .contains(latticeui::dom::State::FOCUS_VISIBLE)
            }));
    let sliding = match event {
        Event::PointerMoved { .. } | Event::TouchMoved { .. } | Event::Modifiers(_) => true,
        Event::Key(key) => focused == Some("tools-range") && key.key != Key::Tab,
        Event::Access(request) => matches!(
            request.action,
            AccessAction::Increment | AccessAction::Decrement
        ),
        _ => false,
    };
    let grabbing = matches!(
        event,
        Event::PointerButton { pressed: true, .. } | Event::TouchDown { .. }
    );
    let dark = rt.program.dark;
    rt.program.pointer_action = pointer;
    rt.program.workflows.tools.sizing &= sliding;
    if notices::deliberate(event) {
        rt.program.idle.active(std::time::Instant::now());
    }
    let mut reply = rt.dispatch(event);
    if let Some(moved) = list_drag::follow(rt, event) {
        reply.redraw |= moved.redraw;
        reply.session_reset |= moved.session_reset;
        reply.close |= moved.close;
    }
    if rt.program.list_drag.active() {
        reply.cursor = Some(latticeui::platform::Cursor::ColResize);
    }
    if let Some(moved) = home_drag::follow(rt, event) {
        reply.redraw |= moved.redraw;
        reply.session_reset |= moved.session_reset;
        reply.close |= moved.close;
    }
    rt.program.pointer_action = false;
    rt.program.workflows.tools.sizing &= sliding || grabbing;
    if let Some((wait, message)) = rt.program.plan_idle_warning(std::time::Instant::now()) {
        let _ = rt.context().after(wait, message);
    }
    if dark != rt.program.dark {
        apply_theme(rt);
    }

    if rt.program.page != Some(Page::Vault) {
        return reply;
    }
    let Some(i) = resize_focus else {
        return reply;
    };
    rt.focus_item("results", i, &format!("account-{i}"), SEARCH_ID, visible);
    reply.redraw = true;
    reply
}

pub fn start<M: TextMeasure>(runtime: &mut Runtime<Desktop, M>) {
    apply_theme(runtime);
    if runtime.program.page == Some(Page::Authenticator)
        && !runtime.program.store.backed_by_vault()
        && runtime.program.workflows.auth.totp_timer.is_none()
    {
        let next = runtime.program.workflows.auth.now_secs.saturating_add(1);
        runtime.program.workflows.auth.totp_timer = workflows::totp_tick(runtime.context(), next);
    }
    if runtime.program.page.is_none()
        && let Some(input) = node(
            runtime,
            if runtime.program.workflows.setup.stage == workflows::SetupStage::Welcome {
                "setup-start"
            } else if runtime.program.is_setup_active() {
                "setup-password"
            } else {
                runtime.program.unlock_target()
            },
        )
    {
        runtime.view_mut().focus(Some(input), false);
    }
}

pub fn apply_theme<M: TextMeasure>(runtime: &mut Runtime<Desktop, M>) {
    runtime.program.markers_dirty = true;
    let dark = runtime.program.dark;
    let view = runtime.view_mut();
    view.stylist.env.dark = dark;
    let root = view.doc.root();
    view.doc.set_attr(
        root,
        "data-theme",
        Some(if dark { "dark" } else { "light" }),
    );
}
