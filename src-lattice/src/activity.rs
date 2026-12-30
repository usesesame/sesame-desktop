use crate::{host::HostCore, services::local_time};
use sesame_app::application::release_record::{
    ReleaseEntryView, ReleaseRecordNotice, ReleaseRecordQuery, ReleaseRecordStatus,
    release_record_page_in_state,
};
use sesame_core::release_record::{EntryKind, FieldKind, MatchKind, Outcome};
use sesame_native_ui::backend::{ActivityPage, ActivityQuery, ActivityRow, Failure, Stamp};
use time::OffsetDateTime;

const TITLE: char = '\0';
const TERMINAL: &str = "terminal";
const ALLOWED_TERMINAL: &str = "terminal-allowance";

fn field_name(field: FieldKind) -> &'static str {
    use FieldKind::*;
    match field {
        Password => "password",
        Username => "username",
        Email => "email",
        TwoFactorCode => "one-time code",
        BackupCodes => "backup codes",
        CustomField => "custom field",
        HiddenField => "hidden field",
        LegacyField => "saved field",
        CardNumber => "card number",
        CardholderName => "cardholder name",
        CardExpiry => "expiry date",
        SecurityCode => "security code",
        FullName => "full name",
        Phone => "phone number",
        Address => "address",
        PrivateKey => "private key",
        PublicKey => "public key",
        Passphrase => "passphrase",
        LicenseKey => "licence key",
        DocumentNumber => "document number",
        NoteContent => "note",
        Passkey => "passkey",
        Other => "field",
    }
}

pub(crate) fn field_list(fields: &[FieldKind]) -> String {
    let names: Vec<_> = fields.iter().map(|field| field_name(*field)).collect();
    match names.split_last() {
        None => String::new(),
        Some((only, [])) => (*only).into(),
        Some((last, first)) => format!("{} and {last}", first.join(", ")),
    }
}

pub(crate) fn item_noun(kind: &str) -> &'static str {
    match kind {
        "login" => "login",
        "identity" => "identity",
        "secure_note" => "note",
        "card" => "card",
        "wifi_network" => "Wi-Fi network",
        "ssh_key" => "SSH key",
        "software_license" => "licence",
        "document" => "document",
        "custom_record" => "record",
        _ => "item",
    }
}

fn request_noun(kind: EntryKind) -> Option<(&'static str, &'static str)> {
    use EntryKind::*;
    Some(match kind {
        BrowserFill => ("a", "login fill"),
        BrowserSave => ("a", "login save"),
        BrowserTotp => ("a", "one-time code fill"),
        BrowserCard => ("a", "card fill"),
        BrowserIdentity => ("an", "identity fill"),
        BrowserChange => ("a", "password change"),
        BrowserCreate => ("a", "new login"),
        BrowserPasskeyCreate => ("a", "new passkey"),
        BrowserPasskeyUse => ("a", "passkey sign-in"),
        _ => return None,
    })
}

fn browser_sentence(entry: &ReleaseEntryView, article: &str, noun: &str) -> String {
    use Outcome::*;
    let host = entry.host.as_deref().unwrap_or("an unknown site");
    let opening = if article == "an" { "An" } else { "A" };
    match entry.outcome {
        Released if entry.kind == EntryKind::BrowserTotp => {
            format!("Filled the one-time code for {TITLE} on {host}")
        }
        Released if entry.kind == EntryKind::BrowserPasskeyUse => {
            format!("Signed in to {host} with the passkey in {TITLE}")
        }
        Released => format!("Filled {TITLE} on {host}"),
        Saved if entry.kind == EntryKind::BrowserPasskeyCreate => {
            format!("Saved a passkey for {host} in {TITLE}")
        }
        Saved => format!("Saved {TITLE} from {host}"),
        Updated => format!("Updated the password for {TITLE} from {host}"),
        Denied => format!("You denied {article} {noun} request from {host}"),
        TimedOut => format!("{opening} {noun} request from {host} was not answered in time"),
        ConnectionClosed => {
            format!("The browser closed {article} {noun} request from {host} before it finished")
        }
        VaultChanged => {
            format!("{opening} {noun} request from {host} stopped because the vault changed")
        }
        Withdrawn => format!("Sesame cancelled {article} {noun} request from {host}"),
        Lookalike => format!(
            "Sesame refused {article} {noun} on {host} because it looks like {}",
            entry.similar_to.as_deref().unwrap_or("a saved site")
        ),
        NoMatch => format!("No saved item matched {article} {noun} request from {host}"),
        Locked => {
            format!("{opening} {noun} request from {host} arrived while Sesame was locked")
        }
        Busy => format!(
            "Sesame refused {article} {noun} request from {host} while another request was open"
        ),
        Mismatch => format!(
            "Sesame refused {article} {noun} on {host} because the choice did not match what it offered"
        ),
        Replayed => format!("Sesame refused a repeated {noun} request from {host}"),
        NeverSave => format!(
            "Sesame did not save a login from {host} because the site is on the never save list"
        ),
        Noted => format!("{opening} {noun} request came from {host}"),
    }
}

