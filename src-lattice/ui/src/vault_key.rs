use super::*;
use crate::pages::setting;
use crate::settings::switch;
use backend::{Change, Failure, KeyChange};
use store::MutationKind;
use worker::{Outcome, Request, ResultData};

const PASSWORD_LENGTH: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyForm {
    Password,
    RequestKit,
    IssueKit,
    StopAsking,
}

#[derive(Clone, Debug)]
pub enum KeyMsg {
    Open(KeyForm),
    Close,
    Current(Secret),
    Kit(Secret),
    Next(Secret),
    Confirm(Secret),
    Prune,
    Submit,
    StartAsking,
    AllowCapture(bool),
    CancelRequest,
    Review,
    Replace,
    Kept,
    Saved,
    SaveFile,
    Done,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sent {
    Form,
    Plain,
    File,
    Done,
}

#[derive(Default)]
pub(super) struct VaultKey {
    form: Option<KeyForm>,
    sent: Option<Sent>,
    pub(super) current: Secret,
    kit: Secret,
    next: Secret,
    confirm: Secret,
    prune: bool,
    saved: bool,
    file_saved: bool,
    error: Option<Arc<str>>,
    notice: Option<&'static str>,
}

impl VaultKey {
    fn close(&mut self) {
        *self = Self {
            sent: self.sent,
            saved: self.saved,
            file_saved: self.file_saved,
            ..Self::default()
        };
    }

    pub(super) fn leave(&mut self) {
        if self.sent.is_none() {
            self.close();
        }
    }

    fn missing(&self, form: KeyForm) -> Option<(&'static str, &'static str)> {
        if form != KeyForm::Password {
            return self
                .current
                .is_empty()
                .then_some(("key-current", "Enter your master password."));
        }
        if self.kit.expose().trim().is_empty() {
            Some(("key-kit", "Enter your recovery kit."))
        } else if self.next.expose().chars().count() < PASSWORD_LENGTH {
            Some(("key-next", "Use at least 12 characters."))
        } else if self.next != self.confirm {
            Some(("key-confirm", "The new passwords do not match."))
        } else {
            None
        }
    }
}

fn field(
    id: &'static str,
    label: &'static str,
    value: &Secret,
    busy: bool,
    update: fn(Secret) -> KeyMsg,
    submit: KeyMsg,
) -> El<Msg> {
    el("label").child(el("span").text(label)).child(
        el("input")
            .id(id)
            .attr("type", "password")
            .attr_if("disabled", "", busy)
            .secret_value(value)
            .on_secret_input(move |value| Msg::Key(update(value)))
            .on_key(shell::on_enter(Msg::Key(submit))),
    )
}

pub(super) fn checkbox(
    id: &'static str,
    label: &'static str,
    checked: bool,
    message: Msg,
) -> El<Msg> {
    el("label")
        .class("recovery-confirm")
        .child(
            el("input")
                .id(id)
                .checkbox(checked, false)
                .on_click(message),
        )
        .child(el("span").text(label))
}

fn dialog(heading: &'static str, first: &str, cancel: KeyMsg, body: Vec<El<Msg>>) -> El<Msg> {
    el("div")
        .key(heading)
        .class("modal-backdrop native-editor")
        .modal("key-heading", first, SEARCH_ID, Msg::Key(cancel))
        .child(
            el("section")
                .class("modal change-master-password-modal")
                .child(el("h2").id("key-heading").text(heading))
                .children(body),
        )
}

pub(super) fn kit_code(kit: &Secret) -> El<Msg> {
    el("div")
        .class("setup-kit")
        .attr("aria-hidden", "true")
        .children(kit.expose().split_inclusive('-').map(|group| {
            el("code").children(
                group
                    .chars()
                    .map(|letter| el("span").text(letter.to_string())),
            )
        }))
}

impl Desktop {
    pub(super) fn new_kit(&self) -> Option<&backend::NewKit> {
        self.store.connected.data.as_ref()?.desktop.new_kit.as_ref()
    }

    pub(super) fn key_dialog_open(&self) -> bool {
        self.new_kit().is_some() || self.workflows.vault_key.form.is_some()
    }

