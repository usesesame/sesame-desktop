use super::*;

pub(super) fn icon(name: &str, size: u32, stroke_width: f32) -> El<Msg> {
    let size = size.to_string();
    let mut svg = el("svg")
        .class("svelte-icon")
        .attr("width", &size)
        .attr("height", &size)
        .attr("viewBox", "0 0 24 24")
        .attr("preserveAspectRatio", "xMidYMid meet")
        .attr("fill", "none")
        .attr("stroke", "currentColor")
        .attr("stroke-width", &stroke_width.to_string())
        .attr("stroke-linecap", "round")
        .attr("stroke-linejoin", "round")
        .attr("aria-hidden", "true")
        .attr("focusable", "false");
    if let Some(graphic) = crate::icons::graphic(name) {
        svg = svg.graphic(graphic);
    }
    svg
}

pub(super) fn entry_avatar(item: &Login, large: bool) -> El<Msg> {
    el("span")
        .class("entry-avatar")
        .class_if("large-entry", large)
        .attr("aria-hidden", "true")
        .child(if item.kind == backend::RecordKind::Login {
            let content = el("span").class("website-icon-content");
            if let Some(image) = &item.icon {
                let size = if large { "32" } else { "22" };
                content.child(
                    el("svg")
                        .attr("width", size)
                        .attr("height", size)
                        .attr("viewBox", "0 0 16 16")
                        .attr("stroke", "none")
                        .graphic(image.clone()),
                )
            } else {
                content.text(vault_text(&item.initials))
            }
        } else {
            icon(item.kind.icon(), if large { 20 } else { 16 }, 1.8)
        })
}

pub(super) fn chevron_down() -> El<Msg> {
    let mut svg = el("svg")
        .class("menu-chevron")
        .attr("viewBox", "0 0 12 12")
        .attr("aria-hidden", "true");
    if let Some(graphic) = crate::icons::graphic("chevron-down") {
        svg = svg.graphic(graphic);
    }
    svg
}

pub(super) fn window_glyph(kind: &str) -> El<Msg> {
    let view = ViewBox::new(0.0, 0.0, 10.0, 10.0).ok();
    let graphic = view.and_then(|v| {
        let g = Graphic::new(v);
        match kind {
            "minimize" => g.path("M2 5h6").ok(),
            "restore" => g.path("M3.5 3.5V1.5H8.5V6.5H6.5M1.5 3.5H6.5V8.5H1.5Z").ok(),
            "maximize" => g
                .with(Shape::rect(2.2, 2.2, 5.6, 5.6, Some(0.4), None).ok()?)
                .ok(),
            _ => g.path("M2.2 2.2 7.8 7.8M7.8 2.2 2.2 7.8").ok(),
        }
    });
    let mut svg = el("svg")
        .attr("viewBox", "0 0 10 10")
        .attr("aria-hidden", "true")
        .attr("focusable", "false");
    if let Some(graphic) = graphic {
        svg = svg.graphic(Arc::new(graphic));
    }
    svg
}

pub(super) fn brand_mark(class: &str) -> El<Msg> {
    let color = |r, g, b| Paint::Color(latticeui::style::value::Rgba::from_u8(r, g, b, 255));
    let graphic=ViewBox::new(0.,0.,512.,512.).ok().and_then(|v|{
        Graphic::new(v).with(Shape::rect(42.,42.,428.,428.,Some(120.),None).ok()?.fill(color(0xeb,0xbf,0x54))).ok()?
            .with(Shape::path("M256 119C302 119 339 156 339 202C339 233 322 260 296 274L327 367C330 378 323 387 312 387H200C189 387 182 378 185 367L216 274C190 260 173 233 173 202C173 156 210 119 256 119Z").ok()?.fill(color(0x23,0x37,0x2a))).ok()?
            .with(Shape::path("M296 274L327 367C330 378 323 387 312 387H200C195 387 191 385 188 382Z").ok()?.fill(color(0x39,0x56,0x42))).ok()?
            .with(Shape::path("M216 274L296 274L188 382Q182 376 185 367Z").ok()?.fill(color(0x2e,0x47,0x35))).ok()
    });
    let mut svg = el("svg")
        .class(class)
        .attr("viewBox", "0 0 512 512")
        .attr("width", "512")
        .attr("height", "512")
        .attr("stroke-width", "16")
        .attr("stroke-linecap", "round")
        .attr("aria-hidden", "true");
    if let Some(graphic) = graphic {
        svg = svg.graphic(Arc::new(graphic));
    }
    svg
}

pub fn site_graphic(bytes: &[u8]) -> Option<Arc<Graphic>> {
    use latticeui::style::value::Rgba;
    use std::{collections::BTreeMap, fmt::Write};
    if bytes.len() != 16 * 16 * 4 {
        return None;
    }
    let mut paths = BTreeMap::<[u8; 4], String>::new();
    for (y, row) in bytes.as_chunks::<64>().0.iter().enumerate() {
        let mut x = 0;
        while x < 16 {
            let p = &row[4 * x..4 * x + 4];
            let mut end = x + 1;
            while end < 16 && &row[4 * end..4 * end + 4] == p {
                end += 1
            }
            if p[3] >= 48 {
                let level = |n: u8| ((u16::from(n) * 3 + 127) / 255 * 85) as u8;
                let key = [level(p[0]), level(p[1]), level(p[2]), 255];
                write!(paths.entry(key).or_default(), "M{x} {y}h{}v1H{x}Z", end - x).ok()?;
            }
            x = end;
        }
    }
    if paths.is_empty() {
        return None;
    }
    let mut image = Graphic::new(ViewBox::new(0., 0., 16., 16.).ok()?);
    for ([r, g, b, a], path) in paths {
        let paint = Paint::Color(Rgba::from_u8(r, g, b, a));
        image = image
            .with(Shape::path(&path).ok()?.fill(paint).stroke(Paint::None))
            .ok()?;
    }
    Some(Arc::new(image))
}

impl Desktop {
    pub(super) fn apply_icons(&mut self) {
        let Some(data) = self.store.connected.data.as_ref() else {
            return;
        };
        let icons = &data.desktop.icons;
        if icons.images.is_empty() && !self.logins.iter().any(|r| r.icon.is_some()) {
            return;
        }
        for item in Rc::make_mut(&mut self.logins) {
            if item.deleted || item.kind != backend::RecordKind::Login {
                continue;
            }
            let image = sesame_core::saved_web_url(&item.site)
                .and_then(|u| icons.images.get(u.host_str()?).cloned());
            let generation = if image.is_some() { icons.generation } else { 0 };
            if item.icon_generation != generation {
                let row = Rc::make_mut(item);
                row.icon_generation = generation;
                row.icon = image;
            }
        }
    }
}
