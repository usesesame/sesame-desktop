use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VaultMenu {
    Add,
    Filter,
    Sort,
}

impl VaultMenu {
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Add => "add-item",
            Self::Filter => "filter",
            Self::Sort => "sort",
        }
    }

    pub(crate) fn initial(self, sort: usize) -> String {
        match self {
            Self::Add => "add-login".into(),
            Self::Filter => "filter-0".into(),
            Self::Sort => format!("sort-{sort}"),
        }
    }
}

struct Choice {
    id: String,
    label: String,
    action: Msg,
    checked: Option<bool>,
    glyph: Option<&'static str>,
}

impl Desktop {
    fn sort_label(&self, index: usize) -> &'static str {
        if index == 0 && self.store.matches.is_some() {
            "Relevance"
        } else {
            SORT_MODES[index]
        }
    }

    fn held_kinds(&self) -> Vec<RecordKind> {
        RecordKind::ALL
            .into_iter()
            .filter(|kind| {
                self.list.kind_filter == Some(*kind)
                    || self
                        .logins
                        .iter()
                        .any(|item| !item.deleted && item.kind == *kind)
            })
            .collect()
    }

    fn shown_title(&self) -> &str {
        match self.list.kind_filter {
            _ if self.list.flagged => "Needs a look",
            Some(kind) if self.list.collection == Collection::All => kind.label(),
            _ => self.list.collection.label(),
        }
    }

    pub(super) fn choices(&self, menu: VaultMenu) -> El<Msg> {
        let id = menu.id();
        let open = self.list.menu == Some(menu);
        let role = if menu == VaultMenu::Sort {
            "listbox"
        } else {
            "menu"
        };
        let (wrapper, label) = match menu {
            VaultMenu::Add => ("add-item-menu", "Add item"),
            VaultMenu::Filter => ("filter-menu", "Filter items"),
            VaultMenu::Sort => ("sort-control", "Sort items"),
        };
        let mut root = el("div").key(id).class(wrapper);
        let mut trigger = el("button").attr("aria-label", label);
        if menu == VaultMenu::Add {
            trigger = trigger
                .class("add-login-button")
                .attr_if("disabled", "", self.bulk.is_some())
                .child(icon("plus", 18, 2.2))
                .children(self.empty_vault().then(|| el("span").text("Add item")));
            if self.store.login_only() {
                return root.child(
                    trigger
                        .id("add-login")
                        .attr("aria-label", "Add login")
                        .on_click(Msg::BeginEdit(None)),
                );
            }
        } else {
            if menu == VaultMenu::Filter {
                let active =
                    usize::from(self.list.collection != Collection::All || self.list.flagged)
                        + usize::from(self.list.kind_filter.is_some());
                trigger = trigger
                    .class("sort-select-trigger filter-trigger")
                    .class_if("filtered", active > 0)
                    .attr("aria-label", &format!("Filter items, {active} active"))
                    .child(el("span").child(el("bdi").text(self.shown_title())))
                    .child(chevron_down());
            } else {
                trigger = trigger
                    .class("round-trigger")
                    .attr("title", "Sort")
                    .attr("aria-describedby", "sort-value")
                    .child(icon("sort", 18, 1.7))
                    .child(
                        el("span")
                            .id("sort-value")
                            .class("sr-only")
                            .child(el("bdi").text(self.sort_label(self.list.sort))),
                    );
            }
        }
        let trigger = trigger
            .id(id)
            .attr("aria-haspopup", role)
            .attr("data-overlay-group", "vault-tools")
            .attr("aria-expanded", &open.to_string())
            .attr_if("aria-controls", &format!("{id}-options"), open)
            .on_click(Msg::ToggleMenu(menu))
            .on_key(move |e| matches!(e.key, Key::Down | Key::Up).then_some(Msg::ToggleMenu(menu)));
        root = root.child(trigger);
        if open {
            let popup = self
                .popup(menu)
                .id(&format!("{id}-options"))
                .attr("role", role)
                .attr("aria-label", label)
                .overlay(Anchor::Element(id.into()), Msg::Dismiss);
            root = root.child(popup);
        }
        root
    }

    fn popup(&self, menu: VaultMenu) -> El<Msg> {
        let mut choices = Vec::new();
        let mut collections = 0;
        let mut kinds = 0;
        let popup = el("div").class("choice-menu");
        let popup =
            match menu {
                VaultMenu::Add => {
                    choices.extend(
                        RecordKind::ALL
                            .into_iter()
                            .filter(|kind| self.store.can_create(*kind))
                            .map(|kind| Choice {
                                id: format!("add-{}", kind.id()),
                                label: kind.label().into(),
                                action: if kind == RecordKind::Login {
                                    Msg::BeginEdit(None)
                                } else {
                                    Msg::Workflow(WorkflowMsg::OpenTypedCreate(kind))
                                },
                                checked: None,
                                glyph: Some(kind.icon()),
                            }),
                    );
                    popup.class("add-item-options")
                }
                VaultMenu::Sort => {
                    choices.extend((0..SORT_MODES.len()).map(|i| Choice {
                        id: format!("sort-{i}"),
                        label: self.sort_label(i).into(),
                        action: Msg::Sort(i),
                        checked: Some(i == self.list.sort),
                        glyph: None,
                    }));
                    popup.class("sort-menu")
                }
                VaultMenu::Filter => {
                    choices.extend(self.collections().into_iter().enumerate().map(|(i, c)| {
                        Choice {
                            id: format!("filter-{i}"),
                            label: c.label().into(),
                            checked: Some(c == self.list.collection && !self.list.flagged),
                            glyph: Some(match c {
                                Collection::All => "vault",
                                Collection::Favourites => "star",
                                Collection::Recent => "history",
                                Collection::Tag(_) => "tag",
                                Collection::Folder(_) | Collection::Stored(_) => "folder",
                            }),
                            action: Msg::Collection(c),
                        }
                    }));
                    if self.list.flagged || self.findings() > 0 {
                        choices.push(Choice {
                            id: "filter-flagged".into(),
                            label: "Needs a look".into(),
                            checked: Some(self.list.flagged),
                            action: Msg::ShowFlagged,
                            glyph: Some("alert"),
                        });
                    }
                    collections = choices.len();
                    let held = self.held_kinds();
                    if held.len() > 1 || self.list.kind_filter.is_some() {
                        choices.push(Choice {
                            id: "kind-filter-all".into(),
                            label: "All types".into(),
                            checked: Some(self.list.kind_filter.is_none()),
                            action: Msg::KindFilter(None),
                            glyph: Some("grid"),
                        });
                        choices.extend(held.into_iter().map(|kind| Choice {
                            id: format!("kind-filter-{}", kind.id()),
                            label: kind.label().into(),
                            action: Msg::KindFilter(Some(kind)),
                            checked: Some(self.list.kind_filter == Some(kind)),
                            glyph: Some(kind.icon()),
                        }));
                    }
                    kinds = choices.len() - collections;
                    if self.store.allows_folders() && self.bulk.is_none() && !self.list.pinned_list
                    {
                        choices.push(Choice {
                            id: "toggle-folder-form".into(),
                            label: if self.workflows.folder_panel_open {
                                "Close folder tools"
                            } else {
                                "Manage folders"
                            }
                            .into(),
                            action: Msg::Workflow(WorkflowMsg::ToggleFolderPanel),
                            checked: None,
                            glyph: Some("settings"),
                        });
                    }
                    popup.class("filter-options")
                }
            };
        let mut buttons = choice_buttons(menu, choices);
        if menu != VaultMenu::Filter {
            return popup.children(buttons);
        }
        let group = |name: &str| {
            el("div")
                .attr("role", "group")
                .attr("aria-label", name)
                .child(el("p").class("filter-group-label").text(name))
        };
        popup.child(
            el("div")
                .class("filter-options-scroll")
                .child(group("Collections").children(buttons.by_ref().take(collections)))
                .children(
                    (kinds > 0).then(|| group("Item type").children(buttons.by_ref().take(kinds))),
                )
                .children(buttons),
        )
    }
}