    pub(super) fn key_error(&self) -> Option<&Arc<str>> {
        let error = self.workflows.vault_key.error.as_ref();
        error.filter(|_| !self.key_dialog_open())
    }

    pub(super) fn key_dialog(&self) -> Option<El<Msg>> {
        let state = &self.workflows.vault_key;
        if let Some(kit) = self.new_kit() {
            return Some(self.new_kit_dialog(kit));
        }
        let form = state.form?;
        let busy = state.sent.is_some();
        let (heading, detail, action) = match form {
            KeyForm::Password => (
                "Change master password",
                "You also get a new recovery kit. PIN and Windows Hello turn off.",
                "Change password",
            ),
            KeyForm::RequestKit => (
                "Request a new recovery kit",
                "The new kit is ready in 72 hours.",
                "Request kit",
            ),
            KeyForm::IssueKit => (
                "Get your new recovery kit",
                "The old kit stops working, and PIN and Windows Hello turn off.",
                "Get kit",
            ),
            KeyForm::StopAsking => (
                "Stop asking for your password",
                "Passwords and hidden fields will show without asking while the vault is unlocked.",
                "Turn off",
            ),
        };
        let mut fields = el("form").child(field(
            "key-current",
            if form == KeyForm::Password {
                "Current master password"
            } else {
                "Master password"
            },
            &state.current,
            busy,
            KeyMsg::Current,
            KeyMsg::Submit,
        ));
        if form == KeyForm::Password {
            fields = fields
                .child(
                    el("p")
                        .class("change-password-note")
                        .text("Leave this blank if you forgot it."),
                )
                .child(field(
                    "key-kit",
                    "Recovery kit",
                    &state.kit,
                    busy,
                    KeyMsg::Kit,
                    KeyMsg::Submit,
                ))
                .child(
                    el("button")
                        .id("key-lost-kit")
                        .attr("type", "button")
                        .class("text-button change-password-forgot")
                        .attr_if("disabled", "", busy)
                        .on_click(Msg::Key(KeyMsg::Open(KeyForm::RequestKit)))
                        .text("Lost your kit?"),
                )
                .child(field(
                    "key-next",
                    "New master password",
                    &state.next,
                    busy,
                    KeyMsg::Next,
                    KeyMsg::Submit,
                ))
                .child(field(
                    "key-confirm",
                    "Confirm new master password",
                    &state.confirm,
                    busy,
                    KeyMsg::Confirm,
                    KeyMsg::Submit,
                ));
        }
        if form == KeyForm::IssueKit {
            fields = fields.child(checkbox(
                "key-prune",
                "Also delete the backups in this vault folder",
                state.prune,
                Msg::Key(KeyMsg::Prune),
            ));
        }
        fields = fields
            .children(state.error.as_ref().map(|error| {
                el("p")
                    .id("key-error")
                    .class("form-error")
                    .attr("role", "alert")
                    .text(error.to_string())
            }))
            .child(
                el("div")
                    .class("confirm-actions")
                    .child(
                        el("button")
                            .id("key-cancel")
                            .attr("type", "button")
                            .class("secondary-button")
                            .attr_if("disabled", "", busy)
                            .on_click(Msg::Key(KeyMsg::Close))
                            .text("Cancel"),
                    )
                    .child(
                        el("button")
                            .id("key-submit")
                            .attr("type", "submit")
                            .class("primary-button")
                            .attr_if("disabled", "", busy)
                            .on_click(Msg::Key(KeyMsg::Submit))
                            .text(if busy { "Working…" } else { action }),
                    ),
            );
        let dialog = dialog(
            heading,
            "key-current",
            KeyMsg::Close,
            vec![el("p").text(detail), fields],
        );
        let making_kit = busy && matches!(form, KeyForm::Password | KeyForm::IssueKit);
        Some(if making_kit {
            dialog
        } else {
            dialog.on_key(widgets::lock_key)
        })
    }

