use super::{Msg, Secret, backend::*};
use latticeui::platform::session::Gate;
use latticeui::ui::{ScheduleError, Sender};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, SyncSender},
};
use std::thread;
use std::time::Duration;

pub(super) enum Request {
    Codes(Stamp, std::sync::Weak<()>),
    Alias(Stamp, Option<String>),
    Activity(Stamp, ActivityQuery, std::sync::Weak<()>),
    ItemActivity(Stamp, String),
    Compare(Stamp, Vec<String>, std::sync::Weak<()>),
    CheckServer(String, std::sync::Weak<()>),
    PrepareReport(Stamp, std::sync::Weak<()>),
    SaveReport(Stamp, String),
    SendReport(Stamp, String),
    ImportFile(Stamp, usize, Secret, std::sync::Weak<()>),
    Preview(Stamp, Version, std::sync::Weak<()>),
    Change(Stamp, Change),
    Save(Box<Draft<usize, Destination>>, Option<Secret>),
    Unlock(Secret),
    Setup(SetupRequest),
    Pin(PinChange),
    UnlockPin(Secret),
    UnlockRecovery(Secret),
    UnlockWindowsHello,
    Reopen,
    Refresh,
    Search(String),
    ReplaceNote(usize, u64, Secret, Secret),
    RenameNote(usize, u64, crate::backend::NoteDetails),
    ManageFolder(FolderOp),
    SetFavourite(usize, bool),
    BulkMutate(BulkRequest),
    TypeLogin(usize, Secret, std::sync::Weak<()>, std::time::Instant),
    ReleaseSecret(usize, SecretField, ReleaseKind, Option<Secret>),
    DeleteLocalVault(Secret),
}

#[derive(Clone)]
pub(super) enum ResultData {
    Codes(Vec<CurrentCode>),
    Alias(String),
    Activity(Arc<ActivityPage>),
    Comparison(Arc<sesame_core::MergeComparison>),
    Server(ServerCheck),
    Report(Arc<Report>),
    ReportSaved(String),
    ReportSent(ReportReceipt),
    Started,
    ImportPlan(Arc<ImportPlan>),
    Preview(Preview),
    Changed(Result<Arc<Loaded>, Failure>, Option<String>),
    Memory,
    Saved(Row<Destination>, Option<Result<Arc<Loaded>, Failure>>),
    Opened(Arc<Loaded>, Option<bool>),
    Pending,
    Kit(Secret),
    Pin(PinOutcome, Result<Arc<Loaded>, Failure>),
    Refreshed(Arc<Loaded>),
    Matches(Vec<usize>),
    Released(ReleaseReply),
    VaultDeleted,
    KitSaved,
    BackupRestored { said: Option<String>, pin: bool },
}

pub(super) type Outcome = Result<ResultData, Failure>;

#[derive(Clone)]
pub struct ReplyMessage(pub(super) u64, pub(super) Outcome);

impl std::fmt::Debug for ReplyMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Editor reply")
    }
}

struct Job {
    permit: Option<(Gate, u64)>,
    epoch: u64,
    ticket: u64,
    sender: Sender<Msg>,
    request: Request,
}

pub(super) struct Worker {
    pub(super) capabilities: VaultCapabilities,
    pub(super) gate: Option<Gate>,
    pub(super) sign_in: bool,
    tx: Option<SyncSender<Option<Job>>>,
    epoch: Arc<AtomicU64>,
    revoke: Option<Box<dyn Fn() + Send>>,
    handle: Option<thread::JoinHandle<()>>,
}

fn deliver(sender: &Sender<Msg>, message: Msg, live: impl Fn() -> bool) -> bool {
    while live() {
        match sender.send(message.clone()) {
            Ok(()) => return true,
            Err(ScheduleError::Full) => thread::sleep(Duration::from_millis(2)),
            Err(_) => break,
        }
    }
    false
}

fn open_after_check(vault: &mut impl Source) -> Outcome {
    vault
        .refresh()
        .map(|rows| ResultData::Opened(Arc::new(rows), None))
        .inspect_err(|_| vault.lock())
}

