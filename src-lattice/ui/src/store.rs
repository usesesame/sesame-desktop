use super::*;
use backend::{
    BulkRequest, Draft, Failure, Folder, FolderOp, Indexed, Loaded, RecordVault, ReleaseKind, Row,
    SecretField, Snapshot, UnlockMethod, Vault,
};
use std::time::Duration;
use worker::{Request, ResultData, Worker};

const PIN_FAILED: &str = "Sesame couldn't check your PIN. Use your master password, and set a new PIN if this keeps happening.";

pub(super) const REFRESH_FAILED: &str = "Sesame couldn't refresh the vault. Refresh before saving.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MutationKind {
    Service(u64, &'static str),
    Folder,
    Favourite,
    Bulk,
    Key,
    Pin,
    RenameNote,
    SaveItem,
    Used,
    Item {
        done: &'static str,
        failed: &'static str,
    },
    NoteText(u64),
    LoginCheck,
    DeleteVault,
}

#[derive(Default)]
pub(super) struct Store {
    pub(super) connected: connected::State,
    pub(super) item_log: Option<item_activity::ItemLog>,
    pub(super) peeking: Option<u64>,
    pub(super) activity_item: Option<String>,
    pub(super) login_check: Option<login_check::LoginCheck>,
    pub(super) account: account::Account,
    pub(super) new_vault: bool,
    next: u64,
    pub(super) folders: Option<Vec<Arc<Folder>>>,
    worker: Option<Worker>,
    pub(super) notice: Option<&'static str>,
    pub(super) requires_password: bool,
    reopening: Option<u64>,
    refreshing: Option<u64>,
    refresh_again: bool,
    pub(super) refresh_required: bool,
    searching: Option<u64>,
    search_again: bool,
    pub(super) open_first: bool,
    pub(super) matches: Option<Vec<usize>>,
    pub(super) supports_notes: bool,
    pub(super) typing: Option<(u64, usize, std::time::Instant, Arc<()>)>,
    releasing: Option<(u64, usize, SecretField, ReleaseKind, bool)>,
    mutating: Option<(u64, MutationKind)>,
}

impl Store {
    pub(super) fn searching(&self) -> bool {
        self.searching.is_some() && self.matches.is_some()
    }

    pub(super) fn backed_by_vault(&self) -> bool {
        self.worker.is_some()
    }

    pub(super) fn can_add_notes(&self) -> bool {
        self.connected.data.is_some()
            && self
                .worker
                .as_ref()
                .is_some_and(|worker| worker.capabilities.create_notes)
    }

    pub(super) fn can_add_items(&self) -> bool {
        self.connected.data.is_some()
            && self.supports_notes
            && self
                .worker
                .as_ref()
                .is_some_and(|worker| worker.capabilities.create_items)
    }

    pub(super) fn can_create(&self, kind: backend::RecordKind) -> bool {
        !self.backed_by_vault()
            || match kind {
                backend::RecordKind::Login => true,
                backend::RecordKind::SecureNote => self.can_add_notes(),
                _ => self.can_add_items(),
            }
    }

    pub(super) fn login_only(&self) -> bool {
        self.backed_by_vault() && !self.can_add_notes() && !self.can_add_items()
    }

    pub(super) fn allows_login_options(&self) -> bool {
        self.worker
            .as_ref()
            .is_none_or(|worker| worker.capabilities.extended_records)
    }

    pub(super) fn allows_folders(&self) -> bool {
        !self.backed_by_vault()
            || self
                .worker
                .as_ref()
                .is_some_and(|worker| worker.capabilities.folders)
    }

    pub(super) fn allows_bulk_and_favourite(&self) -> bool {
        !self.backed_by_vault()
            || self
                .worker
                .as_ref()
                .is_some_and(|worker| worker.capabilities.bulk_and_favourite)
    }

    pub(super) fn allows_secret_release(&self) -> bool {
        !self.backed_by_vault()
            || self
                .worker
                .as_ref()
                .is_some_and(|worker| worker.capabilities.secret_release)
    }

    pub(super) fn allows_lifecycle(&self) -> bool {
        !self.backed_by_vault()
            || self
                .worker
                .as_ref()
                .is_some_and(|worker| worker.capabilities.lifecycle)
    }

    pub(super) fn has_sign_in(&self) -> bool {
        self.worker.as_ref().is_some_and(|worker| worker.sign_in)
    }

    pub(super) fn pin_busy(&self) -> bool {
        matches!(self.mutating, Some((_, MutationKind::Pin)))
    }

    #[cfg(test)]
    pub(super) fn pretend_changing(&mut self, kind: MutationKind) {
        self.mutating = Some((self.ticket(), kind));
    }

    pub(super) fn may_end_the_pin(&self) -> bool {
        matches!(
            self.mutating,
            Some((
                _,
                MutationKind::Key | MutationKind::Pin | MutationKind::Service(..)
            ))
        )
    }

    pub(super) fn asks_password(&self) -> bool {
        self.connected
            .data
            .as_ref()
            .is_none_or(|data| data.desktop.asks_password)
    }

    pub(super) fn answers_in_background(&self, ticket: u64) -> bool {
        self.connected.reading == Some(ticket)
            || self.peeking == Some(ticket)
            || self.account.asking == Some(ticket)
            || self.noting_use() == Some(ticket)
    }

    pub(super) fn noting_use(&self) -> Option<u64> {
        match self.mutating {
            Some((ticket, MutationKind::Used)) => Some(ticket),
            _ => None,
        }
    }

    pub(super) fn mutation_blocked(&self) -> bool {
        self.mutating.is_some() || self.refreshing.is_some() || self.refresh_required
    }

    pub(super) fn change_pin(
        &mut self,
        change: backend::PinChange,
        cx: &mut Context<Msg>,
    ) -> Result<(), Failure> {
        if self.mutation_blocked() || !self.has_sign_in() {
            return Err(Failure::Busy);
        }
        let ticket = self.ticket();
        self.worker.as_mut().ok_or(Failure::Denied)?.submit(
            ticket,
            Request::Pin(change),
            cx.sender(),
        )?;
        self.mutating = Some((ticket, MutationKind::Pin));
        Ok(())
    }

