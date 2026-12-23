use crate::{attachments::choose_file, host::HostCore};
use sesame_app::application::{
    file_choices::{FilePurpose, FileSelectionState},
    imports,
};
use sesame_native_ui::backend::{Failure, IMPORT_SOURCES, ImportPlan, Stamp};
use std::sync::{Arc, Weak};

pub(crate) struct Pending {
    id: String,
    stamp: Stamp,
    plan: Weak<ImportPlan>,
}

pub(crate) fn choose(
    core: &Arc<HostCore>,
    stamp: Stamp,
    source: usize,
    live: &dyn Fn() -> bool,
) -> Result<(Pending, Arc<ImportPlan>), Failure> {
    let &(format, label) = IMPORT_SOURCES.get(source).ok_or(Failure::Unsupported)?;
    if !live() || core.current()?.0 != stamp {
        return Err(Failure::Conflict);
    }
    let path = choose_file("Choose an export to import", None, live)?;
    if !path.is_absolute() || !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(Failure::InvalidFile);
    }
    let path = path.canonicalize().map_err(|_| Failure::InvalidFile)?;
    if path.starts_with(
        core.paths()
            .data_dir()
            .canonicalize()
            .map_err(|_| Failure::Storage)?,
    ) {
        return Err(Failure::InvalidFile);
    }
    let choices = FileSelectionState::default();
    let token = choices
        .issue(FilePurpose::ImportSource, path)
        .map_err(|_| Failure::InvalidFile)?;
    core.write_session(live, |host| {
        if host.current()?.0 != stamp {
            return Err(Failure::Conflict);
        }
        let result =
            imports::preview_import_in_state(&host.state, &choices, Some(&token), None, format)
                .map_err(|_| Failure::InvalidFile)?;
        let p = result.preview;
        let owner = Arc::downgrade(core);
        let id = result.import_id.clone();
        let plan = Arc::new(ImportPlan {
            source: label,
            total: p.total_entries + p.secure_notes + p.cards + p.identities + p.ssh_keys,
            duplicates: p.exact_duplicates,
            counts: vec![
                ("Logins", p.total_entries),
                ("Secure notes", p.secure_notes),
                ("Cards", p.cards),
                ("Identities", p.identities),
                ("SSH keys", p.ssh_keys),
                ("Exact matches in your vault", p.exact_duplicates),
                ("Account conflicts", p.account_conflicts),
                ("Repeated logins in file", p.duplicate_entries),
                ("Missing websites", p.missing_urls),
                ("Invalid websites", p.invalid_urls),
                ("Invalid 2FA secrets", p.invalid_totp),
                ("Passkeys skipped", p.passkeys_not_imported),
                ("Other items skipped", p.intentionally_omitted_items),
            ],
            cancel: Box::new(move || {
                if let Some(host) = owner.upgrade()
                    && let Ok(mut slot) = host.state.pending_import.lock()
                    && slot.as_ref().is_some_and(|p| p.id == id)
                {
                    *slot = None;
                }
            }),
        });
        if !live() || host.current()?.0 != stamp {
            return Err(Failure::Conflict);
        }
        Ok((
            Pending {
                id: result.import_id,
                stamp,
                plan: Arc::downgrade(&plan),
            },
            plan,
        ))
    })
}

impl Pending {
    pub(crate) fn commit(
        self,
        core: &HostCore,
        stamp: Stamp,
        plan: &Arc<ImportPlan>,
        include_duplicates: bool,
    ) -> Result<(), Failure> {
        if self.stamp != stamp || !self.plan.ptr_eq(&Arc::downgrade(plan)) {
            return Err(Failure::Conflict);
        }
        imports::commit_import_in_state(&core.state, &core.presence, &self.id, !include_duplicates)
            .map(|_| ())
            .map_err(|_| Failure::Conflict)
    }
}