impl Worker {
    pub(super) fn start(vault: impl Source) -> Self {
        Self::with_sign_in(vault, None)
    }

    pub(super) fn with_sign_in(
        mut vault: impl Source,
        mut access: Option<Box<dyn SignIn>>,
    ) -> Self {
        let sign_in = access.is_some();
        let capabilities = vault.capabilities();
        let revoke = vault.session_revoker();
        let (tx, rx) = mpsc::sync_channel::<Option<Job>>(16);
        let epoch = Arc::new(AtomicU64::new(0));
        let generation = epoch.clone();
        let handle = thread::spawn(move || {
            let mut active = 0;
            while let Ok(job) = rx.recv() {
                let now = generation.load(Ordering::SeqCst);
                if active != now {
                    vault.lock();
                    active = now;
                }
                let Some(job) = job else { continue };
                let live = || {
                    if job
                        .permit
                        .as_ref()
                        .is_some_and(|(gate, id)| gate.generation() != Some(*id))
                    {
                        return false;
                    }
                    generation.load(Ordering::SeqCst) == job.epoch
                };
                if !live() {
                    continue;
                }
                let mut result = match job.request {
                    Request::Setup(request) => match access.as_mut() {
                        None => Err(Failure::Unsupported),
                        Some(host) => match request {
                            SetupRequest::SaveKit(kit, proof) => host
                                .save_kit(kit, proof, &live)
                                .map(|_| ResultData::KitSaved),
                            SetupRequest::RestoreNew(secret) => host
                                .restore_new(secret, &live)
                                .map(|_| ResultData::BackupRestored {
                                    said: None,
                                    pin: host.pin_ready(),
                                }),
                            SetupRequest::Create(password) => {
                                host.create(password, &live).map(ResultData::Kit)
                            }
                            SetupRequest::ReplaceKit => {
                                host.replace_pending_kit(&live).map(ResultData::Kit)
                            }
                            SetupRequest::Confirm(kit) => host
                                .confirm(kit, &live)
                                .and_then(|_| open_after_check(&mut vault)),
                        },
                    },
                    Request::Pin(change) => access
                        .as_mut()
                        .ok_or(Failure::Unsupported)
                        .and_then(|host| host.change_pin(change, &live))
                        .and_then(|outcome| {
                            if !live() {
                                return Err(Failure::Conflict);
                            }
                            Ok(ResultData::Pin(outcome, vault.refresh().map(Arc::new)))
                        }),
                    Request::Unlock(password) if let Some(host) = access.as_mut() => host
                        .open(password, &live)
                        .and_then(|admission| match admission {
                            Admission::NeedsKit => Ok(ResultData::Pending),
                            Admission::Complete => open_after_check(&mut vault),
                        }),
                    Request::Save(draft, proof) => vault.save(*draft, proof, &live).map(|row| {
                        let refresh = (live() && vault.refresh_after_save())
                            .then(|| vault.refresh().map(Arc::new));
                        ResultData::Saved(row, refresh)
                    }),
                    Request::Codes(_, ref page) | Request::Preview(_, _, ref page)
                        if page.strong_count() == 0 =>
                    {
                        Err(Failure::Conflict)
                    }
                    Request::Codes(stamp, _) => vault.codes(stamp, &live).map(ResultData::Codes),
                    Request::Alias(stamp, site) => vault
                        .create_alias(stamp, site, &live)
                        .map(ResultData::Alias),
                    Request::Activity(stamp, query, page) => vault
                        .activity(stamp, query, &|| live() && page.strong_count() > 0)
                        .map(|p| ResultData::Activity(Arc::new(p))),
                    Request::ItemActivity(stamp, id) => vault
                        .activity(
                            stamp,
                            ActivityQuery {
                                limit: 5,
                                item: Some(id),
                                ..Default::default()
                            },
                            &live,
                        )
                        .map(|p| ResultData::Activity(Arc::new(p))),
                    Request::Compare(stamp, ids, page) => vault
                        .compare(stamp, ids, &|| live() && page.strong_count() > 0)
                        .map(|found| ResultData::Comparison(Arc::new(found))),
                    Request::CheckServer(input, page) => vault
                        .inspect_server(input, &|| live() && page.strong_count() > 0)
                        .map(ResultData::Server),
                    Request::PrepareReport(stamp, page) => vault
                        .prepare_report(stamp, &|| live() && page.strong_count() > 0)
                        .map(|report| ResultData::Report(Arc::new(report))),
                    Request::SaveReport(stamp, id) => vault
                        .save_report(stamp, id, &live)
                        .map(ResultData::ReportSaved),
                    Request::SendReport(stamp, id) => vault
                        .send_report(stamp, id, &live)
                        .map(ResultData::ReportSent),
                    Request::ImportFile(stamp, source, password, page) => vault
                        .import_file(stamp, source, password, &|| {
                            live() && page.strong_count() > 0
                        })
                        .map(ResultData::ImportPlan),
                    Request::Preview(stamp, version, _) => vault
                        .preview(stamp, version, &live)
                        .map(ResultData::Preview),
                    Request::Change(stamp, change @ Change::DeleteLocalVault(_)) => vault
                        .change(stamp, change, &live)
                        .map(|()| ResultData::VaultDeleted),
                    Request::Change(
                        stamp,
                        change @ (Change::CheckLogin(..) | Change::CheckAccount),
                    ) => vault
                        .change(stamp, change, &live)
                        .map(|()| ResultData::Started),
                    Request::Change(stamp, change @ Change::RestoreBackup { .. }) => vault
                        .change(stamp, change, &live)
                        .map(|()| ResultData::BackupRestored {
                            said: vault.report(),
                            pin: access.as_ref().is_some_and(|host| host.pin_ready()),
                        }),
                    Request::Change(stamp, change) => {
                        vault.change(stamp, change, &live).map(|()| {
                            ResultData::Changed(vault.refresh().map(Arc::new), vault.report())
                        })
                    }
                    Request::Refresh => vault.refresh().map(Arc::new).map(ResultData::Refreshed),
                    Request::Unlock(password) => vault
                        .unlock(password, &live)
                        .map(Arc::new)
                        .map(|rows| ResultData::Opened(rows, None)),
                    Request::UnlockPin(pin) => vault
                        .unlock_pin(pin, &live)
                        .map(Arc::new)
                        .map(|rows| ResultData::Opened(rows, None)),
                    Request::UnlockRecovery(kit) => vault
                        .unlock_recovery(kit, &live)
                        .map(Arc::new)
                        .map(|rows| ResultData::Opened(rows, None)),
                    Request::UnlockWindowsHello => vault
                        .unlock_windows_hello(&live)
                        .map(Arc::new)
                        .map(|rows| ResultData::Opened(rows, None)),
                    Request::Reopen => vault
                        .reopen()
                        .map(Arc::new)
                        .map(|rows| ResultData::Opened(rows, None)),
                    Request::Search(query) => vault.search(&query).map(ResultData::Matches),
                    Request::ReplaceNote(key, revision, body, proof) => vault
                        .replace_note(key, revision, body, proof, &live)
                        .map(Arc::new)
                        .map(ResultData::Refreshed),
                    Request::RenameNote(key, revision, details) => vault
                        .rename_note(key, revision, details, &live)
                        .map(Arc::new)
                        .map(ResultData::Refreshed),
                    Request::ManageFolder(op) => vault
                        .manage_folder(op, &live)
                        .map(Arc::new)
                        .map(ResultData::Refreshed),
                    Request::SetFavourite(key, favourite) => vault
                        .set_favourite(key, favourite, &live)
                        .map(Arc::new)
                        .map(ResultData::Refreshed),
                    Request::BulkMutate(op) => vault
                        .bulk_mutate(op, &live)
                        .map(Arc::new)
                        .map(ResultData::Refreshed),
                    Request::TypeLogin(key, proof, permit, deadline) => {
                        let current = || {
                            live()
                                && permit.strong_count() > 0
                                && std::time::Instant::now() < deadline
                        };
                        if !current()
                            || deadline.saturating_duration_since(std::time::Instant::now())
                                < Duration::from_millis(2500)
                        {
                            Err(Failure::Conflict)
                        } else {
                            let field = SecretField::Password;
                            let kind = ReleaseKind::AutoType;
                            vault
                                .release_secret(key, field, kind, Some(proof), &current)
                                .map(|secret| {
                                    ResultData::Released(ReleaseReply {
                                        key,
                                        field,
                                        kind,
                                        secret,
                                    })
                                })
                        }
                    }
                    Request::ReleaseSecret(_, _, ReleaseKind::AutoType, _) => Err(Failure::Denied),
                    Request::ReleaseSecret(key, field, kind, proof) => vault
                        .release_secret(key, field, kind, proof, &live)
                        .map(|secret| {
                            ResultData::Released(ReleaseReply {
                                key,
                                field,
                                kind,
                                secret,
                            })
                        }),
                    Request::DeleteLocalVault(proof) => vault
                        .delete_local_vault(proof, &live)
                        .map(|()| ResultData::VaultDeleted),
                };
                if let Ok(ResultData::Opened(_, pin)) = &mut result
                    && let Some(host) = &access
                {
                    match host.pin_enabled() {
                        Ok(enabled) => *pin = Some(enabled),
                        Err(err) => {
                            vault.lock();
                            result = Err(err);
                        }
                    }
                }
                let opened = matches!(
                    result,
                    Ok(ResultData::Opened(..) | ResultData::Kit(_) | ResultData::Pending)
                );
                let msg = Msg::Finished(ReplyMessage(job.ticket, result));
                if !deliver(&job.sender, msg, live) && opened {
                    vault.lock();
                }
            }
            vault.lock();
        });
        Self {
            capabilities,
            sign_in,
            epoch,
            gate: None,
            revoke,
            tx: Some(tx),
            handle: Some(handle),
        }
    }

