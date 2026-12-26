use super::*;
use latticeui::{
    platform::{self, App, ClipboardRequest, Event as Input, Key, Reply, WindowOptions},
    raster::{Canvas, PixelRect},
    text::SystemText,
    ui::{Context, El, Program, Runtime, el},
};
use sesame_native_ui::{glyph, load, record_avatar, stylist};

#[derive(Clone)]
enum Action {
    Search(String),
    Issue(u64),
    Rows(Arc<Screen>),
    Move(bool),
    Select(u64, usize, Option<usize>),
    Close,
    Start,
    Highlight(u64, usize),
}

struct Picker {
    query: String,
    requested: u64,
    selected: usize,
    page: Arc<Screen>,
    focused: bool,
    pipe: std::sync::mpsc::SyncSender<Request>,
}

impl Program for Picker {
    type Msg = Action;
    fn document_root(&self) -> latticeui::dom::Element {
        latticeui::dom::Element::new("html")
            .attr("data-theme", if self.page.dark { "dark" } else { "light" })
    }
    fn allow_clipboard_export(&self) -> bool {
        false
    }
    fn idle_reset(&self) -> Option<(Duration, Action)> {
        Some((Duration::from_secs(60), Action::Close))
    }
    fn view(&self) -> El<Action> {
        let serial = self.page.serial;
        let selected = self.selected;
        let mut results = el("div")
            .class("quick-results")
            .attr("aria-label", "Saved items");
        let primary = self
            .page
            .rows
            .get(selected)
            .and_then(|row| (!row.actions.is_empty()).then_some(0));
        let second = self
            .page
            .rows
            .get(selected)
            .and_then(|row| (row.actions.len() > 1).then_some(1))
            .or(primary);
        if self.requested != serial {
            results = results.child(el("p").attr("role", "status").text("Searching…"));
        } else if self.page.rows.is_empty() {
            results = results.child(el("p").attr("role", "status").text("No matching items."));
        } else {
            for (index, row) in self
                .page
                .rows
                .iter()
                .enumerate()
                .skip(selected.saturating_sub(5))
                .take(6)
            {
                results = results.child(
                    el("div")
                        .key(index)
                        .class("quick-row")
                        .class_if("active", index == selected)
                        .child(
                            el("button")
                                .class("quick-open")
                                .attr("type", "button")
                                .attr("title", OPEN)
                                .on_click(Action::Select(serial, index, None))
                                .child(record_avatar(
                                    &row.title,
                                    crate::services::record_kind(&row.kind),
                                ))
                                .child(
                                    el("span")
                                        .class("quick-copy")
                                        .child(el("strong").text(row.title.clone()))
                                        .child(el("small").text(row.subtitle.clone())),
                                ),
                        )
                        .children((row.actions.len() > 1 && index != selected).then(|| {
                            icon_action("more", format!("More for {}", row.title))
                                .on_click(Action::Highlight(serial, index))
                        }))
                        .children(
                            row.actions
                                .first()
                                .filter(|label| label.as_str() != OPEN)
                                .map(|label| {
                                    icon_action("copy", label.clone()).on_click(Action::Select(
                                        serial,
                                        index,
                                        Some(0),
                                    ))
                                }),
                        ),
                );
            }
        }
        let actions = self
            .page
            .rows
            .get(selected)
            .filter(|_| self.requested == serial)
            .map(|row| {
                let opens = row.actions.iter().any(|label| label == OPEN);
                el("div")
                    .class("picker-actions")
                    .attr("role", "group")
                    .attr("aria-label", &format!("Actions for {}", row.title))
                    .children(row.actions.iter().enumerate().map(|(index, name)| {
                        el("button")
                            .key(index)
                            .attr("type", "button")
                            .class(if index == 0 {
                                "primary-button"
                            } else {
                                "secondary-button"
                            })
                            .on_click(Action::Select(serial, selected, Some(index)))
                            .text(name.clone())
                    }))
                    .children((!opens).then(|| {
                        el("button")
                            .key("open")
                            .attr("type", "button")
                            .class("text-button")
                            .on_click(Action::Select(serial, selected, None))
                            .text(OPEN)
                    }))
            });
        el("body").child(
            el("main")
                .class("native-quick")
                .on_key(|e| {
                    if e.pressed && e.key == Key::Escape {
                        Some(Action::Close)
                    } else {
                        None
                    }
                })
                .child(
                    el("input")
                        .id("picker-input")
                        .attr("placeholder", "Search Sesame…")
                        .attr("aria-label", "Search saved items")
                        .attr("value", &self.query)
                        .on_input(Action::Search)
                        .on_key(move |e| match e.key {
                            Key::Up | Key::Down if e.pressed => {
                                Some(Action::Move(e.key == Key::Down))
                            }
                            Key::Enter if e.pressed && !e.repeat => Some(Action::Select(
                                serial,
                                selected,
                                if e.modifiers.shift { second } else { primary },
                            )),
                            _ => None,
                        }),
                )
                .child(results)
                .children(actions),
        )
    }
    fn update(&mut self, action: Action, cx: &mut Context<Action>) {
        match action {
            Action::Start => cx.focus("picker-input"),
            Action::Close => cx.close(),
            Action::Rows(page) if !cx.from_input() && page.serial == self.requested => {
                self.page = page;
                self.selected = 0;
                cx.cancel_press();
            }
            Action::Search(query) if self.focused && cx.from_input() => {
                self.query = query.chars().take(240).collect();
                self.requested += 1;
                self.selected = 0;
                cx.cancel_press();
                if cx
                    .after(Duration::from_millis(70), Action::Issue(self.requested))
                    .is_err()
                {
                    cx.close()
                }
            }
            Action::Issue(serial) if !cx.from_input() && serial == self.requested => {
                if self
                    .pipe
                    .try_send(Request::Search(serial, self.query.clone()))
                    .is_err()
                {
                    cx.close()
                }
            }
            Action::Highlight(serial, index)
                if cx.from_input()
                    && self.focused
                    && serial == self.page.serial
                    && serial == self.requested
                    && index < self.page.rows.len() =>
            {
                self.selected = index;
                cx.focus("picker-input");
            }
            Action::Move(down) if cx.from_input() => {
                self.selected = if down {
                    (self.selected + 1).min(self.page.rows.len().saturating_sub(1))
                } else {
                    self.selected.saturating_sub(1)
                };
            }
            Action::Select(serial, index, choice)
                if cx.from_input()
                    && self.focused
                    && serial == self.page.serial
                    && serial == self.requested
                    && index < self.page.rows.len() =>
            {
                if self
                    .pipe
                    .try_send(Request::Select(serial, index, choice))
                    .is_err()
                {
                    cx.close()
                }
                self.focused = false;
                self.requested += 1;
            }
            _ => {}
        }
    }
}

