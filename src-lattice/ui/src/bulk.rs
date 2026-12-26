use super::*;
use crate::toasts::Said;
use latticeui::ui::{Selection, SelectionChange};

#[derive(Default)]
pub(super) struct Bulk {
    pub selection: Selection,
    pub editor: Editor,
}

#[derive(Default)]
pub(super) enum Editor {
    #[default]
    Actions,
    Move {
        folder: Option<Destination>,
        picker: Picker<Option<Destination>>,
    },
    Tag(String),
    Delete(Selection),
}

#[derive(Clone, Debug)]
pub enum Action {
    Mode,
    Toggle(usize),
    Extend(usize, Key),
    All,
    Favourite,
    Move,
    Destination(PickerEvent),
    Tag,
    Input(String),
    Delete,
    Submit,
    Back,
}

impl Editor {
    fn trigger(&self) -> &'static str {
        match self {
            Self::Actions => "select",
            Self::Move { .. } => "move",
            Self::Tag(_) => "tag",
            Self::Delete(_) => "delete",
        }
    }
}

fn button(id: &str, label: &str, action: Action) -> El<Msg> {
    el("button")
        .key(id)
        .id(id)
        .attr("aria-label", label)
        .attr("title", label)
        .on_click(Msg::Bulk(action))
}

impl Desktop {
    fn all_favourite(&self, selection: &Selection) -> bool {
        !selection.keys().is_empty()
            && selection
                .keys()
                .iter()
                .all(|&key| self.logins[key].favourite)
    }

    pub(super) fn bulk_all(&self, bulk: &Bulk) -> El<Msg> {
        let selection = &bulk.selection;
        let count = selection.keys().len();
        let matched = selection.matching(&self.list.order);
        let full = matched > 0 && matched == self.shown_count();
        let counted = count > 0 && !self.wide;
        el("label")
            .class("bulk-select-all")
            .on_click(Msg::Bulk(Action::All))
            .child(
                el("input")
                    .id("select-all")
                    .checkbox(full, matched > 0 && !full)
                    .attr("aria-label", "Select all matching items")
                    .attr_if("disabled", "", self.shown_count() == 0)
                    .on_click(Msg::Bulk(Action::All)),
            )
            .child(
                el("span")
                    .attr("role", "status")
                    .attr("aria-label", &format!("{count} selected"))
                    .text(if counted {
                        count.to_string()
                    } else {
                        "Select all".into()
                    })
                    .children(
                        counted.then(|| el("span").class("bulk-count-suffix").text(" selected")),
                    ),
            )
    }

