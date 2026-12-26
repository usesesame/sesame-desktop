use super::*;
use crate::backend::{Change, ItemPayload, SecretField, UseKind};
use crate::details::CopiedFrom;
use std::time::Duration;

const UNDO_TIME: Duration = Duration::from_secs(12);
const USE_TRIES: u8 = 20;
pub(super) const MORE_ID: &str = "item-more";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plain {
    Email,
    Website(usize),
    Custom(usize),
    Stored(usize),
    Imported(usize),
    RecoveryEmail,
    RecoveryPhone,
    Notes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    CopySecret,
    CopyUsername,
    CopyCode,
    OpenSite,
    Edit,
}

#[derive(Clone, Debug)]
pub enum ItemMsg {
    CopyFromHome(usize, SecretField),
    CopyPassword(usize),
    Copy(usize, Plain),
    CopyShownNote(u64),
    CopyCode(usize),
    OpenSite(usize),
    Press(Shortcut),
    More(usize),
    AskDelete(usize),
    KeepItem,
    Delete,
    Undo,
    NoRecovery(usize),
    Fix(usize, security_fix::Step),
    ShowActivity(usize),
    Check(usize, login_check::Step),
    DropUndo(u64),
    Used(String, UseKind, u8),
}

#[derive(Default)]
pub(super) struct ItemActions {
    pub(super) row: Option<usize>,
    pub(super) from_list: Option<usize>,
    pub(super) deleting: Option<usize>,
    trashing: Vec<String>,
    undo: Vec<String>,
    filing: Option<String>,
    pub(super) naming: Option<String>,
    serial: u64,
}

impl ItemActions {
    pub(super) fn stop_filing(&mut self) {
        self.filing = None;
        self.naming = None;
    }

    pub(super) fn trashed(&mut self, done: bool, cx: &mut Context<Msg>) {
        let ids = std::mem::take(&mut self.trashing);
        if done {
            self.offer_undo(ids, cx);
        }
    }

    pub(super) fn undoable(&self) -> Option<(u64, usize)> {
        (!self.undo.is_empty()).then_some((self.serial, self.undo.len()))
    }

    pub(super) fn offer_undo(&mut self, ids: Vec<String>, cx: &mut Context<Msg>) {
        if ids.is_empty() {
            return;
        }
        self.serial += 1;
        self.undo = ids;
        if cx
            .after(UNDO_TIME, Msg::Item(ItemMsg::DropUndo(self.serial)))
            .is_err()
        {
            self.undo.clear();
        }
    }
}

impl Desktop {
    pub(super) fn record_id(&self, key: usize) -> Option<String> {
        self.store
            .connected
            .data
            .as_ref()?
            .desktop
            .row_keys
            .iter()
            .find(|(_, row)| **row == key)
            .map(|(id, _)| id.to_string())
    }

    pub(super) fn imported_fields(&self, key: usize) -> &[backend::ImportedField] {
        self.store
            .connected
            .data
            .as_ref()
            .and_then(|data| data.desktop.extras.get(&self.record_id(key)?))
            .map_or(&[], |extra| extra.imported.as_slice())
    }

    pub(super) fn install_extras(&mut self) {
        let Some(data) = self.store.connected.data.as_ref() else {
            return;
        };
        let logins = Rc::make_mut(&mut self.logins);
        for (id, extra) in &data.desktop.extras {
            let Some(slot) = data
                .desktop
                .row_keys
                .get(id.as_str())
                .and_then(|&key| logins.get_mut(key))
            else {
                continue;
            };
            if slot.used != extra.used || slot.changed != extra.changed {
                let login = Rc::make_mut(slot);
                login.used = extra.used;
                login.changed = extra.changed;
            }
        }
    }

    pub(super) fn trash_items(&mut self, keys: &[usize]) {
        self.items.undo.clear();
        self.items.trashing = keys.iter().filter_map(|&key| self.record_id(key)).collect();
    }

    fn plain_value(&self, key: usize, field: Plain) -> Option<&str> {
        let login = self.logins.get(key).filter(|login| !login.deleted)?;
        let options = login.options.as_ref();
        let value = match field {
            Plain::Email => &options?.email,
            Plain::RecoveryEmail => &options?.recovery_email,
            Plain::RecoveryPhone => &options?.recovery_phone,
            Plain::Website(index) => options?.websites.lines().nth(index)?,
            Plain::Custom(index) => options?
                .custom
                .get(index)
                .filter(|field| !field.hidden)?
                .value
                .expose(),
            Plain::Stored(index) => {
                let ItemPayload::Stored { fields, .. } = &login.payload else {
                    return None;
                };
                &fields
                    .get(index)
                    .filter(|field| field.slot.is_none())?
                    .value
            }
            Plain::Imported(index) => {
                &self
                    .imported_fields(key)
                    .get(index)
                    .filter(|field| !field.secret)?
                    .value
            }
            Plain::Notes => &login.notes,
        };
        (!value.is_empty()).then_some(value)
    }