const OPEN: &str = "Open in Sesame";

fn icon_action(name: &str, label: String) -> El<Action> {
    el("button")
        .class("icon-button")
        .attr("type", "button")
        .attr("title", &label)
        .attr("aria-label", &label)
        .child(glyph(name, 16, 1.8))
}

const FOCUS_GRACE: Duration = Duration::from_millis(1200);

struct Popup(Runtime<Picker, SystemText>, Option<Instant>);
impl App for Popup {
    fn excluded_from_capture(&self) -> bool {
        !self.0.program.page.capture
    }
    fn connect(&mut self, waker: platform::Waker) {
        self.0.connect(waker)
    }
    fn event(&mut self, event: &Input) -> Reply {
        if let Input::Focus(active) = event {
            self.1 = (!active && (self.0.program.focused || self.1.is_some()))
                .then(|| self.1.unwrap_or_else(|| Instant::now() + FOCUS_GRACE));
            if *active && !self.0.program.focused {
                sesame_platform::screen_capture::set_capture_allowed(self.0.program.page.capture);
            }
            self.0.program.focused = *active;
        }
        self.0.event(event)
    }
    fn draw(&mut self, canvas: &mut Canvas) -> Vec<PixelRect> {
        self.0.draw(canvas)
    }
    fn prepare(
        &mut self,
        surface: latticeui::raster::SurfaceInfo,
    ) -> Option<latticeui::view::PreparedFrame<'_>> {
        self.0.prepare(surface)
    }
    fn clipboard(&mut self) -> Vec<ClipboardRequest> {
        Vec::new()
    }
    fn accessibility(&mut self, title: &str, full: bool) -> latticeui::accesskit::TreeUpdate {
        self.0.accessibility(title, full)
    }
    fn text_input(&mut self) -> Option<platform::ime::TextInput> {
        self.0.text_input()
    }
    fn tick(&mut self, now: Instant) -> Reply {
        if self.1.is_some_and(|until| now >= until) {
            return Reply {
                close: true,
                ..Default::default()
            };
        }
        self.0.tick(now)
    }
    fn wake(&mut self) -> Option<Instant> {
        self.0.wake().into_iter().chain(self.1).min()
    }
    fn frame_deadline(&mut self) -> Option<Instant> {
        self.0.frame_deadline()
    }
    fn task_deadline(&self) -> Option<Instant> {
        self.0.task_deadline()
    }
    fn shutdown(&mut self) {
        self.0.shutdown()
    }
}