    fn new_kit_dialog(&self, kit: &backend::NewKit) -> El<Msg> {
        let state = &self.workflows.vault_key;
        let busy = state.sent.is_some();
        let mut body = vec![el("p").text(kit.note.clone())];
        body.extend(kit.warning.as_ref().map(|warning| {
            el("p")
                .class("backup-removal-warning")
                .attr("role", "alert")
                .text(warning.clone())
        }));
        body.push(kit_code(&kit.kit).id("new-recovery-kit"));
        let mut form = el("form");
        form = if state.file_saved {
            form.child(
                el("p")
                    .class("change-password-note")
                    .attr("role", "status")
                    .text("Saved to a file."),
            )
        } else {
            form.child(field(
                "key-file-proof",
                "Master password, to save the kit to a file",
                &state.current,
                busy,
                KeyMsg::Current,
                KeyMsg::SaveFile,
            ))
            .child(
                el("button")
                    .id("key-save-file")
                    .attr("type", "button")
                    .class("text-button change-password-forgot")
                    .attr_if("disabled", "", busy)
                    .on_click(Msg::Key(KeyMsg::SaveFile))
                    .text("Save to a file"),
            )
        };
        form = form
            .child(checkbox(
                "key-saved",
                "I saved this outside Sesame",
                state.saved,
                Msg::Key(KeyMsg::Saved),
            ))
            .children(state.error.as_ref().map(|error| {
                el("p")
                    .id("key-error")
                    .class("form-error")
                    .attr("role", "alert")
                    .text(error.to_string())
            }))
            .child(
                el("div").class("confirm-actions").child(
                    el("button")
                        .id("key-done")
                        .attr("type", "button")
                        .class("primary-button")
                        .attr_if("disabled", "", busy || !state.saved)
                        .on_click(Msg::Key(KeyMsg::Done))
                        .text("Done"),
                ),
            );
        body.push(form);
        dialog(
            "Save your new recovery kit",
            "key-saved",
            KeyMsg::Done,
            body,
        )
    }

    pub(super) fn kit_request_alert(&self) -> Option<El<Msg>> {
        self.page?;
        self.store
            .connected
            .data
            .as_ref()?
            .desktop
            .kit_request
            .as_ref()?;
        Some(
            el("div")
                .class("idle-warning")
                .attr("role", "alert")
                .child(el("span").text("New recovery kit requested"))
                .child(
                    el("button")
                        .id("review-kit-request")
                        .attr("type", "button")
                        .on_click(Msg::Key(KeyMsg::Review))
                        .text("Review"),
                ),
        )
    }

    pub(super) fn password_switches(&self, desktop: &backend::DesktopServices) -> Vec<El<Msg>> {
        let mut rows = Vec::new();
        if let Some(allowed) = desktop.screen_capture {
            rows.push(
                el("article")
                    .child(setting(
                        "Allow screen capture",
                        "This includes screen sharing.",
                    ))
                    .child(switch(
                        "toggle-screen-capture",
                        "Allow screen capture",
                        allowed,
                        Msg::Key(KeyMsg::AllowCapture(!allowed)),
                    )),
            );
        }
        rows.push(
            el("article")
                .child(setting(
                    "Confirm before showing or copying",
                    "Asks for your master password every two minutes. Codes stay visible.",
                ))
                .child(switch(
                    "toggle-ask-password",
                    "Confirm before showing or copying",
                    desktop.asks_password,
                    Msg::Key(if desktop.asks_password {
                        KeyMsg::Open(KeyForm::StopAsking)
                    } else {
                        KeyMsg::StartAsking
                    }),
                )),
        );
        rows
    }