    pub(super) fn copy_for_a_while(
        &mut self,
        value: &Secret,
        label: &'static str,
        cx: &mut Context<Msg>,
    ) {
        let seconds = u64::from(self.workflows.security_prefs.clipboard_seconds);
        self.workflows.release_armed = true;
        cx.copy_secret(value, Some(Duration::from_secs(seconds)));
        self.copy.begin(label);
        self.copy.clears_after(seconds);
    }

    pub(super) fn record_use(&mut self, key: usize, kind: UseKind, cx: &mut Context<Msg>) {
        if let Some(id) = self.record_id(key) {
            if self.at_home() {
                self.hold_recent();
            }
            self.save_use(id, kind, USE_TRIES, cx);
        }
    }

    fn save_use(&mut self, id: String, kind: UseKind, tries: u8, cx: &mut Context<Msg>) {
        let Some(data) = self.store.connected.data.as_ref() else {
            return;
        };
        if !data.desktop.row_keys.contains_key(id.as_str()) {
            return;
        }
        let change = Change::RecordUse(id.clone(), kind);
        let saved = !self.store.connected.writing
            && self
                .store
                .submit_mutation(
                    worker::Request::Change(data.stamp, change),
                    store::MutationKind::Used,
                    cx,
                )
                .is_ok();
        if !saved && tries > 0 {
            let _ = cx.after(
                Duration::from_millis(250),
                Msg::Item(ItemMsg::Used(id, kind, tries - 1)),
            );
        }
    }

    pub(super) fn apply_use(&mut self, loaded: backend::Loaded, cx: &mut Context<Msg>) {
        let same = loaded.rows.len() == self.logins.len()
            && loaded
                .rows
                .iter()
                .zip(self.logins.iter())
                .all(|(row, login)| row.is_none() == login.deleted)
            && self.store.connected.data.is_some();
        let (true, Some(mut services)) = (same, loaded.services.clone()) else {
            self.apply_snapshot(loaded, cx);
            return;
        };
        if let Some(current) = self.store.connected.data.as_ref() {
            services.desktop.icons = current.desktop.icons.clone();
        }
        for (key, (row, slot)) in loaded
            .rows
            .iter()
            .zip(Rc::make_mut(&mut self.logins).iter_mut())
            .enumerate()
        {
            if let Some(row) = row
                && slot.rev != row.revision
            {
                self.editor.item_moved(key, slot.rev, row.revision);
                Rc::make_mut(slot).rev = row.revision;
            }
        }
        self.store.connected.data = Some(services);
        self.install_extras();
        self.recompute_findings();
        self.refresh_shown();
    }

    pub(super) fn wants_codes(&self) -> bool {
        match self.page {
            Some(Page::Authenticator) => true,
            Some(Page::Vault) => {
                self.store.connected.data.is_some()
                    && self.list.detail
                    && self.bulk.is_none()
                    && self
                        .list
                        .selected
                        .and_then(|key| self.logins.get(key))
                        .is_some_and(|row| {
                            !row.deleted && row.options.as_ref().is_some_and(|o| o.has_totp)
                        })
            }
            _ => false,
        }
    }

    fn code_for(&self, key: usize) -> Option<(&backend::CurrentCode, u64)> {
        let id = &self.logins.get(key)?.options.as_ref()?.record_id;
        let now = workflows::current_unix_secs();
        let code = self
            .store
            .connected
            .codes
            .as_ref()?
            .iter()
            .find(|code| code.id == *id)?;
        let left = code.expires_at.checked_sub(now)?;
        (left > 0 && left <= code.period).then_some((code, left))
    }