pub fn run() -> Result<(), String> {
    let error = "Quick access could not connect to Sesame.";
    let mut pipe = std::io::stdout();
    let mut input = std::io::stdin();
    send(&mut pipe, &Request::Search(1, String::new())).map_err(|_| error)?;
    let first: Screen = receive(&mut input, 65536).map_err(|_| error)?;
    let assets = load();
    let style = stylist(assets.sheet, 580., 540., first.dark);
    let (tx, rx) = std::sync::mpsc::sync_channel::<Request>(4);
    let picker = Picker {
        query: String::new(),
        requested: 1,
        selected: 0,
        page: Arc::new(first),
        focused: false,
        pipe: tx,
    };
    let mut app = Popup(Runtime::new(picker, style, assets.text), None);
    let sender = app.0.sender();
    sender.send(Action::Start).map_err(|_| error)?;
    std::thread::spawn(move || {
        for message in rx {
            if send(&mut pipe, &message).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        while let Ok(page) = receive::<Screen>(&mut input, 65536) {
            if sender.send(Action::Rows(Arc::new(page))).is_err() {
                break;
            }
        }
        if sender.send(Action::Close).is_err() {
            std::process::exit(1)
        }
    });
    let options = WindowOptions {
        title: "Sesame Quick access".into(),
        app_id: "app.usesesame.desktop.preview.quick".into(),
        width: 580,
        height: 540,
        start_minimized: false,
    };
    platform::run(options, &mut app).map_err(|_| error.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn popup() -> Popup {
        popup_with(false, vec![])
    }

    fn popup_with(dark: bool, rows: Vec<Row>) -> Popup {
        let assets = load();
        let (pipe, _) = std::sync::mpsc::sync_channel(4);
        let picker = Picker {
            query: String::new(),
            requested: 1,
            selected: 0,
            page: Arc::new(Screen {
                serial: 1,
                dark,
                capture: true,
                rows,
            }),
            focused: true,
            pipe,
        };
        Popup(
            Runtime::new(picker, stylist(assets.sheet, 580., 540., dark), assets.text),
            None,
        )
    }

    fn saved_rows() -> Vec<Row> {
        let row = |kind: &str, title: &str, subtitle: &str, actions: &[&str]| Row {
            kind: kind.into(),
            title: title.into(),
            subtitle: subtitle.into(),
            actions: actions.iter().map(|name| (*name).into()).collect(),
        };
        let login = ["Copy password", "Copy username", "Copy 2FA code"];
        vec![
            row("login", "GitHub", "alex@home.test", &login),
            row("login", "Harbor Bank", "alex@home.test", &login),
            row("login", "Orbit Travel", "alex@studio.test", &login[..2]),
            row("identity", "Passport", "Identity", &["Copy full name"]),
            row("secure_note", "Spare key", "", &[OPEN]),
        ]
    }

    fn brightness(canvas: &Canvas, x: usize, y: usize) -> u32 {
        canvas.pixel(x, y)[..3]
            .iter()
            .map(|part| u32::from(*part))
            .sum()
    }

    #[test]
    fn the_picker_is_readable_in_both_themes() {
        for dark in [false, true] {
            let mut popup = popup_with(dark, saved_rows());
            let mut canvas = Canvas::new(580, 540, 1., latticeui::style::value::Rgba::WHITE);
            popup.draw(&mut canvas);
            if let Some(folder) = std::env::var_os("SESAME_DESIGN_OUT") {
                let mut bytes = b"P6\n580 540\n255\n".to_vec();
                for y in 0..540 {
                    for x in 0..580 {
                        bytes.extend_from_slice(&canvas.pixel(x, y)[..3]);
                    }
                }
                let theme = if dark { "dark" } else { "light" };
                let name = format!("quick-window-580-{theme}.ppm");
                std::fs::write(std::path::Path::new(&folder).join(name), bytes).unwrap();
            }
            for (x, y) in [(3, 3), (576, 3), (3, 536), (576, 536)] {
                let edge = brightness(&canvas, x, y);
                assert!(
                    if dark { edge < 200 } else { edge > 700 },
                    "{x},{y}: {edge}"
                );
            }
            let tree = popup.0.view().doc.clone();
            let title = tree
                .descendants(tree.root())
                .into_iter()
                .find(|node| tree.text(*node) == Some("Harbor Bank"))
                .unwrap();
            let place = popup
                .0
                .view()
                .visible_bounds(tree.parent(title).unwrap())
                .unwrap();
            assert!(place.x >= 16. && place.width > 40., "{place:?}");
            let page = brightness(&canvas, 3, 536);
            let contrast = (place.x as usize..(place.x + place.width) as usize)
                .flat_map(|x| {
                    (place.y as usize..(place.y + place.height) as usize).map(move |y| (x, y))
                })
                .map(|(x, y)| brightness(&canvas, x, y).abs_diff(page))
                .max()
                .unwrap();
            assert!(contrast > 380, "dark {dark}: {contrast}");
        }
    }

    fn labels(popup: &mut Popup, class: &str) -> Vec<String> {
        popup.0.view_mut().update().unwrap();
        let doc = &popup.0.view().doc;
        let bar = doc.descendants(doc.root()).into_iter().find(|node| {
            doc.element(*node)
                .is_some_and(|found| found.has_class(class))
        });
        bar.into_iter()
            .flat_map(|bar| doc.descendants(bar))
            .filter_map(|node| doc.text(node).map(str::to_owned))
            .collect()
    }

    fn press(popup: &mut Popup, label: &str) {
        popup.0.view_mut().update().unwrap();
        let doc = &popup.0.view().doc;
        let node = doc
            .descendants(doc.root())
            .into_iter()
            .find(|node| {
                doc.element(*node)
                    .is_some_and(|found| found.get_attr("aria-label") == Some(label))
            })
            .unwrap();
        popup.0.apply(vec![latticeui::view::Action::Click(node)]);
    }

    #[test]
    fn the_action_bar_belongs_to_the_chosen_item() {
        let mut popup = popup_with(false, saved_rows());
        let first = ["Copy password", "Copy username", "Copy 2FA code", OPEN];
        assert_eq!(labels(&mut popup, "picker-actions"), first);
        press(&mut popup, "More for Orbit Travel");
        assert_eq!(popup.0.program.selected, 2);
        let next = ["Copy password", "Copy username", OPEN];
        assert_eq!(labels(&mut popup, "picker-actions"), next);
        let redraw = |popup: &mut Popup| {
            popup.0.sender().send(Action::Start).unwrap();
            popup.0.advance(Duration::ZERO);
        };
        popup.0.program.selected = 4;
        redraw(&mut popup);
        assert_eq!(labels(&mut popup, "picker-actions"), [OPEN]);
        popup.0.program.requested += 1;
        redraw(&mut popup);
        assert!(labels(&mut popup, "picker-actions").is_empty());
    }

    #[test]
    fn the_picker_stays_out_of_screenshots_unless_capture_is_allowed() {
        let mut popup = popup();
        assert!(!popup.excluded_from_capture());
        Arc::get_mut(&mut popup.0.program.page).unwrap().capture = false;
        assert!(popup.excluded_from_capture());
    }

    #[test]
    fn the_picker_survives_a_brief_loss_of_focus() {
        let mut popup = popup();
        assert!(!popup.event(&Input::Focus(false)).close);
        let lost = Instant::now();
        assert!(!popup.0.program.focused);
        assert!(popup.wake().is_some_and(|at| at <= lost + FOCUS_GRACE));
        assert!(!popup.tick(lost).close);
        assert!(!popup.event(&Input::Focus(true)).close);
        assert!(popup.0.program.focused);
        assert!(!popup.tick(lost + FOCUS_GRACE * 2).close);
        popup.event(&Input::Focus(false));
        let first = popup.1;
        popup.event(&Input::Focus(false));
        assert_eq!(popup.1, first);
        assert!(popup.tick(Instant::now() + FOCUS_GRACE).close);
    }

    #[test]
    fn a_picker_that_handed_over_a_choice_does_not_close_itself() {
        let mut popup = popup();
        popup.0.program.focused = false;
        popup.event(&Input::Focus(false));
        assert!(!popup.tick(Instant::now() + FOCUS_GRACE * 2).close);
    }
}
