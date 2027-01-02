use super::*;
use crate::approval::UpdateState;
use latticeui::{dom::NodeId, view::View};

pub(super) const TITLE_BAR: latticeui::platform::TitleBar = latticeui::platform::TitleBar {
    height: 36,
    button_width: 46,
};

#[derive(Default)]
pub(super) struct Unlock {
    pub(super) password: Secret,
    pub(super) peek: bool,
    pub(super) error: Option<std::borrow::Cow<'static, str>>,
    pub(super) waiting: Option<String>,
    pub(super) note: Option<std::borrow::Cow<'static, str>>,
}

pub(super) fn drags_window<M: TextMeasure>(view: &View<M>, x: f32, y: f32) -> bool {
    let doc = &view.doc;
    let has = |node, class| doc.element(node).is_some_and(|e| e.has_class(class));
    let is_bar = |&node: &NodeId| has(node, "app-chrome");
    let is_button = |&node: &NodeId| doc.element(node).is_some_and(|e| e.tag == "button");
    let bar = doc.descendants(doc.root()).into_iter().find(is_bar);
    let bounds = bar.and_then(|bar| view.visible_bounds(bar));
    let Some(hit) = view.hit_test(x, y) else {
        return false;
    };
    let empty = std::iter::once(hit)
        .chain(doc.ancestors(hit))
        .find(|node| is_bar(node) || is_button(node))
        .is_some_and(|node| is_bar(&node));
    bounds.is_some_and(|bar| y < bar.y + bar.height) && (empty || has(hit, "modal-backdrop"))
}

pub(super) fn on_enter(msg: Msg) -> impl Fn(&KeyEvent) -> Option<Msg> + 'static {
    move |event| (event.key == Key::Enter && event.pressed && !event.repeat).then(|| msg.clone())
}

pub(super) fn enters(input: El<Msg>, msg: Option<Msg>) -> El<Msg> {
    match msg {
        Some(msg) => input.on_key(on_enter(msg)),
        None => input,
    }
}

impl Desktop {
    pub(super) fn can_peek(&self) -> bool {
        let typed = if self.is_setup_active() {
            &self.workflows.setup.password
        } else {
            match self.workflows.unlock_method {
                backend::UnlockMethod::RecoveryKit => &self.workflows.unlock_recovery,
                _ => &self.unlock.password,
            }
        };
        self.page.is_none() && !typed.is_empty()
    }

    pub(super) fn door_field(&self, input: El<Msg>, peekable: bool) -> El<Msg> {
        let shown = self.unlock.peek;
        let kind = if shown { "text" } else { "password" };
        let label = if shown {
            "Hide what you typed"
        } else {
            "Show what you typed"
        };
        el("div")
            .class("door-field")
            .class_if("shown", shown)
            .child(input.attr("type", kind))
            .children(peekable.then(|| {
                el("button")
                    .id("door-peek")
                    .attr("type", "button")
                    .class("icon-button")
                    .attr("aria-label", label)
                    .attr("title", label)
                    .attr("aria-pressed", &shown.to_string())
                    .attr_if("disabled", "", !self.can_peek())
                    .on_click(Msg::Workflow(WorkflowMsg::Peek))
                    .child(icon(if shown { "eye-off" } else { "eye" }, 18, 1.8))
            }))
    }

    pub(super) fn pin_length(&self) -> usize {
        if self.store.backed_by_vault() {
            workflows::MIN_SAVED_PIN_DIGITS
        } else {
            workflows::MIN_PIN_DIGITS
        }
    }

