use super::*;
use crate::backend::SecretField;
use crate::pages::quantity;

const FAVOURITES: usize = 8;
const SCOPED: (usize, usize) = (9, 12);
const RECENT: usize = 6;
const LANE_GAP: f32 = 1.25;
const LANE_ROW: f32 = 4.125;
const DUE: (usize, usize) = (4, 6);
const PEEKED: usize = 4;
const TALL_TILES: usize = 3;
const ROOMY: f32 = 1088.;
const CHROME: f32 = 216.;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Section {
    Favourites,
    Health,
    Recent,
    Folders,
    Types,
}

impl Section {
    const ALL: [Self; 5] = [
        Self::Favourites,
        Self::Health,
        Self::Recent,
        Self::Folders,
        Self::Types,
    ];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Favourites => "favourites",
            Self::Health => "health",
            Self::Recent => "recent",
            Self::Folders => "folders",
            Self::Types => "types",
        }
    }

    pub(crate) fn named(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|section| section.id() == id)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Favourites => "Favourites",
            Self::Health => "Needs a look",
            Self::Recent => "Recent",
            Self::Folders => "Folders",
            Self::Types => "Item types",
        }
    }

    fn vacant(self) -> &'static str {
        match self {
            Self::Favourites => "Star an item to see it here",
            Self::Health => "Nothing to check yet",
            Self::Recent => "Items you open show up here",
            Self::Folders => "No folders yet",
            Self::Types => "No items yet",
        }
    }

    fn beside(self) -> bool {
        matches!(self, Self::Health | Self::Folders | Self::Types)
    }

    fn first_shown(self) -> bool {
        self != Self::Types
    }

    fn width(self) -> usize {
        if self == Self::Favourites { 2 } else { 1 }
    }

    fn eagerness(self) -> u8 {
        match self {
            Self::Recent => 3,
            Self::Favourites => 2,
            Self::Folders | Self::Types => 1,
            Self::Health => 0,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Layout {
    order: Vec<(Section, bool)>,
    chosen: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            order: Section::ALL
                .map(|section| (section, section.first_shown()))
                .into(),
            chosen: false,
        }
    }
}

impl Layout {
    pub fn from_saved<'a>(saved: impl IntoIterator<Item = &'a str>) -> Self {
        let mut sections: Vec<(Section, bool)> = Vec::with_capacity(Section::ALL.len());
        for word in saved {
            let (id, shown) = word
                .strip_prefix('-')
                .map_or((word, true), |hidden| (hidden, false));
            if let Some(section) = Section::named(id)
                && !sections.iter().any(|(known, _)| *known == section)
            {
                sections.push((section, shown));
            }
        }
        let chosen = !sections.is_empty();
        for section in Section::ALL {
            if !sections.iter().any(|(known, _)| *known == section) {
                sections.push((section, section.first_shown()));
            }
        }
        Self {
            order: sections,
            chosen,
        }
    }

    pub fn saved(&self) -> Vec<String> {
        let kept = if self.chosen {
            self.order.as_slice()
        } else {
            &[]
        };
        kept.iter()
            .map(|(section, shown)| format!("{}{}", if *shown { "" } else { "-" }, section.id()))
            .collect()
    }

    fn shows(&self, section: Section, roomy: bool) -> bool {
        self.order.contains(&(section, true)) || roomy && !self.chosen && section == Section::Types
    }

    fn settle(&mut self, roomy: bool) {
        for section in Section::ALL {
            let shown = self.shows(section, roomy);
            if let Some(known) = self.order.iter_mut().find(|(known, _)| *known == section) {
                known.1 = shown;
            }
        }
        self.chosen = true;
    }

    fn forget_if_usual(&mut self, roomy: bool) {
        let mut usual = Self::default();
        usual.settle(roomy);
        if *self == usual {
            *self = Self::default();
        }
    }

    fn toggle(&mut self, section: Section) {
        for (known, shown) in &mut self.order {
            if *known == section {
                *shown = !*shown;
            }
        }
    }

    fn place(&mut self, section: Section, onto: Section) {
        let find = |list: &[(Section, bool)], wanted| list.iter().position(|(s, _)| *s == wanted);
        if let (Some(from), Some(to)) = (find(&self.order, section), find(&self.order, onto)) {
            let moved = self.order.remove(from);
            self.order.insert(to, moved);
        }
    }
}

#[derive(Default)]
pub(crate) struct Home {
    pub(crate) layout: Layout,
    pub(crate) editing: bool,
    pub(crate) arriving: bool,
    pub(crate) minute: Option<latticeui::ui::TimerId>,
}

#[derive(Clone, Copy, Debug)]
pub enum HomeMsg {
    Edit,
    Done,
    Toggle(Section),
    Shift(Section, bool),
    Place(Section, Section),
    Reset,
    Minute,
}

