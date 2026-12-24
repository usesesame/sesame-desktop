use super::*;
use latticeui::{
    platform::{self, App, ClipboardRequest, Event as Input, Key, Reply, WindowOptions},
    raster::{Canvas, PixelRect},
    text::SystemText,
    ui::{Context, El, Program, Runtime, el},
};
use sesame_native_ui::{load, stylist};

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
                                .attr("title", "Open in Sesame")
                                .on_click(Action::Select(serial, index, None))
                                .child(
                                    el("span")
                                        .class("quick-copy")
                                        .child(el("strong").text(row.title.clone()))
                                        .child(el("small").text(row.subtitle.clone())),
                                ),
                        )
                        .children((row.actions.len() > 1 && index != selected).then(|| {
                            el("button")
                                .class("text-button")
                                .attr("type", "button")
                                .text("More")
                                .on_click(Action::Highlight(serial, index))
                        }))
                        .children(
                            row.actions
                                .first()
                                .filter(|label| label.as_str() != "Open in Sesame")
                                .map(|label| {
                                    el("button")
                                        .class("text-button")
                                        .attr("type", "button")
                                        .text(label.clone())
                                        .on_click(Action::Select(serial, index, Some(0)))
                                }),
                        ),
                );
            }
            if let Some(row) = self.page.rows.get(selected) {
                results = results.child(el("div").class("picker-actions").children(
                    row.actions.iter().enumerate().skip(1).map(|(index, name)| {
                        el("button")
                            .key(index)
                            .attr("type", "button")
                            .class("secondary-button")
                            .on_click(Action::Select(serial, selected, Some(index)))
                            .text(name.clone())
                    }),
                ));
            }
        }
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
                .child(results),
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

struct Popup(Runtime<Picker, SystemText>);
impl App for Popup {
    fn connect(&mut self, waker: platform::Waker) {
        self.0.connect(waker)
    }
    fn event(&mut self, event: &Input) -> Reply {
        if let Input::Focus(active) = event {
            if !active && self.0.program.focused {
                return Reply {
                    close: true,
                    ..Default::default()
                };
            }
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
        self.0.tick(now)
    }
    fn wake(&mut self) -> Option<Instant> {
        self.0.wake()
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
    let mut app = Popup(Runtime::new(picker, style, assets.text));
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
