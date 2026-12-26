use super::*;

pub(super) fn reveal(open: bool, body: El<Msg>) -> El<Msg> {
    el("div")
        .key("reveal")
        .class("reveal")
        .class_if("open", open)
        .child(el("div").child(body))
}

pub(super) fn lock_key(e: &latticeui::platform::KeyEvent) -> Option<Msg> {
    let wanted = matches!(e.key, Key::Char('l' | 'L'))
        && !e.modifiers.alt
        && (e.modifiers.ctrl || e.modifiers.logo);
    wanted.then_some(Msg::Lock)
}

pub(super) trait Dialog {
    fn dialog(self, title: &str, first: &str, back: &str, cancel: Msg) -> Self;
}

impl Dialog for El<Msg> {
    fn dialog(self, title: &str, first: &str, back: &str, cancel: Msg) -> Self {
        self.modal(title, first, back, cancel).on_key(lock_key)
    }
}

pub(super) fn icon(name: &str, size: u32, stroke_width: f32) -> El<Msg> {
    glyph(name, size, stroke_width)
}

pub(super) fn rems(pixels: u32) -> String {
    format!("{}rem", f64::from(pixels) / 16.)
}

pub fn glyph<M: 'static>(name: &str, size: u32, stroke_width: f32) -> El<M> {
    let size = rems(size);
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

const TONES: [&str; 12] = [
    "tone-sun",
    "tone-pine",
    "tone-lake",
    "tone-clay",
    "tone-moss",
    "tone-plum",
    "tone-rose",
    "tone-dusk",
    "tone-iris",
    "tone-bronze",
    "tone-slate",
    "tone-wine",
];

pub(super) fn tone(name: &str) -> &'static str {
    let sum = name.bytes().fold(44usize, |sum, byte| {
        sum * 163 % 65521 + usize::from(byte.to_ascii_lowercase())
    });
    TONES[sum % TONES.len()]
}

pub(super) fn toned(element: El<Msg>, item: &Login) -> El<Msg> {
    let element = element.class(tone(&item.title_lower));
    match &item.icon {
        Some(image) => element.style(&image.tint),
        None => element,
    }
}

pub(super) fn initials(title: &str) -> String {
    title
        .split_whitespace()
        .take(2)
        .filter_map(|word| word.chars().next())
        .collect::<String>()
        .to_uppercase()
}

pub(super) fn title_avatar(title: &str, kind: Option<backend::RecordKind>) -> El<Msg> {
    record_avatar(title, kind)
}

pub fn record_avatar<M: 'static>(title: &str, kind: Option<backend::RecordKind>) -> El<M> {
    el("span")
        .class("entry-avatar")
        .class(tone(&title.to_lowercase()))
        .attr("aria-hidden", "true")
        .child(match kind {
            None | Some(backend::RecordKind::Login) => el("span")
                .class("website-icon-content")
                .text(vault_text(&initials(title))),
            Some(kind) => glyph(kind.icon(), 18, 1.7),
        })
}

pub(super) fn kind_avatar(kind: Option<backend::RecordKind>) -> El<Msg> {
    let kind = kind.unwrap_or(backend::RecordKind::Login);
    el("span")
        .class("entry-avatar kind-mark")
        .attr("aria-hidden", "true")
        .child(glyph(kind.icon(), 18, 1.7))
}

pub(super) fn entry_avatar(item: &Login, large: bool) -> El<Msg> {
    el("span")
        .class("entry-avatar")
        .class_if("large-entry", large)
        .class_if(
            "pictured",
            item.kind == backend::RecordKind::Login && item.icon.is_some(),
        )
        .class(tone(&item.title_lower))
        .attr("aria-hidden", "true")
        .child(if item.kind == backend::RecordKind::Login {
            let content = el("span").class("website-icon-content");
            if let Some(image) = &item.icon {
                let size = rems(if large { 32 } else { 22 });
                content.child(
                    el("svg")
                        .attr("width", &size)
                        .attr("height", &size)
                        .attr("viewBox", "0 0 16 16")
                        .attr("stroke", "none")
                        .graphic(image.drawing.clone()),
                )
            } else {
                content.text(vault_text(&item.initials))
            }
        } else {
            icon(item.kind.icon(), if large { 28 } else { 18 }, 1.7)
        })
}

