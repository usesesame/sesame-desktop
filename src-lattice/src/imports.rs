use crate::{attachments::choose_file, host::HostCore, services::told};
use latticeui::secret::Secret;
use sesame_app::application::{
    file_choices::{FilePurpose, FileSelectionState},
    imports,
};
use sesame_core::{
    ImportAccounting, ImportItemOutcome, ImportItemReason, ImportPreview, ImportResult,
};
use sesame_native_ui::backend::{
    Failure, IMPORT_SOURCES, ImportGroup, ImportPlan, KEEPASS_DATABASE, Stamp,
};
use std::sync::{Arc, Weak};

pub(crate) struct Pending {
    id: String,
    stamp: Stamp,
    plan: Weak<ImportPlan>,
}

fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn reason_label(reason: ImportItemReason) -> &'static str {
    use ImportItemReason::*;
    match reason {
        CounterBasedCode => "Counter-based codes (HOTP)",
        SteamCode => "Steam Guard codes",
        UnsupportedCodeType => "Other code types",
        TransferLink => "Transfer links, which can hold several codes each",
        UnsupportedItemType => "Item types Sesame can't import yet",
        UnsupportedAlgorithm => "Codes with an unsupported hash algorithm",
        UnknownAlgorithm => "Codes with an unknown hash algorithm",
        UnusableCode => "Codes whose secret or settings don't work",
        MissingCredentials => "Rows with no name, username or password",
        UnreadableRow => "Rows Sesame couldn't read",
    }
}

fn groups(accounting: &ImportAccounting) -> Vec<ImportGroup> {
    let because = |outcome: ImportItemOutcome| {
        accounting
            .reasons
            .iter()
            .filter(|known| known.count > 0 && known.reason.outcome() == outcome)
            .map(|known| (reason_label(known.reason), known.count))
            .collect()
    };
    [
        ("Can be added", accounting.accepted, Vec::new()),
        (
            "Can be added, with extra fields kept",
            accounting.retained,
            Vec::new(),
        ),
        (
            "Not supported yet",
            accounting.unsupported,
            because(ImportItemOutcome::Unsupported),
        ),
        (
            "Couldn't be read",
            accounting.malformed,
            because(ImportItemOutcome::Malformed),
        ),
    ]
    .into_iter()
    .filter(|(_, count, _)| *count > 0)
    .map(|(label, count, reasons)| ImportGroup {
        label,
        count,
        reasons,
    })
    .collect()
}

fn notes(preview: &ImportPreview, format: &str, codes: bool) -> Vec<String> {
    let mut notes = Vec::new();
    let left_out = preview.accounting.omitted();
    if left_out > 0 {
        let (one, many, owner) = if codes {
            ("code", "codes", "authenticator")
        } else {
            ("item", "items", "password manager")
        };
        notes.push(format!(
            "Sesame will leave out {}. Keep your old {owner} until you have moved {}.",
            counted(left_out, one, many),
            if left_out == 1 { "it" } else { "them" },
        ));
    }
    let keepassxc = format == KEEPASS_DATABASE;
    if preview.passkeys_not_imported > 0 {
        let count = preview.passkeys_not_imported;
        notes.push(if keepassxc {
            format!(
                "Sesame can't use {} from this file. Keep KeePassXC until you have made {}.",
                counted(count, "passkey", "passkeys"),
                if count == 1 { "a new one" } else { "new ones" },
            )
        } else {
            format!(
                "{} in your old manager until Sesame can import passkeys.",
                counted(count, "passkey stays", "passkeys stay")
            )
        });
    }
    if preview.parts_not_imported > 0 {
        let count = preview.parts_not_imported;
        notes.push(format!(
            "Sesame will leave out {}. Save {} from KeePassXC separately.",
            counted(count, "attached file or field", "attached files or fields"),
            if count == 1 { "it" } else { "them" },
        ));
    }
    if preview.references_not_followed > 0 {
        let count = preview.references_not_followed;
        notes.push(format!(
            "Sesame can't follow {} to another login. Copy {} from KeePassXC.",
            counted(count, "field that points", "fields that point"),
            if count == 1 {
                "its value"
            } else {
                "their values"
            },
        ));
    }
    if keepassxc {
        notes.push("Older versions of your logins stay in KeePassXC.".into());
    } else if format == "keepass-csv" {
        notes.push(
            "A KeePass CSV leaves out attachments, passkeys, tags and fields you added. Choose KeePassXC instead to bring them."
                .into(),
        );
        notes.push("Either way, older versions of your logins stay behind.".into());
    } else if !codes {
        notes.push(
            "Exports leave out file attachments. Save them from your old manager separately."
                .into(),
        );
    }
    if preview.codes_kept_hidden > 0 {
        let count = preview.codes_kept_hidden;
        notes.push(if count == 1 {
            "Sesame can't use the 2FA secret of 1 login and keeps it as a hidden field.".into()
        } else {
            format!("Sesame can't use the 2FA secrets of {count} logins and keeps them as hidden fields.")
        });
    }
    if preview.invalid_urls > 0 && (keepassxc || format == "keepass-csv") {
        notes.push("Sesame skips web addresses it can't use.".into());
    } else if preview.invalid_totp > 0 || preview.invalid_urls > 0 {
        notes.push("Sesame skips 2FA secrets and web addresses it can't use.".into());
    }
    notes
}