    pub(super) fn bulk_bar(&self, bulk: &Bulk) -> El<Msg> {
        let selection = &bulk.selection;
        let count = selection.keys().len();
        let bar = el("div")
            .key("bulk")
            .class(if self.wide {
                "bulk-panel"
            } else {
                "bulk-toolbar"
            })
            .attr("role", "region")
            .attr("aria-label", "Bulk item actions");
        let editor = &bulk.editor;
        if matches!(editor, Editor::Actions) {
            let favourite = self.all_favourite(selection);
            let has_notes = !self.store.allows_login_options()
                && selection
                    .keys()
                    .iter()
                    .any(|&i| self.logins[i].kind != backend::RecordKind::Login);
            let actions = [
                ("move", "Move", "folder", Action::Move),
                ("tag", "Tag", "tag", Action::Tag),
                (
                    "favourite",
                    if favourite {
                        "Unfavourite"
                    } else {
                        "Favourite"
                    },
                    if favourite { "star-filled" } else { "star" },
                    Action::Favourite,
                ),
                ("delete", "Delete", "trash", Action::Delete),
            ];
            return bar
                .children((!self.wide).then(|| self.bulk_all(bulk)))
                .child(
                    el("div")
                        .class("bulk-toolbar-actions")
                        .children(actions.into_iter().map(|(id, label, glyph, action)| {
                            button(id, label, action)
                                .class("bulk-action")
                                .class_if("danger", id == "delete")
                                .attr_if(
                                    "disabled",
                                    "",
                                    count == 0 || (has_notes && id == "delete"),
                                )
                                .child(icon(glyph, 16, 1.8))
                                .child(el("span").text(label))
                        })),
                );
        }
        let bar = bar.child(
            button("bulk-back", "Back to selection", Action::Back)
                .class("bulk-back")
                .child(icon("chevron-left", 16, 1.8)),
        );
        let submit = |label: &str| button("submit", label, Action::Submit).class("bulk-submit");
        if let Editor::Delete(_) = editor {
            return bar
                .child(
                    el("span")
                        .attr("role", "status")
                        .class("bulk-question")
                        .text(format!(
                            "Move {count} {} to Trash?",
                            if count == 1 { "item" } else { "items" }
                        )),
                )
                .child(submit("Confirm deletion").text("Move to Trash"));
        }
        let bar = bar.children((!self.wide).then(|| {
            el("span")
                .class("bulk-edit-count")
                .text(format!("{count} selected"))
        }));
        match editor {
            Editor::Move { folder, picker } => bar
                .child(self.bulk_destination(folder, picker))
                .child(submit("Confirm move").text("Move")),
            Editor::Tag(value) => bar.child(
                el("form")
                    .class("bulk-tag-form")
                    .child(
                        el("input")
                            .id("tag-name")
                            .class("bulk-tag-input")
                            .attr("type", "text")
                            .attr("value", value)
                            .attr("maxlength", "50")
                            .attr("placeholder", "Tag name")
                            .attr("aria-label", "Tag name")
                            .on_key(|e| {
                                (plain(e) && !e.repeat && e.key == Key::Enter)
                                    .then_some(Msg::Bulk(Action::Submit))
                            })
                            .on_input(|s| Msg::Bulk(Action::Input(s))),
                    )
                    .child(
                        submit("Add tag")
                            .attr_if(
                                "disabled",
                                "",
                                value.trim().is_empty() || value.chars().count() > 50,
                            )
                            .text("Add tag"),
                    ),
            ),
            _ => unreachable!(),
        }
    }

    fn bulk_destination(
        &self,
        folder: &Option<Destination>,
        picker: &Picker<Option<Destination>>,
    ) -> El<Msg> {
        let destination = picker.view_with(
            Some(folder),
            |event| Msg::Bulk(Action::Destination(event)),
            |option, _| option.child(el("span").class("menu-check").child(icon("check", 16, 1.8))),
        );
        el("div")
            .key("destination")
            .class("sort-control")
            .child(
                destination
                    .trigger
                    .class("sort-select-trigger")
                    .attr("title", "Destination collection")
                    .child(chevron_down()),
            )
            .children(destination.popup.map(|p| {
                p.class("choice-menu select-menu")
                    .class_if("opens-up", !self.wide)
            }))
    }

