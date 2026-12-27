use latticeui::svg::{Graphic, Paint, Shape, SvgError, ViewBox};
use std::sync::Arc;

pub enum Part {
    Path(&'static str),
    Circle(f32, f32, f32),
    Rect(f32, f32, f32, f32, f32),
    Solid(&'static Part),
}

pub const ICONS: &[(&str, &[Part])] = &[
    ("close", &[Part::Path("M6.5 6.5l11 11M17.5 6.5l-11 11")]),
    (
        "grip",
        &[
            Part::Solid(&Part::Circle(9., 6., 1.5)),
            Part::Solid(&Part::Circle(15., 6., 1.5)),
            Part::Solid(&Part::Circle(9., 12., 1.5)),
            Part::Solid(&Part::Circle(15., 12., 1.5)),
            Part::Solid(&Part::Circle(9., 18., 1.5)),
            Part::Solid(&Part::Circle(15., 18., 1.5)),
        ],
    ),
    ("corner", &[Part::Path("M20.4 7.7A18 18 0 0 1 7.7 20.4")]),
    (
        "grid",
        &[
            Part::Rect(3., 3., 7., 7., 1.),
            Part::Rect(14., 3., 7., 7., 1.),
            Part::Rect(3., 14., 7., 7., 1.),
            Part::Rect(14., 14., 7., 7., 1.),
        ],
    ),
    (
        "tag",
        &[
            Part::Path(
                "M3.5 5.5a2 2 0 0 1 2-2h6l9 9a1.5 1.5 0 0 1 0 2.1l-5.9 5.9a1.5 1.5 0 0 1-2.1 0l-9-9Z",
            ),
            Part::Circle(8., 8., 1.),
        ],
    ),
    (
        "info",
        &[
            Part::Circle(12., 12., 8.5),
            Part::Path("M12 11v5.5"),
            Part::Solid(&Part::Circle(12., 7.8, 0.8)),
        ],
    ),
    ("list", &[Part::Path("M4 5h16M4 12h16M4 19h16")]),
    (
        "vault",
        &[
            Part::Rect(3.5, 3.5, 17.0, 15.5, 3.0),
            Part::Circle(12.0, 11.25, 3.3),
            Part::Path("M12 6.4v1.5M12 14.6v1.5M7.2 11.25h1.5M15.3 11.25h1.5M7 19v1.7M17 19v1.7"),
        ],
    ),
    (
        "shield",
        &[
            Part::Path("M12 3.5 19 6v5.1c0 4.2-2.7 7.6-7 9.4-4.3-1.8-7-5.2-7-9.4V6l7-2.5Z"),
            Part::Path("m9.3 12.1 1.8 1.8 3.8-4"),
        ],
    ),
    (
        "key",
        &[
            Part::Circle(8.0, 15.5, 3.5),
            Part::Path("m10.5 13 7.8-7.8M15.7 7.8l2.2 2.2M13.5 10l2.2 2.2"),
        ],
    ),
    (
        "archive",
        &[Part::Path("M4 8.5h16v11H4zM3 4.5h18v4H3zM10 13h4")],
    ),
    (
        "folder",
        &[Part::Path(
            "M3.5 6.5A2.5 2.5 0 0 1 6 4h4l2 2h6A2.5 2.5 0 0 1 20.5 8.5v8A2.5 2.5 0 0 1 18 19H6a2.5 2.5 0 0 1-2.5-2.5Z",
        )],
    ),
    (
        "folder-minus",
        &[
            Part::Path(
                "M3.5 6.5A2.5 2.5 0 0 1 6 4h4l2 2h6A2.5 2.5 0 0 1 20.5 8.5v8A2.5 2.5 0 0 1 18 19H6a2.5 2.5 0 0 1-2.5-2.5Z",
            ),
            Part::Path("M9 13h6"),
        ],
    ),
    (
        "pencil",
        &[
            Part::Path("m4 20 4.3-1 10.9-10.9a2 2 0 0 0-2.8-2.8L5.5 16.2Z"),
            Part::Path("m14.8 6.9 2.8 2.8M4 20l1.5-3.8 2.8 2.8Z"),
        ],
    ),
    (
        "trash",
        &[Part::Path(
            "M5 7h14M9 7V4h6v3M7 7l1 13h8l1-13M10 11v5M14 11v5",
        )],
    ),
    (
        "sliders",
        &[
            Part::Path("M4 7h2.8M11.2 7H20M4 17h8.8M17.2 17H20"),
            Part::Circle(9.0, 7.0, 2.2),
            Part::Circle(15.0, 17.0, 2.2),
        ],
    ),
    (
        "settings",
        &[
            Part::Path(
                "M10.35 5.61L10.56 2.91L13.44 2.91L13.65 5.61L15.35 6.31L17.41 4.56L19.44 6.59L17.69 8.65L18.39 10.35L21.09 10.56L21.09 13.44L18.39 13.65L17.69 15.35L19.44 17.41L17.41 19.44L15.35 17.69L13.65 18.39L13.44 21.09L10.56 21.09L10.35 18.39L8.65 17.69L6.59 19.44L4.56 17.41L6.31 15.35L5.61 13.65L2.91 13.44L2.91 10.56L5.61 10.35L6.31 8.65L4.56 6.59L6.59 4.56L8.65 6.31Z",
            ),
            Part::Circle(12.0, 12.0, 2.8),
        ],
    ),
    (
        "search",
        &[Part::Circle(10.7, 10.7, 5.7), Part::Path("m15 15 4.2 4.2")],
    ),
    ("plus", &[Part::Path("M12 5v14M5 12h14")]),
    ("minus", &[Part::Path("M5 12h14")]),
    (
        "copy",
        &[
            Part::Rect(8.0, 8.0, 11.0, 12.0, 2.0),
            Part::Path("M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h2"),
        ],
    ),
    (
        "eye",
        &[
            Part::Path("M2.7 12s3.2-5.5 9.3-5.5 9.3 5.5 9.3 5.5-3.2 5.5-9.3 5.5S2.7 12 2.7 12Z"),
            Part::Circle(12.0, 12.0, 2.4),
        ],
    ),
    (
        "eye-off",
        &[
            Part::Path(
                "m3 3 18 18M10.6 6.7A10.8 10.8 0 0 1 12 6.5c6.1 0 9.3 5.5 9.3 5.5a17 17 0 0 1-3 3.6M6.5 8.2A17.2 17.2 0 0 0 2.7 12S5.9 17.5 12 17.5c1.4 0 2.7-.3 3.8-.8",
            ),
            Part::Path("M9.9 9.9a3 3 0 0 0 4.2 4.2"),
        ],
    ),
    (
        "external",
        &[
            Part::Path("M14 4h6v6M20 4l-9.5 9.5"),
            Part::Path("M18 13.5V19a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5.5"),
        ],
    ),
    (
        "more",
        &[
            Part::Solid(&Part::Circle(5.0, 12.0, 1.6)),
            Part::Solid(&Part::Circle(12.0, 12.0, 1.6)),
            Part::Solid(&Part::Circle(19.0, 12.0, 1.6)),
        ],
    ),
    (
        "globe",
        &[
            Part::Circle(12.0, 12.0, 8.5),
            Part::Path("M3.5 12h17M12 3.5a13.5 13.5 0 0 1 0 17M12 3.5a13.5 13.5 0 0 0 0 17"),
        ],
    ),
    (
        "user",
        &[
            Part::Circle(12.0, 8.0, 3.5),
            Part::Path("M5 20c.8-3.3 3.2-5 7-5s6.2 1.7 7 5"),
        ],
    ),
    (
        "mail",
        &[
            Part::Rect(3.5, 5.0, 17.0, 14.0, 2.0),
            Part::Path("m4.5 7 7.5 5.5L19.5 7"),
        ],
    ),
    (
        "phone",
        &[Part::Path(
            "M7.1 3.8 5 5.4c-1 1-1 3.2.2 6.1 1.3 3.2 4.1 6 7.3 7.3 2.9 1.2 5.1 1.2 6.1.2l1.6-2.1-3.3-3.3-2.2 1.4a11.1 11.1 0 0 1-4.8-4.8l1.4-2.2-3.2-3.2Z",
        )],
    ),
    (
        "custom",
        &[
            Part::Path("M4 7h16M4 12h16M4 17h10"),
            Part::Solid(&Part::Circle(15.0, 7.0, 1.6)),
            Part::Solid(&Part::Circle(9.0, 12.0, 1.6)),
            Part::Solid(&Part::Circle(13.0, 17.0, 1.6)),
        ],
    ),
    (
        "id-card",
        &[
            Part::Rect(3.0, 5.5, 18.0, 13.0, 2.2),
            Part::Circle(8.5, 11.0, 2.0),
            Part::Path(
                "M6 15.5c.5-1.5 1.7-2.2 2.5-2.2s2 .7 2.5 2.2M14 9.5h4M14 12.5h4M14 15.5h2.5",
            ),
        ],
    ),
    (
        "license",
        &[
            Part::Path("M6 3.5h9l5 5V16H6z"),
            Part::Path("M15 3.5V8h5"),
            Part::Circle(9.5, 15.5, 2.2),
            Part::Path("m8 19 1.5-1.5L11 19v-3.6M9.5 13.3v-.01"),
        ],
    ),
    (
        "wifi",
        &[
            Part::Path(
                "M4.5 10.2a11 11 0 0 1 15 0M7.4 13.3a7 7 0 0 1 9.2 0M10.3 16.3a3 3 0 0 1 3.4 0",
            ),
            Part::Solid(&Part::Circle(12.0, 19.0, 1.0)),
        ],
    ),
    (
        "card",
        &[
            Part::Rect(3.0, 5.5, 18.0, 13.0, 2.2),
            Part::Path("M3 9.5h18M6 14.5h4"),
        ],
    ),
    (
        "note",
        &[
            Part::Path(
                "M6 3.5h9l5 5V19a1.5 1.5 0 0 1-1.5 1.5h-12A1.5 1.5 0 0 1 5 19V5a1.5 1.5 0 0 1 1.5-1.5Z",
            ),
            Part::Path("M15 3.5V8h5M8.5 12h7M8.5 15.5h7"),
        ],
    ),
    (
        "file-key",
        &[
            Part::Path("M6 3.5h8l4 4V20H6zM14 3.5v4h4"),
            Part::Circle(10.0, 14.0, 1.8),
            Part::Path("M11.4 15.4 14.5 18M13 16.7l1.3-1.3"),
        ],
    ),
    ("chevron-right", &[Part::Path("m9 5 7 7-7 7")]),
    (
        "arrow-right",
        &[Part::Path("M4.5 12h14.5M12.5 5.5 19 12l-6.5 6.5")],
    ),
    (
        "erase",
        &[
            Part::Path(
                "M8.7 5h9.8a2.5 2.5 0 0 1 2.5 2.5v9a2.5 2.5 0 0 1-2.5 2.5H8.7a2 2 0 0 1-1.5-.7L2.5 12l4.7-6.3A2 2 0 0 1 8.7 5Z",
            ),
            Part::Path("m11 9.3 5.4 5.4M16.4 9.3 11 14.7"),
        ],
    ),
    ("chevron-left", &[Part::Path("m15 5-7 7 7 7")]),
    ("check", &[Part::Path("m5 12.5 4.2 4.2L19 7")]),
    (
        "alert",
        &[
            Part::Circle(12.0, 12.0, 8.5),
            Part::Path("M12 8v4.5M12 16h.01"),
        ],
    ),
    (
        "lock",
        &[
            Part::Rect(5.0, 10.0, 14.0, 10.0, 2.0),
            Part::Path("M8.5 10V7.5a3.5 3.5 0 0 1 7 0V10"),
        ],
    ),
    (
        "shield-alert",
        &[
            Part::Path("M12 3.5 19 6v5.1c0 4.2-2.7 7.6-7 9.4-4.3-1.8-7-5.2-7-9.4V6l7-2.5Z"),
            Part::Path("M12 8.3v4.4M12 15.8h.01"),
        ],
    ),
    (
        "refresh",
        &[Part::Path(
            "M19 8.5A7.5 7.5 0 0 0 5.7 7M5 3.5v4h4M5 15.5A7.5 7.5 0 0 0 18.3 17M19 20.5v-4h-4",
        )],
    ),
    (
        "sun",
        &[
            Part::Circle(12.0, 12.0, 4.0),
            Part::Path(
                "M12 2.5v2.5M12 19v2.5M4.6 4.6l1.8 1.8M17.6 17.6l1.8 1.8M2.5 12H5M19 12h2.5M4.6 19.4l1.8-1.8M17.6 6.4l1.8-1.8",
            ),
        ],
    ),
    (
        "moon",
        &[Part::Path(
            "M20.6 14A8.9 8.9 0 1 1 10 3.4 7.1 7.1 0 0 0 20.6 14Z",
        )],
    ),
    (
        "laptop",
        &[
            Part::Rect(5.0, 5.0, 14.0, 10.0, 1.8),
            Part::Path("M3 19h18"),
        ],
    ),
    (
        "monitor",
        &[
            Part::Rect(3.0, 4.5, 18.0, 12.0, 2.0),
            Part::Path("M8.5 20h7M12 16.5V20"),
        ],
    ),
    (
        "browser",
        &[
            Part::Rect(3.0, 4.0, 18.0, 16.0, 2.5),
            Part::Path("M3 8.5h18"),
            Part::Solid(&Part::Circle(6.5, 6.3, 0.55)),
            Part::Solid(&Part::Circle(9.0, 6.3, 0.55)),
        ],
    ),
    (
        "help-circle",
        &[
            Part::Circle(12.0, 12.0, 8.5),
            Part::Path("M9.5 9.5a2.5 2.5 0 1 1 3.5 3.2V14"),
            Part::Solid(&Part::Circle(12.0, 17.2, 0.8)),
        ],
    ),
    (
        "keyboard",
        &[
            Part::Rect(2.5, 6.0, 19.0, 12.5, 2.2),
            Part::Path("M6 10h.01M9.5 10h.01M13 10h.01M16.5 10h.01M6 14h9.5"),
        ],
    ),
    (
        "code",
        &[
            Part::Rect(3.0, 6.0, 18.0, 12.0, 3.4),
            Part::Path("M7.8 12h.01M12 12h.01M16.2 12h.01"),
        ],
    ),
    (
        "history",
        &[Part::Path(
            "M4.3 5v3.8h3.8M4.7 8.6A8 8 0 1 1 4 12.6M12 7.8v4.6l3.1 1.8",
        )],
    ),
    ("sort", &[Part::Path("M4.5 7.5h15M7.5 12h9M10.3 16.5h3.4")]),
    (
        "select",
        &[
            Part::Circle(12.0, 12.0, 8.2),
            Part::Path("m8.6 12.2 2.4 2.4 4.5-5"),
        ],
    ),
    (
        "star",
        &[Part::Path(
            "M12 3.2l2.7 5.5 6 .9-4.3 4.2 1 6-5.4-2.9-5.4 2.9 1-6-4.3-4.2 6-.9Z",
        )],
    ),
    (
        "star-filled",
        &[Part::Solid(&Part::Path(
            "M12 3.2l2.7 5.5 6 .9-4.3 4.2 1 6-5.4-2.9-5.4 2.9 1-6-4.3-4.2 6-.9Z",
        ))],
    ),
];

pub const FALLBACK: &[Part] = &[Part::Circle(12.0, 12.0, 8.0)];

pub const CHEVRON_DOWN: &str = "M2.5 4.5 6 8l3.5-3.5";

fn shape(part: &Part) -> Result<Shape, SvgError> {
    match *part {
        Part::Path(d) => Shape::path(d),
        Part::Circle(cx, cy, r) => Shape::circle(cx, cy, r),
        Part::Rect(x, y, width, height, rx) => {
            Shape::rect(x, y, width, height, (rx > 0.0).then_some(rx), None)
        }
        Part::Solid(inner) => Ok(shape(inner)?.fill(Paint::CurrentColor).stroke(Paint::None)),
    }
}

pub fn build(parts: &[Part]) -> Result<Graphic, SvgError> {
    let mut graphic = Graphic::new(ViewBox::new(0.0, 0.0, 24.0, 24.0)?);
    for part in parts {
        graphic = graphic.with(shape(part)?)?;
    }
    Ok(graphic)
}

pub fn parts(name: &str) -> &'static [Part] {
    ICONS
        .iter()
        .find(|(n, _)| *n == name)
        .map_or(FALLBACK, |(_, p)| p)
}

pub fn chevron_down() -> Result<Graphic, SvgError> {
    Graphic::new(ViewBox::new(0.0, 0.0, 12.0, 12.0)?).path(CHEVRON_DOWN)
}

thread_local! {
    static CACHE: std::cell::RefCell<std::collections::HashMap<String, Arc<Graphic>>> =
        Default::default();
}

pub fn graphic(name: &str) -> Option<Arc<Graphic>> {
    CACHE.with(|cache| {
        if let Some(g) = cache.borrow().get(name) {
            return Some(g.clone());
        }
        let built = if name == "chevron-down" {
            chevron_down()
        } else {
            build(parts(name))
        };
        let g = Arc::new(built.ok()?);
        cache.borrow_mut().insert(name.to_string(), g.clone());
        Some(g)
    })
}

pub const SCOPED_RULE: &str = "svg.svelte-icon { display: block; flex: none; overflow: visible; shape-rendering: geometricPrecision }";
