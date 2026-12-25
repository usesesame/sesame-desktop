use crate::{host::HostCore, live::Request};
use sesame_app::application::browser_fill::ApprovalAnswer;
use sesame_app::application::browser_fill_broker::prompt_text;
use sesame_app::application::cli_broker::*;
use sesame_app::application::cli_requests::{self, CliHost};
use sesame_app::cli_protocol::CliReply;
use sesame_app::release::ReleasePresence;
use sesame_native_ui::approval::Event;
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

pub(crate) struct Terminal<'a> {
    pub core: &'a HostCore,
    pub connection: &'a crate::browser_pipe::TerminalConnection,
    pub presence: &'a ReleasePresence,
}

impl CliHost for Terminal<'_> {
    fn peer_connected(&self) -> bool {
        self.connection.is_connected()
    }
    fn send(&self, reply: &CliReply) -> bool {
        reply
            .to_bytes()
            .is_ok_and(|bytes| self.connection.send(&bytes).is_ok())
    }
    fn unlock_requested(&self, event: &CliUnlockRequestEvent) {
        let asked = heading(event.command, event.field.as_deref(), event.copy, false);
        self.core.bridge.send(Event::Waiting(Some(format!(
            "{asked}. Sesame asks you about it after you unlock."
        ))));
        self.core.bridge.send(Event::Activate);
    }
    fn unlock_ended(&self, _: &'static str) {
        self.core.bridge.send(Event::Waiting(None));
    }
    fn approval_cancelled(&self, _: &str, reason: &'static str) {
        self.core
            .bridge
            .send(Event::QuickStatus(cancelled_line(reason)));
    }
    fn allowances_changed(&self) {
        self.core.bridge.send(Event::Refresh);
    }
    fn approval_requested(&self, event: &CliApprovalRequestEvent) {
        answer(self.core, self.presence, &|| self.peer_connected(), event);
    }
}

fn cancelled_line(reason: &str) -> &'static str {
    match reason {
        "expired" => "The terminal request was not answered in time, so Sesame turned it down.",
        "connectionClosed" => "The terminal stopped waiting, so Sesame closed its request.",
        "vaultChanged" => "The vault locked or changed, so Sesame closed the terminal request.",
        "preempted" => {
            "A browser request needed the window, so Sesame turned the terminal request down."
        }
        _ => "Sesame closed the terminal request.",
    }
}

fn field_words(field: &str) -> Option<&'static str> {
    Some(match field {
        "password" => "password",
        "username" => "username",
        "email" => "email address",
        "url" => "website address",
        "notes" => "notes",
        "backupCodes" => "backup codes",
        "number" => "card number",
        "securityCode" => "security code",
        "cardholderName" => "cardholder name",
        "privateKey" => "private key",
        "publicKey" => "public key",
        "passphrase" => "passphrase",
        "licenseKey" => "licence key",
        "documentNumber" => "document number",
        "content" => "note",
        "totp" => "one-time code",
        _ => return None,
    })
}

fn heading(command: CliCommandKind, field: Option<&str>, copy: bool, hidden: bool) -> String {
    let verb = if copy { "wants to copy" } else { "wants" };
    match (command, field) {
        (CliCommandKind::List, _) => "A terminal wants the names of all your items".into(),
        (CliCommandKind::Totp, _) => format!("A terminal {verb} a one-time code"),
        (CliCommandKind::Get, None) => "A terminal wants to read an item".into(),
        (CliCommandKind::Get, Some(field)) => {
            let what = field_words(field)
                .map(|words| format!("the {words}"))
                .unwrap_or_else(|| {
                    if hidden {
                        "a hidden field"
                    } else {
                        "one field"
                    }
                    .into()
                });
            format!("A terminal {verb} {what} of an item")
        }
    }
}

fn summary(event: &CliApprovalRequestEvent) -> &'static str {
    match (event.command, &event.field, event.copy) {
        (CliCommandKind::List, _, _) => {
            "Sesame sends the title and kind of every item, and no passwords or other fields."
        }
        (CliCommandKind::Totp, _, true) => "Sesame copies the current code to the clipboard.",
        (CliCommandKind::Totp, _, false) => "Sesame prints the current code in the terminal.",
        (_, None, _) => "Sesame prints the visible fields and only the names of hidden ones.",
        (_, _, true) => "Sesame copies the value to the clipboard.",
        (_, _, false) if event.field_hidden => "Sesame prints this hidden value in the terminal.",
        (_, _, false) => "Sesame prints this value in the terminal.",
    }
}

