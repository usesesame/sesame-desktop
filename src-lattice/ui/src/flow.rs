use super::*;
use crate::marks::Marks;
use latticeui::dom::{Document, NodeId, NodeRef};
use latticeui::view::View;
use std::collections::HashMap;

const BOXES: [&str; 10] = [
    "settings-groups",
    "settings-list",
    "settings-group",
    "history-groups",
    "history-group",
    "history-list",
    "authenticator-results",
    "workflow-form",
    "workflow-field",
    "settings-row-expandable",
];
const LASTS: f64 = 0.36;
const ROW_LASTS: f64 = 0.5;
const ROW_WAIT: f64 = 0.018;
const LAST_ROW_WAIT: usize = 14;
const PICK_LASTS: f64 = 0.42;
const PICK_WAIT: f64 = 0.018;
const PICK_BEHIND: f64 = 0.07;

struct Seen {
    height: f32,
    children: Vec<(NodeRef, f32)>,
}

pub(super) struct Flow {
    pub asked: bool,
    seen: HashMap<NodeRef, Seen>,
    list: Option<NodeRef>,
    picking: bool,
    picked: Marks,
    picked_until: f64,
    marked: Marks,
    reveals: HashMap<NodeRef, f32>,
    until: f64,
    turn: bool,
}

impl Default for Flow {
    fn default() -> Self {
        Self {
            asked: true,
            seen: HashMap::new(),
            list: None,
            picking: false,
            picked: Marks::new("flow"),
            reveals: HashMap::new(),
            picked_until: 0.0,
            marked: Marks::new("flow"),
            until: 0.0,
            turn: false,
        }
    }
}

struct Change {
    node: NodeId,
    from: f32,
    before: Vec<(NodeRef, f32)>,
}

fn boxes(doc: &Document) -> Vec<NodeId> {
    with_class(doc, doc.root(), &BOXES)
}

fn with_class(doc: &Document, within: NodeId, names: &[&str]) -> Vec<NodeId> {
    doc.descendants(within)
        .into_iter()
        .filter(|&node| {
            doc.element(node)
                .is_some_and(|e| names.iter().any(|name| e.has_class(name)))
        })
        .collect()
}

fn children(doc: &Document, node: NodeId) -> Vec<NodeRef> {
    doc.element_children(node)
        .filter_map(|child| doc.handle(child))
        .collect()
}

fn measured<M: TextMeasure>(view: &View<M>, node: NodeId) -> Option<Seen> {
    let layout = &view.frame()?.layout;
    let area = layout.get(node)?.border_box;
    let children = children(&view.doc, node)
        .into_iter()
        .filter_map(|child| {
            let at = layout.get(view.doc.resolve(child)?)?.border_box;
            Some((child, at.y - area.y))
        })
        .collect();
    Some(Seen {
        height: area.height,
        children,
    })
}

fn inside_height<M: TextMeasure>(view: &View<M>, node: NodeId) -> Option<f32> {
    let inside = view.doc.element_children(node).next()?;
    Some(view.frame()?.layout.get(inside)?.border_box.height)
}

impl Flow {
    fn restore(&mut self, doc: &mut Document) {
        self.reveals.retain(|&node, _| doc.resolve(node).is_some());
        for (&handle, height) in &self.reveals {
            if let Some(node) = doc.resolve(handle) {
                doc.set_inline_style(node, Some(&format!("--reveal:{height}px;")));
            }
        }
        self.marked.restore(doc);
        self.picked.restore(doc);
    }

    fn measure_reveals<M: TextMeasure>(&mut self, view: &mut View<M>) -> bool {
        let mut changed = false;
        for node in with_class(&view.doc, view.doc.root(), &["reveal"]) {
            if let (Some(handle), Some(height)) = (view.doc.handle(node), inside_height(view, node))
            {
                changed |= self.reveals.insert(handle, height) != Some(height);
            }
        }
        if changed {
            self.restore(&mut view.doc);
        }
        changed
    }

    fn clear(&mut self, doc: &mut Document) {
        for node in self.marked.clear(doc) {
            self.marked.settle(doc, node);
        }
    }

    fn mark(&mut self, doc: &mut Document, node: NodeId, name: &'static str, vars: String) {
        if !self.marked.holds(doc, node) {
            let turn = if self.turn { "b" } else { "a" };
            self.marked.set(doc, node, Some((name, turn)), vars);
        }
    }

    fn changes<M: TextMeasure>(&self, view: &View<M>, moving: bool) -> Vec<Change> {
        boxes(&view.doc)
            .into_iter()
            .filter_map(|node| {
                let seen = self.seen.get(&view.doc.handle(node)?)?;
                let now = children(&view.doc, node);
                let same = now.len() == seen.children.len()
                    && now.iter().zip(&seen.children).all(|(a, (b, _))| a == b);
                if same {
                    return None;
                }
                let shown = view.frame()?.layout.get(node)?.border_box.height;
                Some(Change {
                    node,
                    from: if moving { shown } else { seen.height },
                    before: seen.children.clone(),
                })
            })
            .collect()
    }

