use super::*;
use crate::home_drag::Held;
use crate::marks::Marks;
use latticeui::{
    dom::{Document, NodeId},
    motion::timing::Easing,
    view::View,
};

pub(super) const LASTS: f64 = 0.46;
const GLIDE: Easing = Easing::Bezier(0.22, 1., 0.36, 1.);
const NOTICED: f32 = 0.5;
const STILL: &str = "animation:none !important;";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Spot {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Spot {
    fn between(self, rest: Self, done: f32) -> Self {
        let mix = |from: f32, to: f32| from + (to - from) * done;
        Self {
            x: mix(self.x, rest.x),
            y: mix(self.y, rest.y),
            width: mix(self.width, rest.width),
            height: mix(self.height, rest.height),
        }
    }

    fn moved(self, other: Self) -> bool {
        (self.x - other.x).abs() > NOTICED || (self.y - other.y).abs() > NOTICED
    }

    fn wider(self, other: Self) -> bool {
        (self.width - other.width).abs() > NOTICED
    }

    fn taller(self, other: Self) -> bool {
        (self.height - other.height).abs() > NOTICED
    }
}

struct Slot {
    section: HomeSection,
    node: NodeId,
    area: String,
}

#[derive(Clone, Copy)]
struct Place {
    section: HomeSection,
    rest: Spot,
    from: Option<Spot>,
}

struct Change {
    order: Vec<(HomeSection, String)>,
    seen: Vec<(HomeSection, Spot)>,
    dropped: Option<HomeSection>,
    rests: bool,
    travels: bool,
}

pub(super) struct Hops {
    pub asked: bool,
    pub lead: Option<HomeSection>,
    editing: bool,
    order: Vec<(HomeSection, String)>,
    places: Vec<Place>,
    board: Option<Spot>,
    marks: Marks,
    stills: Marks,
    page: Marks,
    pinned: f32,
    tail: f32,
    carried: Option<(HomeSection, Spot)>,
    change: Option<Change>,
    started: f64,
    moving: bool,
    turn: bool,
}

impl Default for Hops {
    fn default() -> Self {
        Self {
            asked: true,
            lead: None,
            editing: false,
            order: Vec::new(),
            places: Vec::new(),
            board: None,
            marks: Marks::new("hop"),
            stills: Marks::new("still"),
            page: Marks::new("hop"),
            pinned: 0.,
            tail: 0.,
            carried: None,
            change: None,
            started: 0.,
            moving: false,
            turn: false,
        }
    }
}

fn slots(doc: &Document) -> Vec<Slot> {
    doc.descendants(doc.root())
        .into_iter()
        .filter_map(|node| {
            let element = doc.element(node)?;
            let section = HomeSection::named(element.get_attr("data-section")?)?;
            let area = element.get_attr("data-area").unwrap_or_default();
            Some(Slot {
                section,
                node,
                area: area.to_owned(),
            })
        })
        .collect()
}

fn page(doc: &Document, slot: NodeId) -> Option<NodeId> {
    doc.ancestors(slot).find(|&up| {
        doc.element(up)
            .is_some_and(|element| element.has_class("idle-content"))
    })
}

fn measured<M: TextMeasure>(view: &View<M>, slots: &[Slot]) -> Vec<Place> {
    let Some(layout) = view.frame().map(|frame| &frame.layout) else {
        return Vec::new();
    };
    slots
        .iter()
        .filter_map(|slot| {
            let within = layout.get(page(&view.doc, slot.node)?)?.border_box;
            let area = layout.get(slot.node)?.border_box;
            Some(Place {
                section: slot.section,
                rest: Spot {
                    x: area.x - within.x,
                    y: area.y - within.y,
                    width: area.width,
                    height: area.height,
                },
                from: None,
            })
        })
        .collect()
}

fn measured_board<M: TextMeasure>(view: &View<M>, slots: &[Slot]) -> Option<Spot> {
    let layout = &view.frame()?.layout;
    let slot = slots.first()?.node;
    let board = view.doc.ancestors(slot).next()?;
    let within = layout.get(page(&view.doc, slot)?)?.border_box;
    let area = layout.get(board)?.border_box;
    Some(Spot {
        x: area.x - within.x,
        y: area.y - within.y,
        width: area.width,
        height: area.height,
    })
}

pub(super) fn on_page<M: TextMeasure>(
    view: &View<M>,
    slot: NodeId,
    (x, y): (f32, f32),
) -> Option<(f32, f32)> {
    let within = view.frame()?.layout.get(page(&view.doc, slot)?)?.border_box;
    let scrolled = view.doc.ancestors(slot).fold((0., 0.), |sum, up| {
        let by = view.scroll_offset(up);
        (sum.0 + by.0, sum.1 + by.1)
    });
    Some((x + scrolled.0 - within.x, y + scrolled.1 - within.y))
}

impl Hops {
    fn at(&self, now: f64, place: &Place) -> Spot {
        let done = ((now - self.started) / LASTS).clamp(0., 1.);
        match place.from {
            Some(from) if self.moving => from.between(place.rest, GLIDE.eval(done, false) as f32),
            _ => place.rest,
        }
    }

    pub fn shown(&self, section: HomeSection, now: f64) -> Option<Spot> {
        let place = self.places.iter().find(|place| place.section == section)?;
        Some(self.at(now, place))
    }

    pub fn board(&self) -> Option<Spot> {
        self.board
    }

    pub fn rest(&self, section: HomeSection) -> Option<Spot> {
        let place = self.places.iter().find(|place| place.section == section)?;
        Some(place.rest)
    }

    fn seen(&self, now: f64) -> Vec<(HomeSection, Spot)> {
        self.places
            .iter()
            .map(|place| {
                let carried = self.carried.filter(|(held, _)| *held == place.section);
                let spot = carried.map_or_else(|| self.at(now, place), |(_, spot)| spot);
                (place.section, spot)
            })
            .collect()
    }

    fn hold_page<M: TextMeasure>(
        &mut self,
        view: &mut View<M>,
        slots: &[Slot],
        held: bool,
        travels: bool,
    ) {
        let measured = slots.first().and_then(|slot| {
            let layout = &view.frame()?.layout;
            let page = page(&view.doc, slot.node)?;
            let ups = view.doc.ancestors(slot.node);
            let cards = ups.take_while(|&up| up != page).last()?;
            let (whole, cards) = (layout.get(page)?.border_box, layout.get(cards)?.border_box);
            Some((page, whole.height, cards.y + cards.height - whole.y))
        });
        let Some((page, height, filled)) = measured else {
            self.page.clear(&mut view.doc);
            return;
        };
        if self.page.is_empty() {
            self.tail = height - filled;
            self.pinned = height;
        }
        let natural = filled + self.tail;
        let css = if held {
            self.pinned = self.pinned.max(natural);
            format!("min-height:{}px;", self.pinned)
        } else if travels && self.pinned > natural + NOTICED {
            let turn = if self.turn { "b" } else { "a" };
            let from = std::mem::replace(&mut self.pinned, natural);
            format!(
                "--hop-from:{from}px;--hop-to:{natural}px;animation:hop-tall-{turn} {LASTS}s var(--glide) both;"
            )
        } else if self.editing {
            self.pinned = natural;
            format!("min-height:{natural}px;")
        } else {
            self.page.clear(&mut view.doc);
            return;
        };
        self.page.set(&mut view.doc, page, None, css);
    }

    fn clear(&mut self, doc: &mut Document) {
        self.marks.clear(doc);
        self.moving = false;
    }

    fn start(
        &mut self,
        doc: &mut Document,
        slots: &[Slot],
        seen: &[(HomeSection, Spot)],
        held: Option<HomeSection>,
        above: Option<HomeSection>,
    ) {
        self.turn = !self.turn;
        let turn = if self.turn { "b" } else { "a" };
        let lead = self.lead.take();
        for slot in slots {
            let known = seen.iter().find(|(section, _)| *section == slot.section);
            let place = self
                .places
                .iter_mut()
                .find(|place| place.section == slot.section);
            let (Some(&(_, from)), Some(place)) = (known, place) else {
                continue;
            };
            place.from = Some(from);
            let rest = place.rest;
            let parts: Vec<_> = doc
                .element_children(slot.node)
                .filter(|&part| {
                    doc.element(part)
                        .is_some_and(|element| !element.has_class("home-bar"))
                })
                .collect();
            for &part in &parts {
                self.stills.set(doc, part, None, STILL.to_owned());
            }
            let (moved, wider, taller) = (from.moved(rest), from.wider(rest), from.taller(rest));
            if held == Some(slot.section) || !moved && !wider && !taller {
                continue;
            }
            let mut css = String::new();
            let mut names = Vec::new();
            if moved {
                css += &format!(
                    "transform:translate({}px,{}px);",
                    from.x - rest.x,
                    from.y - rest.y
                );
                names.push("hop");
            }
            if wider {
                css += &format!("--hop-from:{}px;--hop-to:{}px;", from.width, rest.width);
                names.push("hop-wide");
            }
            if wider || taller {
                css += &format!("flex:none;min-height:0;height:{}px;", rest.height);
            }
            if above == Some(slot.section) || lead == Some(slot.section) {
                css += "z-index:4;";
            }
            if !names.is_empty() {
                let runs = names
                    .iter()
                    .map(|name| format!("{name}-{turn} {LASTS}s var(--glide) both"))
                    .collect::<Vec<_>>()
                    .join(",");
                css += &format!("animation:{runs};");
            }
            let lifted = (lead == Some(slot.section)).then_some(("data-lead", ""));
            self.marks.set(doc, slot.node, lifted, css);
            if taller {
                let grow = format!(
                    "--hop-from:{}px;--hop-to:{}px;animation:hop-tall-{turn} {LASTS}s var(--glide) both !important;",
                    from.height, rest.height
                );
                let children: Vec<_> = doc.element_children(slot.node).collect();
                for part in children {
                    let more = if parts.contains(&part) {
                        "flex:none;min-height:0;overflow:hidden;"
                    } else {
                        ""
                    };
                    self.marks.set(doc, part, None, format!("{more}{grow}"));
                }
            }
        }
    }
}

fn held<M: TextMeasure>(rt: &Runtime<Desktop, M>) -> Option<Held> {
    let editing = rt.program.home.editing;
    rt.program.home_drag.held().filter(|_| editing).cloned()
}

pub fn restore<M: TextMeasure>(rt: &mut Runtime<Desktop, M>) {
    let now = rt.view().clock();
    let editing = rt.program.home.editing;
    let held = held(rt);
    let mut hops = std::mem::take(&mut rt.program.hops);
    let asked = std::mem::take(&mut hops.asked);
    let ended = hops.moving && now >= hops.started + LASTS;
    let dropped = hops
        .carried
        .map(|(section, _)| section)
        .filter(|&section| held.as_ref().is_none_or(|held| held.section != section));
    if asked || ended || dropped.is_some() {
        let view = rt.view_mut();
        let still = view.stylist.env.reduced_motion;
        let doc = &mut view.doc;
        let order: Vec<_> = slots(doc)
            .into_iter()
            .map(|slot| (slot.section, slot.area))
            .collect();
        let reordered = (editing || hops.editing)
            && !hops.order.is_empty()
            && !order.is_empty()
            && order != hops.order;
        let travels = !still && (reordered || dropped.is_some());
        let rests = travels || ended || !hops.moving;
        let seen = hops.seen(now);
        if rests {
            hops.clear(doc);
            hops.carried = hops.carried.filter(|_| dropped.is_none());
        }
        hops.stills.restore(doc);
        hops.marks.restore(doc);
        hops.page.restore(doc);
        hops.change = Some(Change {
            order,
            seen,
            dropped,
            rests,
            travels,
        });
    }
    rt.program.hops = hops;
}

pub fn settle<M: TextMeasure>(rt: &mut Runtime<Desktop, M>) {
    let now = rt.view().clock();
    let editing = rt.program.home.editing;
    let held = held(rt);
    if rt.program.hops.change.is_none() && held.is_none() {
        return;
    }
    let mut hops = std::mem::take(&mut rt.program.hops);
    let view = rt.view_mut();
    let slots = slots(&view.doc);
    if let Some(change) = hops.change.take() {
        if change.rests {
            if view.update().is_err() {
                rt.program.hops = Hops::default();
                return;
            }
            hops.places = measured(view, &slots);
            hops.board = measured_board(view, &slots);
            if change.travels {
                let holding = held.as_ref().map(|held| held.section);
                hops.start(&mut view.doc, &slots, &change.seen, holding, change.dropped);
                hops.started = now;
                hops.moving = true;
            }
            hops.editing = editing;
            hops.hold_page(view, &slots, held.is_some(), change.travels);
        }
        hops.lead = None;
        hops.order = change.order;
        hops.editing = editing;
    }
    if let Some(held) = held
        && let Some(slot) = slots.iter().find(|slot| slot.section == held.section)
        && let Some(rest) = hops.rest(held.section)
        && let Some(pointer) = on_page(view, slot.node, held.pointer)
    {
        let spot = held.spot(pointer);
        let css = format!(
            "flex:none;min-height:0;height:{}px;transform:translate({}px,{}px);",
            rest.height,
            spot.x - rest.x,
            spot.y - rest.y
        );
        hops.marks.set(&mut view.doc, slot.node, None, css);
        let whole = format!(
            "position:absolute;top:0;left:0;flex:none;width:{}px;height:{}px;",
            spot.width, spot.height
        );
        let children: Vec<_> = view.doc.element_children(slot.node).collect();
        for part in children {
            hops.marks.set(&mut view.doc, part, None, whole.clone());
        }
        hops.carried = Some((held.section, spot));
    }
    rt.program.hops = hops;
}