fn terminal_sentence(entry: &ReleaseEntryView) -> String {
    use Outcome::*;
    let wanted = if entry.kind == EntryKind::TerminalList {
        "the names of your items".into()
    } else {
        let title = if entry.item_id.is_some() {
            TITLE.to_string()
        } else {
            "an item".into()
        };
        match field_list(&entry.fields) {
            fields if !fields.is_empty() => format!("the {fields} of {title}"),
            _ if entry.kind == EntryKind::TerminalCode => format!("the one-time code of {title}"),
            _ => title,
        }
    };
    let terminal = if entry.host.as_deref() == Some(ALLOWED_TERMINAL) {
        "a terminal you allowed"
    } else {
        "a terminal"
    };
    match entry.outcome {
        Released => match entry.kind {
            EntryKind::TerminalList => format!("Sent the names of your items to {terminal}"),
            EntryKind::TerminalCopy => format!("Copied {wanted} for {terminal}"),
            _ => format!("Read {wanted} for {terminal}"),
        },
        Denied => format!("You refused a terminal's request for {wanted}"),
        TimedOut => format!("A terminal's request for {wanted} was not answered in time"),
        ConnectionClosed => {
            format!("A terminal stopped waiting for {wanted} before it was answered")
        }
        Locked => format!("A terminal's request for {wanted} ended because Sesame locked"),
        VaultChanged => {
            format!("A terminal's request for {wanted} ended because the vault changed")
        }
        Busy => format!(
            "Sesame turned away a terminal's request for {wanted} while terminals had to wait after a refusal"
        ),
        Withdrawn => format!("Sesame turned away a terminal's request for {wanted}"),
        NoMatch if entry.item_id.is_some() => {
            format!("A terminal asked for a field that {TITLE} does not have")
        }
        NoMatch => "A terminal asked for an item that is not in the vault".into(),
        Mismatch => format!(
            "Sesame refused a terminal's request for {wanted} because the choice did not match what it offered"
        ),
        Replayed => format!("Sesame refused a repeated terminal request for {wanted}"),
        _ => format!("A terminal asked for {wanted}"),
    }
}

