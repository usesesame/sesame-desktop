use super::home::Section;

pub(crate) const COLUMNS: usize = 12;
pub(crate) const STEP: f32 = 4.125;
pub(crate) const TALLEST: usize = 24;
const NARROWEST: f32 = 14.25;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Width {
    Slim,
    Mid,
    Wide,
}

impl Width {
    pub const ALL: [Self; 3] = [Self::Slim, Self::Mid, Self::Wide];

    pub fn id(self) -> &'static str {
        match self {
            Self::Slim => "slim",
            Self::Mid => "mid",
            Self::Wide => "wide",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sheet {
    pub width: Width,
    pub gap: f32,
    room: f32,
}

impl Sheet {
    pub fn new(pane: f32) -> Self {
        let (width, edge, gap) = match pane {
            68.0.. => (Width::Wide, 2.5, 1.25),
            34.0.. => (Width::Mid, 1.625, 1.),
            _ => (Width::Slim, 1.625, 1.),
        };
        Self {
            width,
            gap,
            room: (pane.min(118.) - 2. * edge).max(1.),
        }
    }

    pub fn across(&self, cells: usize) -> f32 {
        let gaps = self.gap * (COLUMNS - 1) as f32;
        let column = ((self.room - gaps) / COLUMNS as f32).max(0.);
        column * cells as f32 + self.gap * cells.saturating_sub(1) as f32
    }

    pub fn down(&self, cells: usize) -> f32 {
        STEP * cells as f32 - self.gap
    }

    pub fn least(&self) -> usize {
        if self.width == Width::Slim {
            return COLUMNS;
        }
        (1..COLUMNS)
            .find(|&cells| self.across(cells) >= NARROWEST)
            .unwrap_or(COLUMNS)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Place {
    pub section: Section,
    pub x: usize,
    pub wide: usize,
    pub tall: Option<usize>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Card {
    pub section: Section,
    pub x: usize,
    pub y: usize,
    pub wide: usize,
    pub tall: usize,
    pub chosen: Option<usize>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Way {
    Up,
    Left,
    Right,
    Down,
}

impl Way {
    pub const ALL: [Self; 4] = [Self::Left, Self::Up, Self::Down, Self::Right];

    pub fn id(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Left => "left",
            Self::Right => "right",
            Self::Down => "down",
        }
    }
}

impl Card {
    pub fn right(&self) -> usize {
        self.x + self.wide
    }

    pub fn bottom(&self) -> usize {
        self.y + self.tall
    }

    pub fn grows_left(&self) -> bool {
        self.x > 0 && self.right() == COLUMNS
    }

    pub fn place(&self) -> Place {
        Place {
            section: self.section,
            x: self.x,
            wide: self.wide,
            tall: self.chosen,
        }
    }

    fn under(&self, other: &Self) -> bool {
        self.x < other.right() && other.x < self.right()
    }

    fn level(&self, other: &Self) -> bool {
        self.y < other.bottom() && other.y < self.bottom()
    }

    fn at(&self) -> (usize, usize) {
        (self.y, self.x)
    }
}

struct Sky([usize; COLUMNS]);

impl Sky {
    fn new() -> Self {
        Self([0; COLUMNS])
    }

    fn over(&self, x: usize, wide: usize) -> usize {
        self.0[x..x + wide].iter().copied().max().unwrap_or(0)
    }

    fn land(&mut self, card: &mut Card) {
        card.y = self.over(card.x, card.wide);
        self.0[card.x..card.right()].fill(card.bottom());
    }
}

fn settle(cards: &mut [Card]) {
    let mut sky = Sky::new();
    for card in cards {
        sky.land(card);
    }
}

fn in_order(mut cards: Vec<Card>) -> Vec<Card> {
    cards.sort_by_key(Card::at);
    cards
}

pub(crate) fn laid(
    places: &[Place],
    tall: impl Fn(Section, usize, Option<usize>) -> usize,
) -> Vec<Card> {
    let mut cards: Vec<Card> = places
        .iter()
        .map(|place| {
            let wide = place.wide.clamp(1, COLUMNS);
            Card {
                section: place.section,
                x: place.x.min(COLUMNS - wide),
                y: 0,
                wide,
                tall: tall(place.section, wide, place.tall).clamp(1, TALLEST),
                chosen: place.tall,
            }
        })
        .collect();
    settle(&mut cards);
    in_order(cards)
}

pub(crate) fn level(
    cards: &mut [Card],
    fills: impl Fn(&Card) -> usize,
    stretches: impl Fn(Section) -> usize,
) {
    let room = |cards: &[Card], at: usize| {
        let card = cards[at];
        let beneath = cards
            .iter()
            .filter(|other| other.y >= card.bottom() && other.under(&card));
        let end = beneath.map(|other| other.y).min();
        let end = end.or_else(|| cards.iter().map(Card::bottom).max());
        end.unwrap_or(0).saturating_sub(card.y)
    };
    for at in 0..cards.len() {
        if cards[at].chosen.is_none() {
            let most = fills(&cards[at]);
            cards[at].tall = room(cards, at).min(most).max(cards[at].tall);
        }
    }
    for at in 0..cards.len() {
        let spare = room(cards, at) - cards[at].tall;
        if cards[at].chosen.is_none() && spare <= stretches(cards[at].section) {
            cards[at].tall += spare;
        }
    }
}

pub(crate) fn moved(start: &[Card], section: Section, x: usize, y: usize) -> Vec<Card> {
    let Some(from) = start.iter().copied().find(|card| card.section == section) else {
        return start.to_vec();
    };
    let mut held = Card {
        x: x.min(COLUMNS - from.wide),
        y,
        ..from
    };
    let sideways = held.x != from.x;
    let others: Vec<Card> = start
        .iter()
        .copied()
        .filter(|card| card.section != section)
        .collect();
    let first = |other: &Card| {
        let middle = 2 * other.y + other.tall;
        if !other.under(&held) {
            other.y < held.y
        } else if other.under(&from) && other.y > from.y {
            2 * held.bottom() > middle
        } else {
            2 * held.y >= middle
        }
    };
    let mut above: Vec<bool> = others.iter().map(first).collect();
    for later in (0..others.len()).rev() {
        for earlier in 0..later {
            above[earlier] |= above[later] && others[earlier].under(&others[later]);
        }
    }
    let mut sky = Sky::new();
    let mut cards = Vec::with_capacity(start.len());
    for (card, _) in others.iter().zip(&above).filter(|(_, above)| **above) {
        let mut card = *card;
        sky.land(&mut card);
        cards.push(card);
    }
    sky.land(&mut held);
    cards.push(held);
    for (card, _) in others.iter().zip(&above).filter(|(_, above)| !**above) {
        let mut card = *card;
        if sideways && sky.over(card.x, card.wide) > card.y {
            let aside = (0..=COLUMNS - card.wide)
                .filter(|&x| sky.over(x, card.wide) <= card.y)
                .min_by_key(|&x| x.abs_diff(card.x));
            card.x = aside.unwrap_or(card.x);
        }
        sky.land(&mut card);
        cards.push(card);
    }
    in_order(cards)
}

pub(crate) fn sized(
    start: &[Card],
    section: Section,
    (wide, tall): (usize, usize),
    leftwards: bool,
    least: usize,
) -> Vec<Card> {
    let Some(at) = start.iter().position(|card| card.section == section) else {
        return start.to_vec();
    };
    let from = start[at];
    let tall = tall.clamp(1, TALLEST);
    let beside = |other: &Card, held: &Card| other.level(held) && !other.under(&from);
    let mut held = Card {
        tall,
        chosen: (from.chosen.is_some() || tall != from.tall).then_some(tall),
        ..from
    };
    let reach = if leftwards {
        let edge = start[..at]
            .iter()
            .filter(|other| beside(other, &held) && other.right() <= from.x)
            .map(|other| (other.x + least).min(from.x))
            .max();
        from.right() - edge.unwrap_or(0)
    } else {
        let edge = start[..at]
            .iter()
            .filter(|other| beside(other, &held) && other.x >= from.right())
            .map(|other| other.right().saturating_sub(least).max(from.right()))
            .min();
        edge.unwrap_or(COLUMNS) - from.x
    };
    held.wide = wide.clamp(least.min(reach), reach);
    if leftwards {
        held.x = from.right() - held.wide;
    }
    let mut cards = start.to_vec();
    cards[at] = held;
    for other in &mut cards {
        if other.section == section || !other.under(&held) || !beside(other, &held) {
            continue;
        }
        let right = other.right();
        if other.x >= from.right() && right >= held.right() + least {
            other.x = held.right();
            other.wide = right - other.x;
        } else if right <= from.x && held.x >= other.x + least {
            other.wide = held.x - other.x;
        }
    }
    settle(&mut cards);
    in_order(cards)
}

pub(crate) fn set_wide(start: &[Card], section: Section, wide: usize, least: usize) -> Vec<Card> {
    let Some(from) = start.iter().copied().find(|card| card.section == section) else {
        return start.to_vec();
    };
    let leftwards = from.grows_left() || from.x + wide > COLUMNS;
    let mut cards = sized(start, section, (wide, from.tall), leftwards, least);
    if let Some(card) = cards.iter_mut().find(|card| card.section == section)
        && card.wide < wide
    {
        card.x = card.x.min(COLUMNS - wide);
        card.wide = wide;
        settle(&mut cards);
        cards = in_order(cards);
    }
    cards
}

pub(crate) fn fitted(mut cards: Vec<Card>, least: usize) -> Vec<Card> {
    while let Some(card) = cards.iter().copied().find(|card| card.wide < least) {
        cards = set_wide(&cards, card.section, least, least);
    }
    cards
}

pub(crate) fn spread(mut cards: Vec<Card>) -> Vec<Card> {
    for at in 0..cards.len() {
        let card = cards[at];
        let aside = |other: &&Card| other.section != card.section && other.level(&card);
        let right = cards
            .iter()
            .filter(aside)
            .filter(|other| other.x >= card.right())
            .map(|other| other.x)
            .min()
            .unwrap_or(COLUMNS);
        let left = cards
            .iter()
            .filter(aside)
            .filter(|other| other.right() <= card.x)
            .map(Card::right)
            .max()
            .unwrap_or(0);
        cards[at].x = left;
        cards[at].wide = right - left;
    }
    cards
}

pub(crate) fn stepped(start: &[Card], section: Section, way: Way) -> Option<(usize, usize)> {
    let from = start.iter().find(|card| card.section == section)?;
    let others = || start.iter().filter(|card| card.section != section);
    let last = COLUMNS - from.wide;
    let mut tries: Vec<(usize, usize)> = match way {
        Way::Up => others()
            .filter(|other| other.under(from) && other.y < from.y)
            .map(|other| (from.x, other.y))
            .collect(),
        Way::Down => others()
            .filter(|other| other.under(from) && other.y > from.y)
            .map(|other| {
                (
                    from.x,
                    (other.y + other.tall / 2 + 1).saturating_sub(from.tall),
                )
            })
            .collect(),
        Way::Left | Way::Right => {
            let beside: Vec<&Card> = others().filter(|other| other.level(from)).collect();
            let mut stops: Vec<usize> = beside
                .iter()
                .flat_map(|other| [other.x, other.right(), other.x.saturating_sub(from.wide)])
                .chain([0, last])
                .collect();
            if beside.is_empty() {
                stops.push(last / 2);
            }
            stops.into_iter().map(|x| (x.min(last), from.y)).collect()
        }
    };
    match way {
        Way::Up => tries.sort_by_key(|&(_, y)| std::cmp::Reverse(y)),
        Way::Down => tries.sort_by_key(|&(_, y)| y),
        Way::Left => {
            tries.retain(|&(x, _)| x < from.x);
            tries.sort_by_key(|&(x, _)| std::cmp::Reverse(x));
        }
        Way::Right => {
            tries.retain(|&(x, _)| x > from.x);
            tries.sort_by_key(|&(x, _)| x);
        }
    }
    let was = |cards: &[Card]| -> Vec<(Section, usize, usize)> {
        cards
            .iter()
            .map(|card| (card.section, card.x, card.y))
            .collect()
    };
    let before = was(&in_order(start.to_vec()));
    tries
        .into_iter()
        .find(|&(x, y)| was(&moved(start, section, x, y)) != before)
}

fn letter(number: usize) -> Option<char> {
    let at = u8::try_from(number).ok()?;
    (at < 26).then(|| char::from(b'a' + at))
}

fn number(letter: u8) -> Option<usize> {
    letter
        .is_ascii_lowercase()
        .then(|| usize::from(letter - b'a'))
}

pub(crate) fn written(width: Width, place: &Place) -> Option<String> {
    let mut word = format!("{}-{}-", width.id(), place.section.id());
    word.push(letter(place.x)?);
    word.push(letter(place.wide)?);
    if let Some(tall) = place.tall {
        word.push(letter(tall)?);
    }
    Some(word)
}

pub(crate) fn read(word: &str) -> Option<(Width, Place)> {
    let (width, rest) = word.split_once('-')?;
    let width = Width::ALL.into_iter().find(|known| known.id() == width)?;
    let (section, cells) = rest.split_once('-')?;
    let section = Section::named(section)?;
    let mut cells = cells.bytes().map(number);
    let (x, wide) = (cells.next()??, cells.next()??);
    let tall = match cells.next() {
        Some(tall) => Some(tall?),
        None => None,
    };
    let fits = wide >= 1 && x + wide <= COLUMNS;
    let tall_fits = tall.is_none_or(|tall| (1..=TALLEST).contains(&tall));
    (fits && tall_fits && cells.next().is_none()).then_some((
        width,
        Place {
            section,
            x,
            wide,
            tall,
        },
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % sides as u64) as usize
        }

        fn board(&mut self, least: usize) -> Vec<Card> {
            let mut places: Vec<Place> = Section::ALL
                .into_iter()
                .map(|section| {
                    let wide = least + self.roll(COLUMNS + 1 - least);
                    Place {
                        section,
                        x: self.roll(COLUMNS + 1 - wide),
                        wide,
                        tall: Some(1 + self.roll(9)),
                    }
                })
                .collect();
            for at in (1..places.len()).rev() {
                places.swap(at, self.roll(at + 1));
            }
            places.truncate(1 + self.roll(5));
            laid(&places, |_, _, asked| asked.unwrap_or(3))
        }
    }

    fn sound(cards: &[Card]) {
        for (at, card) in cards.iter().enumerate() {
            assert!(card.wide >= 1 && card.right() <= COLUMNS, "{cards:?}");
            let rests = card.y == 0
                || cards
                    .iter()
                    .any(|other| other.bottom() == card.y && other.under(card));
            assert!(rests, "{card:?} floats in {cards:?}");
            for other in &cards[at + 1..] {
                let apart = !card.under(other) || !card.level(other);
                assert!(apart, "{card:?} covers {other:?}");
            }
        }
    }

    fn again(cards: &[Card]) -> Vec<Card> {
        let places: Vec<Place> = cards
            .iter()
            .map(|card| Place {
                tall: Some(card.tall),
                ..card.place()
            })
            .collect();
        laid(&places, |_, _, asked| asked.unwrap())
    }

    fn cells(cards: &[Card]) -> Vec<(Section, usize, usize, usize, usize)> {
        cards
            .iter()
            .map(|card| (card.section, card.x, card.y, card.wide, card.tall))
            .collect()
    }

    #[test]
    fn moving_and_resizing_never_overlaps_or_leaves_a_section_floating() {
        let mut dice = Dice(0x5e5a_3e01);
        for _ in 0..20_000 {
            let least = 1 + dice.roll(6);
            let start = dice.board(least);
            sound(&start);
            let section = start[dice.roll(start.len())].section;
            let was = start.iter().find(|card| card.section == section).unwrap();
            assert_eq!(moved(&start, section, was.x, was.y), start);

            let after = moved(&start, section, dice.roll(14), dice.roll(30));
            sound(&after);
            assert_eq!(cells(&again(&after)), cells(&after));
            for card in &after {
                let before = start.iter().find(|other| other.section == card.section);
                let before = before.unwrap();
                assert_eq!((card.wide, card.tall), (before.wide, before.tall));
            }

            let size = (dice.roll(15), dice.roll(12));
            let left = was.grows_left() && dice.roll(2) == 0;
            let after = sized(&start, section, size, left, least);
            sound(&after);
            assert_eq!(cells(&again(&after)), cells(&after));
            assert!(after.iter().all(|card| card.wide >= least), "{after:?}");
            let now = after.iter().find(|card| card.section == section).unwrap();
            if left {
                assert_eq!(now.right(), was.right());
            } else {
                assert_eq!(now.x, was.x);
            }
            let same = sized(&start, section, (was.wide, was.tall), left, least);
            assert_eq!(cells(&same), cells(&start));

            let narrow = 1 + dice.roll(12);
            let fits = fitted(start.clone(), narrow);
            sound(&fits);
            assert!(fits.iter().all(|card| card.wide >= narrow), "{fits:?}");
            assert_eq!(fits.len(), start.len());
        }
    }

    #[test]
    fn every_step_changes_something_and_leads_back_to_an_end() {
        let mut dice = Dice(0x0c7a_9e55);
        for _ in 0..4_000 {
            let mut cards = dice.board(2);
            let section = cards[dice.roll(cards.len())].section;
            let way = Way::ALL[dice.roll(4)];
            for step in 0.. {
                assert!(step < 24, "{way:?} never ends in {cards:?}");
                let Some((x, y)) = stepped(&cards, section, way) else {
                    break;
                };
                let next = moved(&cards, section, x, y);
                sound(&next);
                assert_ne!(cells(&next), cells(&cards));
                cards = next;
            }
        }
    }

    #[test]
    fn sections_beside_a_moved_one_step_aside() {
        let place = |section, x, wide, tall| Place {
            section,
            x,
            wide,
            tall: Some(tall),
        };
        let start = laid(
            &[
                place(Section::Favourites, 0, 8, 6),
                place(Section::Health, 8, 4, 8),
                place(Section::Recent, 0, 8, 5),
                place(Section::Folders, 8, 4, 3),
            ],
            |_, _, asked| asked.unwrap(),
        );
        let (x, y) = stepped(&start, Section::Health, Way::Left).unwrap();
        assert_eq!((x, y), (0, 0));
        let after = moved(&start, Section::Health, x, y);
        assert_eq!(
            cells(&after),
            [
                (Section::Health, 0, 0, 4, 8),
                (Section::Favourites, 4, 0, 8, 6),
                (Section::Recent, 4, 6, 8, 5),
                (Section::Folders, 0, 8, 4, 3),
            ]
        );
        let grown = sized(&start, Section::Favourites, (9, 6), false, 2);
        assert_eq!(
            cells(&grown)[..2],
            [
                (Section::Favourites, 0, 0, 9, 6),
                (Section::Health, 9, 0, 3, 8)
            ]
        );
    }

    #[test]
    fn a_saved_place_returns_and_a_damaged_one_is_ignored() {
        for width in Width::ALL {
            for tall in [None, Some(1), Some(TALLEST)] {
                let place = Place {
                    section: Section::Favourites,
                    x: 3,
                    wide: 9,
                    tall,
                };
                let word = written(width, &place).unwrap();
                assert!(word.len() <= 24, "{word}");
                assert!(word.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'));
                assert_eq!(read(&word), Some((width, place)));
            }
        }
        for word in [
            "",
            "wide",
            "wide-",
            "wide-recent",
            "wide-recent-",
            "wide-recent-a",
            "wide-recent-aa",
            "wide-recent-bm",
            "wide-recent-acz",
            "wide-recent-aca",
            "wide-recent-accc",
            "wide-weather-ac",
            "huge-recent-ac",
            "wide-recent-aC",
            "wide-recent-a-c",
            "recent",
            "-recent",
            "wide--ac",
        ] {
            assert_eq!(read(word), None, "{word}");
        }
    }
}