    fn animate<M: TextMeasure>(&mut self, view: &mut View<M>, change: Change) {
        let Some(after) = measured(view, change.node) else {
            return;
        };
        let to = after.height;
        if (change.from - to).abs() > 0.5 {
            let vars = format!("--flow-from:{}px;--flow-to:{to}px;", change.from);
            self.mark(&mut view.doc, change.node, "data-flow", vars);
        }
        for (child, y) in after.children {
            let Some(node) = view.doc.resolve(child) else {
                continue;
            };
            match change.before.iter().find(|(known, _)| *known == child) {
                None => self.mark(&mut view.doc, node, "data-fresh", String::new()),
                Some((_, was)) if (was - y).abs() > 0.5 => {
                    let vars = format!("--flow-by:{}px;", was - y);
                    self.mark(&mut view.doc, node, "data-slide", vars);
                }
                Some(_) => {}
            }
        }
    }

    fn enter_rows(&mut self, doc: &mut Document) -> bool {
        let list = doc
            .descendants(doc.root())
            .into_iter()
            .find(|&node| doc.element(node).is_some_and(|e| e.has_class("entry-list")));
        let handle = list.and_then(|node| doc.handle(node));
        if self.list == handle {
            return false;
        }
        self.list = handle;
        let Some(list) = list else {
            return false;
        };
        let rows = with_class(doc, list, &["entry-row"]);
        for (i, row) in rows.iter().enumerate() {
            let wait = i.min(LAST_ROW_WAIT) as f64 * ROW_WAIT;
            self.mark(doc, *row, "data-enter", format!("--flow-wait:{wait:.3}s;"));
        }
        !rows.is_empty()
    }

    fn pick_rows(&mut self, doc: &mut Document, wide: bool, now: f64) {
        self.picked.clear(doc);
        let turn = if self.picking { "in" } else { "out" };
        let rows = with_class(doc, doc.root(), &["entry-row"]);
        for (i, row) in rows.iter().enumerate() {
            let wait = i.min(LAST_ROW_WAIT) as f64 * PICK_WAIT;
            let behind = if self.picking { PICK_BEHIND } else { 0. };
            let vars = format!("--flow-wait:{wait:.3}s;--flow-late:{:.3}s;", wait + behind);
            self.picked.set(doc, *row, Some(("data-pick", turn)), vars);
        }
        let parts = with_class(doc, doc.root(), &["list-heading", "list-tools"]);
        for part in parts.into_iter().filter(|_| wide) {
            self.picked
                .set(doc, part, Some(("data-pick", turn)), String::new());
        }
        self.picked_until = now + PICK_LASTS + PICK_BEHIND + PICK_WAIT * LAST_ROW_WAIT as f64;
    }
}

pub fn restore<M: TextMeasure>(rt: &mut Runtime<Desktop, M>) {
    if rt.program.flow.asked && !rt.program.list.pinned_list {
        let mut flow = std::mem::take(&mut rt.program.flow);
        flow.restore(&mut rt.view_mut().doc);
        rt.program.flow = flow;
    }
}

pub fn settle<M: TextMeasure>(rt: &mut Runtime<Desktop, M>) {
    let now = rt.view().clock();
    let waiting = !rt.program.flow.marked.is_empty() && now >= rt.program.flow.until;
    let picked = !rt.program.flow.picked.is_empty() && now >= rt.program.flow.picked_until;
    if !rt.program.flow.asked && !waiting && !picked || rt.program.list.pinned_list {
        return;
    }
    let (wide, picking) = (rt.program.wide, rt.program.bulk.is_some());
    let mut flow = std::mem::take(&mut rt.program.flow);
    let asked = std::mem::take(&mut flow.asked);
    let view = rt.view_mut();
    let still = view.stylist.env.reduced_motion;
    if waiting || still {
        flow.clear(&mut view.doc);
    }
    if picked || still {
        flow.picked.clear(&mut view.doc);
    }
    if std::mem::replace(&mut flow.picking, picking) != picking && !still {
        flow.pick_rows(&mut view.doc, wide, now);
    }
    let fresh = (asked || waiting)
        && view.update().is_ok()
        && (!flow.measure_reveals(view) || view.update().is_ok());
    if fresh && !still {
        let moving = !flow.marked.is_empty();
        let changes = flow.changes(view, moving);
        if !changes.is_empty() {
            flow.clear(&mut view.doc);
            flow.turn = !flow.turn;
        }
        let measured_again = changes.is_empty() || view.update().is_ok();
        if !moving || !changes.is_empty() {
            flow.seen = boxes(&view.doc)
                .into_iter()
                .filter_map(|node| Some((view.doc.handle(node)?, measured(view, node)?)))
                .collect();
        }
        let mut lasts = if changes.is_empty() { 0.0 } else { LASTS };
        if measured_again {
            for change in changes {
                flow.animate(view, change);
            }
        }
        if flow.enter_rows(&mut view.doc) {
            lasts = ROW_LASTS + ROW_WAIT * LAST_ROW_WAIT as f64;
        }
        if lasts > 0.0 {
            flow.until = now + lasts;
        }
    }
    rt.program.flow = flow;
}