    pub(super) fn bulk_action(&mut self, action: Action, cx: &mut Context<Msg>) {
        use Action::*;
        use SelectionChange as Change;
        if !self.shows_results() || !cx.from_input() {
            return;
        }
        if matches!(action, Mode) {
            if self.bulk.take().is_none() {
                self.list.detail = false;
                self.list.selected = None;
                cx.forget_item();
                self.bulk = Some(Bulk::default());
                cx.focus("select-all");
            } else {
                cx.focus("select");
            }
            return;
        }
        let Some(mut bulk) = self.bulk.take() else {
            return;
        };
        let selection = &mut bulk.selection;
        let editor = &mut bulk.editor;
        let order = &self.list.order;
        let rev = order.revision();
        let submitting = matches!(action, Submit | Favourite);
        let mut finish = false;
        match action {
            Back => {
                if let Editor::Move { picker, .. } = editor
                    && picker.is_open()
                {
                    picker.dismiss();
                    cx.focus("destination");
                } else {
                    cx.focus(editor.trigger());
                    finish = matches!(editor, Editor::Actions);
                    *editor = Editor::Actions;
                }
            }
            Toggle(_) | Extend(..) | All if matches!(editor, Editor::Delete(_)) => {
                *editor = Editor::Actions;
                cx.focus("delete");
            }
            Toggle(i) => {
                let change = if self.pointer_action && self.shift_click {
                    Change::Extend(i)
                } else {
                    Change::Toggle(i)
                };
                if selection.apply(order, rev, change) {
                    focus_account(cx, i);
                }
            }
            Extend(i, key) => {
                if let Some(target) = order.navigate(i, 1, &key) {
                    if selection.anchor().is_none() {
                        selection.apply(order, rev, Change::Focus(i));
                    }
                    selection.apply(order, rev, Change::Extend(target));
                    focus_account(cx, target);
                }
            }
            All if self.shown_count() > 0 => {
                let full = selection.matching(order) == self.shown_count();
                selection.apply(order, rev, if full { Change::Clear } else { Change::All });
            }
            _ if selection.keys().is_empty() => {}
            Move if matches!(editor, Editor::Actions) => {
                *editor = Editor::Move {
                    folder: None,
                    picker: self.destination_picker(
                        "destination",
                        "Destination collection",
                        "Unfiled",
                    ),
                };
                cx.focus("destination");
            }
            Tag if matches!(editor, Editor::Actions) => {
                *editor = Editor::Tag(String::new());
                cx.focus("tag-name");
            }
            Delete if matches!(editor, Editor::Actions) => {
                *editor = Editor::Delete(selection.clone());
                cx.focus("bulk-back");
            }
            Destination(event) => {
                if let Editor::Move { folder, picker } = editor
                    && let Some(next) = picker.update(event, cx)
                    && next
                        .as_ref()
                        .is_none_or(|dest| self.editor_destinations().contains(dest))
                {
                    *folder = next;
                }
            }
            Input(text) if matches!(editor, Editor::Tag(_)) => *editor = Editor::Tag(text),
            Favourite if matches!(editor, Editor::Actions) => {
                finish = self.dispatch_bulk(selection, editor, cx)
            }
            Submit if !matches!(editor, Editor::Actions) => {
                finish = self.dispatch_bulk(selection, editor, cx)
            }
            _ => {}
        }
        if finish {
            if submitting {
                self.refresh_shown();
                if let Some(i) = selection
                    .focused()
                    .filter(|&i| self.result_position(i).is_some())
                {
                    focus_account(cx, i);
                } else {
                    cx.focus(SEARCH_ID);
                }
            }
        } else {
            if selection.keys().is_empty() {
                bulk.editor = Editor::Actions;
            }
            self.bulk = Some(bulk);
        }
    }

    pub(super) fn delete_from_editor(&mut self, key: usize, cx: &mut Context<Msg>) -> bool {
        if self.store.mutation_blocked() || !self.store.allows_bulk_and_favourite() {
            return false;
        }
        let Some(order) = latticeui::ui::CollectionOrder::new(self.list.revision, vec![key]) else {
            return false;
        };
        let mut selection = Selection::default();
        selection.apply(&order, self.list.revision, SelectionChange::Replace(key));
        if !selection.keys().contains(&key)
            || !self.dispatch_bulk(&selection, &Editor::Delete(selection.clone()), cx)
        {
            return false;
        }
        self.list.detail = false;
        self.refresh_shown();
        true
    }

