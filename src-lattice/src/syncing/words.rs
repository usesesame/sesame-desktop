use sesame_app::application::sync::SyncCoordinatorView;
use sesame_app::sync::failure::{BUSY_PREFIX, FORK_PREFIX, NO_ANSWER_PREFIX, TOO_LARGE_PREFIX};
use sesame_native_ui::backend::{Failure, SyncHeadline, SyncTone};

pub(super) const ALREADY_SYNCING: &str = "Sesame is already syncing. Try again in a moment.";
const NOT_ENTITLED_PREFIX: &str = "sync_not_entitled:";
const NO_CONFLICT_PREFIX: &str = "sync_no_conflict:";
const CONFLICT_PREFIX: &str = "sync_conflict:";
const TWO_VERSIONS: &str = "Two devices changed this vault. Choose which version to keep.";
const BUSY: &str = "Sesame Sync is busy right now. Try again in a few seconds.";
const MEBIBYTE: u64 = 1024 * 1024;

fn megabytes(bytes: u64) -> String {
    let tenths = (u128::from(bytes) * 10 + u128::from(MEBIBYTE / 2)) / u128::from(MEBIBYTE);
    if tenths.is_multiple_of(10) {
        format!("{} MB", tenths / 10)
    } else {
        format!("{}.{} MB", tenths / 10, tenths % 10)
    }
}

fn too_large(vault: u64, limit: u64, stopped: bool) -> String {
    let size = match (vault, limit) {
        (0, _) => "This vault is too large for Sesame Sync.".to_owned(),
        (_, 0) => format!(
            "This vault is {}, which is more than the space this Sync server gives it.",
            megabytes(vault)
        ),
        _ => format!(
            "This vault is {}, and Sesame Sync accepts a vault up to {}.",
            megabytes(vault),
            megabytes(limit)
        ),
    };
    let next = if stopped {
        "Remove large attachments to make it smaller. Sync tries again after the vault changes."
    } else {
        "Remove large attachments to make it smaller, then try again."
    };
    format!("{size} {next} Items in the trash still count toward its size.")
}

pub(super) fn plain(message: &str) -> String {
    for prefix in [
        NOT_ENTITLED_PREFIX,
        NO_ANSWER_PREFIX,
        NO_CONFLICT_PREFIX,
        FORK_PREFIX,
    ] {
        if let Some(text) = message.strip_prefix(prefix) {
            return text.to_owned();
        }
    }
    if message.starts_with(CONFLICT_PREFIX) {
        return TWO_VERSIONS.to_owned();
    }
    if let Some(rest) = message.strip_prefix(BUSY_PREFIX) {
        return rest
            .split_once(':')
            .map(|(_, text)| text)
            .filter(|text| !text.is_empty())
            .unwrap_or(BUSY)
            .to_owned();
    }
    if let Some(rest) = message.strip_prefix(TOO_LARGE_PREFIX) {
        let mut sizes = rest
            .split(':')
            .map(|size| size.parse::<u64>().unwrap_or_default());
        return too_large(
            sizes.next().unwrap_or_default(),
            sizes.next().unwrap_or_default(),
            false,
        );
    }
    message.to_owned()
}

pub(super) fn said(error: impl Into<String>) -> Failure {
    let message = error.into();
    if message == sesame_app::release::PRESENCE_REQUIRED
        || message == sesame_app::application::sync::WRONG_MASTER_PASSWORD
    {
        return Failure::Denied;
    }
    Failure::Said(plain(&message).into())
}

