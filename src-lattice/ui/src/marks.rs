use latticeui::dom::{Document, NodeId, NodeRef};

const SETTLED: &str = "data-settled";

struct Mark {
    node: NodeRef,
    attr: Option<(&'static str, &'static str)>,
    css: String,
}

pub(super) struct Marks {
    ours: &'static str,
    held: Vec<Mark>,
    settled: Vec<NodeRef>,
}

impl Marks {
    pub fn new(ours: &'static str) -> Self {
        Self {
            ours,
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
        let style = doc
            .element(node)
            .and_then(|element| element.inline_style.as_deref())
            .unwrap_or_default();
        let mut own = style[..style.find(self.ours).unwrap_or(style.len())].to_owned();
        if !own.is_empty() && !own.ends_with(';') {
            own.push(';');
        }
        own
    }

    fn write(&self, doc: &mut Document, node: NodeId, mark: &Mark) {
        if let Some((name, value)) = mark.attr {
            doc.set_attr(node, name, Some(value));
        }
        let own = self.own_style(doc, node);
        let style = if mark.css.is_empty() {
            own
        } else {
            format!("{own}{}:1;{}", self.ours, mark.css)
        };
        doc.set_inline_style(node, (!style.is_empty()).then_some(&style));
    }
}