    pub(super) fn unlocking(&self) -> bool {
        self.requires_password && self.reopening.is_some()
    }

    pub(super) fn same_session(&self) -> Box<dyn Fn() -> bool + Send> {
        match &self.worker {
            Some(worker) => Box::new(worker.same_session()),
            None => Box::new(|| true),
        }
    }

    pub(super) fn bind_session(&mut self, monitor: &latticeui::platform::session::Monitor) {
        if let Some(worker) = &mut self.worker {
            worker.gate = Some(monitor.gate());
        }
    }

    pub(super) fn request_editor_password(
        &mut self,
        key: usize,
        proof: Secret,
        cx: &mut Context<Msg>,
    ) -> Result<u64, Failure> {
        if self.mutation_blocked() {
            return Err(Failure::Busy);
        }
        if !self.allows_secret_release() || proof.is_empty() {
            return Err(Failure::Denied);
        }
        let ticket = self.ticket();
        self.worker.as_mut().ok_or(Failure::Denied)?.submit(
            ticket,
            Request::ReleaseSecret(key, SecretField::Password, ReleaseKind::Reveal, Some(proof)),
            cx.sender(),
        )?;
        Ok(ticket)
    }

    pub(super) fn request_alias(
        &mut self,
        website: &str,
        cx: &mut Context<Msg>,
    ) -> Result<u64, Failure> {
        if self.mutation_blocked() {
            return Err(Failure::Busy);
        }
        let data = self
            .connected
            .data
            .as_ref()
            .filter(|data| data.provider.is_some())
            .ok_or(Failure::Denied)?;
        let stamp = data.stamp;
        let site = data.name_site.then(|| website.to_owned());
        let ticket = self.ticket();
        self.worker.as_mut().ok_or(Failure::Denied)?.submit(
            ticket,
            Request::Alias(stamp, site),
            cx.sender(),
        )?;
        Ok(ticket)
    }
    pub(super) fn save(
        &mut self,
        ticket: u64,
        request: Draft<usize, Destination>,
        proof: Option<Secret>,
        cx: &mut Context<Msg>,
    ) -> Result<(), Failure> {
        if self.refresh_required {
            return Err(Failure::Conflict);
        }
        if self.mutation_blocked() {
            return Err(Failure::Busy);
        }
        if let Some(worker) = self.worker.as_mut() {
            worker.submit(ticket, Request::Save(Box::new(request), proof), cx.sender())
        } else {
            let outcome = if !preview_website(&request.fields.website) {
                Err(Failure::InvalidSite)
            } else {
                Ok(ResultData::Memory)
            };
            cx.after(
                Duration::from_millis(32),
                Msg::Finished(ReplyMessage(ticket, outcome)),
            )
            .map(|_| ())
            .map_err(|_| Failure::Busy)
        }
    }

    pub(super) fn saving_note_form(&self) -> bool {
        matches!(
            self.mutating,
            Some((_, MutationKind::RenameNote | MutationKind::SaveItem))
        )
    }

    pub(super) fn rename_note(
        &mut self,
        key: usize,
        revision: u64,
        details: backend::NoteDetails,
        cx: &mut Context<Msg>,
    ) -> Result<(), Failure> {
        self.submit_mutation(
            Request::RenameNote(key, revision, details),
            MutationKind::RenameNote,
            cx,
        )
    }

    pub(super) fn saving_text(&self) -> bool {
        matches!(self.mutating, Some((_, MutationKind::NoteText(_))))
    }

    pub(super) fn submit_mutation(
        &mut self,
        request: Request,
        kind: MutationKind,
        cx: &mut Context<Msg>,
    ) -> Result<(), Failure> {
        if self.mutation_blocked() {
            return Err(Failure::Busy);
        }
        let ticket = self.ticket();
        self.worker
            .as_mut()
            .ok_or(Failure::Denied)?
            .submit(ticket, request, cx.sender())?;
        self.mutating = Some((ticket, kind));
        Ok(())
    }

    pub(super) fn submit(
        &mut self,
        request: Request,
        cx: &mut Context<Msg>,
    ) -> Result<u64, Failure> {
        let ticket = self.ticket();
        self.worker
            .as_mut()
            .ok_or(Failure::Denied)?
            .submit(ticket, request, cx.sender())?;
        Ok(ticket)
    }

    pub(super) fn submit_folder(
        &mut self,
        op: FolderOp,
        cx: &mut Context<Msg>,
    ) -> Result<(), Failure> {
        if !self.allows_folders() {
            return Err(Failure::Denied);
        }
        if self.mutation_blocked() {
            return Err(Failure::Busy);
        }
        let ticket = self.ticket();
        if let Some(worker) = self.worker.as_mut() {
            worker.submit(ticket, Request::ManageFolder(op), cx.sender())?;
            self.mutating = Some((ticket, MutationKind::Folder));
            Ok(())
        } else {
            Err(Failure::Denied)
        }
    }

    pub(super) fn submit_favourite(
        &mut self,
        key: usize,
        favourite: bool,
        cx: &mut Context<Msg>,
    ) -> Result<(), Failure> {
        if !self.allows_bulk_and_favourite() {
            return Err(Failure::Denied);
        }
        if self.mutation_blocked() {
            return Err(Failure::Busy);
        }
        let ticket = self.ticket();
        if let Some(worker) = self.worker.as_mut() {
            worker.submit(ticket, Request::SetFavourite(key, favourite), cx.sender())?;
            self.mutating = Some((ticket, MutationKind::Favourite));
            Ok(())
        } else {
            Err(Failure::Denied)
        }
    }

    pub(super) fn submit_bulk(
        &mut self,
        request: BulkRequest,
        cx: &mut Context<Msg>,
    ) -> Result<(), Failure> {
        if !self.allows_bulk_and_favourite() {
            return Err(Failure::Denied);
        }
        if self.mutation_blocked() {
            return Err(Failure::Busy);
        }
        let ticket = self.ticket();
        if let Some(worker) = self.worker.as_mut() {
            worker.submit(ticket, Request::BulkMutate(request), cx.sender())?;
            self.mutating = Some((ticket, MutationKind::Bulk));
            Ok(())
        } else {
            Err(Failure::Denied)
        }
    }