fn stop_text(status: &SyncCoordinatorView) -> String {
    if !status.reason.is_empty() {
        if status.halt == "sync_off" && !status.reason.contains("Sync now") {
            return format!("{} After Sync is on, choose Sync now.", status.reason);
        }
        return status.reason.clone();
    }
    match status.halt.as_str() {
        "revoked" => "This device was removed from the vault. Turn Sync off here and join again with a code.",
        "not_entitled" => "Your subscription does not cover Sesame Sync. You can still download and remove devices.",
        "payment_due" => "Sync is paused because the last payment for your plan did not go through. Update your payment method in your Sesame account.",
        "incompatible" => "Sesame Sync needs a newer version of this app.",
        "floor_damaged" => "Sesame could not read its Sync version file. If Sync stays refused after the next update check, close Sesame and delete sync-floor.json, sync-floor.json.tag and sync-floor.json.next from its data folder.",
        "fork" => "Your devices disagree about this vault. Sync is paused and nothing was changed here.",
        "history_not_kept" => sesame_app::application::sync::HISTORY_NOT_KEPT,
        "set_up_again" => "This device cannot use its Sync keys with the records saved here. Turn Sync off here and set it up again.",
        "conflict" => TWO_VERSIONS,
        "needs_new_key" => "This device needs the new vault key before it can sync.",
        "locked" => "Unlock Sesame to keep syncing.",
        "too_large" => {
            return too_large(
                status.vault_bytes,
                status.limit_bytes,
                true,
            );
        }
        _ => "Sesame Sync stopped.",
    }
    .to_owned()
}

pub(super) fn problem(status: &SyncCoordinatorView) -> Option<String> {
    let reason = || {
        if status.reason.is_empty() {
            "Sesame could not sync."
        } else {
            status.reason.as_str()
        }
    };
    match status.phase.as_str() {
        "halted" => Some(stop_text(status)),
        "gave_up" if status.trouble != "unreachable" => Some(format!(
            "{} Sesame tries again every 30 minutes, and Sync now tries right away.",
            reason()
        )),
        "gave_up" | "retrying" => Some(format!("{} Sesame will try again soon.", reason())),
        "busy" => Some("Sesame Sync is busy right now. Sesame will try again shortly.".into()),
        _ => None,
    }
}

pub(super) struct Standing<'a> {
    pub fork: bool,
    pub needs_key: bool,
    pub unsynced: bool,
    pub status: &'a SyncCoordinatorView,
}

pub(super) fn headline(standing: &Standing<'_>) -> SyncHeadline {
    use SyncTone::*;
    let status = standing.status;
    let (words, tone, needs_attention) = if standing.fork {
        ("Devices disagree, sync paused", Trouble, true)
    } else if standing.needs_key {
        ("Needs the new key", Trouble, true)
    } else {
        match status.phase.as_str() {
            "working" => ("Syncing…", Busy, false),
            "busy" => ("Server busy, will retry", Busy, false),
            "retrying" if status.trouble.is_empty() => ("Offline, will retry", Trouble, false),
            "retrying" | "gave_up" if status.trouble == "unreachable" => {
                ("Offline, will retry", Trouble, false)
            }
            "retrying" | "gave_up" => ("Could not sync, will retry", Trouble, false),
            "halted" => (stop_label(&status.halt), Trouble, true),
            _ if standing.unsynced => ("Changes not synced yet", Busy, false),
            _ if status.last_success_revision > 0 => ("Up to date", Fine, false),
            _ => ("", Fine, false),
        }
    };
    SyncHeadline {
        label: if words.is_empty() {
            "Synced vault".into()
        } else {
            format!("Synced vault · {words}")
        },
        tone,
        needs_attention,
    }
}