    pub(super) fn code_row(&self, key: usize) -> El<Msg> {
        let current = self.code_for(key);
        let label = current.map_or("Loading code".to_owned(), |(_, left)| {
            format!("{left} seconds left")
        });
        let copied = self.copy.confirms(&Msg::Item(ItemMsg::CopyCode(key)));
        el("div")
            .key("login-code")
            .class("credential-row")
            .child(
                el("div")
                    .class("credential-label")
                    .child(el("span").text("One-time code")),
            )
            .child(
                el("code")
                    .id("login-code")
                    .class("login-code")
                    .class_if("expiring", current.is_some_and(|(_, left)| left <= 5))
                    .text(current.map_or("--- ---".into(), |(code, _)| {
                        widgets::spaced(code.value.expose())
                    })),
            )
            .child(
                el("div")
                    .class("workflow-actions")
                    .child(widgets::countdown(
                        current.map(|(_, left)| left),
                        current.map_or(1, |(code, _)| code.period),
                        current.map_or(0, |(code, _)| code.expires_at / code.period.max(1)),
                        &label,
                    ))
                    .child(
                        el("button")
                            .id("copy-code")
                            .attr("type", "button")
                            .class("copy-button")
                            .class_if("copied", copied)
                            .attr("aria-label", "Copy one-time code")
                            .attr("title", "Copy one-time code")
                            .attr_if("disabled", "", current.is_none())
                            .on_click(Msg::Item(ItemMsg::CopyCode(key)))
                            .child(if copied {
                                icon("check", 15, 2.2)
                            } else {
                                icon("copy", 17, 1.7)
                            })
                            .children(copied.then(|| el("span").text("Copied"))),
                    ),
            )
    }

    pub(super) fn delete_dialog(&self) -> Option<El<Msg>> {
        let key = self.items.deleting?;
        let login = self.logins.get(key).filter(|login| !login.deleted)?;
        let name = login.kind.in_a_sentence();
        Some(
            el("div")
                .class("modal-backdrop native-editor")
                .modal(
                    "delete-heading",
                    "delete-cancel",
                    MORE_ID,
                    Msg::Item(ItemMsg::KeepItem),
                )
                .child(
                    el("section")
                        .class("modal login-editor confirm-edit")
                        .child(
                            el("header").class("editor-header").child(
                                el("h2")
                                    .id("delete-heading")
                                    .text("Delete ")
                                    .child(el("bdi").text(vault_text(&login.title)))
                                    .child(el("span").text("?")),
                            ),
                        )
                        .child(el("div").class("editor-fields").child(el("p").text(format!(
                            "This {name} stays in Trash for 30 days, then Sesame deletes it."
                        ))))
                        .child(
                            el("footer")
                                .class("login-actions-bar")
                                .child(
                                    el("button")
                                        .id("delete-cancel")
                                        .attr("type", "button")
                                        .class("secondary-button")
                                        .on_click(Msg::Item(ItemMsg::KeepItem))
                                        .text("Cancel"),
                                )
                                .child(
                                    el("button")
                                        .id("delete-confirm")
                                        .attr("type", "button")
                                        .class("danger-button")
                                        .on_click(Msg::Item(ItemMsg::Delete))
                                        .text(format!("Delete {name}")),
                                ),
                        ),
                ),
        )
    }

    fn shown_item(&self, key: usize) -> Option<&Login> {
        self.logins.get(key).map(Rc::as_ref).filter(|login| {
            !login.deleted
                && self.page == Some(Page::Vault)
                && self.bulk.is_none()
                && (self.list.detail && self.list.selected == Some(key)
                    || self.result_position(key).is_some()
                    || self.on_home(key))
        })
    }

    pub(super) fn copy_from_list(&mut self, key: usize, field: SecretField, cx: &mut Context<Msg>) {
        if self.shown_item(key).is_none() || !self.store.allows_secret_release() {
            return;
        }
        if !self.store.backed_by_vault() {
            if !self.on_home(key) || self.workflows.security_prefs.strict_presence {
                self.list.open(key);
            }
            let copy = match field {
                SecretField::Username => Msg::CopyUsername(key),
                SecretField::Password => Msg::CopyPassword(key),
                field => Msg::Workflow(WorkflowMsg::CopyField(key, field)),
            };
            self.update(copy, cx);
            return;
        }
        if !self.list.detail || self.list.selected != Some(key) {
            self.items.from_list = Some(key);
        }
        self.request_attached_release(key, field, backend::ReleaseKind::Copy, None, cx);
    }

    fn main_secret(&self, key: usize) -> Option<SecretField> {
        let login = self.shown_item(key)?;
        match &login.payload {
            ItemPayload::Login => login.has_password.then_some(SecretField::Password),
            ItemPayload::Stored { fields, .. } => fields
                .iter()
                .position(|field| field.slot.is_some())
                .map(SecretField::CustomField),
            _ => None,
        }
    }