    pub(super) fn submit_delete_vault(
        &mut self,
        proof: Secret,
        cx: &mut Context<Msg>,
    ) -> Result<(), Failure> {
        if !self.allows_lifecycle() {
            return Err(Failure::Denied);
        }
        if self.mutation_blocked() {
            return Err(Failure::Busy);
        }
        let ticket = self.ticket();
        if let Some(worker) = self.worker.as_mut() {
            let request = if let Some(data) = self.connected.data.as_ref() {
                Request::Change(data.stamp, backend::Change::DeleteLocalVault(proof))
            } else {
                Request::DeleteLocalVault(proof)
            };
            worker.submit(ticket, request, cx.sender())?;
            self.mutating = Some((ticket, MutationKind::DeleteVault));
            Ok(())
        } else {
            Err(Failure::Denied)
        }
    }

    pub(super) fn queue_refresh(&mut self) {
        self.refresh_again = true;
    }

    pub(super) fn take_queued_refresh(&mut self) -> bool {
        self.refreshing.is_none() && std::mem::take(&mut self.refresh_again)
    }

    pub(super) fn ticket(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    pub(super) fn retire(&mut self) {
        self.connected.reset(None);
        self.notice = None;
        self.folders = None;
        self.searching = None;
        self.search_again = false;
        self.open_first = false;
        self.matches = None;
        self.reopening = None;
        self.refreshing = None;
        self.refresh_again = false;
        self.refresh_required = false;
        self.typing = None;
        self.releasing = None;
        self.mutating = None;
        if let Some(worker) = &mut self.worker {
            worker.lock();
        }
    }
}

struct NoteDraft {
    key: usize,
    rev: u64,
    ask: bool,
    value: Secret,
    error: Option<std::borrow::Cow<'static, str>>,
}

impl Desktop {
    pub fn with_vault(dark: bool, rows: Vec<Row>, vault: impl Vault) -> Self {
        Self::with_worker(dark, Loaded::legacy(rows), Worker::start(vault))
    }

    pub(super) fn locked_records(dark: bool, vault: impl RecordVault) -> Self {
        Self::locked_with_access(dark, vault, None, None)
    }

    pub(super) fn locked_with_access(
        dark: bool,
        vault: impl RecordVault,
        access: Option<Box<dyn backend::SignIn>>,
        notes: Option<Box<dyn backend::SecureNotes>>,
    ) -> Self {
        let mut model = Self::from_logins(dark, Vec::new(), ["Personal", "Work"]);
        model.workflows.attach_vault();
        model.integrations = crate::integrations::Integrations::attached();
        model.store.requires_password = true;
        model.workflows.security_prefs.windows_hello_available = vault.supports_windows_hello();
        model.workflows.security_prefs.pin_offered =
            access.as_ref().is_none_or(|host| host.pin_ready());
        model.workflows.security_prefs.password_first = access.is_none();
        model.workflows.unlock_method = model.workflows.security_prefs.usual_unlock();
        model.store.supports_notes = notes.is_some();
        model.store.worker = Some(Worker::with_sign_in(Indexed::locked(vault, notes), access));
        model
    }

    pub fn with_records(
        dark: bool,
        records: Snapshot,
        vault: impl RecordVault,
    ) -> Result<Self, Failure> {
        let (indexed, rows) = Indexed::new(records, vault)?;
        Ok(Self::with_worker(dark, rows, Worker::start(indexed)))
    }

    fn with_worker(dark: bool, loaded: Loaded, worker: Worker) -> Self {
        let mut p = Self::from_logins(
            dark,
            loaded
                .rows
                .into_iter()
                .flatten()
                .map(|r| Rc::new(Login::from_row(r)))
                .collect(),
            ["Personal", "Work"],
        );
        p.page = Some(Page::Vault);
        p.integrations = crate::integrations::Integrations::attached();
        p.workflows.attach_vault();
        p.store.worker = Some(worker);
        p.store.connected.reset(loaded.services);
        p.apply_icons();
        p.install_extras();
        p.recompute_findings();
        p.store.folders = loaded.folders;
        p
    }

    pub(super) fn load_codes(&mut self, now: u64, cx: &mut Context<Msg>) {
        let Some(stamp) = self.store.connected.data.as_ref().map(|data| data.stamp) else {
            return;
        };
        if !self.wants_codes()
            || self.store.connected.reading.is_some()
            || !self.store.allows_secret_release()
        {
            return;
        }
        if self.store.connected.codes.as_ref().is_some_and(|codes| {
            codes
                .iter()
                .all(|c| c.expires_at > now && c.expires_at - now <= c.period)
        }) {
            return;
        }
        self.store.connected.codes = None;
        self.store.connected.serial = self.store.connected.serial.wrapping_add(1);
        let id = self.store.ticket();
        let page = Arc::downgrade(&self.store.connected.page_lifetime);
        if self.store.worker.as_mut().is_some_and(|worker| {
            worker
                .submit(id, Request::Codes(stamp, page), cx.sender())
                .is_ok()
        }) {
            self.store.connected.reading = Some(id);
        } else {
            self.store.connected.error = Some("Sesame couldn't load the codes.".into());
        }
    }

    pub(super) fn refresh_vault(&mut self, cx: &mut Context<Msg>) {
        if self.page.is_none() || self.store.folders.is_none() {
            return;
        }
        if self.store.refreshing.is_some() || self.saving() {
            self.store.queue_refresh();
            return;
        }
        let id = self.store.ticket();
        if self
            .store
            .worker
            .as_mut()
            .unwrap()
            .submit(id, Request::Refresh, cx.sender())
            .is_ok()
        {
            self.store.refreshing = Some(id);
        } else {
            self.refresh_failed(cx);
        }
    }

    pub(super) fn refresh_failed(&mut self, cx: &mut Context<Msg>) {
        self.store.refresh_required = true;
        self.store.notice = Some(REFRESH_FAILED);
        self.refresh_error(cx);
    }