    pub(super) fn vault_key_section(&self, desktop: &backend::DesktopServices) -> El<Msg> {
        let state = &self.workflows.vault_key;
        let button = |id: &str, label: &str, class: &str, message: KeyMsg| {
            el("button")
                .id(id)
                .attr("type", "button")
                .class(class)
                .attr_if("disabled", "", state.sent.is_some())
                .on_click(Msg::Key(message))
                .text(label)
        };
        let kit = match &desktop.kit_request {
            None => el("article")
                .child(setting(
                    "Recovery kit",
                    "Works if you forget your password. A new one takes 72 hours.",
                ))
                .child(button(
                    "request-kit",
                    "Make a new kit",
                    "secondary-button settings-manage",
                    KeyMsg::Open(KeyForm::RequestKit),
                )),
            Some(request) if request.ready => el("article")
                .child(setting(
                    "Recovery kit",
                    &format!("The kit you requested on {} is ready.", request.requested),
                ))
                .child(
                    el("div")
                        .class("diagnostic-actions")
                        .child(button(
                            "cancel-kit-request",
                            "Cancel request",
                            "text-button",
                            KeyMsg::CancelRequest,
                        ))
                        .child(button(
                            "issue-kit",
                            "Get new kit",
                            "secondary-button settings-manage",
                            KeyMsg::Open(KeyForm::IssueKit),
                        )),
                ),
            Some(request) => el("article")
                .child(
                    el("div")
                        .class("setting-copy")
                        .child(el("strong").text("Recovery kit"))
                        .child(el("p").class("recovery-request-warning").text(format!(
                            "Requested on {}, ready on {}. If this wasn't you, cancel it and change your password.",
                            request.requested, request.ready_on
                        )))
                        .children((!request.time_confirmed).then(|| {
                            el("p").text("Connect to the internet so Sesame can check the time.")
                        })),
                )
                .child(button(
                    "cancel-kit-request",
                    "Cancel request",
                    "secondary-button settings-manage",
                    KeyMsg::CancelRequest,
                )),
        };
        let shown_error = self.key_error();
        el("section")
            .class("settings-group")
            .child(el("h3").text("Password and recovery"))
            .children(shown_error.map(|error| {
                el("p")
                    .id("key-error")
                    .class("workflow-notice danger")
                    .attr("role", "alert")
                    .text(error.to_string())
            }))
            .children(state.notice.map(|notice| {
                el("p")
                    .id("key-notice")
                    .class("workflow-notice")
                    .attr("role", "status")
                    .text(notice)
            }))
            .child(
                el("div")
                    .class("settings-list")
                    .child(
                        el("article")
                            .child(setting(
                                "Master password",
                                "Changing it also replaces your recovery kit.",
                            ))
                            .child(button(
                                "change-master-password",
                                "Change",
                                "secondary-button settings-manage",
                                KeyMsg::Open(KeyForm::Password),
                            )),
                    )
                    .child(kit),
            )
    }

    pub(super) fn key_action(&mut self, message: KeyMsg, cx: &mut Context<Msg>) {
        if self.page.is_none() || self.store.connected.data.is_none() {
            return;
        }
        let shown = self.new_kit().is_some();
        let settings = self.page == Some(Page::Settings)
            && self.workflows.settings_tab == SettingsTab::Security;
        let state = &mut self.workflows.vault_key;
        if state.sent.is_some() {
            return;
        }
        match message {
            KeyMsg::Review if !shown => {
                self.update(Msg::Navigate(Page::Settings), cx);
                self.handle_workflow(WorkflowMsg::SelectSettingsTab(SettingsTab::Security), cx);
            }
            KeyMsg::Replace if !shown => {
                self.key_action(KeyMsg::Review, cx);
                self.key_action(KeyMsg::Open(KeyForm::RequestKit), cx);
            }
            KeyMsg::Kept if !shown => {
                self.send_key_change(Change::Key(KeyChange::KitSaved), Sent::Plain, cx)
            }
            KeyMsg::Open(form) if settings && !shown => {
                state.close();
                state.form = Some(form);
                cx.focus("key-current");
            }
            KeyMsg::Close if !shown => {
                let opener = match state.form {
                    Some(KeyForm::Password) => "change-master-password",
                    Some(KeyForm::RequestKit) => "request-kit",
                    Some(KeyForm::IssueKit) => "issue-kit",
                    Some(KeyForm::StopAsking) => "toggle-ask-password",
                    None => return,
                };
                state.close();
                cx.focus(opener);
            }
            KeyMsg::Current(value) if shown || state.form.is_some() => state.current = value,
            KeyMsg::Kit(value) if state.form.is_some() => state.kit = value,
            KeyMsg::Next(value) if state.form.is_some() => state.next = value,
            KeyMsg::Confirm(value) if state.form.is_some() => state.confirm = value,
            KeyMsg::Prune if state.form == Some(KeyForm::IssueKit) => state.prune = !state.prune,
            KeyMsg::Saved if shown => state.saved = !state.saved,
            KeyMsg::Submit if settings && !shown => {
                let Some(form) = state.form else { return };
                if let Some((target, error)) = state.missing(form) {
                    state.error = Some(error.into());
                    cx.focus(target);
                    return;
                }
                let current = state.current.clone();
                let change = match form {
                    KeyForm::Password => KeyChange::Password {
                        current,
                        kit: state.kit.clone(),
                        next: state.next.clone(),
                    },
                    KeyForm::RequestKit => KeyChange::RequestKit(current),
                    KeyForm::IssueKit => KeyChange::IssueKit {
                        proof: current,
                        prune: state.prune,
                    },
                    KeyForm::StopAsking => KeyChange::AskPassword(false, current),
                };
                self.send_key_change(Change::Key(change), Sent::Form, cx);
            }
            KeyMsg::StartAsking if settings => self.send_key_change(
                Change::Key(KeyChange::AskPassword(true, Secret::new())),
                Sent::Plain,
                cx,
            ),
            KeyMsg::AllowCapture(allowed) if settings => self.send_key_change(
                Change::Key(KeyChange::AllowCapture(allowed)),
                Sent::Plain,
                cx,
            ),
            KeyMsg::CancelRequest if settings => {
                self.send_key_change(Change::Key(KeyChange::CancelRequest), Sent::Plain, cx)
            }
            KeyMsg::SaveFile if shown => {
                if state.current.is_empty() {
                    state.error = Some("Enter your master password.".into());
                    cx.focus("key-file-proof");
                    return;
                }
                let proof = std::mem::take(&mut state.current);
                if let Some(kit) = self.new_kit().map(|held| held.kit.clone()) {
                    self.send_key_change(Change::SaveKit(kit, proof), Sent::File, cx);
                }
            }
            KeyMsg::Done if shown && state.saved => {
                self.send_key_change(Change::Key(KeyChange::KitSaved), Sent::Done, cx)
            }
            _ => {}
        }
    }