    pub(super) fn item_action(&mut self, message: ItemMsg, cx: &mut Context<Msg>) {
        match message {
            ItemMsg::DropUndo(serial) => {
                if serial == self.items.serial {
                    self.items.undo.clear();
                }
            }
            ItemMsg::Used(id, kind, tries) => self.save_use(id, kind, tries, cx),
            ItemMsg::CopyPassword(key) => self.copy_from_list(key, SecretField::Password, cx),
            ItemMsg::CopyFromHome(key, field) => {
                let offered = matches!(field, SecretField::Username | SecretField::Password);
                if offered && self.on_home(key) {
                    self.copy_from_list(key, field, cx);
                }
            }
            ItemMsg::ShowActivity(key) => self.show_item_activity(key, cx),
            ItemMsg::Check(key, step) => self.check_login(key, step, cx),
            ItemMsg::Copy(key, field) => {
                if self.shown_item(key).is_none() || !self.store.allows_secret_release() {
                    return;
                }
                if let Some(value) = self.plain_value(key, field).map(Secret::from) {
                    let label = match field {
                        Plain::Email => "Email copied",
                        Plain::Website(_) => "Website copied",
                        Plain::Notes => "Notes copied",
                        _ => "Field copied",
                    };
                    self.copy_for_a_while(&value, label, cx);
                    self.copy.from(CopiedFrom::Plain(key, field));
                    self.copy.used = Some((key, UseKind::Field));
                }
            }
            ItemMsg::CopyShownNote(serial) => {
                let shown = &self.workflows.revealed;
                if shown.serial == serial
                    && shown.field == Some(SecretField::SecureNoteBody)
                    && !shown.value.is_empty()
                {
                    let (key, value) = (shown.key, shown.value.clone());
                    self.copy_for_a_while(&value, "Note copied", cx);
                    self.copy.used = Some((key, UseKind::Field));
                }
            }
            ItemMsg::CopyCode(key) => {
                if self.shown_item(key).is_none() || !self.store.allows_secret_release() {
                    return;
                }
                if let Some((code, left)) = self.code_for(key) {
                    let seconds = left.min(self.workflows.security_prefs.clipboard_seconds.into());
                    let value = code.value.clone();
                    self.workflows.release_armed = true;
                    cx.copy_secret(&value, Some(Duration::from_secs(seconds)));
                    self.copy
                        .begin_from("One-time code copied", CopiedFrom::Code(key));
                    self.copy.clears_after(seconds);
                    self.copy.used = Some((key, UseKind::Code));
                }
            }
            ItemMsg::OpenSite(key) => {
                let Some(site) = self
                    .shown_item(key)
                    .map(|login| login.site.clone())
                    .filter(|site| !site.is_empty())
                else {
                    return;
                };
                let url = integrations::normalize_site_url(&site);
                self.handle_workflow(
                    WorkflowMsg::Integration(IntegrationMsg::OpenExternalUrl(url)),
                    cx,
                );
                if self.integrations.about.link_error.is_none() {
                    self.record_use(key, UseKind::Website, cx);
                }
            }
            ItemMsg::Press(shortcut) => {
                let target = if self.list.detail {
                    self.list.selected
                } else {
                    self.items.row.or(self.list.selected)
                };
                let Some(key) = target.filter(|&key| self.shown_item(key).is_some()) else {
                    return;
                };
                let login = &self.logins[key];
                match shortcut {
                    Shortcut::CopySecret => {
                        if let Some(field) = self.main_secret(key) {
                            self.copy_from_list(key, field, cx);
                        }
                    }
                    Shortcut::CopyUsername if !login.username.is_empty() => {
                        self.copy_from_list(key, SecretField::Username, cx);
                    }
                    Shortcut::CopyCode => self.item_action(ItemMsg::CopyCode(key), cx),
                    Shortcut::OpenSite => self.item_action(ItemMsg::OpenSite(key), cx),
                    Shortcut::Edit => self.edit_item(key, cx),
                    Shortcut::CopyUsername => {}
                }
            }
            ItemMsg::More(key) => {
                if self.shown_item(key).is_some() && self.store.allows_bulk_and_favourite() {
                    self.menu_serial += 1;
                    self.account_menu = Some(AccountMenu {
                        index: key,
                        request: None,
                        folders: false,
                        serial: self.menu_serial,
                    });
                    cx.focus(if self.logins[key].kind == backend::RecordKind::Login {
                        "account-copy-username"
                    } else {
                        "account-edit"
                    });
                }
            }
            ItemMsg::AskDelete(key) => {
                if self.shown_item(key).is_some()
                    && self.store.allows_bulk_and_favourite()
                    && !self.store.mutation_blocked()
                {
                    self.items.deleting = Some(key);
                    cx.focus("delete-cancel");
                }
            }
            ItemMsg::KeepItem => {
                self.items.deleting = None;
                cx.focus(MORE_ID);
            }
            ItemMsg::Delete => {
                let Some(key) = self.items.deleting.take() else {
                    return;
                };
                self.retire_release(cx);
                if self.delete_from_editor(key, cx) {
                    self.list.selected = None;
                    cx.focus(SEARCH_ID);
                } else {
                    self.store.notice = Some("The vault is busy. Try again.");
                }
            }
            ItemMsg::Fix(key, step) => self.follow_fix(key, step, cx),
            ItemMsg::NoRecovery(key) => {
                if self.shown_item(key).is_none() {
                    return;
                }
                let stamp = self.store.connected.data.as_ref().map(|data| data.stamp);
                if let (Some(stamp), Some(id)) = (stamp, self.record_id(key))
                    && self
                        .store
                        .submit_mutation(
                            worker::Request::Change(stamp, Change::NoRecoveryOptions(id)),
                            store::MutationKind::Item {
                                done: "Marked as having no recovery options.",
                                failed: "Sesame couldn't save that. Try again.",
                            },
                            cx,
                        )
                        .is_err()
                {
                    self.store.notice = Some("The vault is busy. Try again.");
                }
            }
            ItemMsg::Undo if !self.store.backed_by_vault() => {
                let undo = std::mem::take(&mut self.items.undo);
                let logins = Rc::make_mut(&mut self.logins);
                for key in undo.iter().filter_map(|id| id.parse::<usize>().ok()) {
                    if let Some(slot) = logins.get_mut(key).filter(|login| login.deleted) {
                        let login = Rc::make_mut(slot);
                        login.deleted = false;
                        login.rev += 1;
                    }
                }
                self.recompute_findings();
                self.refresh_shown();
                self.tell("Restored from Trash");
                cx.focus(SEARCH_ID);
            }
            ItemMsg::Undo => {
                let Some(stamp) = self.store.connected.data.as_ref().map(|data| data.stamp) else {
                    return;
                };
                let undo = std::mem::take(&mut self.items.undo);
                if self.store.mutation_blocked()
                    || self
                        .store
                        .submit_mutation(
                            worker::Request::Change(stamp, Change::RestoreItems(undo.clone())),
                            store::MutationKind::Item {
                                done: "Restored from Trash.",
                                failed: "Sesame couldn't restore everything. Check Trash.",
                            },
                            cx,
                        )
                        .is_err()
                {
                    self.items.undo = undo;
                    self.store.notice = Some("The vault is busy. Try again.");
                }
                cx.focus(SEARCH_ID);
            }
        }
    }