    pub(super) fn retire_release(&mut self, cx: &mut Context<Msg>) {
        self.store.typing = None;
        self.store.releasing = None;
        self.workflows.revealed.clear(Some(cx));
        self.workflows.presence.clear();
    }

    pub(super) fn apply_snapshot(&mut self, loaded: Loaded, cx: &mut Context<Msg>) {
        self.hold_home();
        self.quick = None;
        let draft = self.note_draft();
        self.retire_release(cx);
        cx.cancel_press();
        self.account_menu = None;
        let Loaded {
            mut services,
            folders,
            rows,
            mut notes,
        } = loaded;
        if let Some(data) = services.as_mut() {
            let epoch = data.stamp.epoch;
            let next = &mut data.desktop.icons;
            let stored = self
                .store
                .connected
                .data
                .as_ref()
                .filter(|d| d.stamp.epoch == epoch)
                .map(|d| &d.desktop.icons);
            let pending = self.approval.pending_icons.take();
            let pending = pending
                .as_ref()
                .filter(|(pending_epoch, _)| *pending_epoch == epoch)
                .map(|(_, view)| view);
            for current in stored.into_iter().chain(pending) {
                if next.enabled
                    && next.loading
                    && next.generation == current.generation
                    && (!current.loading || current.images.len() > next.images.len())
                {
                    *next = current.clone();
                }
            }
        }
        if let Some(data) = services.as_ref()
            && let (Some(revision), Some(expires)) =
                (&data.desktop.pairing, data.desktop.pairing_expires)
        {
            let delay = expires.saturating_duration_since(std::time::Instant::now());
            let _ = cx.after(
                delay,
                Msg::Live(crate::approval::Event::PairingExpired(revision.clone())),
            );
        }
        if let Some(enabled) = services.as_ref().and_then(|s| s.desktop.pin_enabled) {
            self.workflows.security_prefs.set_pin_enabled(enabled);
        }
        if let Some(enabled) = services.as_ref().and_then(|s| s.desktop.hello_enabled) {
            self.workflows.security_prefs.windows_hello_available = enabled;
        }
        if let Some((minutes, seconds)) = services.as_ref().and_then(|data| data.desktop.timeouts) {
            let prefs = &mut self.workflows.security_prefs;
            prefs.auto_lock_minutes = minutes;
            prefs.clipboard_seconds = seconds;
        }
        self.store.connected.reset(services);
        self.store.refresh_required = false;
        if folders.is_none() {
            self.list.forget_recent();
        } else {
            self.list
                .keep_recent(|key| rows.get(key).is_some_and(Option::is_some));
        }
        self.store.folders = folders;
        if let Collection::Stored(old) = &self.list.collection {
            self.list.collection = self
                .store
                .folders
                .iter()
                .flatten()
                .find(|f| f.id == old.id)
                .cloned()
                .map_or(Collection::All, Collection::Stored);
        }
        if self.list.menu == Some(VaultMenu::Filter) {
            self.list.menu = None;
            cx.focus("filter");
        }
        let removed = Rc::new(Login {
            deleted: true,
            ..Default::default()
        });
        self.logins = Rc::new(
            rows.into_iter()
                .enumerate()
                .map(|(key, row)| match row {
                    Some(row) => {
                        let mut item = Login::from_row(row);
                        if let Some((tags, payload)) = notes.remove(&key) {
                            item.tags = tags;
                            item.kind = payload.kind();
                            item.payload = payload;
                        }
                        Rc::new(item)
                    }
                    None => removed.clone(),
                })
                .collect(),
        );
        self.apply_icons();
        self.install_extras();
        self.recompute_findings();
        self.load_activity(cx);
        if self
            .list
            .selected
            .is_some_and(|i| self.logins.get(i).is_none_or(|l| l.deleted))
        {
            self.list.selected = None;
            self.list.detail = false;
            cx.forget_item();
        }
        self.store.notice = None;
        if let Some(draft) = draft {
            self.keep_note_draft(draft, cx);
        }
        self.recompute_findings();
        self.check_edit_after_refresh(cx);
        self.search_vault(cx);
        self.refresh_shown();
    }

    fn note_draft(&mut self) -> Option<NoteDraft> {
        let shown = &mut self.workflows.revealed;
        if !shown.dirty || shown.field != Some(SecretField::SecureNoteBody) {
            return None;
        }
        Some(NoteDraft {
            rev: self.logins.get(shown.key)?.rev,
            key: shown.key,
            ask: shown.ask,
            value: std::mem::take(&mut shown.value),
            error: shown.error.take(),
        })
    }

    fn keep_note_draft(&mut self, draft: NoteDraft, cx: &mut Context<Msg>) {
        let Some(note) = self
            .logins
            .get(draft.key)
            .filter(|note| note.kind == backend::RecordKind::SecureNote && !note.deleted)
        else {
            self.store.notice =
                Some("This note is no longer in the vault, so your changes were not saved.");
            return;
        };
        let changed = note.rev != draft.rev;
        if self.page != Some(Page::Vault)
            || !self.list.detail
            || self.list.selected != Some(draft.key)
        {
            return;
        }
        let shown = &mut self.workflows.revealed;
        if !shown.arm(cx) {
            return;
        }
        shown.key = draft.key;
        shown.field = Some(SecretField::SecureNoteBody);
        shown.value = draft.value;
        shown.ask = draft.ask;
        shown.dirty = true;
        shown.error = changed
            .then(|| {
                "This note changed while you were typing. Saving replaces the newer text, which stays in History."
                    .into()
            })
            .or(draft.error);
    }

    pub(super) fn request_attached_release(
        &mut self,
        key: usize,
        field: SecretField,
        kind: ReleaseKind,
        proof: Option<Secret>,
        cx: &mut Context<Msg>,
    ) {
        if kind == ReleaseKind::AutoType || !self.store.allows_secret_release() {
            return;
        }
        let had_proof = proof.is_some();
        if field == SecretField::SecureNoteBody {
            if kind != ReleaseKind::Reveal || self.store.saving_text() {
                return;
            }
            self.retire_release(cx);
            if !self.workflows.revealed.arm(cx) {
                return;
            }
        }
        let ticket = self.store.ticket();
        if let Some(worker) = self.store.worker.as_mut() {
            if worker
                .submit(
                    ticket,
                    Request::ReleaseSecret(key, field, kind, proof),
                    cx.sender(),
                )
                .is_ok()
            {
                self.store.releasing = Some((ticket, key, field, kind, had_proof));
            } else {
                self.store.notice = Some("The vault is busy. Try again.");
            }
        }
    }