    fn dispatch_bulk(
        &mut self,
        selection: &Selection,
        editor: &Editor,
        cx: &mut Context<Msg>,
    ) -> bool {
        let keys = selection.keys();
        let said = self.bulk_said(selection, editor);
        if !self.store.backed_by_vault() {
            let done = self.commit_bulk(selection, editor);
            if let Some(said) = said.filter(|_| done) {
                self.toasts.tell(said);
            }
            if done && matches!(editor, Editor::Delete(_)) {
                self.items
                    .offer_undo(keys.iter().map(usize::to_string).collect(), cx);
            }
            return done;
        }
        if keys.is_empty()
            || keys
                .iter()
                .any(|&i| self.logins.get(i).is_none_or(|l| l.deleted))
        {
            return false;
        }
        let key_list: Vec<usize> = keys.iter().copied().collect();
        let req = match editor {
            Editor::Actions => backend::BulkRequest::SetFavourite {
                keys: key_list,
                favourite: !self.all_favourite(selection),
            },
            Editor::Move { folder, picker } => {
                if picker.is_open()
                    || folder
                        .as_ref()
                        .is_some_and(|dest| !self.editor_destinations().contains(dest))
                {
                    return false;
                }
                backend::BulkRequest::MoveFolder {
                    keys: key_list,
                    folder: folder.clone(),
                }
            }
            Editor::Tag(t) => {
                let tag = t.trim();
                if tag.is_empty() || t.chars().count() > 50 {
                    return false;
                }
                backend::BulkRequest::AddTag {
                    keys: key_list,
                    tag: tag.to_owned(),
                }
            }
            Editor::Delete(snapshot) => {
                if snapshot.keys() != keys {
                    return false;
                }
                backend::BulkRequest::Delete { keys: key_list }
            }
        };
        if matches!(req, backend::BulkRequest::Delete { .. }) {
            self.trash_items(&keys.iter().copied().collect::<Vec<_>>());
        }
        let sent = self.store.submit_bulk(req, cx).is_ok();
        if let Some(said) = said.filter(|_| sent) {
            self.toasts.promise(said);
        }
        sent
    }

    fn bulk_said(&self, selection: &Selection, editor: &Editor) -> Option<Said> {
        let keys: Vec<usize> = selection.keys().iter().copied().collect();
        let what = |words: &str| self.items_said(&keys, words);
        match editor {
            Editor::Actions if self.all_favourite(selection) => {
                Some(what("removed from Favourites"))
            }
            Editor::Actions => Some(what("added to Favourites")),
            Editor::Move { folder, .. } => Some(self.moved_said(&keys, folder.as_ref())),
            Editor::Tag(tag) => Some(what(&format!("tagged {}", vault_text(tag.trim())))),
            Editor::Delete(_) => None,
        }
    }

    pub(super) fn moved_said(&self, keys: &[usize], folder: Option<&Destination>) -> Said {
        let place = folder.map_or("Unfiled".to_owned(), |folder| vault_text(folder.label()));
        self.items_said(keys, &format!("moved to {place}"))
    }

    fn items_said(&self, keys: &[usize], words: &str) -> Said {
        match keys {
            [one] => {
                let title = self.logins.get(*one).map_or("", |login| &login.title);
                Said::about(&vault_text(title), words)
            }
            many => Said::new(format!("{} items {words}", many.len())),
        }
    }