fn stop_label(halt: &str) -> &'static str {
    match halt {
        "conflict" => "Two devices changed this vault",
        "revoked" => "This device was removed",
        "not_entitled" => "Not included in your plan",
        "payment_due" => "Payment did not go through",
        "incompatible" => "Update Sesame to sync",
        "floor_damaged" => "Sync version file is damaged",
        "too_large" => "Vault too large to sync",
        "link_ended" => "Desktop is no longer linked",
        "sync_off" => "Sync is switched off",
        "account_suspended" => "Account suspended",
        "storage_full" => "No space left for this vault",
        "server_full" => "Sync server is full",
        "newer_vault" => "Cannot read this vault",
        "server_key_changed" => "Server key changed",
        "server_outdated" => "Sync server needs an update",
        "not_linked" => "Desktop is not linked",
        "waiting_for_new_key" => "Waiting for the new key",
        _ => "Needs attention",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sesame_app::application::sync::coordinator_view;
    use sesame_app::sync::coordinator::{Halt, Phase, Status, Trouble};

    fn halted(halt: Halt) -> SyncCoordinatorView {
        coordinator_view(&Status {
            phase: Phase::Halted(halt),
            ..Default::default()
        })
    }

    fn title(status: &SyncCoordinatorView) -> SyncHeadline {
        headline(&Standing {
            fork: false,
            needs_key: false,
            unsynced: false,
            status,
        })
    }

    #[test]
    fn coded_errors_never_reach_the_screen() {
        for (coded, shown) in [
            ("sync_not_entitled:No plan.", "No plan."),
            ("sync_no_answer:No answer.", "No answer."),
            ("sync_fork:They differ.", "They differ."),
            ("sync_busy:12:Wait a little.", "Wait a little."),
            ("sync_busy:12:", BUSY),
            ("sync_conflict:8", TWO_VERSIONS),
            ("Something else.", "Something else."),
        ] {
            assert_eq!(plain(coded), shown);
        }
        let large = plain("sync_too_large:15728640:10485760:raw");
        assert!(
            large.starts_with("This vault is 15 MB, and Sesame Sync accepts a vault up to 10 MB.")
        );
        assert!(plain("sync_too_large:nonsense").starts_with("This vault is too large"));
        assert_eq!(megabytes(1_600_000), "1.5 MB");
    }

    #[test]
    fn every_stop_says_what_happened_and_asks_for_attention() {
        for halt in [
            Halt::Conflict { server_revision: 4 },
            Halt::Revoked,
            Halt::NotEntitled,
            Halt::PaymentDue,
            Halt::Incompatible,
            Halt::FloorDamaged,
            Halt::Fork,
            Halt::HistoryNotKept,
            Halt::SetUpAgain,
            Halt::NeedsNewKey,
            Halt::TooLarge {
                vault_bytes: 9,
                limit_bytes: 8,
            },
            Halt::LinkEnded,
            Halt::StorageFull,
            Halt::NotLinked,
            Halt::ServerKeyChanged,
        ] {
            let status = halted(halt.clone());
            let text = problem(&status).unwrap_or_default();
            assert!(
                !text.is_empty() && text != "Sesame Sync stopped.",
                "{halt:?}"
            );
            let head = title(&status);
            assert!(head.needs_attention && head.tone == SyncTone::Trouble);
        }
    }

    #[test]
    fn the_title_bar_separates_offline_trouble_from_a_healthy_vault() {
        let view = |phase, trouble, done| {
            coordinator_view(&Status {
                phase,
                trouble,
                last_success_revision: done,
                ..Default::default()
            })
        };
        let offline = view(
            Phase::Retrying { attempt: 1 },
            Some(Trouble::Unreachable),
            None,
        );
        assert_eq!(title(&offline).label, "Synced vault · Offline, will retry");
        assert!(!title(&offline).needs_attention);
        let refused = view(
            Phase::Retrying { attempt: 1 },
            Some(Trouble::ServerError),
            None,
        );
        assert_eq!(
            title(&refused).label,
            "Synced vault · Could not sync, will retry"
        );
        assert_eq!(title(&view(Phase::Idle, None, None)).label, "Synced vault");
        let done = view(Phase::Idle, None, Some(9));
        assert_eq!(title(&done).label, "Synced vault · Up to date");
        assert!(problem(&done).is_none());
        let waiting = headline(&Standing {
            fork: false,
            needs_key: false,
            unsynced: true,
            status: &done,
        });
        assert_eq!(waiting.label, "Synced vault · Changes not synced yet");
    }
}
