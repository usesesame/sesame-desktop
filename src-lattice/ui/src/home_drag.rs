use super::*;
use crate::hop::{self, Spot};
use crate::vault::board::{COLUMNS, Card, STEP, Sheet};
use latticeui::platform::Button;
use latticeui::view::Action;

const FIRM: f32 = 0.62;
const TRAVELLED: f32 = 4.;
const REM: f32 = 16.;
const GIVE: f32 = 24.;

#[derive(Default)]
pub(super) struct HomeDrag {
    pointer: Option<(f32, f32)>,
    held: Option<Held>,
    travelled: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Hold {
    Move,
    Size { leftwards: bool },
}

#[derive(Clone)]
pub(super) struct Held {
    touch: Option<i32>,
    hold: Hold,
    from: (f32, f32),
    spot: Spot,
    least: (f32, f32),
    board: Spot,
    cell: (usize, usize),
    start: Rc<[Card]>,
    pub section: HomeSection,
    pub pointer: (f32, f32),
}

fn within(at: f32, low: f32, high: f32) -> f32 {
    let give = |past: f32| GIVE * past / (past + GIVE);
    if at < low {
        low - give(low - at)
    } else if at > high {
        high + give(at - high)
    } else {
        at
    }
}

impl Held {
    pub fn spot(&self, (x, y): (f32, f32)) -> Spot {
        let (across, down) = (x - self.from.0, y - self.from.1);
        let (least_wide, least_tall) = self.least;
        let (from, board) = (self.spot, self.board);
        let (right, bottom) = (board.x + board.width, board.y + board.height);
        match self.hold {
            Hold::Move => Spot {
                x: within(from.x + across, board.x, right - from.width),
                y: within(from.y + down, board.y, bottom),
                ..from
            },
            Hold::Size { leftwards } => {
                let grown = if leftwards { -across } else { across };
                let room = if leftwards {
                    from.x + from.width - board.x
                } else {
                    right - from.x
                };
                let width = within(from.width + grown, least_wide, room.max(least_wide));
                let x = if leftwards {
                    from.x + from.width - width
                } else {
                    from.x
                };
                Spot {
                    x,
                    width,
                    y: from.y,
                    height: within(from.height + down, least_tall, f32::MAX),
                }
            }
        }
    }
}

impl HomeDrag {
    pub fn holds(&self, section: HomeSection) -> bool {
        self.held
            .as_ref()
            .is_some_and(|held| held.section == section)
    }

    pub fn sizes(&self, section: HomeSection) -> bool {
        self.held
            .as_ref()
            .is_some_and(|held| held.section == section && held.hold != Hold::Move)
    }

    pub fn held(&self) -> Option<&Held> {
        self.held.as_ref()
    }

    pub fn start(&self) -> Option<Rc<[Card]>> {
        self.held.as_ref().map(|held| held.start.clone())
    }

    pub fn travelled(&self) -> bool {
        self.travelled
    }
}

pub(super) fn follow<M: TextMeasure>(rt: &mut Runtime<Desktop, M>, event: &Event) -> Option<Reply> {
    if !rt.program.home.editing {
        rt.program.home_drag.held = None;
    }
    let left = |down: bool| matches!(event, Event::PointerButton { button: Button::Left, pressed } if *pressed == down);
    match *event {
        Event::PointerMoved { x, y } => {
            rt.program.home_drag.pointer = Some((x, y));
            drag(rt, None, x, y)
        }
        Event::TouchMoved { id, x, y } => drag(rt, Some(id), x, y),
        Event::TouchDown { id, x, y } => grab(rt, Some(id), x, y),
        _ if left(true) => {
            let (x, y) = rt.program.home_drag.pointer?;
            grab(rt, None, x, y)
        }
        _ if left(false) => release(rt, None),
        Event::TouchUp { id } => release(rt, Some(id)),
        Event::TouchCancel | Event::Focus(false) => {
            let touch = rt.program.home_drag.held.as_ref()?.touch;
            release(rt, touch)
        }
        _ => None,
    }
}

fn gripped<M: TextMeasure>(
    rt: &Runtime<Desktop, M>,
    x: f32,
    y: f32,
) -> Option<(HomeSection, Hold)> {
    let view = rt.view();
    let hit = view.hit_test(x, y)?;
    let mut hold = None;
    for node in std::iter::once(hit).chain(view.doc.ancestors(hit)) {
        let Some(element) = view.doc.element(node) else {
            continue;
        };
        if element.has_class("home-grip") || element.has_class("home-dots") {
            hold = Some(Hold::Move);
        } else if element.has_class("home-size") {
            let leftwards = element.has_class("left");
            hold = Some(Hold::Size { leftwards });
        }
        if let Some(id) = element.get_attr("data-section") {
            return HomeSection::named(id).zip(hold);
        }
    }
    None
}

fn on_page<M: TextMeasure>(
    rt: &Runtime<Desktop, M>,
    section: HomeSection,
    pointer: (f32, f32),
) -> Option<(f32, f32)> {
    let slot = input::node(rt, &format!("home-slot-{}", section.id()))?;
    hop::on_page(rt.view(), slot, pointer)
}

fn grab<M: TextMeasure>(
    rt: &mut Runtime<Desktop, M>,
    touch: Option<i32>,
    x: f32,
    y: f32,
) -> Option<Reply> {
    if !rt.program.home.editing || rt.program.home_drag.held.is_some() {
        return None;
    }
    let (section, hold) = gripped(rt, x, y)?;
    let spot = rt.program.hops.shown(section, rt.view().clock())?;
    let from = on_page(rt, section, (x, y))?;
    let plan = rt.program.plan();
    let card = *plan.cards.iter().find(|card| card.section == section)?;
    let grid = Grid::new(rt, &plan.sheet)?;
    let cell = match hold {
        Hold::Move => (card.x, card.y),
        Hold::Size { .. } => (card.wide, card.tall),
    };
    rt.program.home_drag.travelled = false;
    rt.program.home_drag.held = Some(Held {
        touch,
        hold,
        from,
        spot,
        least: (
            plan.sheet.across(plan.sheet.least()) * grid.rem,
            plan.sheet.down(1) * grid.rem,
        ),
        board: rt.program.hops.board()?,
        cell,
        start: plan.cards.into(),
        section,
        pointer: (x, y),
    });
    tell(rt, section, "hold")
}

struct Grid {
    rem: f32,
    gap: f32,
    left: f32,
    top: f32,
    across: f32,
}

impl Grid {
    fn new<M: TextMeasure>(rt: &Runtime<Desktop, M>, sheet: &Sheet) -> Option<Self> {
        let board = rt.program.hops.board()?;
        let rem = REM * rt.program.scale;
        let gap = sheet.gap * rem;
        Some(Self {
            rem,
            gap,
            left: board.x,
            top: board.y,
            across: (board.width + gap) / COLUMNS as f32,
        })
    }

