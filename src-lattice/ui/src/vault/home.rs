use super::board::{self, COLUMNS, Card, Place, Sheet, Way, Width};
use super::shape;
use super::*;
use crate::backend::SecretField;
use crate::pages::quantity;

const FAVOURITES: usize = 8;
const FAVOURITES_MOST: usize = 24;
const SCOPED: (usize, usize) = (9, 12);
const RECENT_ROWS: (usize, usize, usize) = (3, 6, 8);
const DUE: (usize, usize) = (4, 6);
const PEEKED: usize = 4;
const VACANT: usize = 2;
const NARROW_ROW: f32 = 18.;
const CHROME: (f32, f32) = (64., 216.);
const ICONS_ONLY: f32 = 1040.;
const REM: f32 = 16.;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Section {
    Favourites,
    Health,
    Recent,
    Folders,
    Types,
}

impl Section {
    pub(crate) const ALL: [Self; 5] = [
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

    fn lowest(self) -> usize {
        if self == Self::Favourites { 1 } else { 2 }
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
    boards: [Vec<Place>; 3],
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            order: Section::ALL
                .map(|section| (section, section.first_shown()))
                .into(),
            chosen: false,
            boards: Default::default(),
        }
    }
}

impl Layout {
    pub fn from_saved<'a>(saved: impl IntoIterator<Item = &'a str>) -> Self {
        let mut sections: Vec<(Section, bool)> = Vec::with_capacity(Section::ALL.len());
        let mut boards: [Vec<Place>; 3] = Default::default();
        for word in saved {
            if let Some((width, place)) = board::read(word) {
                let board = &mut boards[width as usize];
                if !board.iter().any(|known| known.section == place.section) {
                    board.push(place);
                }
                continue;
            }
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
        if !chosen {
            boards = Default::default();
        }
        Self {
            order: sections,
            chosen,
            boards,
        }
    }

    pub fn saved(&self) -> Vec<String> {
        if !self.chosen {
            return Vec::new();
        }
        let order = self
            .order
            .iter()
            .map(|(section, shown)| format!("{}{}", if *shown { "" } else { "-" }, section.id()));
        let boards = Width::ALL.into_iter().flat_map(|width| {
            let places = self.boards[width as usize].iter();
            places.filter_map(move |place| board::written(width, place))
        });
        order.chain(boards).collect()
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

    fn board(&self, width: Width) -> &[Place] {
        &self.boards[width as usize]
    }

    fn keep(&mut self, width: Width, cards: &[Card]) {
        let mut places: Vec<Place> = cards.iter().map(Card::place).collect();
        let every: Vec<Section> = self.sequence(width);
        let known = self.places(width, &every);
        for (at, place) in known.into_iter().enumerate() {
            if !places.iter().any(|kept| kept.section == place.section) {
                places.insert(at.min(places.len()), place);
            }
        }
        self.boards[width as usize] = places;
    }

    fn sequence(&self, width: Width) -> Vec<Section> {
        let others = match width {
            Width::Slim => [Width::Mid, Width::Wide],
            Width::Mid => [Width::Wide, Width::Slim],
            Width::Wide => [Width::Mid, Width::Slim],
        };
        let near = [width].into_iter().chain(others);
        let near = near.map(|width| self.board(width));
        let board = near.into_iter().find(|board| !board.is_empty());
        let mut sections: Vec<Section> = board
            .unwrap_or_default()
            .iter()
            .map(|place| place.section)
            .collect();
        for (section, _) in &self.order {
            if !sections.contains(section) {
                sections.push(*section);
            }
        }
        sections
    }

    fn places(&self, width: Width, shown: &[Section]) -> Vec<Place> {
        let mut places: Vec<Place> = self.board(width).to_vec();
        places.retain(|place| shown.contains(&place.section));
        for place in usual(width, shown) {
            if !places.iter().any(|known| known.section == place.section) {
                places.push(place);
            }
        }
        places
    }
}

fn usual(width: Width, shown: &[Section]) -> Vec<Place> {
    let place = |section: Section, x: usize, wide: usize| Place {
        section,
        x,
        wide,
        tall: None,
    };
    let columns = match width {
        Width::Slim => 1,
        Width::Mid => 2,
        Width::Wide => 3,
    };
    if width == Width::Wide {
        let alone = !shown.contains(&Section::Recent);
        let side = |section: Section| section.beside() && (section != Section::Folders || !alone);
        let beside = shown.iter().filter(|&&section| side(section)).count();
        if beside > 0 && beside < shown.len() {
            let lane = |&section: &Section| match side(section) {
                true => place(section, 8, 4),
                false => place(section, 0, 8),
            };
            return shown.iter().map(lane).collect();
        }
    }
    let each = COLUMNS / columns;
    let mut x = 0;
    let spans = spans(shown, columns).into_iter();
    let row = shown.iter().zip(spans).map(|(&section, span)| {
        let at = x % COLUMNS;
        x += span * each;
        place(section, at, span * each)
    });
    row.collect()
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
    Shift(Section, Way),
    Stretch(Section, Way),
    NextSize(Section),
    Hold,
    Place(Section, usize, usize),
    Size(Section, usize, usize),
    Drop,
    Reset,
    Minute,
}

impl HomeMsg {
    fn told(section: Section, words: &str) -> Self {
        let mut words = words.split(' ');
        let what = words.next();
        let mut cell = || words.next().and_then(|word| word.parse().ok());
        match (what, cell(), cell()) {
            (Some("move"), Some(x), Some(y)) => Self::Place(section, x, y),
            (Some("size"), Some(wide), Some(tall)) => Self::Size(section, wide, tall),
            (Some("drop"), ..) => Self::Drop,
            _ => Self::Hold,
        }
    }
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

struct Stock {
    favourites: Vec<usize>,
    more: Vec<usize>,
    health: bool,
    due: Vec<usize>,
    recent: Vec<usize>,
    folders: usize,
    types: usize,
}

impl Stock {
    fn holds(&self, section: Section) -> bool {
        match section {
            Section::Favourites => !self.favourites.is_empty(),
            Section::Health => self.health,
            Section::Recent => !self.recent.is_empty(),
            Section::Folders => self.folders > 0,
            Section::Types => self.types > 0,
        }
    }

    fn picked(&self, sheet: &Sheet, card: &Card) -> &[usize] {
        if card.chosen.is_none() || self.more.len() <= self.favourites.len() {
            return &self.favourites;
        }
        let held = board_holds(sheet, card).max(self.favourites.len());
        &self.more[..held.min(self.more.len())]
    }

    fn tall(&self, sheet: &Sheet, section: Section, wide: usize, asked: Option<usize>) -> usize {
        if !self.holds(section) {
            return VACANT;
        }
        let columns = shape::list_columns(sheet, wide);
        let rows = |count: usize| count.div_ceil(columns);
        let usual = match section {
            Section::Favourites => shape::passes_tall(sheet, self.favourites.len(), wide),
            Section::Health => {
                let due = if sheet.width == Width::Wide {
                    DUE.1
                } else {
                    DUE.0
                };
                2 + rows(self.due.len().min(due))
            }
            Section::Recent => {
                let alone = wide == COLUMNS && columns == 1;
                let most = if alone { RECENT_ROWS.1 } else { RECENT_ROWS.0 };
                1 + rows(self.recent.len()).min(most)
            }
            Section::Folders => shape::tiles_tall(sheet, self.folders, wide),
            Section::Types => shape::tiles_tall(sheet, self.types, wide),
        };
        let most = match section {
            Section::Favourites => self.more.len().max(self.favourites.len()) * 4,
            Section::Health => 2 + rows(self.due.len()),
            Section::Recent => 1 + rows(self.recent.len()),
            Section::Folders => shape::tiles_most(sheet, self.folders, wide),
            Section::Types => shape::tiles_most(sheet, self.types, wide),
        };
        asked.map_or(usual, |asked| {
            asked.clamp(section.lowest(), most.max(usual))
        })
    }
}

fn board_holds(sheet: &Sheet, card: &Card) -> usize {
    shape::passes_held(sheet, card.wide, card.tall)
}

pub(crate) struct Plan {
    pub(crate) sheet: Sheet,
    pub(crate) cards: Vec<Card>,
    stock: Stock,
}

impl Plan {
    fn card(&self, section: Section) -> Option<&Card> {
        self.cards.iter().find(|card| card.section == section)
    }

    fn keys(&self, card: &Card) -> &[usize] {
        let first = |keys: &'_ [usize], rows: usize| {
            let columns = shape::list_columns(&self.sheet, card.wide);
            keys.len().min(rows * columns)
        };
        match card.section {
            Section::Favourites => {
                let picked = self.stock.picked(&self.sheet, card);
                let shape = self.passes(card, picked.len());
                &picked[..picked.len().min(shape.rows * shape.columns)]
            }
            Section::Health => {
                let due = &self.stock.due;
                &due[..first(due, card.tall.saturating_sub(2))]
            }
            Section::Recent => {
                let recent = &self.stock.recent;
                &recent[..first(recent, card.tall.saturating_sub(1))]
            }
            Section::Folders | Section::Types => &[],
        }
    }

    fn rows(&self, card: &Card) -> El<Msg> {
        let columns = shape::list_columns(&self.sheet, card.wide);
        let rows = el("div").class("home-rows");
        let narrow = self.sheet.across(card.wide) / (columns as f32) < NARROW_ROW;
        rows.class_if("two", columns == 2)
            .class_if("three", columns == 3)
            .class_if("narrow", narrow)
    }

    fn passes(&self, card: &Card, count: usize) -> shape::Passes {
        let own = card.chosen.is_none();
        shape::passes(&self.sheet, count, card.wide, card.tall, own)
    }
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
            HomeMsg::Minute | HomeMsg::Hold => return,
            _ if !self.home.editing => return,
            HomeMsg::Drop => {}
            HomeMsg::Toggle(section) => {
                self.home.layout.settle(self.types_fit());
                self.home.layout.toggle(section);
                self.forget_usual_board();
            }
            HomeMsg::Shift(section, way) => {
                let plan = self.plan();
                if let Some((x, y)) = board::stepped(&plan.cards, section, way) {
                    self.keep_board(&plan, &board::moved(&plan.cards, section, x, y));
                    self.hops.lead = Some(section);
                }
                let back = match way {
                    Way::Up => Way::Down,
                    Way::Down => Way::Up,
                    Way::Left => Way::Right,
                    Way::Right => Way::Left,
                };
                let onward = board::stepped(&self.plan().cards, section, way).is_some();
                let next = if onward { way } else { back };
                cx.focus(&format!("home-{}-{}", next.id(), section.id()));
            }
            HomeMsg::Stretch(section, way) => {
                let plan = self.plan();
                let Some(card) = plan.card(section) else {
                    return;
                };
                let (wide, tall) = match way {
                    Way::Up => (card.wide, card.tall.saturating_sub(1)),
                    Way::Down => (card.wide, card.tall + 1),
                    Way::Left => (card.wide.saturating_sub(1), card.tall),
                    Way::Right => (card.wide + 1, card.tall),
                };
                self.size_section(&plan, section, wide, tall);
            }
            HomeMsg::NextSize(section) => {
                if self.home_drag.travelled() {
                    return;
                }
                self.next_size(section);
            }
            HomeMsg::Place(section, x, y) => {
                let plan = self.held_plan();
                self.keep_board(&plan, &board::moved(&plan.cards, section, x, y));
                return;
            }
            HomeMsg::Size(section, wide, tall) => {
                let plan = self.held_plan();
                self.size_section(&plan, section, wide, tall);
                return;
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

    fn held_plan(&self) -> Plan {
        let mut plan = self.plan();
        if let Some(start) = self.home_drag.start() {
            plan.cards = start.to_vec();
        }
        plan
    }

    fn keep_board(&mut self, plan: &Plan, cards: &[Card]) {
        self.home.layout.settle(self.types_fit());
        self.home.layout.keep(plan.sheet.width, cards);
        self.forget_usual_board();
        self.home.layout.forget_if_usual(self.types_fit());
    }

    fn forget_usual_board(&mut self) {
        let plan = self.plan();
        let own = &mut self.home.layout.boards[plan.sheet.width as usize];
        let own = std::mem::take(own);
        if own.is_empty() {
            return;
        }
        if self.plan().cards != plan.cards {
            self.home.layout.boards[plan.sheet.width as usize] = own;
        }
    }

    fn size_section(&mut self, plan: &Plan, section: Section, wide: usize, tall: usize) {
        let leftwards = plan.card(section).is_some_and(Card::grows_left);
        let lowest = section.lowest();
        let size = (wide, tall.max(lowest));
        let least = plan.sheet.least();
        let cards = board::sized(&plan.cards, section, size, leftwards, least);
        self.keep_board(plan, &cards);
    }

    fn next_size(&mut self, section: Section) {
        let plan = self.plan();
        let Some(card) = plan.card(section).copied() else {
            return;
        };
        let least = plan.sheet.least();
        let mut cards = plan.cards.clone();
        let mut chosen = None;
        if least == COLUMNS {
            let usual = plan.stock.tall(&plan.sheet, section, card.wide, None);
            let short = usual.div_ceil(2).max(section.lowest());
            chosen = (card.chosen.is_none() && short < usual).then_some(short);
        } else {
            let sizes = [least, 4, 6, 8, COLUMNS].into_iter();
            let wider = sizes.filter(|&size| size > card.wide).min();
            cards = board::set_wide(&plan.cards, section, wider.unwrap_or(least), least);
        }
        for known in &mut cards {
            if known.section == section {
                known.chosen = chosen;
            }
        }
        self.keep_board(&plan, &cards);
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

    pub(crate) fn sheet(&self) -> Sheet {
        let chrome = if self.room * self.scale <= ICONS_ONLY {
            CHROME.0
        } else {
            CHROME.1
        };
        Sheet::new((self.room - chrome - self.list_width as f32) / REM)
    }

    pub(crate) fn roomy(&self) -> bool {
        self.sheet().width == Width::Wide
    }

    fn types_fit(&self) -> bool {
        self.roomy() && self.held_kinds().len() > 1
    }

    fn shows(&self, section: Section) -> bool {
        self.home.layout.shows(section, self.types_fit())
    }

    pub(crate) fn plan(&self) -> Plan {
        let sheet = self.sheet();
        let stock = self.stock();
        let editing = self.home.editing;
        let layout = &self.home.layout;
        let mut shown = layout.sequence(sheet.width);
        shown.retain(|&section| self.shows(section) && self.offers(section));
        let every = shown.len();
        shown.retain(|&section| editing || stock.holds(section));
        let tall = |section: Section, wide: usize, asked: Option<usize>| {
            stock.tall(&sheet, section, wide, asked)
        };
        let again = |cards: &[Card]| {
            let places: Vec<Place> = cards.iter().map(Card::place).collect();
            board::laid(&places, tall)
        };
        let mut cards = board::laid(&layout.places(sheet.width, &shown), tall);
        if !layout.board(sheet.width).is_empty() {
            let least = sheet.least();
            if cards.iter().any(|card| card.wide < least) {
                cards = again(&board::fitted(cards, least));
            }
            if shown.len() < every {
                cards = again(&board::spread(cards));
            }
        }
        let recent = stock.recent.len();
        board::level(
            &mut cards,
            |card| {
                let columns = shape::list_columns(&sheet, card.wide);
                let rows = recent.div_ceil(columns).min(RECENT_ROWS.2);
                if card.section == Section::Recent && recent > 0 {
                    1 + rows
                } else {
                    0
                }
            },
            |section| match section {
                Section::Folders | Section::Types => 2,
                _ => 1,
            },
        );
        Plan {
            sheet,
            cards,
            stock,
        }
    }

    fn stock(&self) -> Stock {
        let mut recent = self.recent_order();
        recent.retain(|&key| self.listed(key));
        let mut due = self.due_order();
        due.retain(|&key| self.is_due(key));
        let favourites = self.favourites();
        let more = self.starred(FAVOURITES_MOST);
        Stock {
            favourites,
            more,
            health: self.has_health(),
            due,
            recent,
            folders: self.shown_folders().len(),
            types: self.held_kinds().len(),
        }
    }

    pub(crate) fn home_shape(&self) -> Vec<(Card, usize, usize)> {
        if !self.at_home() {
            return Vec::new();
        }
        let plan = self.plan();
        let facts = |card: &Card| match card.section {
            Section::Favourites => {
                let shape = plan.passes(card, plan.stock.picked(&plan.sheet, card).len());
                (shape.columns, shape.face as usize)
            }
            Section::Folders => {
                let tiles = shape::tiles(&plan.sheet, plan.stock.folders, card.wide, card.tall);
                (tiles.columns, tiles.peeks)
            }
            Section::Types => {
                let tiles = shape::tiles(&plan.sheet, plan.stock.types, card.wide, card.tall);
                (tiles.columns, tiles.peeks)
            }
            _ => (shape::list_columns(&plan.sheet, card.wide), 0),
        };
        plan.cards
            .iter()
            .map(|card| (*card, facts(card).0, facts(card).1))
            .collect()
    }

    fn offers(&self, section: Section) -> bool {
        section != Section::Folders || !self.shown_folders().is_empty()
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
        let starred = self.starred(FAVOURITES);
        if starred.is_empty() && self.scoped() && !self.used_lately() {
            let most = if self.roomy() { SCOPED.1 } else { SCOPED.0 };
            return self.live().map(|(key, _)| key).take(most).collect();
        }
        starred
    }

    fn starred(&self, most: usize) -> Vec<usize> {
        self.live()
            .filter(|(_, item)| item.favourite)
            .map(|(key, _)| key)
            .take(most)
            .collect()
    }

    fn is_due(&self, key: usize) -> bool {
        self.listed(key) && self.logins[key].needs_work
    }

    fn due_order(&self) -> Vec<usize> {
        let breached = self.breached_logins();
        let reason = |key: usize| {
            findings::issue_label(self.logins[key].options.as_deref(), breached.contains(&key))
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
        let plan = self.plan();
        plan.cards.iter().any(|card| plan.keys(card).contains(&key))
    }

    fn offered(&self) -> Vec<Section> {
        self.home
            .layout
            .order
            .iter()
            .map(|(section, _)| *section)
            .filter(|&section| self.offers(section))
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

    fn favourites_section(&self, plan: &Plan, card: &Card) -> El<Msg> {
        let picked = plan.keys(card);
        let shape = plan.passes(card, picked.len());
        let mut left = picked.iter().copied();
        let lines = shape::split(picked.len(), shape.columns).into_iter();
        let lines = lines.enumerate().map(|(row, count)| {
            let passes = left.by_ref().take(count).map(|key| self.pass(key));
            let line = el("div").key(row).class("pass-line");
            line.children(passes.collect::<Vec<_>>())
        });
        el("section")
            .class("home-favourites")
            .child(el("h3").class("sr-only").text("Favourites"))
            .child(
                el("div")
                    .class("pass-grid")
                    .class(shape.face.id())
                    .children(lines.collect::<Vec<_>>()),
            )
    }

    fn pass(&self, key: usize) -> El<Msg> {
        let item = &self.logins[key];
        let name = format!("{}, {}", vault_text(&item.title), entry_subtitle(item));
        let title = el("strong").child(el("bdi").text(vault_text(&item.title)));
        let account = el("small").child(el("bdi").text(entry_subtitle(item)));
        widgets::toned(el("div").key(key).class("pass-slot"), item)
            .child(
                el("button")
                    .id(&format!("pass-{key}"))
                    .attr("type", "button")
                    .class("pass")
                    .attr("aria-label", &name)
                    .on_context(move |request| Msg::Context(key, request))
                    .on_click(Msg::OpenPass(key))
                    .child(widgets::entry_avatar(item, false))
                    .child(el("span").class("pass-text").child(title).child(account)),
            )
            .children(self.card_copies(key))
    }

    fn has_health(&self) -> bool {
        let logins = self.live().map(|(_, item)| item);
        let mut logins = logins
            .filter(|item| item.kind == RecordKind::Login)
            .peekable();
        let unread = self.store.backed_by_vault() && self.store.connected.data.is_none();
        if logins.peek().is_none() && !self.other_checks() || unread && self.findings() == 0 {
            return false;
        }
        !self.scoped() || logins.any(|item| item.needs_work)
    }

    fn health_section(&self, plan: &Plan, card: &Card) -> El<Msg> {
        let count = self
            .live()
            .filter(|(_, item)| item.kind == RecordKind::Login)
            .count();
        let affected = if self.scoped() {
            self.live()
                .filter(|(_, item)| item.kind == RecordKind::Login && item.needs_work)
                .count()
        } else {
            self.findings().min(count)
        };
        let breached = self.breached_logins();
        let rows = plan.keys(card).iter().map(|&key| {
            let item = &self.logins[key];
            let reason = findings::issue_label(item.options.as_deref(), breached.contains(&key));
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
            .child(plan.rows(card).children(rows))
    }

    fn recent_section(&self, plan: &Plan, card: &Card) -> El<Msg> {
        let now = crate::workflows::current_unix_secs();
        let rows = plan.keys(card).iter().map(|&key| {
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
        el("section")
            .class("home-card home-recent")
            .child(el("h3").text("Recent"))
            .child(plan.rows(card).children(rows))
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
        (chosen, open): (bool, Msg),
        tiles: &shape::Tiles,
    ) -> El<Msg> {
        let inside = || {
            self.logins
                .iter()
                .enumerate()
                .filter(|(_, item)| !item.deleted && held(item))
        };
        let count = inside().count();
        let peek = (!tiles.slim).then(|| {
            let most = tiles.peeks.clamp(1, PEEKED + 1);
            let shown = if count > most { most - 1 } else { count };
            let peek = inside()
                .take(shown.min(PEEKED))
                .map(|(key, item)| widgets::entry_avatar(item, false).key(key));
            el("span")
                .class("place-peek")
                .attr("aria-hidden", "true")
                .children(peek.collect::<Vec<_>>())
                .children((count == 0).then(|| el("small").key("none").text("Empty")))
                .children((count > shown).then(|| {
                    el("span")
                        .key("more")
                        .class("place-more")
                        .text(format!("+{}", count - shown))
                }))
        });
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
            .children(peek)
    }

    fn place_tiles(&self, tiles: &shape::Tiles, held: Vec<El<Msg>>) -> El<Msg> {
        el("div")
            .class("place-tiles")
            .class_if("slim", tiles.slim)
            .style(&format!(
                "grid-template-columns:repeat({},minmax(0,1fr));",
                tiles.columns
            ))
            .children(held)
    }

    fn folders_section(&self, plan: &Plan, card: &Card) -> El<Msg> {
        let folders = self.shown_folders();
        let shape = shape::tiles(&plan.sheet, folders.len(), card.wide, card.tall);
        let tiles = folders.into_iter().enumerate().map(|(place, folder)| {
            let chosen = self.list.collection == folder && !self.list.flagged;
            self.place_tile(
                format!("home-folder-{place}"),
                ("folder", vault_text(folder.label())),
                |item| folder.includes(item),
                (
                    chosen,
                    Msg::Collection(if chosen {
                        Collection::All
                    } else {
                        folder.clone()
                    }),
                ),
                &shape,
            )
        });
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
            .child(self.place_tiles(&shape, tiles.collect()))
    }

    fn types_section(&self, plan: &Plan, card: &Card) -> El<Msg> {
        let kinds = self.held_kinds();
        let shape = shape::tiles(&plan.sheet, kinds.len(), card.wide, card.tall);
        let tiles = kinds.into_iter().map(|kind| {
            let chosen = self.list.kind_filter == Some(kind);
            self.place_tile(
                format!("home-type-{}", kind.id()),
                (kind.icon(), kind.label().into()),
                |item| item.kind == kind,
                (chosen, Msg::KindFilter((!chosen).then_some(kind))),
                &shape,
            )
        });
        el("section")
            .class("home-card home-places home-types")
            .child(el("h3").text("Item types"))
            .child(self.place_tiles(&shape, tiles.collect()))
    }

    fn section_bar(&self, plan: &Plan, card: &Card) -> El<Msg> {
        let section = card.section;
        let shift = |way: Way| {
            let title = match way {
                Way::Up => "Move up",
                Way::Down => "Move down",
                Way::Left => "Move left",
                Way::Right => "Move right",
            };
            let stuck = board::stepped(&plan.cards, section, way).is_none();
            el("button")
                .key(way.id())
                .id(&format!("home-{}-{}", way.id(), section.id()))
                .attr("type", "button")
                .class("icon-button")
                .class(way.id())
                .attr("aria-label", &format!("{title}: {}", section.label()))
                .attr("title", title)
                .attr_if("disabled", "", stuck)
                .on_click(Msg::Home(HomeMsg::Shift(section, way)))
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
                    .child(shift(Way::Left))
                    .child(shift(Way::Up))
                    .child(
                        el("span")
                            .class("home-dots")
                            .attr("title", "Drag to move")
                            .child(icon("grip", 16, 1.8)),
                    )
                    .child(shift(Way::Down))
                    .child(shift(Way::Right)),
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
            .child(self.size_handle(plan, card))
    }

    fn size_handle(&self, plan: &Plan, card: &Card) -> El<Msg> {
        let section = card.section;
        let label = format!(
            "Resize {}, {} of {COLUMNS} wide, {} tall",
            section.label(),
            card.wide,
            card.tall
        );
        let fixed = plan.sheet.least() == COLUMNS;
        el("button")
            .id(&format!("home-size-{}", section.id()))
            .attr("type", "button")
            .class("home-size")
            .class_if("left", card.grows_left())
            .class_if("upright", fixed)
            .attr("aria-label", &label)
            .attr("title", "Drag to resize")
            .on_key(move |event| {
                let way = match event.key {
                    Key::Up => Way::Up,
                    Key::Down => Way::Down,
                    Key::Left => Way::Left,
                    Key::Right => Way::Right,
                    _ => return None,
                };
                event
                    .pressed
                    .then_some(Msg::Home(HomeMsg::Stretch(section, way)))
            })
            .on_click(Msg::Home(HomeMsg::NextSize(section)))
            .child(icon("corner", 36, 2.6))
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

    fn section(&self, plan: &Plan, card: &Card) -> El<Msg> {
        if !plan.stock.holds(card.section) {
            let vacant = el("section").class("home-card home-vacant");
            return vacant.text(card.section.vacant());
        }
        match card.section {
            Section::Favourites => self.favourites_section(plan, card),
            Section::Health => self.health_section(plan, card),
            Section::Recent => self.recent_section(plan, card),
            Section::Folders => self.folders_section(plan, card),
            Section::Types => self.types_section(plan, card),
        }
    }

    fn home_sections(&self, plan: &Plan) -> El<Msg> {
        let editing = self.home.editing;
        let area = |card: &Card| {
            let (x, y) = (card.x + 1, card.y + 1);
            let (wide, tall) = (card.wide, card.tall);
            format!("grid-column:{x} / span {wide};grid-row:{y} / span {tall};")
        };
        let landing = plan.cards.iter().find(|card| {
            let section = card.section;
            editing && self.home_drag.holds(section)
        });
        let landing = landing.map(|card| {
            let spot = el("div").key("landing").class("home-landing");
            spot.style(&area(card))
        });
        let slots = plan.cards.iter().map(|card| {
            let section = card.section;
            el("div")
                .key(section.id())
                .id(&format!("home-slot-{}", section.id()))
                .class("home-slot")
                .class_if("held", self.home_drag.holds(section))
                .class_if("sizing", self.home_drag.sizes(section))
                .style(&area(card))
                .attr("data-section", section.id())
                .attr(
                    "data-area",
                    &format!("{} {} {} {}", card.x, card.y, card.wide, card.tall),
                )
                .on_input(move |words| Msg::Home(HomeMsg::told(section, &words)))
                .children(editing.then(|| self.section_bar(plan, card)))
                .child(self.section(plan, card).key("body"))
        });
        el("div")
            .key("board")
            .class("home-board")
            .children(landing)
            .children(slots.collect::<Vec<_>>())
    }

    pub(super) fn vault_idle(&self) -> El<Msg> {
        if let Some(bulk) = &self.bulk {
            return self.chosen_items(bulk);
        }
        if self.searched() {
            return self.search_pane();
        }
        let plan = self.plan();
        let empty = !self.home.editing && plan.cards.is_empty();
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
                    .child(self.home_sections(&plan)),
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
        layout.keep(
            Width::Wide,
            &board::laid(
                &[
                    Place {
                        section: Section::Recent,
                        x: 0,
                        wide: 5,
                        tall: Some(4),
                    },
                    Place {
                        section: Section::Folders,
                        x: 5,
                        wide: 7,
                        tall: None,
                    },
                ],
                |_, _, asked| asked.unwrap_or(3),
            ),
        );
        let saved = layout.saved();
        assert_eq!(saved.len(), 10);
        assert_eq!(
            saved[..5],
            ["favourites", "health", "recent", "folders", "types"]
        );
        assert!(saved.contains(&"wide-recent-afe".to_owned()));
        assert!(saved.contains(&"wide-folders-fh".to_owned()));
        assert_eq!(Layout::from_saved(saved.iter().map(String::as_str)), layout);
        assert_eq!(Layout::from_saved([]), Layout::default());
        let repaired = Layout::from_saved(["-recent", "attachments", "recent", "", "-", "types"]);
        assert_eq!(
            repaired.saved(),
            ["-recent", "types", "favourites", "health", "folders"]
        );
    }
}
