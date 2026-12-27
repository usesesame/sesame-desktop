use super::*;

pub(super) struct Opened {
    pub(super) key: usize,
    at: u64,
}

pub(super) struct VaultList {
    pub(super) query: String,
    pub(super) selected: Option<usize>,
    pub(super) recent: Vec<Opened>,
    pub(super) held: Option<vault::home::HomeOrder>,
    pub(super) detail: bool,
    pub(super) fix: Option<&'static str>,
    pub(super) sort: usize,
    pub(super) kind_filter: Option<backend::RecordKind>,
    pub(super) menu: Option<VaultMenu>,
    pub(super) flagged: bool,
    pub(super) pinned_list: bool,
    pub(super) collection: Collection,
    pub(super) scope: Option<(Collection, bool, Option<backend::RecordKind>)>,
    pub(super) turn: u64,
    pub(super) revision: u64,
    pub(super) order: CollectionOrder,
}

impl VaultList {
    pub(super) fn open(&mut self, key: usize) {
        self.selected = Some(key);
        self.detail = true;
        self.fix = None;
        self.recent.retain(|opened| opened.key != key);
        let at = workflows::current_unix_secs();
        self.recent.insert(0, Opened { key, at });
        self.recent.truncate(6);
    }

    pub(super) fn opened_at(&self, key: usize) -> Option<u64> {
        let opened = self.recent.iter().find(|opened| opened.key == key)?;
        Some(opened.at)
    }

    pub(super) fn recent_keys(&self) -> Vec<usize> {
        self.recent.iter().map(|opened| opened.key).collect()
    }

    pub(super) fn forget_recent(&mut self) {
        self.recent.clear();
        self.held = None;
    }

    pub(super) fn keep_recent(&mut self, still: impl Fn(usize) -> bool) {
        self.recent.retain(|opened| still(opened.key));
        if let Some(held) = &mut self.held {
            held.recent.retain(|&key| still(key));
            held.due.retain(|&key| still(key));
        }
    }

    pub(super) fn clear_filters(&mut self) {
        self.collection = Collection::All;
        self.kind_filter = None;
        self.flagged = false;
    }
}

