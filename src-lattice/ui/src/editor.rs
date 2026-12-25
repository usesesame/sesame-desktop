use super::*;
use super::{program::demo_password, shell::on_enter};
use backend::{Draft, Failure, Fields, Password, Row};
use worker::{Outcome, ResultData};
mod extra;
mod suggestions;
mod view;
use crate::crypto_util::{PasswordOptions, generate_password};
use crate::shown_secrets::Shown;
use backend::{LoginChanges, WebsiteMatch};
pub use extra::FieldEdit;

impl Failure {
    fn message(&self) -> (&'static str, &'static str) {
        match self {
            Self::Said(_) => SAVE_FAILED,
            Self::RefreshRequired => ("login-title", "Refresh your vault and try again."),
            Self::Cancelled => ("login-title", "Cancelled."),
            Self::InvalidFile => ("login-title", "Choose a different file."),
            Self::Busy => ("login-title", "Sesame is busy. Try saving again."),
            Self::InvalidTotp => (
                "login-totp",
                "Paste a valid base32 secret or otpauth:// link.",
            ),
            Self::InvalidCodes => (
                "login-backup-codes",
                "Check the backup codes. Enter one code per line.",
            ),
            Self::InvalidSite => ("login-url", "Enter a valid http or https website address."),
            Self::Denied => (
                "login-password",
                "Confirm your identity before changing the password.",
            ),
            Self::Conflict => (
                "login-title",
                "This login changed or was removed. Close the editor and reopen it.",
            ),
            Self::Storage => SAVE_FAILED,
            Self::Unsupported => (
                "login-title",
                "Sesame can't edit this login without losing information.",
            ),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Field {
    Name,
    Website,
    Email,
    Websites,
    RecoveryEmail,
    RecoveryPhone,
    Username,
    Tags,
    Notes,
}

impl Field {
    fn spec(self) -> (&'static str, &'static str, usize) {
        match self {
            Self::Name => ("login-title", "Name", 160),
            Self::Website => ("login-url", "Website", 2048),
            Self::Email => ("login-email", "Email", 2048),
            Self::Websites => ("login-websites", "Additional websites", 16384),
            Self::RecoveryEmail => ("login-recovery-email", "Recovery email", 320),
            Self::RecoveryPhone => ("login-recovery-phone", "Recovery phone", 80),
            Self::Username => ("login-username", "Username", 2048),
            Self::Tags => ("login-tags", "Tags", 10000),
            Self::Notes => ("login-notes", "Notes", 20000),
        }
    }
    fn value(self, fields: &mut Fields<Destination>) -> &mut String {
        match self {
            Self::Name => &mut fields.name,
            Self::Website => &mut fields.website,
            Self::Email => &mut fields.options.get_or_insert_default().email,
            Self::Websites => &mut fields.options.get_or_insert_default().websites,
            Self::RecoveryEmail => &mut fields.options.get_or_insert_default().recovery_email,
            Self::RecoveryPhone => &mut fields.options.get_or_insert_default().recovery_phone,
            Self::Username => &mut fields.username,
            Self::Tags => &mut fields.tags,
            Self::Notes => &mut fields.notes,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Action {
    Matching(PickerEvent),
    ToggleGenerator,
    More,
    Generate,
    Length(i8),
    ToggleOption(GeneratorOption),
    Reveal,
    Conceal(u64),
    Custom(FieldEdit),
    AddTag(String),
    SuggestedFolder,
    Totp(Secret),
    RemoveTotp,
    BackupCodes(Secret),
    KeepCodes,
    NoRecovery,
    Delete,
    ConfirmDelete,
    CreateAlias,
    Change(Field, String),
    Password(Secret),
    Proof(Secret),
    Verify,
    Folder(PickerEvent),
    Cancel,
    Keep,
    Discard,
    Save,
}

impl Action {
    pub(super) fn opens_or_closes_a_list(&self) -> bool {
        matches!(self, Self::Folder(_) | Self::Matching(_))
    }

    fn control(&self) -> Option<String> {
        Some(match self {
            Self::Change(field, _) => field.spec().0.into(),
            Self::Password(_) | Self::Generate | Self::Length(_) | Self::ToggleOption(_) => {
                "login-password".into()
            }
            Self::Folder(_) | Self::SuggestedFolder => "login-folder".into(),
            Self::Matching(_) => "login-matching".into(),
            Self::More => "login-more".into(),
            Self::AddTag(_) => "login-tags".into(),
            Self::CreateAlias => "login-email".into(),
            Self::Totp(_) | Self::RemoveTotp => "login-totp".into(),
            Self::BackupCodes(_) => "login-backup-codes".into(),
            Self::KeepCodes => "login-keep-codes".into(),
            Self::NoRecovery => "login-no-recovery".into(),
            Self::Custom(edit) => edit.control(),
            _ => return None,
        })
    }
}

const SAVE_FAILED: (&str, &str) = ("login-title", "Sesame couldn't save this login. Try again.");
const ALIAS_FAILED: &str =
    "Sesame couldn't confirm the new alias. Check your provider before trying again.";
const MISSING_FOLDER: (&str, &str) = (
    "login-folder",
    "The folder was removed. Choose another or select \"Unfiled\".",
);

#[derive(Clone, Copy, Debug)]
pub enum GeneratorOption {
    Lower,
    Upper,
    Digits,
    Symbols,
    AvoidSimilar,
}

impl GeneratorOption {
    fn option(self, options: &mut PasswordOptions) -> &mut bool {
        match self {
            Self::Lower => &mut options.lowercase,
            Self::Upper => &mut options.uppercase,
            Self::Digits => &mut options.digits,
            Self::Symbols => &mut options.symbols,
            Self::AvoidSimilar => &mut options.exclude_ambiguous,
        }
    }
}

enum Step {
    Delete,
    Edit,
    Discard,
    Verify(Secret),
    Inspect(Secret),
    Shown(Secret),
}

struct Editor {
    serial: u64,
    target: Option<(usize, u64)>,
    fields: Fields<Destination>,
    matching: Picker<WebsiteMatch>,
    suggested_name: bool,
    hints: suggestions::Hints,
    changes: LoginChanges,
    generator_open: bool,
    more: bool,
    generator: PasswordOptions,
    reveal: bool,
    reveal_sequence: u64,
    attached: bool,
    can_delete: bool,
    saved_password: bool,
    missing_folder: bool,
    last_used: String,
    password: Secret,
    dirty: bool,
    step: Step,
    folders: Picker<Option<Destination>>,
    error: Option<(&'static str, &'static str)>,
    said: Option<std::sync::Arc<str>>,
    pending: Option<u64>,
    creating_alias: bool,
    waiting: bool,
}

#[derive(Default)]
pub(super) struct Session {
    form: Option<Editor>,
}

impl Session {
    pub(super) fn name(&mut self, title: String) {
        if let Some(form) = self.form.as_mut() {
            form.fields.name = title;
            form.suggested_name = false;
            form.dirty = true;
        }
    }

    pub fn active(&self) -> bool {
        self.form.is_some()
    }
    pub(super) fn shown_secrets(&self, shown: &mut Vec<Shown>) {
        let Some(form) = &self.form else { return };
        shown.push(Shown::LoginForm(form.serial));
        if form.reveal {
            shown.push(Shown::LoginPassword(form.serial));
        }
        if matches!(form.step, Step::Shown(_)) {
            shown.push(Shown::LoginSaved(form.serial));
        }
        let fields = form.custom().iter().enumerate();
        shown.extend(
            fields
                .filter(|(_, field)| !field.hidden)
                .map(|(index, _)| Shown::LoginField(index)),
        );
    }
    pub(super) fn item_moved(&mut self, key: usize, from: u64, to: u64) {
        if let Some(target) = self.form.as_mut().and_then(|form| form.target.as_mut())
            && *target == (key, from)
        {
            target.1 = to;
        }
    }
    pub fn retire(&mut self) {
        self.form = None;
    }
}

impl Login {
    fn fields(&self) -> Fields<Destination> {
        Fields {
            options: self.options.clone(),
            name: self.title.clone(),
            website: self.site.clone(),
            username: self.username.clone(),
            folder: self.folder.clone(),
            tags: self.tags.join(", "),
            notes: self.notes.clone(),
        }
    }

    pub(super) fn from_row(row: Row<Destination>) -> Self {
        let mut login = Self {
            rev: row.revision,
            has_password: row.has_password,
            favourite: row.favourite,
            ..Default::default()
        };
        login.replace(row.fields);
        login
    }

    fn replace(&mut self, fields: Fields<Destination>) {
        self.tags = fields.tags();
        self.options = fields.options;
        self.folder = fields.folder;
        self.replace_details(fields.name, fields.website, fields.username, fields.notes);
    }

    pub(super) fn replace_details(
        &mut self,
        title: String,
        site: String,
        username: String,
        notes: String,
    ) {
        self.title = title;
        self.title_lower = self.title.to_lowercase();
        self.initials = widgets::initials(&self.title);
        self.site = site;
        self.username = username;
        self.username_lower = self.username.to_lowercase();
        self.notes = notes;
    }
}

impl Desktop {
    pub fn editing(&self) -> bool {
        self.editor.active()
    }
    pub fn saving(&self) -> bool {
        self.editor
            .form
            .as_ref()
            .is_some_and(|e| e.pending.is_some())
    }
    pub fn editor_error(&self) -> bool {
        self.editor
            .form
            .as_ref()
            .is_some_and(|e| self.store.refresh_required || e.error.is_some())
    }
    pub(super) fn begin_generated_login(&mut self) {
        self.begin_edit(None);
        if let Some(editor) = self.editor.form.as_mut() {
            editor.password = self.workflows.tools.generated.clone();
            editor.dirty = true;
        }
    }

    pub(super) fn edit_code(&mut self, key: Option<usize>, remove: bool, cx: &mut Context<Msg>) {
        self.retire_release(cx);
        self.list.query.clear();
        self.list.clear_filters();
        self.search_vault(cx);
        self.refresh_shown();
        if let Some(i) = key {
            self.list.open(i);
        }
        self.store.connected.leave();
        self.workflows.leave_page();
        self.page = Some(Page::Vault);
        self.begin_edit(key);
        if remove {
            if let Some(form) = self.editor.form.as_ref() {
                self.editor_action(form.serial, Action::RemoveTotp, cx);
                cx.focus("save-login");
            }
        } else {
            if let Some(form) = self.editor.form.as_mut() {
                form.more = true;
            }
            cx.focus("login-totp");
        }
    }

    pub(super) fn begin_edit(&mut self, key: Option<usize>) {
        if self.editor.active() || self.bulk.is_some() || self.page != Some(Page::Vault) {
            return;
        }
        let (target, fields) = if let Some(i) = key {
            let Some(login) = self.logins.get(i).filter(|l| {
                !l.deleted
                    && l.kind == backend::RecordKind::Login
                    && self.list.detail
                    && self.list.selected == key
            }) else {
                return;
            };
            (Some((i, login.rev)), login.fields())
        } else {
            (
                None,
                Fields {
                    options: self.store.allows_login_options().then(Box::default),
                    ..Default::default()
                },
            )
        };
        let mut fields = fields;
        if self.store.allows_login_options() {
            let options = fields.options.get_or_insert_default();
            let mut addresses = std::mem::take(&mut options.typed_addresses).into_iter();
            if let Some(first) = addresses.next() {
                fields.website = first;
                options.websites = addresses.collect::<Vec<_>>().join("\n");
            }
        }
        self.store.notice = None;
        self.editor.form = Some(Editor {
            serial: self.store.ticket(),
            target,
            suggested_name: target.is_none(),
            hints: suggestions::Hints::new(&self.logins, target.map(|v| v.0), &fields.website),
            fields,
            password: Secret::new(),
            dirty: false,
            step: Step::Edit,
            folders: self.editor_folders(),
            matching: Picker::new(
                "login-matching",
                "Browser filling",
                [
                    Choice::new(WebsiteMatch::Exact, "This address only"),
                    Choice::new(WebsiteMatch::Site, "Whole site"),
                    Choice::new(WebsiteMatch::Never, "Never fill"),
                ],
            ),
            changes: LoginChanges::default(),
            generator_open: false,
            more: target.is_some(),
            generator: PasswordOptions::default(),
            reveal: false,
            reveal_sequence: 0,
            attached: self.store.backed_by_vault(),
            saved_password: self.store.backed_by_vault()
                && self.store.allows_secret_release()
                && key.is_some_and(|i| self.logins[i].has_password),
            can_delete: target.is_some() && self.store.allows_bulk_and_favourite(),
            missing_folder: false,
            last_used: "login-title".into(),
            error: None,
            said: None,
            pending: None,
            creating_alias: false,
            waiting: false,
        });
    }

    pub(super) fn editor_action(&mut self, serial: u64, action: Action, cx: &mut Context<Msg>) {
        if let Action::Conceal(sequence) = action {
            if let Some(form) = self.editor.form.as_mut()
                && form.serial == serial
                && form.reveal_sequence == sequence
            {
                form.reveal = false;
                if matches!(form.step, Step::Shown(_))
                    || matches!(form.step, Step::Inspect(_)) && form.pending.is_some()
                {
                    form.end_inspection(cx);
                }
            }
            return;
        }
        if (matches!(action, Action::CreateAlias | Action::Reveal)
            || matches!(action, Action::Verify)
                && self
                    .editor
                    .form
                    .as_ref()
                    .is_some_and(|f| matches!(f.step, Step::Inspect(_))))
            && self
                .editor
                .form
                .as_ref()
                .is_some_and(|form| !self.valid_target(form.target))
        {
            return;
        }
        let Some(form) = self
            .editor
            .form
            .as_mut()
            .filter(|e| e.serial == serial && e.pending.is_none())
        else {
            return;
        };
        if matches!(form.step, Step::Shown(_)) {
            if matches!(action, Action::Cancel) {
                form.end_inspection(cx);
            }
            return;
        }
        let inspecting = matches!(form.step, Step::Inspect(_));
        if let Step::Verify(value) | Step::Inspect(value) = &mut form.step {
            match action {
                Action::Proof(proof) => {
                    *value = proof;
                    form.error = None;
                }
                Action::Cancel => {
                    form.step = Step::Edit;
                    form.error = None;
                    cx.focus("login-password");
                }
                Action::Verify if value.is_empty() => {
                    form.error = Some(("confirm-password", "Enter your master password."));
                    cx.focus("confirm-password");
                }
                Action::Verify if inspecting => {
                    let Some((key, _)) = form.target else { return };
                    let proof = std::mem::take(value);
                    form.reveal_sequence = form.reveal_sequence.wrapping_add(1);
                    if cx
                        .after(
                            workflows::REVEAL_TIMEOUT,
                            Msg::Edit(serial, Action::Conceal(form.reveal_sequence)),
                        )
                        .is_err()
                    {
                        form.failed(Failure::Busy, cx);
                        return;
                    }
                    match self.store.request_editor_password(key, proof, cx) {
                        Ok(ticket) => {
                            form.pending = Some(ticket);
                            form.error = None;
                        }
                        Err(error) => form.failed(error, cx),
                    }
                }
                Action::Verify => self.submit(cx),
                _ => {}
            }
            return;
        }
        if matches!(form.step, Step::Delete) {
            match action {
                Action::Keep | Action::Cancel => {
                    form.step = Step::Edit;
                    cx.focus(&form.last_used);
                }
                Action::ConfirmDelete if form.can_delete => {
                    let target = form.target;
                    if let Some((key, _)) = target
                        && self.valid_target(target)
                        && self.delete_from_editor(key, cx)
                    {
                        self.editor.retire();
                        cx.focus(SEARCH_ID);
                    } else if let Some(form) = self.editor.form.as_mut() {
                        form.failed(Failure::Conflict, cx);
                    }
                }
                _ => {}
            }
            return;
        }
        if matches!(form.step, Step::Discard) {
            match action {
                Action::Discard => self.editor.form = None,
                Action::Keep | Action::Cancel => {
                    form.step = Step::Edit;
                    cx.focus(&form.last_used);
                }
                _ => {}
            }
            return;
        }
        if form.folders.is_open() && !matches!(action, Action::Folder(_))
            || form.matching.is_open() && !matches!(action, Action::Matching(_))
        {
            return;
        }
        if let Some(control) = action.control() {
            form.last_used = control;
        }
        match action {
            Action::Cancel if form.dirty => {
                form.reveal = false;
                form.step = Step::Discard;
                cx.focus("keep-editing");
                return;
            }
            Action::Cancel => {
                self.editor.form = None;
                return;
            }
            Action::Folder(event) => {
                let Some(folder) = form.folders.update(event, cx) else {
                    return;
                };
                if folder == form.fields.folder && !form.missing_folder {
                    return;
                }
                form.fields.folder = folder;
                form.missing_folder = false;
            }
            Action::Delete if form.can_delete => {
                form.step = Step::Delete;
                form.reveal = false;
                cx.focus("keep-editing");
                return;
            }
            Action::Matching(event) => {
                let Some(rule) = form.matching.update(event, cx) else {
                    return;
                };
                let Some(options) = &mut form.fields.options else {
                    return;
                };
                if options.matching == rule {
                    return;
                }
                options.matching = rule;
            }
            Action::ToggleGenerator => {
                form.generator_open = !form.generator_open;
                return;
            }
            Action::More => {
                form.more = !form.more;
                return;
            }
            Action::Reveal if !form.password.is_empty() => {
                form.reveal_sequence = form.reveal_sequence.wrapping_add(1);
                form.reveal = !form.reveal
                    && cx
                        .after(
                            std::time::Duration::from_secs(30),
                            Msg::Edit(serial, Action::Conceal(form.reveal_sequence)),
                        )
                        .is_ok();
                return;
            }
            Action::Reveal if form.saved_password && !self.store.mutation_blocked() => {
                form.serial = self.store.ticket();
                form.step = Step::Inspect(Secret::new());
                form.error = None;
                cx.focus("confirm-password");
                return;
            }
            Action::Length(_) | Action::ToggleOption(_) | Action::Generate => {
                let mut options = form.generator;
                match action {
                    Action::Length(n) if form.generator_open => {
                        options.length =
                            options.length.saturating_add_signed(n.into()).clamp(12, 64)
                    }
                    Action::ToggleOption(option) if form.generator_open => {
                        let flag = option.option(&mut options);
                        *flag = !*flag;
                    }
                    Action::Generate => {}
                    _ => return,
                }
                match generate_password(options) {
                    Ok(password) => {
                        form.generator = options;
                        form.password = password;
                        form.reveal = false;
                    }
                    Err(message) => {
                        form.error = Some(("login-password", message));
                        return;
                    }
                }
            }
            Action::Totp(value) if form.attached && form.fields.options.is_some() => {
                form.changes.totp = (!value.is_empty()).then_some(value);
            }
            Action::RemoveTotp
                if form.attached && form.fields.options.as_ref().is_some_and(|o| o.has_totp) =>
            {
                form.changes.totp = if form.changes.totp.as_ref().is_some_and(Secret::is_empty) {
                    None
                } else {
                    Some(Secret::new())
                };
            }
            Action::BackupCodes(value)
                if form.attached
                    && form
                        .fields
                        .options
                        .as_ref()
                        .is_some_and(|o| !o.recovery_not_applicable) =>
            {
                form.changes.backup_codes = value;
            }
            Action::KeepCodes
                if form.attached
                    && form
                        .fields
                        .options
                        .as_ref()
                        .is_some_and(|o| o.backup_code_count > 0 && !o.recovery_not_applicable) =>
            {
                form.changes.remove_backup_codes = !form.changes.remove_backup_codes;
            }
            Action::NoRecovery => {
                let Some(o) = &mut form.fields.options else {
                    return;
                };
                if !o.recovery_not_applicable
                    && (!o.recovery_email.is_empty()
                        || !o.recovery_phone.is_empty()
                        || !form.changes.backup_codes.is_empty()
                        || (o.backup_code_count > 0 && !form.changes.remove_backup_codes))
                {
                    form.error = Some((
                        "login-no-recovery",
                        "Clear the recovery details and remove saved backup codes first.",
                    ));
                    return;
                }
                o.recovery_not_applicable = !o.recovery_not_applicable;
            }
            Action::CreateAlias => {
                if !form
                    .fields
                    .options
                    .as_ref()
                    .is_some_and(|o| o.email.is_empty())
                {
                    return;
                }
                if self.store.backed_by_vault() {
                    match self.store.request_alias(&form.fields.website, cx) {
                        Ok(ticket) => {
                            form.error = None;
                            form.pending = Some(ticket);
                            form.reveal = false;
                            form.creating_alias = true;
                        }
                        Err(_) => {
                            form.error =
                                Some(("login-email", "Sesame can't request an alias right now."))
                        }
                    }
                    return;
                }
                if !self.integrations.aliases.configured {
                    return;
                }
                let label = if form.fields.name.trim().is_empty() {
                    "login"
                } else {
                    &form.fields.name
                };
                match self.integrations.aliases.create(label) {
                    Ok(alias) => form.fields.options.as_mut().unwrap().email = alias,
                    Err(message) => {
                        form.error = Some(("login-email", message));
                        return;
                    }
                }
                cx.focus("login-email");
            }
            Action::SuggestedFolder if form.fields.folder.is_none() => {
                let Some(folder) = form.hints.folder.clone() else {
                    return;
                };
                form.fields.folder = Some(folder);
                form.missing_folder = false;
                cx.focus("login-folder");
            }
            Action::Custom(edit) if form.fields.options.is_some() => {
                if !form.edit_field(edit, cx) {
                    return;
                }
            }
            Action::AddTag(tag) if form.hints.tags.contains(&tag) => {
                let mut tags = form.fields.tags();
                if tags.iter().any(|t| t.eq_ignore_ascii_case(&tag)) {
                    return;
                }
                tags.push(tag);
                form.fields.tags = tags.join(", ");
            }
            Action::Change(field, value) => {
                match field {
                    Field::Name => form.suggested_name = value.trim().is_empty(),
                    Field::Website => {
                        if form.suggested_name {
                            form.fields.name = suggestions::name(&value);
                        }
                        form.hints
                            .update(&self.logins, form.target.map(|v| v.0), &value);
                    }
                    _ => {}
                }
                if matches!(
                    field,
                    Field::Email | Field::Websites | Field::RecoveryEmail | Field::RecoveryPhone
                ) && form.fields.options.is_none()
                {
                    return;
                }
                *field.value(&mut form.fields) = value;
            }
            Action::Password(value) => {
                form.reveal &= !value.is_empty();
                form.password = value;
            }
            Action::Save => {
                self.submit(cx);
                return;
            }
            _ => return,
        }
        form.dirty = true;
        form.error = form.missing_folder.then_some(MISSING_FOLDER);
    }

    pub(super) fn refresh_error(&mut self, cx: &mut Context<Msg>) {
        if let Some(form) = self.editor.form.as_mut() {
            form.folders.dismiss();
            form.step = Step::Edit;
            form.error = form.missing_folder.then_some(MISSING_FOLDER);
            cx.focus("refresh-vault");
        }
    }

    pub(super) fn check_edit_after_refresh(&mut self, cx: &mut Context<Msg>) {
        let Some(form) = &self.editor.form else {
            return;
        };
        let valid = self.valid_target(form.target);
        let choices = self.editor_folders();
        let form = self.editor.form.as_mut().unwrap();
        if form.folders.is_open() {
            cx.focus("login-folder");
        }
        form.folders = choices;
        if let Some(Destination::Stored(selected)) = &form.fields.folder {
            let current = self
                .store
                .folders
                .iter()
                .flatten()
                .find(|f| f.id == selected.id);
            form.missing_folder = current.is_none();
            form.fields.folder = current.cloned().map(Destination::Stored);
        }
        if !valid {
            form.failed(Failure::Conflict, cx);
        } else if form.missing_folder {
            form.step = Step::Edit;
            form.error = Some(MISSING_FOLDER);
            cx.focus("login-folder");
        }
    }

    fn valid_target(&self, target: Option<(usize, u64)>) -> bool {
        target.is_none_or(|(i, rev)| {
            self.logins
                .get(i)
                .is_some_and(|l| !l.deleted && l.rev == rev)
        })
    }

    pub(super) fn submit_waiting_save(&mut self, cx: &mut Context<Msg>) {
        if let Some(form) = self.editor.form.as_mut().filter(|form| form.waiting) {
            form.waiting = false;
            form.pending = None;
            self.submit(cx);
            if !self.saving() && self.store.take_queued_refresh() {
                self.refresh_vault(cx);
            }
        }
    }

    fn submit(&mut self, cx: &mut Context<Msg>) {
        if self.store.refresh_required {
            self.refresh_vault(cx);
            return;
        }
        if let Some(ticket) = self.store.noting_use() {
            let form = self.editor.form.as_mut().unwrap();
            form.waiting = true;
            form.pending = Some(ticket);
            return;
        }
        let form = self.editor.form.as_ref().unwrap();
        let problem = if !self.valid_target(form.target) {
            Some(Failure::Conflict.message())
        } else if form.missing_folder
            || form
                .fields
                .folder
                .as_ref()
                .is_some_and(|folder| !self.editor_destinations().contains(folder))
        {
            Some(MISSING_FOLDER)
        } else {
            form.validate()
        };
        if let Some(error) = problem {
            let form = self.editor.form.as_mut().unwrap();
            form.step = Step::Edit;
            form.error = Some(error);
            cx.focus(error.0);
            return;
        }
        let ticket = self.store.ticket();
        let form = self.editor.form.as_mut().unwrap();
        let proof = match &mut form.step {
            Step::Verify(value) => Some(std::mem::take(value)),
            Step::Edit
                if self.store.backed_by_vault()
                    && self.store.asks_password()
                    && (!form.password.is_empty() || form.changes.requires_proof()) =>
            {
                form.serial = ticket;
                form.reveal = false;
                form.step = Step::Verify(Secret::new());
                form.error = None;
                cx.focus("confirm-password");
                return;
            }
            _ => None,
        };
        let request = Draft {
            target: form.target,
            changes: form.changes.clone(),
            fields: form.fields.normalized(),
            password: match form.target {
                None => Password::Create(form.password.clone()),
                Some(_) if form.password.is_empty() => Password::Unchanged,
                Some(_) => Password::Replace(form.password.clone()),
            },
        };
        let sent = self.store.save(ticket, request, proof, cx);
        match sent {
            Ok(()) => {
                form.error = None;
                form.pending = Some(ticket);
            }
            Err(error) => {
                form.failed(error, cx);
            }
        }
    }

    pub(super) fn finish_save(&mut self, ticket: u64, result: Outcome, cx: &mut Context<Msg>) {
        let Some(form) = self
            .editor
            .form
            .as_ref()
            .filter(|e| e.pending == Some(ticket))
        else {
            return;
        };
        let result = if self.valid_target(form.target) {
            result
        } else {
            Err(Failure::Conflict)
        };
        if matches!(form.step, Step::Inspect(_)) {
            let form = self.editor.form.as_mut().unwrap();
            form.pending = None;
            match result {
                Ok(ResultData::Released(reply))
                    if reply.field == backend::SecretField::Password
                        && reply.kind == backend::ReleaseKind::Reveal
                        && form.target.is_some_and(|(key, _)| key == reply.key)
                        && !reply.secret.is_empty() =>
                {
                    form.step = Step::Shown(reply.secret);
                    cx.focus("hide-editor-password");
                }
                Err(error) => form.failed(error, cx),
                _ => form.failed(Failure::Conflict, cx),
            }
            return;
        }
        if form.creating_alias {
            let Some(form) = self.editor.form.as_mut() else {
                return;
            };
            form.creating_alias = false;
            form.pending = None;
            let said = match &result {
                Err(Failure::Said(reason)) => Some(reason.clone()),
                _ => None,
            };
            if let Ok(ResultData::Alias(alias)) = result
                && form
                    .fields
                    .options
                    .as_ref()
                    .is_some_and(|o| o.email.is_empty())
                && !alias.is_empty()
            {
                form.fields.options.as_mut().unwrap().email = alias;
                form.dirty = true;
                form.error = None;
            } else {
                form.said = said;
                form.error = Some(("login-email", ALIAS_FAILED));
            }
            cx.focus("login-email");
            return;
        }
        let row = match result {
            Ok(ResultData::Memory) if !self.store.backed_by_vault() => Row {
                fields: form.fields.normalized(),
                has_password: !form.password.is_empty()
                    || form
                        .target
                        .is_some_and(|(key, _)| self.logins[key].has_password),
                revision: form.target.map_or(1, |(_, rev)| rev + 1),
                favourite: false,
            },
            Ok(ResultData::Saved(row, snapshot)) if self.store.backed_by_vault() => {
                match snapshot {
                    Some(Ok(all)) => {
                        let known = form.target.map(|(key, _)| key);
                        let key = known.unwrap_or(self.logins.len());
                        self.editor.form = None;
                        self.list.open(key);
                        self.apply_snapshot(Arc::unwrap_or_clone(all), cx);
                        self.tell_item(key, if known.is_some() { "saved" } else { "added" });
                        cx.focus("edit-login");
                        return;
                    }
                    Some(Err(_)) => self.refresh_failed(cx),
                    None => {}
                }
                row
            }
            other => {
                let error = other.err().unwrap_or(Failure::Storage);
                let form = self.editor.form.as_mut().unwrap();
                form.pending = None;
                let stale = error == Failure::Conflict;
                form.failed(error, cx);
                if stale {
                    self.store.queue_refresh();
                }
                return;
            }
        };
        let form = self.editor.form.take().unwrap();
        let mut row = row;
        if !self.store.backed_by_vault()
            && let Some(fields) = form.changes.custom
            && let Some(options) = row.fields.options.as_mut()
        {
            options.custom = fields;
        }
        let items = Rc::make_mut(&mut self.logins);
        let key = if let Some((i, _)) = form.target {
            let login = Rc::make_mut(&mut items[i]);
            if !self.store.backed_by_vault() {
                self.workflows.remember_login(i, login, "Before edit");
                if !form.password.is_empty() {
                    self.passwords.insert(i, form.password);
                } else {
                    self.passwords
                        .entry(i)
                        .or_insert_with(|| demo_password(login));
                }
            }
            login.replace(row.fields);
            if self.store.backed_by_vault() {
                login.favourite = row.favourite;
            }
            login.rev = row.revision;
            login.has_password = row.has_password;
            login.changed = u32::MAX;
            i
        } else {
            let mut login = Login::from_row(row);
            if !self.store.backed_by_vault() {
                self.passwords.insert(items.len(), form.password);
            }
            login.changed = u32::MAX;
            items.push(Rc::new(login));
            cx.forget_item();
            items.len() - 1
        };
        self.search_vault(cx);
        let shown = self.shown();
        if shown != self.list.order.keys() {
            self.set_order(shown);
        }
        self.markers_dirty = true;
        self.apply_icons();
        self.list.open(key);
        self.tell_item(
            key,
            if form.target.is_some() {
                "saved"
            } else {
                "added"
            },
        );
        cx.focus("edit-login");
    }
}

impl Editor {
    fn validate(&self) -> Option<(&'static str, &'static str)> {
        let f = &self.fields;
        if let Some(changes) = &self.changes.custom
            && changes.iter().any(|field| field.label.trim().is_empty())
        {
            return Some(("login-add-field", "Give every custom field a name."));
        }
        if f.name.trim().is_empty() {
            return Some((
                "login-title",
                "Give this login a name so you can find it again.",
            ));
        }
        for (id, value, max) in [
            ("login-title", f.name.as_str(), 160),
            ("login-url", &f.website, 2048),
            ("login-username", &f.username, 2048),
            ("login-password", self.password.expose(), 8192),
            ("login-tags", &f.tags, 10000),
            ("login-notes", &f.notes, 20000),
        ] {
            if value.encode_utf16().count() > max {
                return Some((id, "This value is too long to save."));
            }
        }
        if let Some(secret) = &self.changes.totp
            && !secret.is_empty()
            && secret.expose().trim().is_empty()
        {
            return Some(Failure::InvalidTotp.message());
        }
        if !self.changes.backup_codes.is_empty()
            && self
                .changes
                .backup_codes
                .expose()
                .split([',', '\n'])
                .all(|s| s.trim().is_empty())
        {
            return Some(Failure::InvalidCodes.message());
        }
        if f.tags().iter().any(|t| t.chars().count() > 100) {
            return Some(("login-tags", "Keep each tag under 101 characters."));
        }
        None
    }
    fn end_inspection(&mut self, cx: &mut Context<Msg>) {
        self.step = Step::Edit;
        self.pending = None;
        self.error = None;
        cx.focus("login-reveal");
    }
    fn failed(&mut self, failure: Failure, cx: &mut Context<Msg>) {
        let error = if failure == Failure::Denied
            && matches!(self.step, Step::Verify(_) | Step::Inspect(_))
        {
            (
                "confirm-password",
                "Sesame couldn't confirm the password. Try again.",
            )
        } else if failure == Failure::Denied {
            self.reveal = false;
            self.step = Step::Verify(Secret::new());
            (
                "confirm-password",
                "Enter your master password to continue.",
            )
        } else {
            self.step = Step::Edit;
            failure.message()
        };
        self.said = match failure {
            Failure::Said(message) => Some(message),
            _ => None,
        };
        self.error = Some(error);
        cx.focus(error.0);
    }
}

impl Desktop {
    pub(super) fn editor_view(&self) -> Option<El<Msg>> {
        self.editor.form.as_ref().map(|form| {
            form.dialog(
                self.store.refresh_required,
                self.valid_target(form.target)
                    && (self
                        .store
                        .connected
                        .data
                        .as_ref()
                        .is_some_and(|data| data.provider.is_some())
                        || !self.store.backed_by_vault() && self.integrations.aliases.configured),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use latticeui::layout::FixedAdvance;

    #[test]
    fn replayed_reply_cannot_finish_a_different_edit() {
        let model = Desktop::overview(false, true, 100);
        let style = stylist(Stylesheet::parse(""), 1100., 800., false);
        let mut rt = Application::new(model).into_runtime(style, FixedAdvance);
        rt.program.begin_edit(None);
        let stale = rt.program.store.ticket();
        rt.program.editor.retire();
        rt.program.begin_edit(None);
        let current = rt.program.store.ticket();
        rt.program.editor.form.as_mut().unwrap().pending = Some(current);
        rt.sender()
            .send(Msg::Finished(ReplyMessage(stale, Ok(ResultData::Memory))))
            .unwrap();
        rt.advance(std::time::Duration::ZERO);
        assert!(rt.program.saving());
        assert_eq!(rt.program.entry_count(), 100);
    }
}