fn spans(sections: &[Section], columns: usize) -> Vec<usize> {
    let mut spans: Vec<usize> = Vec::with_capacity(sections.len());
    let mut row = 0;
    let fill = |spans: &mut Vec<usize>, row: usize| {
        let spare = columns - spans[row..].iter().sum::<usize>();
        let grows = (row..spans.len()).max_by_key(|&at| sections[at].eagerness());
        if let Some(at) = grows {
            spans[at] += spare;
        }
    };
    for section in sections {
        let width = section.width().min(columns);
        if spans[row..].iter().sum::<usize>() + width > columns {
            fill(&mut spans, row);
            row = spans.len();
        }
        spans.push(width);
    }
    fill(&mut spans, row);
    spans
}

pub(crate) fn since(then: u64, now: u64) -> String {
    const HOUR: u64 = 3_600;
    const DAY: u64 = 24 * HOUR;
    let ago = now.saturating_sub(then);
    let days = ago / DAY;
    let some = |count: u64, unit: &str| {
        let ending = if count == 1 { "" } else { "s" };
        format!("{count} {unit}{ending} ago")
    };
    match ago {
        0..60 => "Now".into(),
        60..HOUR => format!("{} min ago", ago / 60),
        HOUR..DAY => format!("{} h ago", ago / HOUR),
        _ => match days {
            1 => "Yesterday".into(),
            2..7 => some(days, "day"),
            7..35 => some(days / 7, "week"),
            35..365 => some(days / 30, "month"),
            _ => "Over a year ago".into(),
        },
    }
}

pub(crate) struct HomeOrder {
    pub(crate) turn: u64,
    pub(crate) recent: Vec<usize>,
    pub(crate) due: Vec<usize>,
}

impl Desktop {
    pub(crate) fn home_message(&mut self, message: HomeMsg, cx: &mut Context<Msg>) {
        if self.page != Some(Page::Vault) || self.list.detail || !self.wide || self.bulk.is_some() {
            return;
        }
        match message {
            HomeMsg::Edit => {
                self.home.editing = !self.home.editing && !self.scoped();
                cx.focus("edit-home");
                return;
            }
            HomeMsg::Done => {
                self.home.editing = false;
                cx.focus("edit-home");
                return;
            }
            HomeMsg::Minute => return,
            _ if !self.home.editing => return,
            HomeMsg::Toggle(section) => {
                self.home.layout.settle(self.types_fit());
                self.home.layout.toggle(section);
            }
            HomeMsg::Shift(section, later) => {
                self.home.layout.settle(self.types_fit());
                if let Some(onto) = self.neighbour(section, later) {
                    self.home.layout.place(section, onto);
                    self.hops.lead = Some(section);
                }
                let way = if self.neighbour(section, later).is_some() == later {
                    "down"
                } else {
                    "up"
                };
                cx.focus(&format!("home-{way}-{}", section.id()));
            }
            HomeMsg::Place(section, onto) => {
                if !self.neighbours(section).contains(&onto) {
                    return;
                }
                self.home.layout.settle(self.types_fit());
                self.home.layout.place(section, onto);
            }
            HomeMsg::Reset => {
                self.home.layout = Layout::default();
                cx.focus("edit-home");
            }
        }
        self.home.layout.forget_if_usual(self.types_fit());
        let saved = self.home.layout.saved();
        self.remember(|choice| choice.home = saved);
    }

    pub(crate) fn at_home(&self) -> bool {
        self.page == Some(Page::Vault) && self.wide && !self.list.detail
    }

    pub(crate) fn tend_home(&mut self, cx: &mut Context<Msg>) {
        if !self.at_home() {
            self.list.held = None;
            if let Some(timer) = self.home.minute.take() {
                cx.cancel(timer);
            }
        } else if self.home.minute.is_none() {
            let next = std::time::Duration::from_secs(60);
            self.home.minute = cx.after(next, Msg::Home(HomeMsg::Minute)).ok();
        }
    }

    pub(crate) fn hold_home(&mut self) {
        if self.at_home() {
            let mut recent = self.recent_order();
            recent.sort_by_key(|&key| !self.listed(key));
            let mut due = self.due_order();
            due.sort_by_key(|&key| !self.is_due(key));
            let turn = self.list.turn;
            self.list.held = Some(HomeOrder { turn, recent, due });
        }
    }

    fn below_held(&self, held: fn(&HomeOrder) -> &[usize], mut keys: Vec<usize>) -> Vec<usize> {
        let order = self.list.held.as_ref();
        if let Some(order) = order.filter(|order| order.turn == self.list.turn) {
            let placed: HashSet<usize> = held(order).iter().copied().collect();
            keys.retain(|key| !placed.contains(key));
            keys.splice(..0, held(order).iter().copied());
        }
        keys
    }