impl Default for VaultList {
    fn default() -> Self {
        Self {
            query: String::new(),
            selected: None,
            recent: Vec::new(),
            held: None,
            fix: None,
            detail: false,
            sort: 0,
            kind_filter: None,
            menu: None,
            flagged: false,
            pinned_list: false,
            collection: Collection::All,
            scope: None,
            turn: 0,
            revision: 0,
            order: CollectionOrder::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Collection {
    All,
    Favourites,
    Recent,
    Tag(String),
    Folder(&'static str),
    Stored(Arc<backend::Folder>),
    Unfiled,
}

pub(super) fn same_tag(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

impl Collection {
    pub(super) fn label(&self) -> &str {
        match self {
            Self::All => "All items",
            Self::Favourites => "Favourites",
            Self::Recent => "Recently used",
            Self::Tag(tag) => tag,
            Self::Folder(name) => name,
            Self::Stored(folder) => &folder.name,
            Self::Unfiled => "Unfiled",
        }
    }

    pub(super) fn includes(&self, login: &Login) -> bool {
        match self {
            Self::All => true,
            Self::Favourites => login.favourite,
            Self::Recent => login.used > 0,
            Self::Tag(tag) => login.tags.iter().any(|held| same_tag(held, tag)),
            Self::Unfiled => login.folder.is_none(),
            Self::Folder(name) => login.folder.as_ref().and_then(Destination::named) == Some(*name),
            Self::Stored(folder) => {
                matches!(&login.folder, Some(Destination::Stored(f)) if f.id == folder.id)
            }
        }
    }
}

impl Desktop {
    pub fn entry_count(&self) -> usize {
        self.logins.iter().filter(|l| !l.deleted).count()
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.list.selected
    }

    pub fn selected_title(&self) -> Option<&str> {
        self.list
            .selected
            .and_then(|i| self.logins.get(i))
            .map(|l| l.title.as_str())
    }

    pub fn entry_title(&self, index: usize) -> Option<&str> {
        self.logins
            .get(index)
            .filter(|l| !l.deleted)
            .map(|l| l.title.as_str())
    }

    pub fn detail_open(&self) -> bool {
        self.list.detail
    }

    pub fn query(&self) -> &str {
        &self.list.query
    }

    pub fn shown_indices(&self) -> &[usize] {
        self.list.order.keys()
    }

    pub fn selection(&self) -> Option<&latticeui::ui::Selection> {
        self.bulk.as_ref().map(|b| &b.selection)
    }

    pub fn tags(&self, key: usize) -> Option<&[String]> {
        self.logins
            .get(key)
            .filter(|l| !l.deleted)
            .map(|l| l.tags.as_slice())
    }

    pub(super) fn editor_destinations(&self) -> Vec<Destination> {
        match &self.store.folders {
            Some(folders) => folders.iter().cloned().map(Destination::Stored).collect(),
            None => self
                .destinations()
                .into_iter()
                .map(Destination::Named)
                .collect(),
        }
    }

    pub(super) fn editor_folders(&self) -> Picker<Option<Destination>> {
        Picker::new(
            "login-folder",
            "Folder",
            std::iter::once(Choice::new(None, "Unfiled")).chain(
                self.editor_destinations().into_iter().map(|folder| {
                    let label = vault_text(folder.label());
                    Choice::new(Some(folder), label)
                }),
            ),
        )
    }

    pub(super) fn destination_picker(
        &self,
        id: &str,
        label: &str,
        empty: &str,
    ) -> Picker<Option<Destination>> {
        Picker::new(
            id,
            label,
            std::iter::once(Choice::new(None, empty)).chain(
                self.editor_destinations().into_iter().map(|folder| {
                    let label = vault_text(folder.label());
                    Choice::new(Some(folder), label)
                }),
            ),
        )
    }

    pub fn folder(&self, key: usize) -> Option<&str> {
        self.logins
            .get(key)
            .filter(|l| !l.deleted)
            .and_then(|l| l.folder.as_ref().map(Destination::label))
    }

    pub fn favourite(&self, key: usize) -> Option<bool> {
        self.logins
            .get(key)
            .filter(|l| !l.deleted)
            .map(|l| l.favourite)
    }

    pub fn shown_count(&self) -> usize {
        self.list.order.keys().len()
    }

    pub(super) fn refresh_shown(&mut self) {
        let list = &mut self.list;
        let scope = (list.collection.clone(), list.flagged, list.kind_filter);
        if list.scope.as_ref() != Some(&scope) {
            list.scope = Some(scope);
            list.turn += 1;
        }
        let shown = self.shown();
        self.set_order(shown);
    }

    pub(super) fn set_order(&mut self, shown: Vec<usize>) {
        self.list.revision += 1;
        self.list.order =
            CollectionOrder::new(self.list.revision, shown).expect("one result per account");
    }

    pub(super) fn shown(&self) -> Vec<usize> {
        let q = self.list.query.trim().to_lowercase();
        let ranked = self.store.matches.as_deref();
        let candidates = ranked.map_or_else(
            || (0..self.logins.len()).collect::<Vec<_>>(),
            |keys| keys.to_vec(),
        );
        let mut shown: Vec<usize> = candidates
            .into_iter()
            .filter(|i| *i < self.logins.len())
            .filter(|i| !self.logins[*i].deleted)
            .filter(|i| self.list.collection.includes(&self.logins[*i]))
            .filter(|i| {
                self.list
                    .kind_filter
                    .is_none_or(|kind| self.logins[*i].kind == kind)
            })
            .filter(|i| !self.list.flagged || self.logins[*i].needs_work)
            .filter(|i| {
                let l = &self.logins[*i];
                if ranked.is_some() {
                    return true;
                }
                q.split_whitespace().all(|word| {
                    l.title_lower.contains(word)
                        || l.site.contains(word)
                        || (l.rev > 0 && l.site.to_lowercase().contains(word))
                        || l.username_lower.contains(word)
                        || l.tags.iter().any(|tag| tag.to_lowercase().contains(word))
                })
            })
            .collect();
        let by_title = |a: &usize, b: &usize| {
            self.logins[*a]
                .title_lower
                .cmp(&self.logins[*b].title_lower)
        };
        let sort = if self.list.collection == Collection::Recent && ranked.is_none() {
            1
        } else {
            self.list.sort
        };
        match sort {
            1 => shown.sort_by(|a, b| {
                self.logins[*b]
                    .used
                    .cmp(&self.logins[*a].used)
                    .then_with(|| by_title(a, b))
            }),
            2 => shown.sort_by(|a, b| {
                self.logins[*b]
                    .changed
                    .cmp(&self.logins[*a].changed)
                    .then_with(|| by_title(a, b))
            }),
            3 => shown.sort_by(|a, b| {
                self.logins[*a]
                    .score
                    .cmp(&self.logins[*b].score)
                    .then_with(|| by_title(a, b))
            }),
            _ if ranked.is_some() => {}
            _ if self.list.pinned_list || !self.wide => shown.sort_by(by_title),
            _ => shown.sort_by(|a, b| {
                self.logins[*b]
                    .favourite
                    .cmp(&self.logins[*a].favourite)
                    .then_with(|| by_title(a, b))
            }),
        }
        shown
    }

    pub(super) fn findings_label(&self) -> String {
        match self.findings() {
            0 => "Checkup".into(),
            1 => "1 login needs a look".into(),
            n => format!("{n} logins need a look"),
        }
    }

    pub(super) fn findings(&self) -> usize {
        self.findings_count
    }
}