fn outcome(result: &ImportResult) -> String {
    let added: Vec<_> = [
        (result.imported_entries, "login", "logins"),
        (result.imported_secure_notes, "secure note", "secure notes"),
        (result.imported_cards, "card", "cards"),
        (result.imported_identities, "identity", "identities"),
        (result.imported_ssh_keys, "SSH key", "SSH keys"),
        (result.imported_documents, "document", "documents"),
    ]
    .into_iter()
    .filter(|(n, ..)| *n > 0)
    .map(|(n, one, many)| counted(n, one, many))
    .collect();
    let added = match added.as_slice() {
        [] => "nothing new".into(),
        [one] => one.clone(),
        [others @ .., last] => format!("{} and {last}", others.join(", ")),
    };
    let skipped = match result.skipped_exact_duplicates {
        0 => String::new(),
        n => format!(
            " It skipped {}.",
            counted(n, "exact match", "exact matches")
        ),
    };
    let undo = result
        .revision_backup_name
        .as_ref()
        .map(|name| format!(" To undo this, restore {name} in Backups."))
        .unwrap_or_default();
    format!("Sesame imported {added}.{skipped}{undo}")
}

pub(crate) fn choose(
    core: &Arc<HostCore>,
    stamp: Stamp,
    source: usize,
    password: &Secret,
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
    let file = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let codes = matches!(format, "otpauth-txt" | "aegis-json" | "2fas-json");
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
        let result = if format == KEEPASS_DATABASE {
            imports::preview_keepass_import_in_state(
                &host.state,
                &choices,
                &token,
                password.expose(),
            )
        } else {
            imports::preview_import_in_state(&host.state, &choices, Some(&token), None, format)
        }
        .map_err(told)?;
        let p = result.preview;
        let owner = Arc::downgrade(core);
        let id = result.import_id.clone();
        let plan = Arc::new(ImportPlan {
            source: label,
            file,
            codes,
            encrypted: format == KEEPASS_DATABASE,
            from_keepass: format == KEEPASS_DATABASE || format == "keepass-csv",
            supplied: p.accounting.supplied,
            left_out: p.accounting.omitted(),
            groups: groups(&p.accounting),
            notes: notes(&p, format, codes),
            total: p.total_entries
                + p.secure_notes
                + p.cards
                + p.identities
                + p.ssh_keys
                + p.documents,
            already_saved: p.already_saved,
            documents_already_saved: p.documents_already_saved,
            counts: vec![
                ("Logins", p.total_entries),
                ("Secure notes", p.secure_notes),
                ("Cards", p.cards),
                ("Identities", p.identities),
                ("SSH keys", p.ssh_keys),
                ("Documents with attached files", p.documents),
                ("Accounts already saved", p.already_saved),
                ("Repeated logins in file", p.duplicate_entries),
                ("Missing websites", p.missing_urls),
                ("Invalid websites", p.invalid_urls),
                ("No 2FA secret", p.no_totp),
                ("Invalid 2FA secrets", p.invalid_totp),
                ("Extra fields kept", p.preserved_legacy_fields),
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
        let result = imports::commit_import_in_state(
            &core.state,
            &core.presence,
            &self.id,
            !include_duplicates,
        )
        .map_err(told)?;
        core.say(outcome(&result));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keepass_import_tells_skipped_addresses_from_codes_it_keeps() {
        let noted = |invalid_urls, codes_kept_hidden, format| {
            let preview = ImportPreview {
                invalid_urls,
                codes_kept_hidden,
                ..ImportPreview::default()
            };
            notes(&preview, format, false).split_off(if format == "keepass-csv" { 2 } else { 1 })
        };
        let skipped = "Sesame skips web addresses it can't use.";
        let kept = "Sesame can't use the 2FA secret of 1 login and keeps it as a hidden field.";
        for format in [KEEPASS_DATABASE, "keepass-csv"] {
            assert_eq!(noted(1, 0, format), [skipped]);
            assert_eq!(noted(0, 1, format), [kept]);
            assert_eq!(noted(1, 1, format), [kept, skipped]);
        }
        assert_eq!(
            noted(0, 2, "keepass-csv"),
            ["Sesame can't use the 2FA secrets of 2 logins and keeps them as hidden fields."]
        );
        assert_eq!(
            noted(1, 0, "bitwarden-json"),
            ["Sesame skips 2FA secrets and web addresses it can't use."]
        );
    }

    #[test]
    fn a_pointer_that_leads_nowhere_is_named_before_importing() {
        let preview = ImportPreview {
            references_not_followed: 2,
            ..ImportPreview::default()
        };
        assert_eq!(
            notes(&preview, KEEPASS_DATABASE, false),
            [
                "Sesame can't follow 2 fields that point to another login. Copy their values from KeePassXC.",
                "Older versions of your logins stay in KeePassXC.",
            ]
        );
    }
}