    fn listed(&self, key: usize) -> bool {
        let item = self.logins.get(key).filter(|item| !item.deleted);
        item.is_some_and(|item| self.in_scope(item))
    }

    fn recent_order(&self) -> Vec<usize> {
        self.below_held(|held| &held.recent, self.by_last_use())
    }

    fn last_seen(&self, key: usize) -> u64 {
        let used = u64::from(self.logins[key].used);
        self.list.opened_at(key).unwrap_or(0).max(used)
    }

    fn by_last_use(&self) -> Vec<usize> {
        let mut keys = self.list.recent_keys();
        keys.retain(|&key| self.recent_item(key).is_some());
        let used = self.logins.iter().enumerate();
        let used: Vec<usize> = used
            .filter(|(key, item)| item.used > 0 && !keys.contains(key))
            .map(|(key, _)| key)
            .collect();
        keys.extend(used);
        keys.sort_by_key(|&key| std::cmp::Reverse(self.last_seen(key)));
        keys
    }

    pub(crate) fn roomy(&self) -> bool {
        self.room - CHROME - self.list_width as f32 >= ROOMY
    }

    fn types_fit(&self) -> bool {
        self.roomy() && self.held_kinds().len() > 1
    }

    fn shows(&self, section: Section) -> bool {
        self.home.layout.shows(section, self.types_fit())
    }

    pub(crate) fn lanes(&self) -> bool {
        let shown = Section::ALL
            .into_iter()
            .filter(|&section| self.shows(section));
        let beside = shown.clone().filter(|section| section.beside()).count();
        self.roomy() && beside > 0 && shown.count() > beside
    }

    fn beside(&self, section: Section) -> bool {
        let alone = || !self.shows(Section::Recent) || !self.used_lately();
        section.beside() && (section != Section::Folders || !alone())
    }

    pub(crate) fn neighbours(&self, section: Section) -> Vec<Section> {
        let split = self.lanes();
        self.offered()
            .into_iter()
            .filter(|&other| self.shows(other))
            .filter(|&other| !split || self.beside(other) == self.beside(section))
            .collect()
    }

    fn neighbour(&self, section: Section, later: bool) -> Option<Section> {
        let row = self.neighbours(section);
        let at = row.iter().position(|&other| other == section)?;
        let next = if later { at + 1 } else { at.checked_sub(1)? };
        row.get(next).copied()
    }

    fn scoped(&self) -> bool {
        self.filtered()
    }