    pub(super) fn submit_setup(&mut self, request: backend::SetupRequest, cx: &mut Context<Msg>) {
        if self.store.unlocking() || !self.store.has_sign_in() || self.page.is_some() {
            return;
        }
        let ticket = self.store.ticket();
        let setup = &mut self.workflows.setup;
        setup.wipe_inputs();
        if let Some(worker) = self.store.worker.as_mut()
            && worker
                .submit(ticket, Request::Setup(request), cx.sender())
                .is_ok()
        {
            self.store.reopening = Some(ticket);
            setup.error = None;
            cx.focus("cancel-unlock");
        } else {
            setup.error = Some("Sesame could not start setup. Try again.".into());
        }
    }

    pub(super) fn submit_pin_unlock(&mut self, pin: Secret, cx: &mut Context<Msg>) {
        if self.store.reopening.is_some() || self.page.is_some() {
            return;
        }
        let id = self.store.ticket();
        if let Some(worker) = self.store.worker.as_mut() {
            if worker
                .submit(id, Request::UnlockPin(pin), cx.sender())
                .is_ok()
            {
                self.store.reopening = Some(id);
                self.unlock.error = None;
                cx.focus("cancel-unlock");
            } else {
                self.unlock.error = Some("The vault is busy. Try again.".into());
            }
        }
    }

    pub(super) fn submit_recovery_unlock(&mut self, kit: Secret, cx: &mut Context<Msg>) {
        if self.store.reopening.is_some() || self.page.is_some() {
            return;
        }
        let id = self.store.ticket();
        if let Some(worker) = self.store.worker.as_mut() {
            if worker
                .submit(id, Request::UnlockRecovery(kit), cx.sender())
                .is_ok()
            {
                self.store.reopening = Some(id);
                self.unlock.error = None;
                cx.focus("cancel-unlock");
            } else {
                self.unlock.error = Some("The vault is busy. Try again.".into());
            }
        }
    }

    pub(super) fn submit_hello_unlock(&mut self, cx: &mut Context<Msg>) {
        if self.store.reopening.is_some() || self.page.is_some() {
            return;
        }
        let id = self.store.ticket();
        if let Some(worker) = self.store.worker.as_mut() {
            if worker
                .submit(id, Request::UnlockWindowsHello, cx.sender())
                .is_ok()
            {
                self.store.reopening = Some(id);
                self.unlock.error = None;
                cx.focus("cancel-unlock");
            } else {
                self.unlock.error = Some("The vault is busy. Try again.".into());
            }
        }
    }

    pub(super) fn reopen_vault(&mut self, cx: &mut Context<Msg>) {
        if self.store.reopening.is_some() || self.page.is_some() {
            return;
        }
        let id = self.store.ticket();
        if let Some(worker) = self.store.worker.as_mut() {
            let request = if self.store.requires_password {
                Request::Unlock(std::mem::take(&mut self.unlock.password))
            } else {
                Request::Reopen
            };
            if worker.submit(id, request, cx.sender()).is_ok() {
                self.store.reopening = Some(id);
                self.unlock.error = None;
                if self.store.requires_password {
                    cx.focus("cancel-unlock");
                }
            } else {
                self.unlock.error = Some("The vault is busy. Try again.".into());
                cx.focus(PASSWORD_ID);
            }
        }
    }

    pub(super) fn search_vault(&mut self, cx: &mut Context<Msg>) {
        self.store.search_again = self.store.searching.is_some();
        self.store.matches = None;
        if !self.store.backed_by_vault() || self.list.query.trim().is_empty() {
            return;
        }
        self.store.matches = Some(Vec::new());
        if self.store.search_again {
            return;
        }
        let id = self.store.ticket();
        if self
            .store
            .worker
            .as_mut()
            .unwrap()
            .submit(id, Request::Search(self.list.query.clone()), cx.sender())
            .is_ok()
        {
            self.store.searching = Some(id);
        } else {
            self.store.notice = Some("Search is busy. Try again.");
        }
    }