    fn window_controls(&self, commands: &[WindowCommand]) -> Option<El<Msg>> {
        let button = |&action: &WindowCommand| {
            let (label, glyph) = match action {
                WindowCommand::Minimize => ("Minimize", "minimize"),
                WindowCommand::ToggleMaximize if self.title_bar.maximized => ("Restore", "restore"),
                WindowCommand::ToggleMaximize => ("Maximize", "maximize"),
                _ if self.closes_to_tray() => ("Hide Sesame to tray", "close"),
                _ => ("Close Sesame", "close"),
            };
            let button = el("button")
                .key(format!("{action:?}"))
                .attr("type", "button")
                .class("window-control")
                .class_if("close", action == WindowCommand::Close)
                .class_if("native-hover", self.title_bar.hovered == Some(action))
                .attr("aria-label", label)
                .attr("title", label)
                .child(window_glyph(glyph))
                .on_click(Msg::Window(action));
            if cfg!(target_os = "windows") {
                button.style(&format!("width:{}px", TITLE_BAR.button_width))
            } else {
                button
            }
        };
        (!commands.is_empty()).then(|| {
            el("div")
                .class("window-controls")
                .attr("role", "group")
                .attr("aria-label", "Window controls")
                .children(commands.iter().map(button))
        })
    }

    pub(super) fn chrome(&self) -> El<Msg> {
        let header = el("header").class("app-chrome");
        let header = if cfg!(target_os = "windows") {
            header
                .class("windows-title-bar")
                .style(&format!("height:{}px", TITLE_BAR.height))
        } else {
            header
        };
        let buttons = &self.title_bar.buttons;
        let [left, right] = if cfg!(target_os = "macos") {
            [None, None]
        } else {
            [buttons.left(), buttons.right()].map(|side| self.window_controls(side))
        };
        header
            .children(left)
            .child(
                el("div")
                    .class("chrome-brand")
                    .child(brand_mark("chrome-mark"))
                    .child(el("span").class("chrome-name").text("Sesame")),
            )
            .child(el("div").class("chrome-drag-space"))
            .children(self.kit_request_alert())
            .children(self.idle_alert())
            .children(right)
    }

    pub(super) fn command_window(&mut self, command: WindowCommand, cx: &mut Context<Msg>) {
        if self.store.typing.is_some() {
            self.retire_release(cx);
        }
        self.window_command = Some(
            if command == WindowCommand::Close && self.closes_to_tray() {
                WindowCommand::Hide
            } else {
                command
            },
        );
    }

    pub(super) fn free_window_button(&self, pressed: WindowCommand, cx: &mut Context<Msg>) {
        if self.page.is_none() && !self.is_setup_active() {
            cx.focus(self.unlock_target());
        } else if pressed != WindowCommand::ToggleMaximize {
            cx.blur();
        }
    }

    pub(super) fn settle_into_tray(&mut self) {
        if self.hide_into_tray && self.closes_to_tray() {
            self.hide_into_tray = false;
            self.window_command = Some(WindowCommand::Hide);
        }
    }

    pub(super) fn closes_to_tray(&self) -> bool {
        self.integrations.shell.tray_enabled
            && !self.integrations.shell.tray_missing
            && self
                .shell_host
                .as_ref()
                .is_some_and(|host| host.registers_in_background())
    }