    fn live(&self) -> impl Iterator<Item = (usize, &Login)> {
        self.logins
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.deleted && self.in_scope(item))
            .map(|(key, item)| (key, item.as_ref()))
    }

    pub(super) fn favourites(&self) -> Vec<usize> {
        let picked = |all: bool, most: usize| -> Vec<usize> {
            self.live()
                .filter(|(_, item)| all || item.favourite)
                .map(|(key, _)| key)
                .take(most)
                .collect()
        };
        let starred = picked(false, FAVOURITES);
        if starred.is_empty() && self.scoped() && !self.used_lately() {
            return picked(true, if self.roomy() { SCOPED.1 } else { SCOPED.0 });
        }
        starred
    }

    fn is_due(&self, key: usize) -> bool {
        self.listed(key) && self.logins[key].needs_work
    }

    fn due(&self) -> Vec<usize> {
        let mut keys = self.due_order();
        keys.retain(|&key| self.is_due(key));
        keys.truncate(if self.roomy() { DUE.1 } else { DUE.0 });
        keys
    }

    fn due_order(&self) -> Vec<usize> {
        let breached = self.breached_logins();
        let reason = |key: usize| {
            security::issue_label(self.logins[key].options.as_deref(), breached.contains(&key))
        };
        let mut keys: Vec<usize> = self
            .live()
            .filter(|(_, item)| item.needs_work)
            .map(|(key, _)| key)
            .collect();
        keys.sort_by_key(|&key| reason(key) == "Website missing");
        self.below_held(|held| &held.due, keys)
    }

    fn used_lately(&self) -> bool {
        self.recent_order().iter().any(|&key| self.listed(key))
    }

    fn lately(&self) -> Vec<usize> {
        let mut keys = self.recent_order();
        keys.retain(|&key| self.listed(key));
        keys.truncate(if self.lanes() {
            self.lane_rows() * 2
        } else if self.roomy() || !self.shows(Section::Health) {
            RECENT
        } else {
            (self.due().len() + 1).clamp(2, RECENT)
        });
        keys
    }

    fn lane_heights(&self) -> (f32, f32) {
        let stack = |heights: &[f32]| {
            let shown = heights.iter().filter(|height| **height > 0.);
            shown.clone().sum::<f32>() + LANE_GAP * shown.count().saturating_sub(1) as f32
        };
        let when = |section: Section, height: f32| {
            if self.shows(section) { height } else { 0. }
        };
        let tiles = |held: usize| match held {
            0 => 0.,
            1..=TALL_TILES => 3.875 + 8.125 * held as f32,
            _ => 3.875 + 7.625 * held.div_ceil(2) as f32,
        };
        let picked = self.favourites().len();
        let across = if picked == 4 || picked > 6 { 4 } else { 3 };
        let passes = picked.div_ceil(across) as f32;
        let favourites = if picked == 0 {
            0.
        } else {
            12.375 * passes - 1.125
        };
        let side = stack(&[
            when(Section::Health, 8.25 + LANE_ROW * self.due().len() as f32),
            when(Section::Folders, tiles(self.shown_folders().len())),
            when(Section::Types, tiles(self.held_kinds().len())),
        ]);
        (when(Section::Favourites, favourites), side)
    }

    fn lane_rows(&self) -> usize {
        let (favourites, side) = self.lane_heights();
        let left = side - favourites - LANE_GAP - 3.875;
        ((left / LANE_ROW).round().max(0.) as usize).clamp(3, 8)
    }

    fn lanes_level(&self) -> bool {
        let (favourites, side) = self.lane_heights();
        let rows = match self.lately().len() {
            _ if !self.shows(Section::Recent) => 0,
            held => held.div_ceil(2),
        };
        if rows == 0 {
            return false;
        }
        let main = favourites + LANE_GAP + 3.875 + LANE_ROW * rows as f32;
        (main - side).abs() < 1.5 * LANE_ROW
    }

    fn in_scope(&self, item: &Login) -> bool {
        self.list.collection.includes(item)
            && self.list.kind_filter.is_none_or(|kind| item.kind == kind)
            && (!self.list.flagged || item.needs_work)
    }

    pub(crate) fn on_home(&self, key: usize) -> bool {
        if self.page != Some(Page::Vault)
            || !self.wide
            || self.list.detail
            || self.bulk.is_some()
            || self.home.editing
        {
            return false;
        }
        if self.searched() {
            return self.top_result() == Some(key);
        }
        [
            (Section::Favourites, self.favourites()),
            (Section::Health, self.due()),
            (Section::Recent, self.lately()),
        ]
        .iter()
        .any(|(section, keys)| self.shows(*section) && keys.contains(&key))
    }

    fn offered(&self) -> Vec<Section> {
        self.home
            .layout
            .order
            .iter()
            .map(|(section, _)| *section)
            .filter(|section| *section != Section::Folders || !self.shown_folders().is_empty())
            .collect()
    }

    pub(super) fn card_copies(&self, key: usize) -> Option<El<Msg>> {
        let item = &self.logins[key];
        if item.kind != RecordKind::Login || !self.store.allows_secret_release() {
            return None;
        }
        let copy = |field: SecretField, label: &str, word: &str, glyph: &str| {
            let copied = self.copy.confirms(&match field {
                SecretField::Username => Msg::CopyUsername(key),
                _ => Msg::CopyPassword(key),
            });
            el("button")
                .key(label)
                .attr("type", "button")
                .attr("tabindex", "-1")
                .class("card-copy")
                .class_if("copied", copied)
                .attr("title", label)
                .attr(
                    "aria-label",
                    &format!("{label} for {}", vault_text(&item.title)),
                )
                .on_click(Msg::Item(ItemMsg::CopyFromHome(key, field)))
                .child(icon(if copied { "check" } else { glyph }, 16, 1.8))
                .children((!copied).then(|| icon("copy", 15, 1.8)))
                .child(el("span").text(if copied { "Copied" } else { word }))
        };
        let username = (!item.username.is_empty())
            .then(|| copy(SecretField::Username, "Copy username", "Username", "user"));
        let password = item
            .has_password
            .then(|| copy(SecretField::Password, "Copy password", "Password", "key"));
        (username.is_some() || password.is_some()).then(|| {
            el("span")
                .class("card-copies")
                .children(username)
                .children(password)
        })
    }

    fn home_row(
        &self,
        key: usize,
        id: &str,
        (title, note): (&str, El<Msg>),
        when: Option<String>,
        open: Msg,
    ) -> El<Msg> {
        let item = &self.logins[key];
        let end = match when {
            Some(when) => el("small").class("home-when").text(when),
            None => icon("chevron-right", 16, 1.9),
        };
        el("div")
            .key(key)
            .class("home-row")
            .child(
                el("button")
                    .id(id)
                    .attr("type", "button")
                    .class("home-row-main")
                    .attr("title", title)
                    .attr("aria-label", title)
                    .on_context(move |request| Msg::Context(key, request))
                    .on_click(open)
                    .child(widgets::entry_avatar(item, false))
                    .child(
                        el("span")
                            .class("home-row-text")
                            .child(el("strong").child(el("bdi").text(vault_text(&item.title))))
                            .child(note),
                    )
                    .child(end),
            )
            .children(self.card_copies(key))
    }

    fn favourites_section(&self) -> Option<El<Msg>> {
        let picked = self.favourites();
        if picked.is_empty() {
            return None;
        }
        Some(
            el("section")
                .class("home-favourites")
                .child(el("h3").class("sr-only").text("Favourites"))
                .child(
                    el("div")
                        .class("pass-grid")
                        .class(&format!("of-{}", picked.len()))
                        .children(picked.into_iter().map(|key| {
                            let item = &self.logins[key];
                            widgets::toned(el("div").key(key).class("pass-slot"), item)
                                .child(
                                    el("button")
                                        .id(&format!("pass-{key}"))
                                        .attr("type", "button")
                                        .class("pass")
                                        .attr(
                                            "aria-label",
                                            &format!(
                                                "{}, {}",
                                                vault_text(&item.title),
                                                entry_subtitle(item)
                                            ),
                                        )
                                        .on_context(move |request| Msg::Context(key, request))
                                        .on_click(Msg::OpenPass(key))
                                        .child(widgets::entry_avatar(item, false))
                                        .child(
                                            el("span")
                                                .class("pass-text")
                                                .child(
                                                    el("strong").child(
                                                        el("bdi").text(vault_text(&item.title)),
                                                    ),
                                                )
                                                .child(
                                                    el("small").child(
                                                        el("bdi").text(entry_subtitle(item)),
                                                    ),
                                                ),
                                        ),
                                )
                                .children(self.card_copies(key))
                        })),
                ),
        )
    }

    fn health_section(&self) -> Option<El<Msg>> {
        let count = self
            .live()
            .filter(|(_, item)| item.kind == RecordKind::Login)
            .count();
        let unread = self.store.backed_by_vault() && self.store.connected.data.is_none();
        if count == 0 && !self.other_checks() || unread && self.findings() == 0 {
            return None;
        }
        let affected = if self.scoped() {
            self.live()
                .filter(|(_, item)| item.kind == RecordKind::Login && item.needs_work)
                .count()
        } else {
            self.findings().min(count)
        };
        if self.scoped() && affected == 0 {
            return None;
        }
        let breached = self.breached_logins();
        let rows = self.due().into_iter().map(|key| {
            let item = &self.logins[key];
            let reason = security::issue_label(item.options.as_deref(), breached.contains(&key));
            let account = entry_subtitle(item);
            let title = format!("{}, {account}, {reason}", vault_text(&item.title));
            let note = el("small")
                .child(el("span").class("home-reason").text(reason))
                .child(el("bdi").text(format!(" · {account}")));
            self.home_row(
                key,
                &format!("look-{key}"),
                (&title, note),
                None,
                Msg::OpenPass(key),
            )
        });
        let more = self.other_checks();
        let face = match affected {
            0 if more => widgets::keyhole(),
            0 => icon("check", 26, 2.2),
            _ => el("span").class("dial-count").text(affected.to_string()),
        };
        let verdict = match affected {
            0 if more => security::OTHER_CHECKS.to_owned(),
            0 => security::NOTHING_FOUND.to_owned(),
            1 => "1 login needs a look".to_owned(),
            _ => format!("{affected} logins need a look"),
        };
        Some(
            el("section")
                .class("home-card home-health")
                .attr("aria-label", "Needs a look")
                .child(
                    el("button")
                        .id("open-security")
                        .attr("type", "button")
                        .class("home-verdict security-summary-button")
                        .on_click(Msg::Navigate(Page::Security))
                        .child(opening::dial_showing(affected, count, face))
                        .child(
                            el("span")
                                .class("home-row-text")
                                .child(el("strong").text(verdict))
                                .children((affected < count).then(|| {
                                    el("small").text(security::in_good_shape(affected, count))
                                })),
                        )
                        .child(icon("chevron-right", 17, 1.9)),
                )
                .child(el("div").class("home-rows").children(rows)),
        )
    }

    fn recent_section(&self) -> Option<El<Msg>> {
        let keys = self.lately();
        if keys.is_empty() {
            return None;
        }
        let now = crate::workflows::current_unix_secs();
        let rows = keys.into_iter().map(|key| {
            let item = &self.logins[key];
            let note = el("small").child(el("bdi").text(entry_subtitle(item)));
            let when = Some(since(self.last_seen(key), now));
            match self.recent_title(key) {
                Some(title) => self.home_row(
                    key,
                    &format!("recent-{key}"),
                    (&title, note),
                    when,
                    Msg::Recent(key),
                ),
                None => {
                    let title = format!("{}, {}", vault_text(&item.title), entry_subtitle(item));
                    self.home_row(
                        key,
                        &format!("used-{key}"),
                        (&title, note),
                        when,
                        Msg::OpenPass(key),
                    )
                }
            }
        });
        Some(
            el("section")
                .class("home-card home-recent")
                .child(el("h3").text("Recent"))
                .child(el("div").class("home-rows").children(rows)),
        )
    }

    fn shown_folders(&self) -> Vec<Collection> {
        self.collections()
            .into_iter()
            .filter(|shown| matches!(shown, Collection::Stored(_) | Collection::Folder(_)))
            .collect()
    }

    fn place_tile(
        &self,
        id: String,
        (glyph, name): (&str, String),
        held: impl Fn(&Login) -> bool,
        chosen: bool,
        open: Msg,
    ) -> El<Msg> {
        let inside = || {
            self.logins
                .iter()
                .enumerate()
                .filter(|(_, item)| !item.deleted && held(item))
        };
        let count = inside().count();
        let peek = inside()
            .take(PEEKED)
            .map(|(key, item)| widgets::entry_avatar(item, false).key(key));
        el("button")
            .key(&id)
            .id(&id)
            .attr("type", "button")
            .class("place-tile")
            .class_if("chosen", chosen)
            .attr("aria-pressed", &chosen.to_string())
            .attr("title", &name)
            .attr(
                "aria-label",
                &format!("{name}, {}", quantity(count, "item")),
            )
            .on_click(open)
            .child(
                el("span")
                    .class("place-name")
                    .child(icon(glyph, 20, 1.7))
                    .child(el("strong").child(el("bdi").text(name)))
                    .children((count > 0).then(|| el("small").text(count.to_string()))),
            )
            .child(
                el("span")
                    .class("place-peek")
                    .attr("aria-hidden", "true")
                    .children(peek)
                    .children((count == 0).then(|| el("small").key("none").text("Empty")))
                    .children((count > PEEKED).then(|| {
                        el("span")
                            .key("more")
                            .class("place-more")
                            .text(format!("+{}", count - PEEKED))
                    })),
            )
    }

    fn folders_section(&self) -> Option<El<Msg>> {
        let folders = self.shown_folders();
        if folders.is_empty() {
            return None;
        }
        let few = folders.len() <= TALL_TILES;
        let tiles = folders.into_iter().enumerate().map(|(place, folder)| {
            let chosen = self.list.collection == folder && !self.list.flagged;
            self.place_tile(
                format!("home-folder-{place}"),
                ("folder", vault_text(folder.label())),
                |item| folder.includes(item),
                chosen,
                Msg::Collection(if chosen {
                    Collection::All
                } else {
                    folder.clone()
                }),
            )
        });
        Some(
            el("section")
                .class("home-card home-places home-folders")
                .child(
                    el("div")
                        .class("home-card-head")
                        .child(el("h3").text("Folders"))
                        .children(self.store.allows_folders().then(|| {
                            el("button")
                                .id("manage-folders")
                                .attr("type", "button")
                                .class("icon-button")
                                .attr("aria-label", "Manage folders")
                                .attr("title", "Manage folders")
                                .on_click(Msg::Workflow(WorkflowMsg::ToggleFolderPanel))
                                .child(icon("pencil", 16, 1.8))
                        })),
                )
                .child(
                    el("div")
                        .class("place-tiles")
                        .class_if("few", few)
                        .children(tiles),
                ),
        )
    }

    fn types_section(&self) -> Option<El<Msg>> {
        let kinds = self.held_kinds();
        if kinds.is_empty() {
            return None;
        }
        let tiles = kinds.into_iter().map(|kind| {
            let chosen = self.list.kind_filter == Some(kind);
            self.place_tile(
                format!("home-type-{}", kind.id()),
                (kind.icon(), kind.label().into()),
                |item| item.kind == kind,
                chosen,
                Msg::KindFilter((!chosen).then_some(kind)),
            )
        });
        Some(
            el("section")
                .class("home-card home-places home-types")
                .child(el("h3").text("Item types"))
                .child(el("div").class("place-tiles").children(tiles)),
        )
    }

    fn section_bar(&self, section: Section) -> El<Msg> {
        let shift = |later: bool| {
            let (way, title) = if later {
                ("down", "Move later")
            } else {
                ("up", "Move earlier")
            };
            el("button")
                .id(&format!("home-{way}-{}", section.id()))
                .attr("type", "button")
                .class("icon-button")
                .class(way)
                .attr("aria-label", &format!("{title}: {}", section.label()))
                .attr("title", title)
                .attr_if("disabled", "", self.neighbour(section, later).is_none())
                .on_click(Msg::Home(HomeMsg::Shift(section, later)))
                .child(icon("chevron-right", 16, 2.0))
        };
        el("div")
            .class("home-bar")
            .child(
                el("span")
                    .class("home-grip")
                    .attr("title", "Drag to move")
                    .child(el("span").class("sr-only").text(section.label())),
            )
            .child(
                el("span")
                    .class("home-moves")
                    .child(shift(false))
                    .child(icon("grip", 16, 1.8))
                    .child(shift(true)),
            )
            .child(
                el("button")
                    .id(&format!("home-show-{}", section.id()))
                    .attr("type", "button")
                    .class("home-hide")
                    .attr("title", "Hide")
                    .attr("aria-label", &format!("Hide {}", section.label()))
                    .on_click(Msg::Home(HomeMsg::Toggle(section)))
                    .child(icon("minus", 16, 2.4)),
            )
    }

    fn hidden_sections(&self) -> Option<El<Msg>> {
        let hidden: Vec<_> = self
            .offered()
            .into_iter()
            .filter(|&section| !self.shows(section))
            .collect();
        (!hidden.is_empty()).then(|| {
            el("div")
                .class("home-hidden")
                .attr("role", "group")
                .attr("aria-label", "Hidden sections")
                .children(hidden.into_iter().map(|section| {
                    el("button")
                        .key(section.id())
                        .id(&format!("home-show-{}", section.id()))
                        .attr("type", "button")
                        .class("home-add")
                        .attr("aria-label", &format!("Show {}", section.label()))
                        .on_click(Msg::Home(HomeMsg::Toggle(section)))
                        .child(icon("plus", 16, 2.0))
                        .child(el("span").text(section.label()))
                }))
        })
    }

    fn home_head(&self) -> El<Msg> {
        let editing = self.home.editing;
        let head = el("header").class("home-head");
        if self.scoped() {
            return head
                .child(el("h2").child(el("bdi").text(vault_text(self.shown_title()))))
                .child(
                    el("button")
                        .id("leave-scope")
                        .attr("type", "button")
                        .class("text-button")
                        .on_click(Msg::ClearFilters)
                        .text("Show all items"),
                );
        }
        let reset = (editing && self.home.layout.chosen).then(|| {
            el("button")
                .key("reset")
                .id("home-reset")
                .attr("type", "button")
                .class("text-button")
                .on_click(Msg::Home(HomeMsg::Reset))
                .text("Reset")
        });
        let edit = el("button")
            .key("edit")
            .id("edit-home")
            .attr("type", "button")
            .class(if editing {
                "primary-button"
            } else {
                "secondary-button"
            })
            .attr("aria-pressed", &editing.to_string())
            .on_click(Msg::Home(HomeMsg::Edit));
        head.child(el("h2").text("Home"))
            .children(editing.then(|| self.hidden_sections()).flatten())
            .child(
                el("div")
                    .class("home-edit")
                    .children(reset)
                    .child(if editing {
                        edit.text("Done")
                    } else {
                        edit.child(icon("pencil", 16, 1.8))
                            .child(el("span").text("Customise"))
                    }),
            )
    }

    fn section(&self, section: Section) -> Option<El<Msg>> {
        match section {
            Section::Favourites => self.favourites_section(),
            Section::Health => self.health_section(),
            Section::Recent => self.recent_section(),
            Section::Folders => self.folders_section(),
            Section::Types => self.types_section(),
        }
    }

    fn home_sections(&self) -> El<Msg> {
        let editing = self.home.editing;
        let slots: Vec<_> = self
            .offered()
            .into_iter()
            .filter(|&section| self.shows(section))
            .filter_map(|section| {
                let body = self.section(section).or_else(|| {
                    editing.then(|| {
                        el("section")
                            .class("home-card home-vacant")
                            .text(section.vacant())
                    })
                })?;
                let slot = el("div")
                    .key(section.id())
                    .id(&format!("home-slot-{}", section.id()))
                    .class("home-slot")
                    .class_if("held", self.home_drag.holds(section))
                    .attr("data-section", section.id())
                    .on_input(move |onto| {
                        let onto = Section::named(&onto).unwrap_or(section);
                        Msg::Home(HomeMsg::Place(section, onto))
                    })
                    .children(editing.then(|| self.section_bar(section)))
                    .child(body.key("body"));
                Some((section, slot))
            })
            .collect();
        let beside = slots
            .iter()
            .filter(|(section, _)| self.beside(*section))
            .count();
        if self.roomy() && beside > 0 && beside < slots.len() {
            let (side, main): (Vec<_>, Vec<_>) = slots
                .into_iter()
                .partition(|(section, _)| self.beside(*section));
            let lane = |class: &str, slots: Vec<(Section, El<Msg>)>| {
                let sections: Vec<_> = slots.iter().map(|(section, _)| *section).collect();
                el("div")
                    .key(class)
                    .class("home-lane")
                    .class(class)
                    .children(
                        slots
                            .into_iter()
                            .zip(spans(&sections, 2))
                            .map(|((_, slot), span)| slot.class(&format!("of-lane-{span}"))),
                    )
            };
            return el("div")
                .key("lanes")
                .class("home-lanes")
                .class_if("level", self.lanes_level())
                .child(lane("lane-main", main))
                .child(lane("lane-side", side));
        }
        let shown: Vec<_> = slots.iter().map(|(section, _)| *section).collect();
        let (two, three) = (spans(&shown, 2), spans(&shown, 3));
        el("div").key("grid").class("home-grid").children(
            slots
                .into_iter()
                .zip(two.into_iter().zip(three))
                .map(|((_, slot), (two, three))| {
                    slot.class(&format!("of-two-{two} of-three-{three}"))
                }),
        )
    }

    pub(super) fn vault_idle(&self) -> El<Msg> {
        if let Some(bulk) = &self.bulk {
            return self.chosen_items(bulk);
        }
        if self.searched() {
            return self.search_pane();
        }
        let empty = !self.home.editing
            && self
                .offered()
                .into_iter()
                .all(|section| !self.shows(section) || self.section(section).is_none());
        let editing = self.home.editing;
        el("div")
            .key(format!("idle-{}", self.list.turn))
            .class("vault-idle")
            .class_if("arriving", self.home.arriving)
            .class_if("editing", editing)
            .on_key(move |event| {
                (editing && event.pressed && event.key == Key::Escape)
                    .then_some(Msg::Home(HomeMsg::Done))
            })
            .child(
                el("div")
                    .class("idle-content")
                    .child(self.home_head())
                    .children(empty.then(|| {
                        el("p")
                            .class("home-nothing")
                            .text("Choose Customise to add sections here.")
                    }))
                    .child(self.home_sections()),
            )
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn rows_of_the_home_page_are_always_filled() {
        use Section::*;
        assert_eq!(spans(&Section::ALL[..4], 3), [2, 1, 2, 1]);
        assert_eq!(spans(&Section::ALL[..4], 2), [2, 1, 1, 2]);
        assert_eq!(spans(&[Health, Favourites, Recent], 3), [1, 2, 3]);
        assert_eq!(spans(&[Health, Favourites], 2), [2, 2]);
        assert_eq!(spans(&[Health], 3), [3]);
        assert!(spans(&[], 3).is_empty());
        for columns in [2, 3] {
            for picked in 0..32u32 {
                let sections: Vec<_> = (0..5)
                    .filter(|bit| picked >> bit & 1 == 1)
                    .map(|bit| Section::ALL[bit])
                    .collect();
                let mut used = 0;
                for span in spans(&sections, columns) {
                    used += span;
                    assert!(used <= columns, "{sections:?} in {columns}");
                    used %= columns;
                }
                assert_eq!(used, 0, "{sections:?} in {columns}");
            }
        }
    }

    #[test]
    fn the_time_of_the_last_use_reads_like_a_person_would_say_it() {
        let now = 2_000_000_000;
        for (ago, words) in [
            (0, "Now"),
            (59, "Now"),
            (60, "1 min ago"),
            (3_599, "59 min ago"),
            (3_600, "1 h ago"),
            (86_399, "23 h ago"),
            (86_400, "Yesterday"),
            (2 * 86_400, "2 days ago"),
            (7 * 86_400, "1 week ago"),
            (34 * 86_400, "4 weeks ago"),
            (35 * 86_400, "1 month ago"),
            (364 * 86_400, "12 months ago"),
            (365 * 86_400, "Over a year ago"),
        ] {
            assert_eq!(since(now - ago, now), words);
        }
        assert_eq!(since(now + 600, now), "Now");
    }

    #[test]
    fn a_saved_layout_returns_and_a_damaged_one_is_repaired() {
        let mut layout = Layout::default();
        assert!(layout.saved().is_empty());
        assert!(!layout.shows(Section::Types, false));
        assert!(layout.shows(Section::Types, true));
        layout.settle(false);
        assert!(!layout.shows(Section::Types, true));
        layout.toggle(Section::Types);
        layout.place(Section::Folders, Section::Recent);
        let saved = layout.saved();
        assert_eq!(
            saved,
            ["favourites", "health", "folders", "recent", "types"]
        );
        assert_eq!(Layout::from_saved(saved.iter().map(String::as_str)), layout);
        assert_eq!(Layout::from_saved([]), Layout::default());
        let repaired = Layout::from_saved(["-recent", "attachments", "recent", "", "-", "types"]);
        assert_eq!(
            repaired.saved(),
            ["-recent", "types", "favourites", "health", "folders"]
        );
    }
}
