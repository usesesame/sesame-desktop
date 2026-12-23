use crate::{host::HostCore, services::when};
use sesame_app::application::release_record::{ReleaseRecordQuery, release_record_page_in_state};
use sesame_core::release_record::{EntryKind, Outcome};
use sesame_native_ui::backend::{ActivityPage, ActivityRow, Failure, Stamp};

fn action(kind: EntryKind) -> &'static str {
    use EntryKind::*;
    match kind {
        BrowserFill => "Browser fill",
        BrowserSave => "Browser save",
        BrowserTotp => "Browser code",
        BrowserCard => "Card fill",
        BrowserIdentity => "Identity fill",
        BrowserChange => "Password change",
        BrowserCreate => "New login",
        Reveal => "Reveal",
        Copy => "Copy",
        AutoType => "Auto-type",
        QuickAccess => "Quick access",
        CsvExport => "CSV export",
        JsonExport => "JSON export",
        BackupExport => "Backup export",
        BackupCreated => "Backup",
        WebsiteOpened => "Open website",
        RecoveryKitSaved => "Save recovery kit",
        AttachmentSaved => "Save attachment",
        DevicePaired => "Pair device",
        EmailAlias => "Email alias",
        TerminalRead => "Terminal read",
        TerminalCopy => "Terminal copy",
        TerminalList => "Terminal list",
        TerminalCode => "Terminal code",
        Cleared => "Activity cleared",
        RetentionShortened => "Retention shortened",
        Unreadable => "Unreadable record",
        Interrupted => "Activity interrupted",
        FileChanged => "Activity file changed",
        LockedOverflow => "Some activity was lost while locked",
        RefusalLimit => "Repeated refusals",
        WritesLost => "Some activity could not be saved",
        Newer => "Activity from a newer version",
    }
}

fn outcome(result: Outcome) -> &'static str {
    use Outcome::*;
    match result {
        Released => "Released",
        Saved => "Saved",
        Updated => "Updated",
        Denied => "Denied",
        TimedOut => "Timed out",
        ConnectionClosed => "Connection closed",
        VaultChanged => "Vault changed",
        Withdrawn => "Withdrawn",
        Lookalike => "Similar website",
        NoMatch => "No match",
        Locked => "Locked",
        Busy => "Busy",
        Mismatch => "Mismatch",
        Replayed => "Repeated request",
        NeverSave => "Saving disabled",
        Noted => "Recorded",
    }
}

impl HostCore {
    pub(crate) fn activity_page(
        &self,
        stamp: Stamp,
        offset: u32,
        refused: bool,
    ) -> Result<ActivityPage, Failure> {
        let (now, snapshot) = self.current()?;
        if stamp != now {
            return Err(Failure::Conflict);
        }
        let page = release_record_page_in_state(
            &self.state,
            ReleaseRecordQuery {
                offset: Some(offset),
                limit: Some(50),
                refused_only: refused,
                item_id: None,
            },
        )
        .map_err(|_| Failure::Storage)?;
        if !page.status.available {
            return Err(Failure::Storage);
        }
        let titles: std::collections::HashMap<_, _> = snapshot
            .entries
            .iter()
            .map(|r| (&r.id, &r.title))
            .chain(snapshot.items.iter().map(|r| (&r.id, &r.title)))
            .collect();
        let rows = page
            .entries
            .into_iter()
            .map(|entry| {
                let title = entry
                    .item_id
                    .as_ref()
                    .and_then(|id| titles.get(id))
                    .map(|name| name.to_string());
                ActivityRow {
                    seq: entry.seq,
                    when: when(entry.at),
                    action: action(entry.kind),
                    target: title.or(entry.host).unwrap_or_default(),
                    outcome: outcome(entry.outcome),
                }
            })
            .collect();
        if self.state.session_epoch() != stamp.epoch {
            return Err(Failure::Conflict);
        }
        Ok(ActivityPage {
            offset,
            refused,
            total: page.total,
            rows,
            incomplete: page.status.notice.is_some() || page.status.unwritten > 0,
            retention_days: page.status.retention_days,
        })
    }
}

use sesame_app::application::release_record::{
    RETENTION_CHOICES, set_release_record_retention_in_state,
};
use std::path::Path;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActivitySettings {
    retention_days: u32,
}

pub(crate) fn load_retention(state: &sesame_app::vault::VaultState, dir: &Path) {
    if let Ok(bytes) = sesame_core::read_file_with_limit(&dir.join("activity-settings.json"), 4096)
        && let Ok(settings) = serde_json::from_slice::<ActivitySettings>(&bytes)
        && RETENTION_CHOICES.contains(&settings.retention_days)
    {
        state
            .release_record
            .set_retention_days(settings.retention_days);
    }
}

impl HostCore {
    pub(crate) fn set_retention(
        &self,
        stamp: Stamp,
        days: u32,
        proof: latticeui::secret::Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        let prior = self.state.release_record.retention_days();
        if !RETENTION_CHOICES.contains(&days) || days == prior {
            return Err(Failure::Conflict);
        }
        let apply = || {
            let path = self.paths().data_dir().join("activity-settings.json");
            if path.is_symlink() {
                return Err(Failure::Storage);
            }
            let save = |retention_days| {
                let bytes = serde_json::to_vec(&ActivitySettings { retention_days })
                    .map_err(|_| Failure::Storage)?;
                sesame_core::storage::atomic_replace(&path, &bytes).map_err(|_| Failure::Storage)
            };
            save(days)?;
            if !live()
                || set_release_record_retention_in_state(&self.state, &self.presence, days).is_err()
            {
                save(prior)?;
                return Err(Failure::Storage);
            }
            Ok(())
        };
        if days < prior {
            self.confirm_change(stamp, proof, live, apply)
        } else {
            apply()
        }
    }
}