    fn commit_bulk(&mut self, selection: &Selection, editor: &Editor) -> bool {
        let keys = selection.keys();
        if keys.is_empty()
            || keys
                .iter()
                .any(|&i| self.logins.get(i).is_none_or(|l| l.deleted))
        {
            return false;
        }
        match editor {
            Editor::Delete(snapshot) if snapshot.keys() != keys => return false,
            Editor::Tag(t) if t.trim().is_empty() || t.chars().count() > 50 => return false,
            Editor::Move { folder, picker }
                if picker.is_open()
                    || folder
                        .as_ref()
                        .is_some_and(|f| !self.editor_destinations().contains(f)) =>
            {
                return false;
            }
            _ => {}
        }
        let favourite = !self.all_favourite(selection);
        let logins = Rc::make_mut(&mut self.logins);
        for &i in keys {
            let login = Rc::make_mut(&mut logins[i]);
            match editor {
                Editor::Actions => login.favourite = favourite,
                Editor::Move { folder, .. } => login.folder = folder.clone(),
                Editor::Tag(t) => {
                    let tag = t.trim();
                    if login.tags.iter().any(|s| s == tag) {
                        continue;
                    }
                    login.tags.push(tag.to_owned());
                }
                Editor::Delete(_) => {
                    login.deleted = true;
                    self.findings_count = self
                        .findings_count
                        .saturating_sub(usize::from(login.needs_work));
                }
            }
            login.rev += 1;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_folder_and_changed_snapshot_cannot_mutate_the_batch() {
        let mut p = Desktop::overview(false, true, 100);
        let mut selection = Selection::default();
        let k = p.shown_indices()[1];
        selection.apply(&p.list.order, p.list.revision, SelectionChange::Replace(k));
        let snapshot = Editor::Delete(selection.clone());
        let stale = Editor::Move {
            folder: Some(Destination::Named("Closed")),
            picker: p.destination_picker("destination", "Destination collection", "Unfiled"),
        };
        assert!(!p.commit_bulk(&selection, &stale));
        selection.apply(&p.list.order, p.list.revision, SelectionChange::All);
        assert!(!p.commit_bulk(&selection, &snapshot));
        assert_eq!(p.entry_count(), 100);
        assert!(p.logins.iter().all(|l| l.rev == 0));
    }

    #[test]
    fn repeated_tag_does_not_duplicate_or_edit_another_key() {
        let mut p = Desktop::overview(false, true, 100);
        let mut selection = Selection::default();
        let k = p.shown_indices()[1];
        selection.apply(&p.list.order, p.list.revision, SelectionChange::Replace(k));
        for text in [" ".to_string(), "x".repeat(51)] {
            assert!(!p.commit_bulk(&selection, &Editor::Tag(text)));
        }
        let tag = format!("{} שלום", "A".repeat(42));
        for _ in 0..2 {
            assert!(p.commit_bulk(&selection, &Editor::Tag(tag.clone())));
        }
        assert_eq!(p.logins[k].tags, [tag]);
        assert_eq!(p.logins[k].rev, 1);
        assert!(
            p.logins
                .iter()
                .enumerate()
                .all(|(i, l)| i == k || l.tags.is_empty())
        );
    }

    #[test]
    fn worker_messages_cannot_submit_after_relocking() {
        let mut p = Desktop::overview(false, true, 100);
        let mut cx = Context::default();
        p.update(Msg::Lock, &mut cx);
        p.update(Msg::Password("fictional".into()), &mut cx);
        p.update(Msg::Unlock, &mut cx);
        let mut b = Bulk::default();
        b.selection
            .apply(&p.list.order, p.list.revision, SelectionChange::All);
        b.editor = Editor::Delete(b.selection.clone());
        p.bulk = Some(b);
        p.update(Msg::Bulk(Action::Submit), &mut cx);
        assert_eq!(p.entry_count(), 100);
        assert!(p.bulk.is_some());
    }

    #[test]
    fn bulk_delete_never_underflows_findings_count() {
        let mut p = Desktop::overview(false, true, 100);
        let k = p
            .shown_indices()
            .iter()
            .copied()
            .find(|&i| p.logins[i].needs_work)
            .unwrap_or_else(|| {
                let first = p.shown_indices()[0];
                Rc::make_mut(&mut Rc::make_mut(&mut p.logins)[first]).needs_work = true;
                first
            });
        p.findings_count = 0;
        let mut selection = Selection::default();
        selection.apply(&p.list.order, p.list.revision, SelectionChange::Replace(k));
        let snapshot = Editor::Delete(selection.clone());
        assert!(p.commit_bulk(&selection, &snapshot));
        assert!(p.logins[k].deleted);
        assert_eq!(p.findings_count, 0);
    }
}