    pub(super) fn finish_request(
        &mut self,
        ReplyMessage(ticket, result): ReplyMessage,
        cx: &mut Context<Msg>,
    ) {
        if self.store.peeking == Some(ticket) {
            self.store.peeking = None;
            self.show_item_log(result);
            return;
        }
        if self.store.account.asking == Some(ticket) {
            self.account_asked(result);
            return;
        }
        if self.store.connected.reading == Some(ticket) {
            let wanted = self.wants_codes();
            let state = &mut self.store.connected;
            state.reading = None;
            if wanted {
                let now = workflows::current_unix_secs();
                if let Ok(ResultData::Codes(codes)) = result {
                    if codes
                        .iter()
                        .all(|c| c.expires_at > now && c.expires_at - now <= c.period)
                    {
                        state.codes = Some(codes);
                        state.error = None;
                    }
                } else {
                    state.error = Some("Sesame couldn't load the codes.".into());
                    state.codes = Some(Vec::new());
                }
            }
            return;
        }
        if self.store.reopening == Some(ticket) {
            self.store.reopening = None;
            if let Ok(ResultData::Opened(rows, pin)) = result {
                self.store.new_vault = self.is_setup_active() && pin == Some(false);
                self.workflows.setup = Default::default();
                if let Some(enabled) = pin {
                    self.workflows.security_prefs.set_pin_enabled(enabled);
                }
                if self.workflows.unlock_method == UnlockMethod::Pin {
                    self.workflows.security_prefs.password_first = false;
                }
                self.workflows.security_prefs.pin_attempts = 0;
                self.apply_snapshot(Arc::unwrap_or_clone(rows), cx);
                self.enter_vault(cx);
            } else if self.workflows.setup.stage == workflows::SetupStage::RecoveryKit {
                let setup = &mut self.workflows.setup;
                match result {
                    Ok(ResultData::KitSaved) => {
                        setup.kit_saved = true;
                        cx.focus("setup-saved");
                    }
                    Err(Failure::Cancelled) => cx.focus("kit-save-proof"),
                    Err(Failure::InvalidFile) => {
                        setup.error = Some("Choose a new .txt file outside your vault folder.".into())
                    }
                    Err(Failure::Denied) => {
                        setup.error = Some("Check your master password and try again.".into())
                    }
                    _ => {
                        setup.error = Some(
                            "Sesame couldn't save the recovery kit. Keep a private copy before continuing.".into(),
                        )
                    }
                }
            } else if self.workflows.setup.restoring {
                match result {
                    Ok(ResultData::BackupRestored { pin, .. }) => {
                        self.workflows.setup = Default::default();
                        self.workflows.unlock_method = UnlockMethod::Password;
                        self.workflows.security_prefs.pin_offered = pin;
                        self.workflows.security_prefs.pin_in_doubt = false;
                        self.unlock.error = None;
                        self.unlock.note = Some(
                            "Backup restored. Unlock with the password or recovery kit for that backup."
                                .into(),
                        );
                        cx.focus(PASSWORD_ID);
                    }
                    Err(Failure::Cancelled) => cx.focus("setup-password"),
                    Err(Failure::InvalidFile) => {
                        self.workflows.setup.error =
                            Some("Choose an encrypted Sesame backup with a .sesame extension.".into())
                    }
                    Err(Failure::Conflict) => {
                        self.workflows.setup.error =
                            Some("This profile changed. Reopen Sesame before restoring.".into())
                    }
                    Err(Failure::Said(reason)) => {
                        self.workflows.setup.error = Some(reason.to_string().into())
                    }
                    Err(Failure::Denied) => {
                        self.workflows.setup.error = Some("Check the password or recovery kit for that backup.".into())
                    }
                    _ => {
                        self.workflows.setup.error = Some(
                            "Sesame couldn't restore the backup. Check its password or recovery kit and the profile folder.".into(),
                        )
                    }
                }
            } else if matches!(result, Ok(ResultData::Pending)) {
                self.workflows.setup = workflows::SetupState {
                    stage: workflows::SetupStage::RecoveryInterrupted,
                    ..Default::default()
                };
                cx.focus("setup-proof");
            } else if let Ok(ResultData::Kit(kit)) = result {
                self.workflows.setup = workflows::SetupState {
                    stage: workflows::SetupStage::RecoveryKit,
                    recovery_kit: kit,
                    ..Default::default()
                };
                cx.focus("setup-saved");
            } else if self.is_setup_active() {
                self.workflows.setup.error = Some(
                    match (self.workflows.setup.stage, result) {
                        (workflows::SetupStage::CreatePassword, Err(Failure::Denied)) => {
                            "Choose a stronger master password with more words."
                        }
                        (workflows::SetupStage::CreatePassword, _) => {
                            "Sesame could not create the vault. Check the profile folder."
                        }
                        (_, Err(Failure::Denied)) => "Check your recovery kit and try again.",
                        _ => "Sesame could not save recovery setup. Try again.",
                    }
                    .into(),
                );
            } else if self.store.requires_password {
                if self.workflows.unlock_method == UnlockMethod::Pin
                    && matches!(result, Err(Failure::Denied))
                {
                    self.workflows.security_prefs.pin_attempts =
                        self.workflows.security_prefs.pin_attempts.saturating_add(1);
                    if self.workflows.security_prefs.pin_attempts >= workflows::MAX_PIN_ATTEMPTS {
                        self.workflows.unlock_method = UnlockMethod::Password;
                        self.unlock.error =
                            Some("Too many PIN attempts. Enter your master password.".into());
                        cx.focus(PASSWORD_ID);
                        return;
                    }
                    self.unlock.error = Some("Incorrect PIN. Try again.".into());
                    cx.focus("unlock-pin");
                    return;
                }
                if self.workflows.unlock_method == UnlockMethod::Pin
                    && matches!(result, Err(Failure::Storage))
                {
                    self.workflows.security_prefs.password_first = true;
                    self.workflows.unlock_method = UnlockMethod::Password;
                    self.unlock.note = Some(PIN_FAILED.into());
                    cx.focus(PASSWORD_ID);
                    return;
                }
                if let Err(Failure::Said(reason)) = &result {
                    self.unlock.error = Some(reason.to_string().into());
                    cx.focus(self.unlock_target());
                    return;
                }
                let message = match result {
                    Err(Failure::Denied)
                        if self.workflows.unlock_method == UnlockMethod::RecoveryKit =>
                    {
                        "That recovery kit is invalid or obsolete."
                    }
                    Err(Failure::Denied)
                        if self.workflows.unlock_method == UnlockMethod::WindowsHello =>
                    {
                        "Windows Hello is unavailable. Use your master password."
                    }
                    Err(Failure::Denied) => "Check your master password and try again.",
                    Err(Failure::Busy) => "The vault is busy. Try again.",
                    _ => "Sesame couldn't open the vault. Try again.",
                };
                self.unlock.error = Some(message.into());
                cx.focus(self.unlock_target());
            } else {
                self.unlock.error = Some("The test vault couldn't reopen.".into());
            }
            return;
        }
        if let Some((pending, key, field, kind, had_proof)) = self.store.releasing
            && pending == ticket
        {
            if self.store.typing.take().is_some() {
                self.workflows.presence.clear();
            }
            self.store.releasing = None;
            let from_list = self.items.from_list.take() == Some(key);
            if self.page != Some(Page::Vault)
                || !from_list && (!self.list.detail || self.list.selected != Some(key))
            {
                return;
            }
            if from_list && matches!(result, Err(Failure::Denied)) {
                self.list.open(key);
                self.markers_dirty = true;
            }
            match result {
                Ok(ResultData::Released(reply))
                    if reply.key == key && reply.field == field && reply.kind == kind =>
                {
                    match kind {
                        ReleaseKind::Reveal => {
                            self.install_revealed(key, field, reply.secret, cx);
                        }
                        ReleaseKind::Copy => {
                            self.deliver_clipboard_release(key, field, reply.secret, cx);
                        }
                        ReleaseKind::AutoType => self.tell("Sesame typed the login"),
                    }
                }
                Err(Failure::Said(reason)) if had_proof => {
                    self.workflows.presence.key = key;
                    self.workflows.presence.field = Some(field);
                    self.workflows.presence.kind = Some(kind);
                    self.workflows.presence.proof.wipe();
                    self.workflows.presence.error = Some(reason.to_string().into());
                    cx.focus("presence-proof");
                }
                Err(Failure::Denied) => {
                    if field == SecretField::SecureNoteBody {
                        self.workflows.revealed.clear(Some(cx));
                    }
                    self.workflows.presence.key = key;
                    self.workflows.presence.field = Some(field);
                    self.workflows.presence.kind = Some(kind);
                    self.workflows.presence.proof.wipe();
                    self.workflows.presence.error = had_proof.then(|| {
                        "Verification failed. Check your master password and try again.".into()
                    });
                    cx.focus("presence-proof");
                }
                result => {
                    self.store.notice = Some(match (kind, result) {
                        (ReleaseKind::AutoType, Err(Failure::Unsupported)) => {
                            "Sesame did not type this login because it contains a hidden key press, such as Enter. Check its username and password."
                        }
                        (ReleaseKind::AutoType, _) => {
                            "Auto-type stopped. Check the target window before trying again."
                        }
                        _ => "Couldn't release secret. Try again.",
                    });
                }
            }
            return;
        }
        if let Some((pending, kind)) = self.store.mutating
            && pending == ticket
        {
            self.store.mutating = None;
            if matches!(kind, MutationKind::Bulk | MutationKind::Folder) {
                self.toasts
                    .resolve(matches!(result, Ok(ResultData::Refreshed(_))));
            }
            if let MutationKind::Service(serial, message) = kind {
                self.finish_service(serial, message, result, cx);
                return;
            }
            if kind == MutationKind::LoginCheck {
                self.login_check_started(result, cx);
                return;
            }
            if kind == MutationKind::Used {
                match result {
                    Ok(ResultData::Changed(Ok(rows), _)) => {
                        self.apply_use(Arc::unwrap_or_clone(rows), cx)
                    }
                    Ok(ResultData::Changed(Err(_), _)) => self.refresh_failed(cx),
                    _ => self.refresh_vault(cx),
                }
                self.submit_waiting_save(cx);
                return;
            }
            if let MutationKind::Item { done, failed } = kind {
                if let Ok(ResultData::Changed(rows, _)) = result {
                    match rows {
                        Ok(rows) => {
                            self.apply_snapshot(Arc::unwrap_or_clone(rows), cx);
                            self.tell(done);
                        }
                        Err(_) => self.refresh_failed(cx),
                    }
                } else {
                    self.refresh_vault(cx);
                    self.store.notice = Some(failed);
                }
                return;
            }
            if kind == MutationKind::Bulk {
                let done = matches!(result, Ok(ResultData::Refreshed(_)));
                self.items.trashed(done, cx);
            }
            if kind == MutationKind::Key {
                self.finish_key_change(result, cx);
                return;
            }
            if let MutationKind::NoteText(serial) = kind {
                match result {
                    Ok(ResultData::Refreshed(rows)) => {
                        self.workflows.revealed.dirty = false;
                        self.apply_snapshot(Arc::unwrap_or_clone(rows), cx)
                    }
                    Err(Failure::Denied) => {
                        let shown = &mut self.workflows.revealed;
                        if shown.serial == serial
                            && shown.field == Some(SecretField::SecureNoteBody)
                        {
                            shown.error = Some(
                                if shown.ask {
                                    "Check your master password and try again."
                                } else {
                                    "Enter your master password to save this note."
                                }
                                .into(),
                            );
                            shown.ask = true;
                            cx.focus("note-password");
                        }
                    }
                    Err(Failure::Said(reason)) => {
                        let shown = &mut self.workflows.revealed;
                        if shown.serial == serial {
                            shown.error = Some(reason.to_string().into());
                        }
                    }
                    _ => {
                        let shown = &mut self.workflows.revealed;
                        if shown.serial == serial {
                            shown.error = Some(
                                "Sesame couldn't confirm the change. Check the note, then save again."
                                    .into(),
                            );
                        }
                        self.refresh_vault(cx);
                    }
                }
                return;
            }
            if kind == MutationKind::SaveItem {
                match result {
                    Ok(ResultData::Changed(rows, _)) => {
                        let edited = self
                            .workflows
                            .typed_create
                            .take()
                            .and_then(|form| form.editing);
                        match rows {
                            Ok(rows) => {
                                self.apply_snapshot(Arc::unwrap_or_clone(rows), cx);
                                self.tell(if edited.is_some() {
                                    "Item saved"
                                } else {
                                    "Item added"
                                });
                                if edited.is_some()
                                    && self.list.detail
                                    && self.list.selected == edited
                                {
                                    cx.focus("edit-item");
                                } else {
                                    cx.focus(SEARCH_ID);
                                }
                            }
                            Err(_) => self.refresh_failed(cx),
                        }
                    }
                    Err(Failure::Denied) => {
                        if let Some(form) = self.workflows.typed_create.as_mut() {
                            form.error = Some(
                                if form.ask {
                                    "Check your master password and try again."
                                } else {
                                    "Enter your master password to save this."
                                }
                                .into(),
                            );
                            form.ask = true;
                            cx.focus("typed-proof");
                        }
                    }
                    Err(Failure::Said(reason)) => {
                        if let Some(form) = self.workflows.typed_create.as_mut() {
                            form.error = Some(reason.to_string().into());
                        }
                    }
                    _ => {
                        if let Some(form) = self.workflows.typed_create.as_mut() {
                            form.error = Some(
                                "Check the vault before trying again. Sesame couldn't confirm the save.".into());
                        }
                        self.refresh_vault(cx);
                    }
                }
                return;
            }
            if kind == MutationKind::RenameNote {
                if let Ok(ResultData::Refreshed(rows)) = result {
                    self.workflows.typed_create = None;
                    self.apply_snapshot(Arc::unwrap_or_clone(rows), cx);
                } else {
                    if let Some(form) = self.workflows.typed_create.as_mut() {
                        form.error = Some(
                            "Sesame couldn't confirm the change. Close this window and check the note title.".into());
                    }
                    self.refresh_vault(cx);
                }
                return;
            }
            if kind == MutationKind::Pin {
                self.finish_pin_change(result, cx);
                return;
            }
            match result {
                Ok(ResultData::Refreshed(rows)) => {
                    self.apply_snapshot(Arc::unwrap_or_clone(rows), cx);
                    if kind == MutationKind::Folder {
                        if std::mem::take(&mut self.workflows.folder_panel_open) {
                            cx.focus("filter");
                        }
                        self.move_into_new_folder(cx);
                    }
                }
                Ok(ResultData::VaultDeleted) => {
                    self.workflows.data.vault_deleted = true;
                    self.logins = Rc::new(Vec::new());
                    self.lock(cx);
                    if self.store.has_sign_in() {
                        self.workflows.setup = workflows::SetupState {
                            stage: workflows::SetupStage::CreatePassword,
                            ..Default::default()
                        };
                        cx.focus("setup-password");
                    }
                }
                Err(Failure::Unsupported) if kind == MutationKind::DeleteVault => {
                    self.workflows.data.delete_error = Some(
                        "Turn off Sync and unlink this device before deleting the local vault.",
                    );
                }
                Err(Failure::RefreshRequired) if kind == MutationKind::DeleteVault => {
                    self.lock(cx);
                    self.unlock.error = Some(
                        "Sesame couldn't finish local removal. Check the profile folder before starting again.".into());
                }
                Err(Failure::Denied) => match kind {
                    MutationKind::DeleteVault => {
                        self.workflows.data.delete_error =
                            Some("Verification failed. Check your master password.");
                    }
                    MutationKind::Service(..)
                    | MutationKind::Key
                    | MutationKind::Pin
                    | MutationKind::NoteText(_)
                    | MutationKind::RenameNote
                    | MutationKind::SaveItem
                    | MutationKind::Used
                    | MutationKind::LoginCheck
                    | MutationKind::Item { .. }
                    | MutationKind::Folder
                    | MutationKind::Favourite
                    | MutationKind::Bulk => {
                        self.store.notice = Some("That action requires verification.");
                    }
                },
                _ => {
                    if matches!(
                        kind,
                        MutationKind::Bulk | MutationKind::Folder | MutationKind::Favourite
                    ) {
                        self.retire_release(cx);
                        self.refresh_vault(cx);
                    }
                    self.store.notice = Some(
                        "Sesame couldn't confirm the change. Check the vault before trying again.",
                    );
                }
            }
            return;
        }
        if self.store.searching == Some(ticket) {
            self.store.searching = None;
            if std::mem::take(&mut self.store.search_again) {
                self.search_vault(cx);
                return;
            }
            let open_first = std::mem::take(&mut self.store.open_first);
            if let Ok(ResultData::Matches(keys)) = result {
                self.store.matches = Some(keys);
                self.refresh_shown();
                if open_first
                    && self.can_focus_search()
                    && let Some(first) = self.top_result()
                {
                    self.open_result(first, true, cx);
                    self.sync_totp_timer(cx);
                }
            } else {
                self.store.notice = Some("Search failed. Try again.");
            }
            return;
        }
        if self.store.refreshing == Some(ticket) {
            self.store.refreshing = None;
            if let Ok(ResultData::Refreshed(rows)) = result {
                self.apply_snapshot(Arc::unwrap_or_clone(rows), cx);
            } else {
                self.refresh_failed(cx);
            }
        } else {
            self.finish_save(ticket, result, cx);
        }
        if !self.saving() && self.store.take_queued_refresh() {
            self.refresh_vault(cx);
        }
    }
}

fn preview_website(site: &str) -> bool {
    if site.is_empty() {
        return true;
    }
    let host = site
        .strip_prefix("https://")
        .or_else(|| site.strip_prefix("http://"))
        .unwrap_or(site)
        .split('/')
        .next()
        .unwrap_or_default();
    !host.is_empty()
        && !host.ends_with(':')
        && !host.contains('@')
        && !site.chars().any(char::is_whitespace)
}

impl Desktop {
    pub(super) fn finish_countdown(&mut self, ticket: u64, cx: &mut Context<Msg>) {
        let Some((id, key, due, permit)) = self.store.typing.as_ref() else {
            return;
        };
        if *id != ticket || self.store.releasing.is_some() {
            return;
        }
        let (key, due, permit) = (*key, *due, Arc::downgrade(permit));
        let now = std::time::Instant::now();
        if !cfg!(windows)
            || self.store.mutation_blocked()
            || self.page != Some(Page::Vault)
            || self.list.selected != Some(key)
            || !self.list.detail
            || self.workflows.presence.kind != Some(ReleaseKind::AutoType)
            || self.workflows.presence.key != key
            || self.approval.visible()
            || self.editor.active()
            || self.quick.is_some()
        {
            self.retire_release(cx);
            return;
        }
        if now < due {
            if cx
                .after(
                    (due - now).min(Duration::from_secs(1)),
                    Msg::TypeAfter(ticket),
                )
                .is_err()
            {
                self.retire_release(cx);
            }
            return;
        }
        if self.approval.focused || now.duration_since(due) > Duration::from_millis(400) {
            self.retire_release(cx);
            self.store.notice =
                Some("Auto-type stopped. Switch to the target window and try again.");
            return;
        }
        let proof = std::mem::take(&mut self.workflows.presence.proof);
        let request = Request::TypeLogin(key, proof, permit, due + Duration::from_secs(3));
        if self
            .store
            .worker
            .as_mut()
            .is_some_and(|worker| worker.submit(ticket, request, cx.sender()).is_ok())
        {
            self.store.releasing = Some((
                ticket,
                key,
                SecretField::Password,
                ReleaseKind::AutoType,
                true,
            ));
        } else {
            self.retire_release(cx);
            self.store.notice = Some("The vault is busy. Try again.");
        }
    }
}

#[cfg(test)]
mod tests;