    pub(super) fn submit(
        &mut self,
        ticket: u64,
        request: Request,
        sender: Sender<Msg>,
    ) -> Result<(), Failure> {
        let epoch = self.epoch.load(Ordering::SeqCst);
        let needs_gate = matches!(
            request,
            Request::Setup(_)
                | Request::Pin(_)
                | Request::Unlock(_)
                | Request::UnlockPin(_)
                | Request::UnlockRecovery(_)
                | Request::TypeLogin(..)
                | Request::UnlockWindowsHello
        );
        let permit = match &self.gate {
            Some(gate) => Some((gate.clone(), gate.generation().ok_or(Failure::Conflict)?)),
            None if needs_gate => return Err(Failure::Denied),
            None => None,
        };
        self.tx
            .as_ref()
            .unwrap()
            .try_send(Some(Job {
                permit,
                ticket,
                request,
                sender,
                epoch,
            }))
            .map_err(|_| Failure::Busy)
    }
    pub(super) fn same_session(&self) -> impl Fn() -> bool + Send + use<> {
        let permit = self.gate.clone().map(|gate| (gate.generation(), gate));
        let current = self.epoch.clone();
        let epoch = current.load(Ordering::SeqCst);
        move || {
            permit
                .as_ref()
                .is_none_or(|(id, gate)| id.is_some() && gate.generation() == *id)
                && current.load(Ordering::SeqCst) == epoch
        }
    }
    pub(super) fn lock(&mut self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        if let Some(revoke) = &self.revoke {
            revoke();
        }
        let _ = self.tx.as_ref().unwrap().try_send(None);
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.lock();
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Application, Desktop, stylist};
    use latticeui::{css::sheet::Stylesheet, layout::FixedAdvance};