fn half_ring(side: &str, path: &str, turn: f64) -> El<Msg> {
    let graphic = ViewBox::new(0., 0., 36., 36.)
        .ok()
        .and_then(|view| Graphic::new(view).path(path).ok());
    let mut arc = el("svg")
        .class("ring-arc")
        .style(&format!("transform:rotate({turn}deg)"))
        .attr("aria-hidden", "true");
    if let Some(graphic) = graphic {
        arc = arc.graphic(Arc::new(graphic));
    }
    el("span").class("ring-half").class(side).child(arc)
}

pub(super) fn countdown(left: Option<u64>, period: u64, round: u64, label: &str) -> El<Msg> {
    let period = period.max(1);
    let next = left.unwrap_or_default().min(period).saturating_sub(1);
    let shown = next as f64 * 360. / period as f64;
    el("span")
        .class("code-countdown")
        .class_if("expiring", left.is_some_and(|left| left <= 5))
        .attr("role", "img")
        .attr("aria-label", label)
        .children(left.map(|_| {
            el("span")
                .key(round)
                .class("ring")
                .child(half_ring(
                    "first-half",
                    "M18 2a16 16 0 0 1 0 32",
                    shown.min(180.) - 180.,
                ))
                .child(
                    half_ring(
                        "last-half",
                        "M18.84 33.98A16 16 0 1 1 18 2",
                        shown.max(180.) - 360.,
                    )
                    .class_if("spent", shown < 180.),
                )
        }))
        .child(el("small").text(left.map_or_else(|| "?".to_owned(), |left| left.to_string())))
}