    fn cell(&self, held: &Held, spot: Spot) -> (usize, usize) {
        let down = STEP * self.rem;
        let (across, along) = match held.hold {
            Hold::Move => (
                (spot.x - self.left) / self.across,
                (spot.y - self.top) / down,
            ),
            Hold::Size { .. } => (
                (spot.width + self.gap) / self.across,
                (spot.height + self.gap) / down,
            ),
        };
        let firm = |now: f32, was: usize| {
            if (now - was as f32).abs() < FIRM {
                was
            } else {
                now.round().max(0.) as usize
            }
        };
        let end = held.start.iter().map(Card::bottom).max().unwrap_or(0);
        let (x, y) = (firm(across, held.cell.0), firm(along, held.cell.1));
        match held.hold {
            Hold::Move => (x.min(COLUMNS - 1), y.min(end)),
            Hold::Size { .. } => (x.min(COLUMNS), y.max(1)),
        }
    }
}

fn drag<M: TextMeasure>(
    rt: &mut Runtime<Desktop, M>,
    touch: Option<i32>,
    x: f32,
    y: f32,
) -> Option<Reply> {
    let held = rt.program.home_drag.held.as_mut()?;
    if held.touch != touch {
        return None;
    }
    held.pointer = (x, y);
    let held = held.clone();
    let moved = Some(Reply {
        redraw: true,
        ..Default::default()
    });
    let at = on_page(rt, held.section, (x, y))?;
    let gone = (at.0 - held.from.0).hypot(at.1 - held.from.1);
    rt.program.home_drag.travelled |= gone > TRAVELLED;
    if rt.program.hops.asked {
        return moved;
    }
    let sheet = rt.program.sheet();
    let cell = Grid::new(rt, &sheet)?.cell(&held, held.spot(at));
    if cell == held.cell {
        return moved;
    }
    if let Some(held) = rt.program.home_drag.held.as_mut() {
        held.cell = cell;
    }
    let what = match held.hold {
        Hold::Move => "move",
        Hold::Size { .. } => "size",
    };
    let words = format!("{what} {} {}", cell.0, cell.1);
    tell(rt, held.section, &words).or(moved)
}

fn release<M: TextMeasure>(rt: &mut Runtime<Desktop, M>, touch: Option<i32>) -> Option<Reply> {
    let held = rt
        .program
        .home_drag
        .held
        .take_if(|held| held.touch == touch)?;
    tell(rt, held.section, "drop")
}

fn tell<M: TextMeasure>(
    rt: &mut Runtime<Desktop, M>,
    section: HomeSection,
    words: &str,
) -> Option<Reply> {
    let target = input::node(rt, &format!("home-slot-{}", section.id()))?;
    let mut value = Secret::with_capacity(words.len());
    value.push_str(words);
    let mut reply = rt.apply(vec![Action::Input { target, value }]);
    reply.redraw = true;
    Some(reply)
}
