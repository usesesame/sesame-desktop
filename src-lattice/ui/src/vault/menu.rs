use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VaultMenu {
    Add,
    Filter,
    Sort,
    More,
}

impl VaultMenu {
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Add => "add-item",
            Self::Filter => "filter",
            Self::Sort => "sort",
            Self::More => "nav-more",
        }
    }

    pub(crate) fn initial(self, sort: usize) -> String {
        match self {
            Self::Add => "add-login".into(),
            Self::Filter => "filter-0".into(),
            Self::Sort => format!("sort-{sort}"),
            Self::More => "more-history".into(),
        }
    }
}

struct Choice {
    id: String,
    label: String,
    action: Msg,
    checked: Option<bool>,
    glyph: Option<&'static str>,
    count: Option<usize>,
}

pub(super) fn place_glyph(place: &Collection) -> &'static str {
    match place {
        Collection::All => "vault",
        Collection::Favourites => "star",
        Collection::Recent => "history",
        Collection::Tag(_) => "tag",
        Collection::Folder(_) | Collection::Stored(_) | Collection::Unfiled => "folder",
    }
}

impl Desktop {
    fn sort_label(&self, index: usize) -> &'static str {
        if index == 0 && self.store.matches.is_some() {
            "Relevance"
        } else {
            SORT_MODES[index]
        }
    }

    pub(super) fn held_kinds(&self) -> Vec<RecordKind> {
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

    pub(super) fn shown_title(&self) -> &str {
        match self.list.kind_filter {
            _ if self.list.flagged => "Needs a look",
            Some(kind) if self.list.collection == Collection::All => kind.label(),
            _ => self.list.collection.label(),
        }
    }

    pub(crate) fn choices(&self, menu: VaultMenu) -> El<Msg> {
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
            VaultMenu::More => ("nav-more", "More"),
        };
        let mut root = el("div").key(id).class(wrapper);
        let mut trigger = el("button").attr("aria-label", label);
        if menu == VaultMenu::Add {
            trigger = trigger
                .class("add-login-button")
                .class_if(
                    "calm",
                    self.home.editing
                        || self.empty_vault() && self.can_import()
                        || self.wide && (self.list.detail || self.searched())
                        || self.searched() && self.list.order.keys().is_empty(),
                )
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
            } else if menu == VaultMenu::More {
                let shown = self
                    .page
                    .is_some_and(|page| !crate::navigation::GROUPS[0].1.contains(&page.home()));
                let sync_trouble = self.sync_in_trouble();
                trigger = trigger
                    .attr("type", "button")
                    .attr_if("aria-label", "More, Sync needs a look", sync_trouble)
                    .class_if("active", shown || open)
                    .child(
                        el("span")
                            .class("nav-icon")
                            .attr("aria-hidden", "true")
                            .child(icon("more", 18, 1.7))
                            .children(
                                (self.wants_attention() || sync_trouble)
                                    .then(|| el("span").class("nav-attention")),
                            ),
                    )
                    .child(el("span").class("nav-text").text(label));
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
        let mut folders = 0;
        let mut tags = 0;
        let mut kinds = 0;
        let popup = el("div").class("choice-menu");
        let popup = match menu {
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
                            count: None,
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
                    count: None,
                }));
                popup.class("sort-menu")
            }
            VaultMenu::More => {
                choices.extend(
                    crate::navigation::GROUPS[1..]
                        .iter()
                        .flat_map(|(_, pages)| pages.iter())
                        .map(|&page| {
                            let (id, label, glyph) = page.item();
                            Choice {
                                id: format!("more-{id}"),
                                label: label.into(),
                                action: Msg::Navigate(page),
                                checked: None,
                                glyph: Some(glyph),
                                count: None,
                            }
                        }),
                );
                choices.extend(self.sync_headline().map(|headline| Choice {
                    id: "more-sync".into(),
                    label: format!("Sync: {}", headline.words()),
                    action: Msg::OpenSync,
                    checked: None,
                    glyph: Some(match headline.tone {
                        backend::SyncTone::Trouble => "alert",
                        backend::SyncTone::Fine | backend::SyncTone::Busy => "refresh",
                    }),
                    count: None,
                }));
                choices.push(Choice {
                    id: "more-lock".into(),
                    label: "Lock".into(),
                    action: Msg::Lock,
                    checked: None,
                    glyph: Some("lock"),
                    count: None,
                });
                popup.class("opens-up more-menu")
            }
            VaultMenu::Filter => {
                let (smart, filed): (Vec<_>, Vec<_>) = self
                    .collections()
                    .into_iter()
                    .enumerate()
                    .partition(|(_, place)| {
                        matches!(
                            place,
                            Collection::All | Collection::Favourites | Collection::Recent
                        )
                    });
                let held_by = |held: &dyn Fn(&Login) -> bool| {
                    let live = self.logins.iter().filter(|item| !item.deleted);
                    Some(live.filter(|item| held(item)).count())
                };
                let entry = |(i, c): (usize, Collection)| Choice {
                    count: held_by(&|item| c.includes(item)),
                    id: format!("filter-{i}"),
                    label: c.label().into(),
                    checked: Some(c == self.list.collection && !self.list.flagged),
                    glyph: Some(place_glyph(&c)),
                    action: Msg::Collection(c),
                };
                choices.extend(smart.into_iter().map(entry));
                if self.list.flagged || self.findings() > 0 {
                    choices.push(Choice {
                        id: "filter-flagged".into(),
                        label: "Needs a look".into(),
                        checked: Some(self.list.flagged),
                        action: Msg::ShowFlagged,
                        glyph: Some("alert"),
                        count: held_by(&|item| item.needs_work),
                    });
                }
                collections = choices.len();
                let (tagged, filed): (Vec<_>, Vec<_>) = filed
                    .into_iter()
                    .partition(|(_, place)| matches!(place, Collection::Tag(_)));
                folders = filed.len();
                choices.extend(filed.into_iter().map(entry));
                tags = tagged.len();
                choices.extend(tagged.into_iter().map(entry));
                let held = self.held_kinds();
                if held.len() > 1 || self.list.kind_filter.is_some() {
                    choices.push(Choice {
                        id: "kind-filter-all".into(),
                        label: "All types".into(),
                        checked: Some(self.list.kind_filter.is_none()),
                        action: Msg::KindFilter(None),
                        glyph: Some("grid"),
                        count: None,
                    });
                    choices.extend(held.into_iter().map(|kind| Choice {
                        id: format!("kind-filter-{}", kind.id()),
                        label: kind.label().into(),
                        action: Msg::KindFilter(Some(kind)),
                        checked: Some(self.list.kind_filter == Some(kind)),
                        glyph: Some(kind.icon()),
                        count: held_by(&|item| item.kind == kind),
                    }));
                }
                kinds = choices.len() - collections - folders - tags;
                if self.store.allows_folders() && self.bulk.is_none() && !self.list.pinned_list {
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
                        glyph: Some("pencil"),
                        count: None,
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
        let smart = el("div")
            .attr("role", "group")
            .attr("aria-label", "Collections");
        popup.child(
            el("div")
                .class("filter-options-scroll")
                .child(smart.children(buttons.by_ref().take(collections)))
                .children(
                    (folders > 0)
                        .then(|| group("Folders").children(buttons.by_ref().take(folders))),
                )
                .children((tags > 0).then(|| group("Tags").children(buttons.by_ref().take(tags))))
                .children(
                    (kinds > 0).then(|| group("Item type").children(buttons.by_ref().take(kinds))),
                )
                .children(buttons.enumerate().flat_map(|(place, button)| {
                    let line = (place == 0).then(|| {
                        el("div")
                            .class("context-menu-separator")
                            .attr("role", "separator")
                    });
                    line.into_iter().chain([button])
                })),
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
            .child(el("bdi").text(choice.label))
            .children(
                choice
                    .count
                    .map(|count| el("small").class("menu-count").text(count.to_string())),
            );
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