    struct PausedVault {
        events: mpsc::Sender<&'static str>,
        resume: mpsc::Receiver<()>,
    }

    impl Vault for PausedVault {
        fn save(
            &mut self,
            _: Draft,
            _: Option<Secret>,
            live: &dyn Fn() -> bool,
        ) -> Result<Row, Failure> {
            assert!(live());
            self.events.send("started").unwrap();
            self.resume.recv_timeout(Duration::from_secs(5)).unwrap();
            self.events
                .send(if live() { "admitted" } else { "cancelled" })
                .unwrap();
            Err(Failure::Conflict)
        }
        fn reopen(&mut self) -> Result<Vec<Row>, Failure> {
            self.events.send("reopened").unwrap();
            Ok(Vec::new())
        }
        fn search(&mut self, _: &str) -> Result<Vec<usize>, Failure> {
            self.events.send("searched").unwrap();
            Ok(Vec::new())
        }
        fn lock(&mut self) {
            self.events.send("locked").unwrap();
        }
    }

    #[test]
    fn lock_revokes_a_paused_save_and_drops_a_full_queue_before_reopen() {
        let (events, rx) = mpsc::channel();
        let (tx, resume) = mpsc::channel();
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut worker = Worker::start(PausedVault { events, resume });
        let rt = Application::new(Desktop::new(false)).into_runtime(
            stylist(Stylesheet::parse(""), 1100., 800., false),
            FixedAdvance,
        );
        let draft = Draft {
            changes: Default::default(),
            target: None,
            fields: Fields::default(),
            password: Password::Create(Secret::new()),
        };
        worker
            .submit(1, Request::Save(Box::new(draft), None), rt.sender())
            .unwrap();
        assert_eq!(next(), "started");
        for ticket in 2..18 {
            worker
                .submit(ticket, Request::Search(String::new()), rt.sender())
                .unwrap();
        }
        assert_eq!(
            worker.submit(18, Request::Reopen, rt.sender()),
            Err(Failure::Busy)
        );
        let (revoke, revoked) = mpsc::channel();
        worker.revoke = Some(Box::new(move || {
            let _ = revoke.send(());
        }));
        worker.lock();
        revoked.try_recv().unwrap();
        tx.send(()).unwrap();
        assert_eq!(next(), "cancelled");
        assert_eq!(next(), "locked");
        worker.submit(19, Request::Reopen, rt.sender()).unwrap();
        assert_eq!(next(), "reopened");
        drop(worker);
        assert_eq!(next(), "locked");
    }