fn counted(count: u32, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn sentence(entry: &ReleaseEntryView) -> String {
    use EntryKind::*;
    if let Some((article, noun)) = request_noun(entry.kind) {
        return browser_sentence(entry, article, noun);
    }
    let fields = match field_list(&entry.fields) {
        fields if fields.is_empty() => "secret".into(),
        fields => fields,
    };
    let by_terminal = if entry.host.as_deref() == Some(TERMINAL) {
        " for a terminal"
    } else {
        ""
    };
    match entry.kind {
        TerminalRead | TerminalCopy | TerminalList | TerminalCode => terminal_sentence(entry),
        Reveal if !by_terminal.is_empty() => {
            format!("Read the {fields} of {TITLE}{by_terminal}")
        }
        Reveal => format!("Showed the {fields} of {TITLE}"),
        Copy => format!("Copied the {fields} of {TITLE}{by_terminal}"),
        AutoType => format!("Typed the {fields} of {TITLE} into another window"),
        QuickAccess => format!("Copied the {fields} of {TITLE} from quick access"),
        CsvExport => format!(
            "Exported {} to a readable CSV file",
            counted(entry.count, "item", "items")
        ),
        JsonExport => format!(
            "Exported {} to a readable JSON file",
            counted(entry.count, "item", "items")
        ),
        BackupExport => "Saved an encrypted backup to a folder you chose".into(),
        BackupCreated => "Made an encrypted backup on this device".into(),
        WebsiteOpened => match &entry.host {
            Some(host) => format!("Opened the saved website at {host}"),
            None => "Opened a saved website".into(),
        },
        RecoveryKitSaved => "Saved the recovery kit to a file".into(),
        AttachmentSaved => format!("Saved an attachment from {TITLE} to a file"),
        DevicePaired => "Gave the vault key to a new device through Sync".into(),
        EmailAlias => {
            let host = entry.host.as_deref().unwrap_or("the alias service");
            match entry.outcome {
                Outcome::Withdrawn => format!(
                    "Sesame tried to make a new alias but did not send your API token to {host}"
                ),
                Outcome::ConnectionClosed => format!(
                    "Sesame may have sent your alias API token to {host}, but the connection ended before an answer"
                ),
                _ => format!("Sent your alias API token to {host} to make a new alias"),
            }
        }
        Cleared => "The activity record was cleared".into(),
        RetentionShortened => "You shortened how long Sesame keeps activity".into(),
        Unreadable => "Sesame could not read part of the activity record".into(),
        Interrupted => "An entry was cut off while Sesame was writing it".into(),
        FileChanged => "The activity file changed outside Sesame, so Sesame wrote it again".into(),
        LockedOverflow => "More requests arrived while Sesame was locked than it could keep".into(),
        RefusalLimit if !by_terminal.is_empty() => {
            "Some refused terminal requests were counted but not listed one by one".into()
        }
        RefusalLimit => {
            "Some refused browser requests were counted but not listed one by one".into()
        }
        WritesLost => "Some entries could not be written and were lost".into(),
        Newer => "Something a newer version of Sesame recorded".into(),
        _ => "Sesame recorded an event".into(),
    }
}

fn note(entry: &ReleaseEntryView) -> String {
    use EntryKind::*;
    let matched = match entry.match_kind {
        Some(MatchKind::WwwAlias) => Some("Matched without www".to_owned()),
        Some(MatchKind::Site) => Some("Matched by site".to_owned()),
        _ => None,
    };
    let count = match entry.kind {
        Cleared | RetentionShortened => Some(format!(
            "{} removed",
            counted(entry.count, "entry", "entries")
        )),
        Unreadable => (entry.count > 1).then(|| format!("{} entries lost", entry.count)),
        LockedOverflow | RefusalLimit | WritesLost => {
            Some(counted(entry.count, "request", "requests"))
        }
        CsvExport | JsonExport => None,
        _ => (entry.count > 1).then(|| format!("{} times", entry.count)),
    };
    let late = entry.late.then(|| "Written later".to_owned());
    [matched, count, late]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

pub(crate) fn short_date(at: OffsetDateTime, now: OffsetDateTime) -> String {
    if at.year() == now.year() {
        format!("{} {}", at.day(), at.month())
    } else {
        format!("{} {} {}", at.day(), at.month(), at.year())
    }
}

fn day_label(at: OffsetDateTime, now: OffsetDateTime) -> String {
    if at.date() == now.date() {
        "Today".into()
    } else if Some(at.date()) == now.date().previous_day() {
        "Yesterday".into()
    } else if at.year() == now.year() {
        format!("{} {} {}", at.weekday(), at.day(), at.month())
    } else {
        short_date(at, now)
    }
}

fn status_notice(status: &ReleaseRecordStatus) -> Option<String> {
    if status.unwritten > 0 {
        let (what, them) = if status.unwritten == 1 {
            ("one entry".into(), "it")
        } else {
            (format!("{} entries", status.unwritten), "them")
        };
        return Some(format!(
            "Sesame could not write {what} to the activity record. It keeps {them} in memory and will try again, but this list is incomplete."
        ));
    }
    status.notice.map(|notice| {
        match notice {
            ReleaseRecordNotice::Unreadable => {
                "Part of the activity record couldn't be read, so Sesame kept the rest and started a new record."
            }
            ReleaseRecordNotice::Interrupted => {
                "Sesame was interrupted while writing the last entry, so that entry is missing."
            }
            ReleaseRecordNotice::FileChanged => {
                "The activity file changed while Sesame was running, so Sesame wrote it again from what it had in memory."
            }
        }
        .into()
    })
}

impl HostCore {
    pub(crate) fn activity_changed(&self) {
        self.bridge
            .send(sesame_native_ui::approval::Event::ActivityChanged);
    }

    pub(crate) fn activity_page(
        &self,
        stamp: Stamp,
        query: ActivityQuery,
    ) -> Result<ActivityPage, Failure> {
        let (now, snapshot) = self.current()?;
        if stamp != now {
            return Err(Failure::Conflict);
        }
        let page = release_record_page_in_state(
            &self.state,
            ReleaseRecordQuery {
                offset: Some(query.offset),
                limit: Some(query.limit),
                refused_only: query.refused,
                item_id: query.item.clone(),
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
        let today = local_time(sesame_core::unix_timestamp());
        let rows = page
            .entries
            .into_iter()
            .map(|entry| {
                let noun = item_noun(entry.item_kind.as_deref().unwrap_or_default());
                let found = entry.item_id.as_ref().and_then(|id| titles.get(id));
                let title = match found {
                    _ if query.item.is_some() => format!("this {noun}"),
                    Some(name) => name.to_string(),
                    None => format!("a removed {noun}"),
                };
                let text = sentence(&entry);
                let (before, after) = match text.split_once(TITLE) {
                    Some((before, after)) => (before.into(), Some(after.into())),
                    None => (text, None),
                };
                let at = local_time(entry.at).zip(today);
                ActivityRow {
                    seq: entry.seq,
                    day: at.map_or("Unknown date".into(), |(at, now)| day_label(at, now)),
                    date: at.map_or(String::new(), |(at, now)| short_date(at, now)),
                    time: at.map_or(String::new(), |(at, _)| {
                        format!("{:02}:{:02}", at.hour(), at.minute())
                    }),
                    before,
                    title,
                    after,
                    note: note(&entry),
                    refused: !matches!(
                        entry.outcome,
                        Outcome::Released | Outcome::Saved | Outcome::Updated | Outcome::Noted
                    ),
                    item: found.and(entry.item_id),
                }
            })
            .collect();
        if self.state.session_epoch() != stamp.epoch {
            return Err(Failure::Conflict);
        }
        Ok(ActivityPage {
            since: page
                .status
                .starts_at
                .and_then(local_time)
                .map(|at| format!("{} {} {}", at.day(), at.month(), at.year())),
            notice: status_notice(&page.status),
            retention_days: page.status.retention_days,
            total: page.total,
            query,
            rows,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: EntryKind, outcome: Outcome) -> ReleaseEntryView {
        ReleaseEntryView {
            seq: 1,
            at: 1_798_000_000,
            kind,
            outcome,
            item_id: Some("item".into()),
            item_kind: Some("login".into()),
            fields: vec![FieldKind::Password],
            host: Some("harbor.example".into()),
            similar_to: None,
            match_kind: None,
            count: 1,
            late: false,
        }
    }

    fn said(entry: &ReleaseEntryView) -> String {
        sentence(entry).replace(TITLE, "Harbor")
    }

    #[test]
    fn sentences_say_what_left_the_vault_and_what_was_refused() {
        use EntryKind::*;
        use Outcome::*;
        let mut row = entry(BrowserFill, Released);
        assert_eq!(said(&row), "Filled Harbor on harbor.example");
        row = entry(BrowserIdentity, TimedOut);
        assert_eq!(
            said(&row),
            "An identity fill request from harbor.example was not answered in time"
        );
        row = entry(BrowserFill, Lookalike);
        row.similar_to = Some("harbour.example".into());
        assert_eq!(
            said(&row),
            "Sesame refused a login fill on harbor.example because it looks like harbour.example"
        );
        row = entry(Copy, Released);
        row.fields = vec![
            FieldKind::Username,
            FieldKind::Password,
            FieldKind::TwoFactorCode,
        ];
        row.host = None;
        assert_eq!(
            said(&row),
            "Copied the username, password and one-time code of Harbor"
        );
        row = entry(TerminalRead, Denied);
        assert_eq!(
            said(&row),
            "You refused a terminal's request for the password of Harbor"
        );
        row = entry(TerminalCopy, Released);
        row.host = Some(ALLOWED_TERMINAL.into());
        assert_eq!(
            said(&row),
            "Copied the password of Harbor for a terminal you allowed"
        );
        row = entry(TerminalList, Busy);
        assert_eq!(
            said(&row),
            "Sesame turned away a terminal's request for the names of your items while terminals had to wait after a refusal"
        );
    }

    #[test]
    fn notes_explain_repeats_loose_matches_and_late_entries() {
        let mut row = entry(EntryKind::BrowserFill, Outcome::Released);
        assert_eq!(note(&row), "");
        row.match_kind = Some(MatchKind::Site);
        row.count = 3;
        row.late = true;
        assert_eq!(note(&row), "Matched by site · 3 times · Written later");
        row = entry(EntryKind::Cleared, Outcome::Noted);
        assert_eq!(note(&row), "1 entry removed");
        row = entry(EntryKind::CsvExport, Outcome::Released);
        row.count = 2;
        assert_eq!(note(&row), "");
        assert_eq!(said(&row), "Exported 2 items to a readable CSV file");
    }

    #[test]
    fn days_are_named_from_today_backwards() {
        let now = OffsetDateTime::from_unix_timestamp(1_798_000_000).unwrap();
        let ago = |days| now - time::Duration::days(days);
        assert_eq!(day_label(now, now), "Today");
        assert_eq!(day_label(ago(1), now), "Yesterday");
        assert!(day_label(ago(3), now).starts_with(&ago(3).weekday().to_string()));
        assert_eq!(day_label(ago(400), now), short_date(ago(400), now));
        assert!(short_date(ago(400), now).ends_with(&ago(400).year().to_string()));
    }
}