pub(super) fn spaced(code: &str) -> String {
    let middle = code.len().div_ceil(2);
    if !code.is_ascii() || middle < 3 {
        return code.to_owned();
    }
    format!("{} {}", &code[..middle], &code[middle..])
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

const KEYHOLE_FOOT: &str = "M226 247h60l27 126a22 22 0 0 1-22 27h-70a22 22 0 0 1-22-27l27-126Z";

pub(super) fn brand_mark(class: &str) -> El<Msg> {
    let color = |r, g, b, a| Paint::Color(latticeui::style::value::Rgba::from_u8(r, g, b, a));
    let ink = color(0x29, 0x40, 0x33, 255);
    let graphic = ViewBox::new(42., 42., 428., 428.).ok().and_then(|view| {
        Graphic::new(view)
            .with(
                Shape::rect(42., 42., 428., 428., Some(126.), None)
                    .ok()?
                    .fill(color(0xf1, 0xc7, 0x58, 255)),
            )
            .ok()?
            .with(Shape::circle(256., 207., 58.).ok()?.fill(ink))
            .ok()?
            .with(Shape::path(KEYHOLE_FOOT).ok()?.fill(ink))
            .ok()?
            .with(
                Shape::path("M118 138c-18 32-27 67-28 105")
                    .ok()?
                    .fill(Paint::None)
                    .stroke(color(0xf8, 0xdc, 0x91, 230)),
            )
            .ok()
    });
    let mut svg = el("svg")
        .class(class)
        .attr("viewBox", "42 42 428 428")
        .attr("width", "428")
        .attr("height", "428")
        .attr("stroke-width", "16")
        .attr("stroke-linecap", "round")
        .attr("aria-hidden", "true");
    if let Some(graphic) = graphic {
        svg = svg.graphic(Arc::new(graphic));
    }
    svg
}

pub(super) fn trouble_note(id: &str, words: &str) -> El<Msg> {
    el("p")
        .id(id)
        .class("form-error")
        .attr("role", "alert")
        .text(words)
}

pub(super) fn skeleton(rows: usize) -> El<Msg> {
    el("div")
        .class("skeleton")
        .attr("aria-hidden", "true")
        .children((0..rows).map(|row| {
            el("div")
                .key(row)
                .class("skeleton-row")
                .child(el("span").class("skeleton-mark"))
                .child(
                    el("span")
                        .class("skeleton-lines")
                        .child(el("span").class("skeleton-line"))
                        .child(el("span").class("skeleton-line short")),
                )
        }))
}

const MOST_COLOURS: usize = 64;
const CHARCOAL: [u8; 3] = [0x2b, 0x30, 0x2d];

#[derive(Debug)]
pub struct SiteImage {
    drawing: Arc<Graphic>,
    tint: String,
}

impl SiteImage {
    fn new(drawing: Graphic, colour: [u8; 3]) -> Arc<Self> {
        let [r, g, b] = under_white_text(colour);
        Arc::new(Self {
            drawing: Arc::new(drawing),
            tint: format!("--tone:#{r:02x}{g:02x}{b:02x}"),
        })
    }
}

fn luminance(colour: [f32; 3]) -> f32 {
    let [r, g, b] = colour.map(|n| {
        let n = n / 255.;
        if n <= 0.04045 {
            n / 12.92
        } else {
            ((n + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn under_white_text(colour: [u8; 3]) -> [u8; 3] {
    let ink = luminance([255., 253., 246.]) + 0.05;
    let mut shade = colour.map(f32::from);
    while ink / (luminance(shade) + 0.05) < 5.4 {
        shade = shade.map(|n| n * 0.97);
    }
    shade.map(|n| n.round() as u8)
}

fn main_colour(pixels: impl Iterator<Item = [u8; 3]>) -> [u8; 3] {
    let mut hues = [[0f32; 4]; 12];
    let (mut seen, mut vivid) = (0, 0);
    for pixel in pixels {
        let [r, g, b] = pixel.map(f32::from);
        let (high, low) = (r.max(g).max(b), r.min(g).min(b));
        let spread = high - low;
        seen += 1;
        if spread < 56. {
            continue;
        }
        vivid += 1;
        let turn = if high == r {
            (g - b) / spread
        } else if high == g {
            2. + (b - r) / spread
        } else {
            4. + (r - g) / spread
        };
        let hue = &mut hues[(turn.rem_euclid(6.) * 2.) as usize % 12];
        for (sum, part) in hue.iter_mut().zip([r, g, b, 1.]) {
            *sum += part * spread;
        }
    }
    if vivid * 8 < seen {
        return CHARCOAL;
    }
    let most = hues.iter().fold(0f32, |most, hue| most.max(hue[3]));
    let strong = |n: &usize| hues[*n][3] > 0. && hues[*n][3] >= most / 3.;
    let calm = (1..11).any(|n| strong(&n));
    (0..12)
        .filter(strong)
        .filter(|n| !calm || (1..11).contains(n))
        .map(|n| [0, 1, 2].map(|part| hues[n][part] / hues[n][3]))
        .min_by(|a, b| luminance(*a).total_cmp(&luminance(*b)))
        .map_or(CHARCOAL, |colour| colour.map(|n| n.round() as u8))
}

fn hex(colour: &str) -> Option<[u8; 3]> {
    let [_, r, g, b] = u32::from_str_radix(colour, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

pub fn drawn_icon(lines: &str) -> Option<Arc<SiteImage>> {
    use latticeui::style::value::Rgba;
    let mut image = Graphic::new(ViewBox::new(0., 0., 16., 16.).ok()?);
    let mut tint = CHARCOAL;
    for line in lines.lines().filter(|line| !line.is_empty()) {
        if let Some(colour) = line.strip_prefix("tint #") {
            tint = hex(colour)?;
            continue;
        }
        let (colour, path) = line.strip_prefix('#')?.split_once(' ')?;
        let [r, g, b] = hex(colour)?;
        let paint = Paint::Color(Rgba::from_u8(r, g, b, 255));
        image = image
            .with(Shape::path(path).ok()?.fill(paint).stroke(Paint::None))
            .ok()?;
    }
    Some(SiteImage::new(image, tint))
}

pub fn site_graphic(bytes: &[u8]) -> Option<Arc<SiteImage>> {
    use latticeui::style::value::Rgba;
    use std::{collections::BTreeMap, fmt::Write};
    if bytes.len() != 16 * 16 * 4 {
        return None;
    }
    let over_white = |p: &[u8]| {
        let alpha = u16::from(p[3]);
        [0, 1, 2].map(|n| (255 - (255 - u16::from(p[n])) * alpha / 255) as u8)
    };
    let mut paths = BTreeMap::<[u8; 3], String>::new();
    for steps in [51u16, 17, 15, 9, 7, 5, 3] {
        paths.clear();
        let level = |n: u8| ((u16::from(n) * steps + 127) / 255 * 255 / steps) as u8;
        for (y, row) in bytes.as_chunks::<64>().0.iter().enumerate() {
            let mut x = 0;
            while x < 16 {
                let p = &row[4 * x..4 * x + 4];
                let mut end = x + 1;
                while end < 16 && &row[4 * end..4 * end + 4] == p {
                    end += 1
                }
                if p[3] >= 24 {
                    let key = over_white(p).map(level);
                    write!(paths.entry(key).or_default(), "M{x} {y}h{}v1H{x}Z", end - x).ok()?;
                }
                x = end;
            }
        }
        if paths.len() <= MOST_COLOURS {
            break;
        }
    }
    if paths.is_empty() {
        return None;
    }
    let mut image = Graphic::new(ViewBox::new(0., 0., 16., 16.).ok()?);
    for ([r, g, b], path) in paths {
        let paint = Paint::Color(Rgba::from_u8(r, g, b, 255));
        image = image
            .with(Shape::path(&path).ok()?.fill(paint).stroke(Paint::None))
            .ok()?;
    }
    let pixels = bytes.as_chunks::<4>().0.iter();
    let solid = pixels.filter(|p| p[3] >= 128).map(|p| [p[0], p[1], p[2]]);
    Some(SiteImage::new(image, main_colour(solid)))
}

impl Desktop {
    pub(super) fn avatar_titled(&self, title: &str, kind: Option<backend::RecordKind>) -> El<Msg> {
        let mut named = self
            .logins
            .iter()
            .filter(|item| !item.deleted && item.title == title);
        let only = named.next().filter(|first| {
            named.all(|other| match (&first.icon, &other.icon) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (a, b) => a.is_none() && b.is_none(),
            })
        });
        match only {
            Some(item) if item.icon.is_some() => entry_avatar(item, false),
            _ => title_avatar(title, kind),
        }
    }

    pub(super) fn apply_icons(&mut self) {
        let saved = self.store.connected.data.as_ref();
        let (images, latest) = match saved.map(|data| &data.desktop.icons) {
            Some(icons) => (&icons.images, icons.generation),
            None => (&self.sample_icons, 1),
        };
        let shown = saved.is_some() || self.workflows.security_prefs.website_icons;
        if images.is_empty() && !self.logins.iter().any(|r| r.icon.is_some()) {
            return;
        }
        for item in Rc::make_mut(&mut self.logins) {
            if item.deleted || item.kind != backend::RecordKind::Login {
                continue;
            }
            let image = sesame_core::saved_web_url(&item.site)
                .filter(|_| shown)
                .and_then(|u| images.get(u.host_str()?).cloned());
            let generation = if image.is_some() { latest } else { 0 };
            if item.icon_generation != generation {
                let row = Rc::make_mut(item);
                row.icon_generation = generation;
                row.icon = image;
            }
        }
    }
}

fn drawing(width: f32, height: f32, path: &str) -> El<Msg> {
    let view = ViewBox::new(0., 0., width, height).expect("drawing size");
    let graphic = Graphic::new(view).path(path).expect("drawing path");
    el("svg")
        .attr("width", &width.to_string())
        .attr("height", &height.to_string())
        .attr("aria-hidden", "true")
        .attr("focusable", "false")
        .style("fill:currentColor;stroke:none")
        .graphic(std::sync::Arc::new(graphic))
}

pub(super) fn keyhole() -> El<Msg> {
    drawing(
        10.,
        14.,
        "M5 .5a3.6 3.6 0 0 1 1.7 6.8L8 13H2l1.3-5.7A3.6 3.6 0 0 1 5 .5Z",
    )
    .class("keyhole-mark")
}

pub(super) fn hidden_value() -> El<Msg> {
    let path = (0..10)
        .map(|i| format!("M{} 5a3.5 3.5 0 1 1 7 0a3.5 3.5 0 1 1 -7 0Z", 1 + i * 12))
        .collect::<String>();
    el("span")
        .class("hidden-value")
        .attr("role", "img")
        .attr("aria-label", "Hidden")
        .child(drawing(118., 10., &path))
}

pub(super) fn strength(score: u8) -> (&'static str, El<Msg>) {
    let level = match score {
        0 | 1 => "Weak",
        2 => "Fair",
        3 => "Strong",
        _ => "Very strong",
    };
    (level, pins(level, score.max(1)))
}

pub(super) fn knob() -> El<Msg> {
    el("span").class("knob")
}

pub(super) fn pins(level: &str, score: u8) -> El<Msg> {
    let set = match level {
        _ if score == 0 => 0,
        "Weak" => 1,
        "Fair" => 2,
        "Strong" => 3,
        _ => 4,
    };
    el("div")
        .class("pins")
        .class(match set {
            0 => "none",
            1 => "weak",
            2 => "fair",
            _ => "strong",
        })
        .attr("aria-hidden", "true")
        .children((0..4).map(|i| el("span").key(i).class("pin").class_if("set", i < set)))
}