    #[test]
    fn host_revokes_a_paused_save_before_the_window_can_process_a_reset() {
        use latticeui::platform::session::{HostState, Monitor};
        use latticeui::view::Action;
        let (monitor, mut host) = Monitor::from_host(HostState::Active);
        let gate = monitor.gate();
        let (events, rx) = mpsc::channel();
        let (tx, resume) = mpsc::channel();
        let next = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let model = Desktop::with_vault(
            false,
            vec![Row {
                has_password: false,
                favourite: false,
                revision: 1,
                fields: Fields {
                    name: "Harbor".to_owned(),
                    ..Default::default()
                },
            }],
            PausedVault { events, resume },
        );
        let mut rt = Application::new(model).watch_session(monitor).into_runtime(
            stylist(Stylesheet::parse(""), 1100., 800., false),
            FixedAdvance,
        );
        let prior = rt.sender();
        for id in ["account-0", "edit-login", "save-login"] {
            rt.view_mut().update().unwrap();
            let button = crate::input::node(&rt, id).unwrap();
            rt.apply(vec![Action::Click(button)]);
        }
        assert_eq!(next(), "started");
        host.notify(HostState::Blocked);
        host.notify(HostState::Active);
        assert!(gate.generation().is_none());
        tx.send(()).unwrap();
        assert_eq!(next(), "cancelled");
        assert!(rt.program.saving());
        assert!(rt.advance(Duration::ZERO).session_reset);
        assert!(gate.generation().is_some());
        assert_eq!(next(), "locked");
        assert_eq!(rt.program.entry_count(), 0);
        assert!(rt.program.page.is_none() && !rt.program.editing());
        assert!(prior.send(Msg::Refresh).is_err());
    }
}
