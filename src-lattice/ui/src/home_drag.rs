use super::*;
use crate::hop::{self, Spot};
use latticeui::platform::Button;
use latticeui::view::Action;

const STEADY: f32 = 8.;
const RETURNS: f32 = 28.;

#[derive(Default)]
pub(super) struct HomeDrag {
    pointer: Option<(f32, f32)>,
    held: Option<Held>,
}

#[derive(Clone, Copy)]
struct Passed {
    section: HomeSection,
    at: (f32, f32),
    way: (f32, f32),
}

#[derive(Clone, Copy)]
pub(super) struct Held {
    touch: Option<i32>,
    grip: (f32, f32),
    size: (f32, f32),
    passed: Option<Passed>,
    pub section: HomeSection,
    pub pointer: (f32, f32),
}

impl Held {
    pub fn spot(&self, (x, y): (f32, f32)) -> Spot {
        Spot {
            x: x - self.grip.0,
            y: y - self.grip.1,
            width: self.size.0,
            height: self.size.1,
        }
    }

    fn fitted(&self, (x, y): (f32, f32), slot: Spot) -> Spot {
        Spot {
            x: x - self.grip.0 * slot.width / self.size.0.max(1.),
            y: y - self.grip.1 * slot.height / self.size.1.max(1.),
            ..slot
        }
    }

    fn may_pass(&self, other: HomeSection, way: (f32, f32)) -> bool {
        self.passed.is_none_or(|last| {
            let along = |a: (f32, f32), b: (f32, f32)| a.0 * b.0 + a.1 * b.1;
            let gone = (self.pointer.0 - last.at.0, self.pointer.1 - last.at.1);
            if last.section == other || along(way, last.way) < 0. {
                along(gone, way) >= RETURNS * way.0.hypot(way.1)
            } else {
                gone.0.hypot(gone.1) >= STEADY
            }
        })
    }
}

impl HomeDrag {
    pub fn holds(&self, section: HomeSection) -> bool {
        self.held.is_some_and(|held| held.section == section)
    }

    pub fn held(&self) -> Option<Held> {
        self.held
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
            let touch = rt.program.home_drag.held?.touch;
            release(rt, touch)
        }
        _ => None,
    }
}

fn gripped<M: TextMeasure>(rt: &Runtime<Desktop, M>, x: f32, y: f32) -> Option<HomeSection> {
    let view = rt.view();
    let hit = view.hit_test(x, y)?;
    let mut gripped = false;
    for node in std::iter::once(hit).chain(view.doc.ancestors(hit)) {
        let Some(element) = view.doc.element(node) else {
            continue;
        };
        gripped |= element.has_class("home-grip");
        if let Some(id) = element.get_attr("data-section") {
            return HomeSection::named(id).filter(|_| gripped);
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
    let section = gripped(rt, x, y)?;
    let spot = rt.program.hops.shown(section, rt.view().clock())?;
    let at = on_page(rt, section, (x, y))?;
    rt.program.home_drag.held = Some(Held {
        touch,
        grip: (at.0 - spot.x, at.1 - spot.y),
        size: (spot.width, spot.height),
        passed: None,
        section,
        pointer: (x, y),
    });
    place(rt, section, section)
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
    let held = *held;
    let moved = Some(Reply {
        redraw: true,
        ..Default::default()
    });
    if rt.program.hops.asked {
        return moved;
    }
    let Some((onto, way)) = passed(rt, held).filter(|&(onto, way)| held.may_pass(onto, way)) else {
        return moved;
    };
    if let Some(held) = rt.program.home_drag.held.as_mut() {
        held.passed = Some(Passed {
            section: onto,
            at: (x, y),
            way,
        });
    }
    place(rt, held.section, onto).or(moved)
}

fn passed<M: TextMeasure>(
    rt: &Runtime<Desktop, M>,
    held: Held,
) -> Option<(HomeSection, (f32, f32))> {
    let hops = &rt.program.hops;
    let rest = hops.rest(held.section)?;
    let pointer = on_page(rt, held.section, held.pointer)?;
    let spot = held.fitted(pointer, rest);
    let shared = |a: f32, a_size: f32, b: f32, b_size: f32| {
        ((a + a_size).min(b + b_size) - a.max(b)) / a_size.min(b_size).max(1.)
    };
    let crossed = |at: f32, size: f32, home: f32, other: f32, other_size: f32| {
        let middle = other + other_size / 2.;
        if middle > home + size / 2. {
            at + size >= middle
        } else {
            at <= middle
        }
    };
    let way = |other: &Spot| {
        let across = other.x + other.width / 2. - rest.x - rest.width / 2.;
        let down = other.y + other.height / 2. - rest.y - rest.height / 2.;
        (across, down)
    };
    let aside = |other: &Spot| (other.x + other.width / 2. - pointer.0).abs();
    rt.program
        .neighbours(held.section)
        .into_iter()
        .filter(|&other| other != held.section)
        .filter_map(|other| Some((other, hops.rest(other)?)))
        .filter(|(_, other)| {
            let level = shared(rest.y, rest.height, other.y, other.height) > 0.5;
            if level {
                crossed(spot.x, spot.width, rest.x, other.x, other.width)
                    && shared(spot.y, spot.height, other.y, other.height) > 0.4
            } else {
                crossed(spot.y, spot.height, rest.y, other.y, other.height)
                    && shared(spot.x, spot.width, other.x, other.width) > 0.4
            }
        })
        .max_by(|(_, a), (_, b)| {
            if shared(a.y, a.height, b.y, b.height) > 0.5 && rest.width > a.width + b.width {
                return aside(b).total_cmp(&aside(a));
            }
            let away = |other: &Spot| way(other).0.hypot(way(other).1);
            away(a).total_cmp(&away(b))
        })
        .map(|(other, spot)| (other, way(&spot)))
}

fn release<M: TextMeasure>(rt: &mut Runtime<Desktop, M>, touch: Option<i32>) -> Option<Reply> {
    let held = rt
        .program
        .home_drag
        .held
        .take_if(|held| held.touch == touch)?;
    place(rt, held.section, held.section)
}

fn place<M: TextMeasure>(
    rt: &mut Runtime<Desktop, M>,
    section: HomeSection,
    onto: HomeSection,
) -> Option<Reply> {
    let target = input::node(rt, &format!("home-slot-{}", section.id()))?;
    let mut value = Secret::with_capacity(onto.id().len());
    value.push_str(onto.id());
    let mut reply = rt.apply(vec![Action::Input { target, value }]);
    reply.redraw = true;
    Some(reply)
}