    fn send_key_change(&mut self, change: Change, sent: Sent, cx: &mut Context<Msg>) {
        let Some(stamp) = self.store.connected.data.as_ref().map(|data| data.stamp) else {
            return;
        };
        let result =
            self.store
                .submit_mutation(Request::Change(stamp, change), MutationKind::Key, cx);
        let state = &mut self.workflows.vault_key;
        state.notice = None;
        state.error = None;
        match result {
            Ok(()) => state.sent = Some(sent),
            Err(_) => state.error = Some("Sesame is busy. Try again.".into()),
        }
    }

    pub(super) fn finish_key_change(&mut self, result: Outcome, cx: &mut Context<Msg>) {
        let Some(sent) = self.workflows.vault_key.sent.take() else {
            return;
        };
        let error: Arc<str> = match result {
            Ok(ResultData::Changed(rows, _)) => {
                let state = &mut self.workflows.vault_key;
                match sent {
                    Sent::File => state.file_saved = true,
                    Sent::Done => *state = VaultKey::default(),
                    Sent::Form | Sent::Plain => {
                        state.notice = match state.form {
                            Some(KeyForm::RequestKit) => Some("The new kit is ready in 72 hours."),
                            _ => None,
                        };
                        let notice = state.notice;
                        state.close();
                        state.notice = notice;
                        state.saved = false;
                        state.file_saved = false;
                    }
                }
                match rows {
                    Ok(rows) => self.apply_snapshot(Arc::unwrap_or_clone(rows), cx),
                    Err(_) => self.refresh_failed(cx),
                }
                return;
            }
            Err(Failure::RefreshRequired | Failure::Conflict) => {
                self.refresh_vault(cx);
                "The vault changed. Check it and try again.".into()
            }
            Err(Failure::Cancelled) => return,
            Err(Failure::Said(reason)) => reason,
            Err(Failure::Denied) => "Check your master password and try again.".into(),
            Err(Failure::InvalidFile) => "Choose a new .txt file outside your vault folder.".into(),
            _ => "Sesame couldn't finish this. Try again.".into(),
        };
        let state = &mut self.workflows.vault_key;
        state.error = Some(error);
        if state.form.is_some() {
            cx.focus("key-current");
        }
    }
}