    pub(super) fn unlock_target(&self) -> &'static str {
        match self.workflows.unlock_method {
            backend::UnlockMethod::Password => PASSWORD_ID,
            backend::UnlockMethod::Pin => "unlock-pin",
            backend::UnlockMethod::RecoveryKit => "unlock-recovery",
            backend::UnlockMethod::WindowsHello => "unlock-hello-submit",
        }
    }

    pub(super) fn blocked_screen(&self, reason: &str) -> El<Msg> {
        opening_panel(
            false,
            el("section")
                .class("unlock-card")
                .attr("role", "alert")
                .attr("aria-labelledby", "blocked-heading")
                .child(
                    el("h1")
                        .id("blocked-heading")
                        .text("Sesame can't open your vault"),
                )
                .child(el("p").text(reason))
                .child(
                    el("button")
                        .id("blocked-quit")
                        .attr("type", "button")
                        .class("primary-button full")
                        .on_click(Msg::Window(WindowCommand::Close))
                        .text("Quit Sesame"),
                ),
        )
    }

    fn pin_entry(&self) -> El<Msg> {
        let failed = self.unlock.error.is_some();
        let typed = self.workflows.unlock_pin.len();
        let slots = typed.max(self.pin_length());
        el("div")
            .class("pin-entry")
            .class_if("failed", failed)
            .class_if("long", slots > 8)
            .child(
                el("input")
                    .key(self.workflows.pin_presses)
                    .id("unlock-pin")
                    .attr("type", "password")
                    .attr_if("aria-invalid", "true", failed)
                    .attr_if("aria-describedby", "unlock-error", failed)
                    .secret_value(&self.workflows.unlock_pin)
                    .on_key(on_enter(Msg::Workflow(WorkflowMsg::SubmitPinUnlock)))
                    .on_secret_input(|s| Msg::Workflow(WorkflowMsg::UnlockPinInput(s))),
            )
            .child(
                el("div")
                    .class("pin-dots")
                    .attr("aria-hidden", "true")
                    .children((0..slots).map(|slot| {
                        el("span")
                            .key(slot)
                            .class("pin-dot")
                            .class_if("filled", slot < typed)
                    })),
            )
    }

    fn pin_pad(&self) -> El<Msg> {
        let key = |id: String, label: String, message: WorkflowMsg| {
            el("button")
                .key(&id)
                .id(&id)
                .attr("type", "button")
                .attr("tabindex", "-1")
                .attr("aria-label", &label)
                .class("pin-key")
                .on_click(Msg::Workflow(message))
        };
        let digit = |digit: u8| {
            key(
                format!("pin-key-{digit}"),
                digit.to_string(),
                WorkflowMsg::PinKey(workflows::PinKey::Digit(digit)),
            )
            .text(digit.to_string())
        };
        el("div")
            .class("pin-pad")
            .children((1..10).map(digit))
            .child(
                key(
                    "pin-key-erase".into(),
                    "Delete".into(),
                    WorkflowMsg::PinKey(workflows::PinKey::Erase),
                )
                .class("quiet")
                .attr_if("disabled", "", self.workflows.unlock_pin.is_empty())
                .child(icon("erase", 24, 1.7)),
            )
            .child(digit(0))
            .child(
                key(
                    "pin-key-open".into(),
                    "Unlock".into(),
                    WorkflowMsg::SubmitPinUnlock,
                )
                .class("open")
                .class_if("early", self.workflows.unlock_pin.len() < self.pin_length())
                .child(icon("arrow-right", 24, 2.1)),
            )
    }

    pub(super) fn unlock_screen(&self) -> El<Msg> {
        if self.store.unlocking() {
            return opening_panel(
                self.closing,
                el("section")
                    .class("unlock-card unlocking")
                    .attr("aria-labelledby", "unlock-heading")
                    .child(el("h1").id("unlock-heading").attr("role", "status").text(
                        if self.is_setup_active() {
                            "Saving setup…"
                        } else {
                            "Unlocking vault…"
                        },
                    ))
                    .child(
                        el("button")
                            .id("cancel-unlock")
                            .class("secondary-button")
                            .on_click(Msg::Lock)
                            .text("Cancel"),
                    ),
            );
        }
        if self.store.backed_by_vault() && !self.store.requires_password {
            let card = el("section")
                .class("unlock-card")
                .attr("aria-labelledby", "unlock-heading")
                .child(el("h1").id("unlock-heading").text("Test vault locked"))
                .child(el("p").text("Reopen this disposable vault to see your saved logins. Closing the window deletes the vault."))
                .children(self.unlock.error.as_ref().map(|s| el("p").class("form-error").attr("role", "alert").text(s.to_string())))
                .child(
                    el("button")
                        .class("primary-button full")
                        .id(PASSWORD_ID)
                        .on_click(Msg::Reopen)
                        .text("Reopen test vault"),
                );
            return opening_panel(self.closing, card);
        }
        let method = self.workflows.unlock_method;
        let (heading, hint) = match method {
            backend::UnlockMethod::Password => ("Open Sesame", None),
            backend::UnlockMethod::Pin => ("Enter your PIN", None),
            backend::UnlockMethod::RecoveryKit => {
                ("Use your kit", Some("Use the newest kit you saved."))
            }
            backend::UnlockMethod::WindowsHello => ("Use Windows Hello", None),
        };
        let prefs = &self.workflows.security_prefs;
        let methods = el("div").class("unlock-methods").children(
            [
                (
                    backend::UnlockMethod::Password,
                    "Use master password",
                    "unlock-method-password",
                    true,
                ),
                (
                    backend::UnlockMethod::Pin,
                    "Use PIN",
                    "unlock-method-pin",
                    prefs.pin_offered || prefs.pin_enabled,
                ),
                (
                    backend::UnlockMethod::WindowsHello,
                    "Use Windows Hello",
                    "unlock-method-hello",
                    prefs.windows_hello_available,
                ),
                (
                    backend::UnlockMethod::RecoveryKit,
                    "Forgot your password?",
                    "unlock-method-recovery",
                    true,
                ),
            ]
            .into_iter()
            .filter(|(m, _, _, available)| {
                let detour = method == backend::UnlockMethod::Pin
                    && *m == backend::UnlockMethod::RecoveryKit;
                *available && *m != method && !detour
            })
            .map(|(m, label, id, _)| {
                let locked = m == backend::UnlockMethod::Pin
                    && prefs.pin_attempts >= workflows::MAX_PIN_ATTEMPTS;
                el("button")
                    .key(id)
                    .id(id)
                    .attr("type", "button")
                    .class("text-button")
                    .attr_if("disabled", "", locked)
                    .on_click(Msg::Workflow(WorkflowMsg::SelectUnlockMethod(m)))
                    .text(label)
            }),
        );
        let mut form = el("form").key(heading);
        match method {
            backend::UnlockMethod::Password => {
                form = form
                    .child(el("label").attr("for", PASSWORD_ID).text("Master password"))
                    .child(
                        self.door_field(
                            el("input")
                                .id(PASSWORD_ID)
                                .attr("name", PASSWORD_ID)
                                .attr_if("aria-invalid", "true", self.unlock.error.is_some())
                                .attr_if(
                                    "aria-describedby",
                                    "unlock-error",
                                    self.unlock.error.is_some(),
                                )
                                .attr("spellcheck", "false")
                                .secret_value(&self.unlock.password)
                                .on_key(on_enter(Msg::Unlock))
                                .on_secret_input(Msg::Password),
                            true,
                        ),
                    );
            }
            backend::UnlockMethod::Pin => {
                form = form
                    .child(
                        el("label")
                            .id("unlock-method-pin")
                            .class("sr-only")
                            .attr("for", "unlock-pin")
                            .on_click(Msg::Workflow(WorkflowMsg::SelectUnlockMethod(
                                backend::UnlockMethod::Pin,
                            )))
                            .text("Vault PIN"),
                    )
                    .child(self.pin_entry());
            }
            backend::UnlockMethod::RecoveryKit => {
                form = form
                    .child(
                        el("label")
                            .attr("for", "unlock-recovery")
                            .text("Recovery kit"),
                    )
                    .child(
                        self.door_field(
                            el("input")
                                .id("unlock-recovery")
                                .attr_if("aria-invalid", "true", self.unlock.error.is_some())
                                .attr_if(
                                    "aria-describedby",
                                    "unlock-error",
                                    self.unlock.error.is_some(),
                                )
                                .secret_value(&self.workflows.unlock_recovery)
                                .on_key(on_enter(Msg::Workflow(WorkflowMsg::SubmitRecoveryUnlock)))
                                .on_secret_input(|s| {
                                    Msg::Workflow(WorkflowMsg::UnlockRecoveryInput(s))
                                }),
                            true,
                        ),
                    );
            }
            backend::UnlockMethod::WindowsHello => {
                form = form.child(el("p").class("workflow-meta").text(
                    if self.workflows.security_prefs.windows_hello_available {
                        "Confirm it's you to open your vault."
                    } else {
                        "Windows Hello isn't available here. Use your master password."
                    },
                ));
            }
        }
        let failed = self.unlock.error.as_ref().map(|error| {
            el("p")
                .id("unlock-error")
                .class("form-error")
                .attr("role", "alert")
                .text(error.to_string())
        });
        form = if method == backend::UnlockMethod::Pin {
            form.child(el("div").class("pin-note").children(failed))
        } else {
            form.children(failed)
        };
        let (submit_id, submit_msg, submit_label) = match method {
            backend::UnlockMethod::Password => ("unlock-vault", Msg::Unlock, "Unlock"),
            backend::UnlockMethod::Pin => (
                "unlock-pin-submit",
                Msg::Workflow(WorkflowMsg::SubmitPinUnlock),
                "Unlock",
            ),
            backend::UnlockMethod::RecoveryKit => (
                "unlock-recovery-submit",
                Msg::Workflow(WorkflowMsg::SubmitRecoveryUnlock),
                "Unlock",
            ),
            backend::UnlockMethod::WindowsHello => (
                "unlock-hello-submit",
                Msg::Workflow(WorkflowMsg::SubmitWindowsHello),
                "Unlock",
            ),
        };
        form = form
            .children((method == backend::UnlockMethod::Pin).then(|| self.pin_pad()))
            .child(
                el("button")
                    .class("primary-button full")
                    .attr("type", "submit")
                    .id(submit_id)
                    .on_click(submit_msg)
                    .text(submit_label),
            )
            .child(methods);
        opening_panel(
            self.closing,
            el("section")
                .class("unlock-card")
                .class_if("with-pin", method == backend::UnlockMethod::Pin)
                .attr("aria-labelledby", "unlock-heading")
                .child(el("h1").id("unlock-heading").text(heading))
                .children(self.unlock.note.as_ref().map(|said| {
                    el("p")
                        .id("restore-result")
                        .class("workflow-notice")
                        .attr("role", "status")
                        .text(vault_text(said))
                }))
                .children(match &self.unlock.waiting {
                    Some(reason) => Some(
                        el("p")
                            .id("unlock-waiting")
                            .attr("role", "status")
                            .text(vault_text(reason)),
                    ),
                    None => hint.map(|text| el("p").text(text)),
                })
                .children(self.screen_lock_is_unwatched().then(|| {
                    el("p")
                        .id("screen-lock-warning")
                        .class("workflow-notice")
                        .attr("role", "status")
                        .text(notices::UNWATCHED_SCREEN)
                }))
                .child(form)
                .children(self.integrations.about.available.as_ref().map(|update| {
                    let note = match update.state {
                        UpdateState::Installed { .. } => update.message(),
                        _ => format!("{}. Unlock to see it in Settings.", update.title()),
                    };
                    el("p").class("tiny-note").text(note)
                }))
                .children((!self.store.requires_password).then(|| {
                    el("p")
                        .class("tiny-note")
                        .text("This is a preview. Nothing you add is saved.")
                })),
        )
    }

    pub(super) fn wants_attention(&self) -> bool {
        workflows::SettingsTab::ALL
            .into_iter()
            .any(|tab| self.needs_attention(tab))
    }

    pub(super) fn sidebar(&self) -> El<Msg> {
        let nav = el("nav")
            .attr("aria-label", "Primary navigation")
            .children((!self.list.pinned_list).then(marker))
            .children(navigation::GROUPS.iter().map(|(label, items)| {
                let mut group = el("div")
                    .key(items[0].item().0)
                    .class("nav-group")
                    .class_if("spare", items[0] != Page::Vault)
                    .class_if("utility", label.is_empty());
                if !label.is_empty() {
                    group = group.child(el("p").class("sr-only").text(*label));
                }
                group.children(items.iter().map(|&page| {
                    let (id, label, glyph) = page.item();
                    let attention = page == Page::Settings && self.wants_attention();
                    let mut button = el("button").key(id).id(&format!("nav-{id}"));
                    if page == Page::Vault && self.can_focus_search() {
                        let current = self.page;
                        button = button.on_key(move |key| input::vault_shortcut(key, current));
                    }
                    let current = self.page.is_some_and(|shown| shown.home() == page);
                    let findings = page == Page::Security && self.findings() > 0;
                    button
                        .attr("type", "button")
                        .class_if("active", current && self.list.menu != Some(VaultMenu::More))
                        .attr_if("aria-current", "page", current)
                        .attr(
                            "aria-label",
                            &if findings {
                                format!("{label}, {}", self.findings_label())
                            } else if attention {
                                format!("{label}, needs attention")
                            } else {
                                label.to_string()
                            },
                        )
                        .attr("title", label)
                        .on_click(Msg::Navigate(page))
                        .child(
                            el("span")
                                .class("nav-icon")
                                .attr("aria-hidden", "true")
                                .child(icon(glyph, 18, 1.7))
                                .children(attention.then(|| el("span").class("nav-attention"))),
                        )
                        .child(el("span").class("nav-text").text(label))
                        .children(findings.then(|| {
                            el("span")
                                .class("nav-count")
                                .attr("aria-hidden", "true")
                                .text(self.findings().to_string())
                        }))
                        .children(
                            findings
                                .then(|| el("span").class("nav-flag").attr("aria-hidden", "true")),
                        )
                }))
            }))
            .children((!self.list.pinned_list).then(|| self.choices(VaultMenu::More)));
        let minutes = self.workflows.security_prefs.auto_lock_minutes;
        el("aside").class("sidebar").child(nav).child(
            el("div")
                .class("sidebar-bottom")
                .children(self.update_notice("sidebar-update"))
                .children(self.vault_status())
                .child(
                    el("button")
                        .attr("type", "button")
                        .class("lock-button")
                        .attr("aria-label", "Lock vault")
                        .attr(
                            "title",
                            if cfg!(target_os = "macos") {
                                "Lock vault (Cmd+L)"
                            } else {
                                "Lock vault (Ctrl+L)"
                            },
                        )
                        .attr(
                            "aria-keyshortcuts",
                            if cfg!(target_os = "macos") {
                                "Meta+L"
                            } else {
                                "Control+L"
                            },
                        )
                        .on_click(Msg::Lock)
                        .child(
                            el("span")
                                .class("nav-icon")
                                .attr("aria-hidden", "true")
                                .child(icon("lock", 18, 1.7)),
                        )
                        .attr("aria-describedby", "lock-delay")
                        .child(
                            el("span").class("nav-text").text("Lock").child(
                                el("small")
                                    .class("lock-time")
                                    .attr("aria-hidden", "true")
                                    .text(format!("{minutes} min")),
                            ),
                        )
                        .child(
                            el("span")
                                .id("lock-delay")
                                .class("sr-only")
                                .text(format!("Auto-lock after {minutes} min")),
                        ),
                ),
        )
    }
}

pub(super) fn opening_panel(closing: bool, card: El<Msg>) -> El<Msg> {
    el("main").class("opening-frame").child(
        el("div").class("opening-hall").child(
            el("div")
                .class("opening-panel")
                .class_if("closing", closing)
                .children(opening::door_steps())
                .child(opening::door_key())
                .child(card)
                .children(closing.then(opening::door_closing).into_iter().flatten()),
        ),
    )
}
