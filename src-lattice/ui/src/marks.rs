use super::*;
use latticeui::dom::{Document, NodeId, NodeRef};

const SETTLED: &str = "data-settled";

struct Mark {
    node: NodeRef,
    attr: Option<(&'static str, &'static str)>,
    css: String,
}

pub fn settle<M: TextMeasure>(rt: &mut Runtime<Desktop, M>) {
    hop::restore(rt);
    flow::restore(rt);
    selection::place_markers(rt);
    flow::settle(rt);
    hop::settle(rt);
}

fn inline_style(doc: &Document, node: NodeId) -> &str {
    doc.element(node)
        .and_then(|element| element.inline_style.as_deref())
        .unwrap_or_default()
}

pub(super) struct Marks {
    opens: String,
    closes: String,
    held: Vec<Mark>,
    settled: Vec<NodeRef>,
}

impl Marks {
    pub fn new(ours: &str) -> Self {
        Self {
            opens: format!("/*{ours}*/"),
            closes: format!("/*{ours} ends*/"),
            held: Vec::new(),
            settled: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    pub fn holds(&self, doc: &Document, node: NodeId) -> bool {
        let handle = doc.handle(node);
        self.held.iter().any(|mark| Some(mark.node) == handle)
    }

    pub fn set(
        &mut self,
        doc: &mut Document,
        node: NodeId,
        attr: Option<(&'static str, &'static str)>,
        css: String,
    ) {
        let Some(handle) = doc.handle(node) else {
            return;
        };
        let mark = Mark {
            node: handle,
            attr,
            css,
        };
        self.write(doc, node, &mark);
        match self.held.iter_mut().find(|known| known.node == handle) {
            Some(known) => *known = mark,
            None => self.held.push(mark),
        }
    }

    pub fn settle(&mut self, doc: &mut Document, node: NodeId) {
        doc.set_attr(node, SETTLED, Some(""));
        if let Some(handle) = doc.handle(node)
            && !self.settled.contains(&handle)
        {
            self.settled.push(handle);
        }
    }

    pub fn restore(&mut self, doc: &mut Document) {
        self.held.retain(|mark| doc.resolve(mark.node).is_some());
        self.settled.retain(|&node| doc.resolve(node).is_some());
        for mark in &self.held {
            if let Some(node) = doc.resolve(mark.node) {
                self.write(doc, node, mark);
            }
        }
        for &handle in &self.settled {
            if let Some(node) = doc.resolve(handle) {
                doc.set_attr(node, SETTLED, Some(""));
            }
        }
    }

    pub fn clear(&mut self, doc: &mut Document) -> Vec<NodeId> {
        let mut freed = Vec::new();
        for mark in std::mem::take(&mut self.held) {
            let Some(node) = doc.resolve(mark.node) else {
                continue;
            };
            if let Some((name, _)) = mark.attr {
                doc.set_attr(node, name, None);
            }
            let own = self.own_style(doc, node);
            doc.set_inline_style(node, (!own.is_empty()).then_some(&own));
            freed.push(node);
        }
        freed
    }

    fn own_style(&self, doc: &Document, node: NodeId) -> String {
        let style = inline_style(doc, node);
        let Some((before, ours)) = style.split_once(&self.opens) else {
            return style.to_owned();
        };
        let after = ours.split_once(&self.closes).map_or("", |(_, after)| after);
        format!("{before}{after}")
    }

    fn write(&self, doc: &mut Document, node: NodeId, mark: &Mark) {
        if let Some((name, value)) = mark.attr {
            doc.set_attr(node, name, Some(value));
        }
        let ours = if mark.css.is_empty() {
            String::new()
        } else {
            format!("{}{}{}", self.opens, mark.css, self.closes)
        };
        if !ours.is_empty() && inline_style(doc, node).contains(&ours) {
            return;
        }
        let mut style = self.own_style(doc, node);
        if !ours.is_empty() && !style.is_empty() && !style.ends_with([';', '/']) {
            style.push(';');
        }
        style += &ours;
        doc.set_inline_style(node, (!style.is_empty()).then_some(&style));
    }
}