    pub(super) fn start_folder_for(&mut self, key: usize, cx: &mut Context<Msg>) {
        if !self.store.allows_folders() || self.store.mutation_blocked() {
            return;
        }
        self.items.filing = self.record_id(key);
        if !self.wide {
            self.list.detail = false;
        }
        self.workflows.folder_panel_open = true;
        self.workflows.folder_removing = None;
        self.workflows.folder_input.clear();
        self.workflows.folder_notice =
            Some("Name the folder. Sesame moves this item into it.".into());
        cx.focus("folder-name-input");
    }

    pub(super) fn move_into_new_folder(&mut self, cx: &mut Context<Msg>) {
        let Some((id, name)) = self.items.filing.take().zip(self.items.naming.take()) else {
            return;
        };
        let key = self
            .store
            .connected
            .data
            .as_ref()
            .and_then(|data| data.desktop.row_keys.get(id.as_str()).copied());
        let folder = self
            .editor_destinations()
            .into_iter()
            .find(|folder| folder.label() == name);
        if let (Some(key), Some(folder)) = (key, folder) {
            self.workflows.folder_panel_open = false;
            let said = self.moved_said(&[key], Some(&folder));
            let request = backend::BulkRequest::MoveFolder {
                keys: vec![key],
                folder: Some(folder),
            };
            if self.store.submit_bulk(request, cx).is_ok() {
                self.toasts.promise(said);
            }
        }
    }

    pub(super) fn edit_item(&mut self, key: usize, cx: &mut Context<Msg>) {
        let Some(login) = self.shown_item(key) else {
            return;
        };
        let stored = matches!(login.payload, ItemPayload::Stored { .. });
        if stored && !self.store.can_add_items() {
            return;
        }
        let login_kind = login.kind == backend::RecordKind::Login;
        if !self.list.detail || self.list.selected != Some(key) {
            self.update(Msg::Select(key), cx);
        }
        self.update(
            if login_kind {
                Msg::BeginEdit(Some(key))
            } else {
                Msg::Workflow(WorkflowMsg::OpenTypedEdit(key))
            },
            cx,
        );
    }
}