fn kind_words(kind: &str) -> String {
    let words = kind.replace('_', " ");
    let mut letters = words.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

fn sent_field(candidate: &CliCandidate, asked: &str) -> String {
    let Some(name) = &candidate.field_name else {
        return "no field by that name".into();
    };
    let hidden = if candidate.field_hidden {
        ", a hidden value"
    } else {
        ""
    };
    let asked = asked.trim();
    let differs = if name.trim().eq_ignore_ascii_case(asked) {
        String::new()
    } else {
        format!(", asked for as {}", prompt_text(asked))
    };
    format!("{}{hidden}{differs}", prompt_text(name))
}

fn describe(event: &CliApprovalRequestEvent) -> String {
    let mut lines = vec![match (&event.not_found, event.missing_field) {
        (Some(name), _) => format!(
            "No item is named {}, so Sesame sends nothing back.",
            prompt_text(name)
        ),
        (None, true) => {
            "No matching item has a field by that name, so Sesame sends nothing back.".into()
        }
        (None, false) => summary(event).to_owned(),
    }];
    if let [only] = event.candidates.as_slice() {
        lines.push(format!(
            "Item: {}, {}",
            prompt_text(&only.title),
            kind_words(&only.kind).to_lowercase()
        ));
        if let Some(asked) = &event.field {
            lines.push(format!("Field: {}", sent_field(only, asked)));
        }
    } else if let Some(asked) = event.field.as_ref().filter(|_| event.missing_field) {
        lines.push(format!("Field: {}", prompt_text(asked)));
    }
    let terminal = event
        .terminal
        .as_deref()
        .map_or_else(|| "none".into(), prompt_text);
    lines.push(match &event.program {
        Some(program) => format!(
            "Terminal: {terminal}. The program calls itself {}.",
            prompt_text(&program.reported_name)
        ),
        None => format!("Terminal: {terminal}"),
    });
    if event.remote {
        lines.push(
            "This came through a remote login such as SSH, not from a window on this computer."
                .into(),
        );
    }
    lines.join("\n")
}

fn title(event: &CliApprovalRequestEvent) -> String {
    if event.not_found.is_some() {
        "A terminal asked for an item you do not have".into()
    } else if event.missing_field {
        "A terminal asked for a field this item does not have".into()
    } else {
        heading(
            event.command,
            event.field.as_deref(),
            event.copy,
            event.field_hidden,
        )
    }
}

fn choices(event: &CliApprovalRequestEvent) -> Vec<(String, Option<String>)> {
    match event.candidates.as_slice() {
        [] => vec![("Allow once".into(), None)],
        [only] => vec![("Allow once".into(), Some(only.id.clone()))],
        many => many
            .iter()
            .map(|item| {
                let mut label =
                    format!("{} · {}", prompt_text(&item.title), kind_words(&item.kind));
                if let Some(asked) = &event.field {
                    label = format!("{label} · {}", sent_field(item, asked));
                }
                (label, Some(item.id.clone()))
            })
            .collect(),
    }
}

pub(crate) fn answer(
    core: &HostCore,
    presence: &ReleasePresence,
    connected: &dyn Fn() -> bool,
    event: &CliApprovalRequestEvent,
) {
    let epoch = core.state.session_epoch();
    let generation = core.bridge.generation.load(Ordering::Acquire);
    let id = &event.approval_id;
    let ends = Instant::now() + Duration::from_millis(event.expires_in_ms);
    let wanted = || connected() && core.state.session_epoch() == epoch && core.cli.is_open(id);
    let unavailable = event.missing_field || event.not_found.is_some();
    let remember = event.can_allow_terminal && !event.allowed && !unavailable;
    let needs_presence = !unavailable
        && (event.needs_presence || event.candidates.iter().any(|item| item.field_hidden));
    let options = choices(event);
    let reply = core.bridge.answer(
        Request {
            title: &title(event),
            detail: describe(event),
            choices: if unavailable {
                vec!["Dismiss".to_string().into()]
            } else {
                options
                    .iter()
                    .map(|option| option.0.clone().into())
                    .collect()
            },
            ends: Some(ends),
            proof: needs_presence,
            remember: remember.then_some("Allow this terminal for five minutes"),
            ..Default::default()
        },
        &wanted,
    );
    if !wanted() || core.bridge.generation.load(Ordering::Acquire) != generation {
        return;
    }
    let selected = reply
        .as_ref()
        .and_then(|response| options.get(response.index));
    let proven = !needs_presence
        || reply.as_ref().is_some_and(|response| {
            !response.proof.is_empty()
                && presence
                    .grant_with_password_in(&core.state, response.proof.expose())
                    .is_ok()
        });
    let allow = selected.is_some() && proven && wanted() && !unavailable;
    let decision = CliDecisionInput {
        approval_id: id.clone(),
        decision: if unavailable {
            CliDecisionKind::Dismiss
        } else if allow {
            CliDecisionKind::Allow
        } else {
            CliDecisionKind::Deny
        },
        item_id: selected.and_then(|option| option.1.clone()),
        allow_terminal: Some(
            allow && remember && reply.as_ref().is_some_and(|response| response.remember),
        ),
        clear_after_seconds: None,
    };
    let result = cli_requests::resolve_connected_request(
        &core.cli,
        core,
        decision,
        &|| core.terminal.revision(),
        &|| wanted() && presence.require(epoch).is_ok(),
        &|| connected() && core.state.session_epoch() == epoch,
    );
    let settled = matches!(result, Ok(ApprovalAnswer::Sent | ApprovalAnswer::Declined));
    if !settled && wanted() && core.bridge.generation.load(Ordering::Acquire) == generation {
        let refusal = CliDecisionInput {
            approval_id: id.clone(),
            decision: CliDecisionKind::Deny,
            item_id: None,
            allow_terminal: None,
            clear_after_seconds: None,
        };
        let _ = core.cli.decide(refusal, core.terminal.revision(), false);
    }
}

pub(crate) fn time_left(milliseconds: u64) -> String {
    let (count, unit) = if milliseconds >= 60_000 {
        (milliseconds / 60_000, "minute")
    } else {
        (milliseconds.div_ceil(1000), "second")
    };
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asking(candidates: Vec<CliCandidate>) -> CliApprovalRequestEvent {
        CliApprovalRequestEvent {
            approval_id: "one".into(),
            command: CliCommandKind::Get,
            field: Some("pin".into()),
            field_hidden: true,
            copy: false,
            candidates,
            not_found: None,
            missing_field: false,
            terminal: Some("pts/3".into()),
            program: Some(
                sesame_app::application::terminal_allowances::UnverifiedProgram::reported(
                    "fish".into(),
                ),
            ),
            remote: true,
            can_allow_terminal: true,
            needs_presence: true,
            allowed: false,
            expires_in_ms: 1,
        }
    }

    fn item(id: &str, title: &str) -> CliCandidate {
        CliCandidate {
            id: id.into(),
            kind: "secure_note".into(),
            title: title.into(),
            field_name: Some("Door PIN".into()),
            field_hidden: true,
        }
    }

    #[test]
    fn a_request_names_the_item_field_terminal_and_program() {
        let event = asking(vec![item("a", "Harbor\u{202e}\nshed")]);
        assert_eq!(title(&event), "A terminal wants a hidden field of an item");
        let text = describe(&event);
        for part in [
            "Sesame prints this hidden value in the terminal.",
            "Item: Harbor shed, secure note",
            "Field: Door PIN, a hidden value, asked for as pin",
            "Terminal: pts/3. The program calls itself fish.",
            "remote login",
        ] {
            assert!(text.contains(part), "{part} is missing from {text}");
        }
        assert_eq!(text.lines().count(), 5);
        assert_eq!(choices(&event), [("Allow once".into(), Some("a".into()))]);
    }

    #[test]
    fn several_matches_stay_separate_choices() {
        let event = asking(vec![item("a", "Harbor"), item("b", "Harbor")]);
        let options = choices(&event);
        assert_eq!(options.len(), 2);
        assert_eq!(options[1].1.as_deref(), Some("b"));
        assert!(options[0].0.starts_with("Harbor · Secure note · Door PIN"));
    }

    #[test]
    fn a_missing_item_or_field_says_nothing_is_sent() {
        let mut event = asking(Vec::new());
        event.not_found = Some("Boat".into());
        assert!(describe(&event).starts_with("No item is named Boat"));
        event.not_found = None;
        event.missing_field = true;
        assert!(title(&event).contains("does not have"));
        assert!(describe(&event).contains("Field: pin"));
    }

    #[test]
    fn time_left_rounds_to_whole_units() {
        assert_eq!(time_left(299_000), "4 minutes");
        assert_eq!(time_left(60_000), "1 minute");
        assert_eq!(time_left(900), "1 second");
    }
}