fn choice_buttons(menu: VaultMenu, choices: Vec<Choice>) -> impl Iterator<Item = El<Msg>> {
    let labels: Rc<Vec<_>> = Rc::new(
        choices
            .iter()
            .map(|c| (c.id.clone(), c.label.to_lowercase()))
            .collect(),
    );
    choices.into_iter().enumerate().map(move |(i, choice)| {
        let labels = labels.clone();
        let mut button = el("button")
            .id(&choice.id)
            .attr("tabindex", "-1")
            .on_click(choice.action)
            .on_key(move |e| {
                let n = labels.len();
                let next = match e.key {
                    Key::Up => (i + n - 1) % n,
                    Key::Down => (i + 1) % n,
                    Key::Home => 0,
                    Key::End => n - 1,
                    Key::Char(c) if plain(e) => (1..=n)
                        .map(|k| (i + k) % n)
                        .find(|&j| labels[j].1.starts_with(c.to_ascii_lowercase()))?,
                    _ => return None,
                };
                Some(Msg::MenuFocus(menu, labels[next].0.clone()))
            })
            .children(choice.glyph.map(|name| icon(name, 16, 1.8)))
            .child(el("bdi").text(choice.label));
        if let Some(checked) = choice.checked {
            let (role, attr) = if menu == VaultMenu::Sort {
                ("option", "aria-selected")
            } else {
                ("menuitemradio", "aria-checked")
            };
            button = button
                .attr("role", role)
                .attr(attr, &checked.to_string())
                .child(el("span").class("menu-check").child(icon("check", 16, 1.8)));
        } else {
            button = button.attr("role", "menuitem");
        }
        button
    })
}
