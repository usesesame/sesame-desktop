use crate::{
    activity::short_date,
    host::HostCore,
    services::{local_time, when},
};
use sesame_app::application::{
    browser_fill::{BrowserFillCandidate, PasskeyCandidate, is_control_or_format},
    browser_fill_broker::ApprovalEvent,
    release_record::{ReleaseRecordHint, release_record_hint_in_state},
};
use sesame_core::unix_timestamp;
use sesame_native_ui::approval::{Choice, Entry};
use sesame_native_ui::backend::RecordKind;

pub(crate) struct Prompt {
    pub title: String,
    pub detail: String,
    pub origin: String,
    pub caution: String,
    pub choices: Vec<Choice>,
    pub ids: Vec<Option<String>>,
    pub entry: Option<Entry>,
    pub extra: Option<&'static str>,
    pub verify: bool,
}

fn date(at: u64) -> String {
    local_time(at)
        .zip(local_time(unix_timestamp()))
        .map(|(at, now)| short_date(at, now))
        .unwrap_or_else(|| "an unknown date".into())
}

fn times(count: u32) -> String {
    if count == 1 {
        "1 time".into()
    } else {
        format!("{count} times")
    }
}

fn history(hint: Option<&ReleaseRecordHint>, id: &str) -> String {
    let Some(hint) = hint.filter(|hint| !hint.incomplete) else {
        return String::new();
    };
    let Some(item) = hint.items.iter().find(|item| item.item_id == id) else {
        return String::new();
    };
    match item.last_released_at.filter(|_| item.released_here > 0) {
        Some(last) => format!(
            "Filled here {}, last on {}",
            times(item.released_here),
            date(last)
        ),
        None => format!(
            "No record of filling this here since {}",
            date(hint.record_since)
        ),
    }
}

fn caution(hint: Option<&ReleaseRecordHint>) -> String {
    let Some(hint) = hint else {
        return String::new();
    };
    let mut lines = Vec::new();
    if hint.incomplete {
        lines.push(
            "The activity record is incomplete, so Sesame cannot say how often this was filled here."
                .to_string(),
        );
    }
    if let Some(last) = hint.last_denied_at {
        match hint.denied_recently {
            0 => {}
            1 => lines.push(format!(
                "You denied a request from this site on {}.",
                date(last)
            )),
            count => lines.push(format!(
                "You denied {count} requests from this site in the last two weeks, most recently on {}.",
                date(last)
            )),
        }
    }
    lines.join("\n")
}

fn matched(kind: &str, saved: &str) -> String {
    match kind {
        "site" => format!("Matched by site. Saved for {saved}"),
        "wwwAlias" => format!("Saved for {saved}, treated as the same site"),
        _ => String::new(),
    }
}

fn joined(first: String, second: String) -> String {
    match (first.is_empty(), second.is_empty()) {
        (_, true) => first,
        (true, _) => second,
        _ => format!("{first}\n{second}"),
    }
}

fn account(row: &BrowserFillCandidate) -> String {
    [&row.username, &row.email]
        .into_iter()
        .find(|name| !name.is_empty())
        .cloned()
        .unwrap_or_else(|| "No username saved".into())
}

fn passkey_age(candidate: &PasskeyCandidate, all: &[PasskeyCandidate]) -> String {
    let same_account = all
        .iter()
        .filter(|other| other.username == candidate.username)
        .count();
    match candidate.created_at.filter(|_| same_account > 1) {
        Some(at) => format!("Created {}", when(at)),
        None => String::new(),
    }
}

fn logins(
    rows: &[BrowserFillCandidate],
    action: &'static str,
    note: impl Fn(&BrowserFillCandidate) -> String,
) -> (Vec<Choice>, Vec<Option<String>>) {
    rows.iter()
        .map(|row| {
            (
                Choice {
                    kind: RecordKind::Login,
                    label: row.title.clone(),
                    detail: account(row),
                    note: joined(matched(row.match_kind, &row.saved_origin), note(row)),
                    action,
                },
                Some(row.id.clone()),
            )
        })
        .unzip()
}

fn field_label(key: &str) -> &str {
    match key {
        "cardholderName" => "cardholder name",
        "number" => "card number",
        "expiryMonth" => "expiry month",
        "expiryYear" => "expiry year",
        "securityCode" => "security code",
        "fullName" => "name",
        "email" => "email",
        "phone" => "phone",
        "addressLine1" => "address",
        "addressLine2" => "second address line",
        "city" => "city",
        "region" => "region",
        "postalCode" => "postal code",
        "country" => "country",
        other => other,
    }
}

fn requested(fields: &[String]) -> String {
    fields
        .iter()
        .map(|field| field_label(field))
        .collect::<Vec<_>>()
        .join(", ")
}

fn visible(name: &str) -> String {
    name.chars()
        .filter(|&letter| !is_control_or_format(letter))
        .collect::<String>()
        .trim()
        .into()
}

impl HostCore {
    pub(crate) fn browser_prompt(&self, id: &str, event: &ApprovalEvent) -> Prompt {
        let hint = release_record_hint_in_state(&self.state, &self.approvals, id, unix_timestamp())
            .ok()
            .flatten();
        describe(event, hint.as_ref())
    }
}

fn describe(event: &ApprovalEvent, hint: Option<&ReleaseRecordHint>) -> Prompt {
    let mut prompt = Prompt {
        title: String::new(),
        detail: String::new(),
        origin: String::new(),
        caution: String::new(),
        choices: Vec::new(),
        ids: Vec::new(),
        entry: None,
        extra: None,
        verify: false,
    };
    match event {
        ApprovalEvent::Fill(e) => {
            prompt.title = "Fill a login?".into();
            prompt.detail = "Sesame fills the fields and does not submit the form.".into();
            prompt.origin = e.origin.clone();
            prompt.caution = caution(hint);
            (prompt.choices, prompt.ids) =
                logins(&e.candidates, "Fill login", |row| history(hint, &row.id));
            if let [only] = e.candidates.as_slice()
                && !only.title.trim().is_empty()
            {
                prompt.title = format!("Fill {}?", only.title);
            }
        }
        ApprovalEvent::Change(e) => {
            prompt.title = format!("Change the password for {}?", e.hostname);
            prompt.detail =
                "Sesame fills your current password and saves a new one. The old one stays in history."
                    .into();
            prompt.origin = e.origin.clone();
            (prompt.choices, prompt.ids) = logins(&e.candidates, "Change password", |row| {
                if e.unconfirmed.contains(&row.id) {
                    "An earlier change is not confirmed. The site may still have the older password."
                        .into()
                } else {
                    String::new()
                }
            });
        }
        ApprovalEvent::Create(e) => {
            prompt.title = format!("Create a login for {}?", e.hostname);
            prompt.detail = "Sesame makes a password, fills it in and saves the new login.".into();
            prompt.origin = e.origin.clone();
            prompt.choices = vec!["Create login".to_string().into()];
            prompt.ids = vec![None];
            if e.allow_username {
                let suggestions: Vec<_> = e.suggestions.iter().map(|name| visible(name)).collect();
                prompt.entry = Some(Entry {
                    label: "Email or username",
                    hint: "Leave blank to fill the password only",
                    value: suggestions.first().cloned().unwrap_or_default(),
                    suggestions,
                });
            }
        }
        ApprovalEvent::Passkey(e) => {
            prompt.title = if e.creating {
                format!("Create a passkey for {}?", e.hostname)
            } else {
                format!("Sign in to {}?", e.hostname)
            };
            prompt.detail = if e.creating {
                "Sesame saves the passkey in the login you choose."
            } else {
                "Sesame signs in with your passkey."
            }
            .into();
            prompt.origin = e.origin.clone();
            prompt.caution = caution(hint);
            prompt.verify = e.verify;
            (prompt.choices, prompt.ids) = e
                .candidates
                .iter()
                .map(|candidate| {
                    (
                        Choice {
                            kind: RecordKind::Login,
                            label: candidate.title.clone(),
                            detail: if candidate.username.is_empty() {
                                "No username saved".into()
                            } else {
                                candidate.username.clone()
                            },
                            note: passkey_age(candidate, &e.candidates),
                            action: if e.creating {
                                "Create passkey"
                            } else {
                                "Sign in"
                            },
                        },
                        Some(candidate.id.clone()),
                    )
                })
                .unzip();
        }
        ApprovalEvent::Save(e) => {
            let update = e.kind == "update";
            prompt.title = if update {
                "Update this login?"
            } else {
                "Save this login?"
            }
            .into();
            prompt.detail = if update {
                format!("Sesame noticed a changed password for {}.", e.hostname)
            } else {
                format!("Sesame noticed a new sign-in for {}.", e.hostname)
            };
            prompt.origin = e.origin.clone();
            prompt.extra = Some("Never for this site");
            if update {
                (prompt.choices, prompt.ids) =
                    logins(&e.candidates, "Update login", |_| String::new());
            } else {
                prompt.choices = vec![Choice {
                    kind: RecordKind::Login,
                    label: e.title.clone(),
                    detail: if e.username.is_empty() {
                        "No username captured".into()
                    } else {
                        e.username.clone()
                    },
                    note: String::new(),
                    action: "Save login",
                }];
                prompt.ids = vec![None];
            }
        }
        ApprovalEvent::Card(e) => {
            prompt.title = "Fill a card?".into();
            prompt.detail = format!("The page asks for: {}.", requested(&e.requested_fields));
            prompt.origin = e.origin.clone();
            prompt.caution = caution(hint);
            (prompt.choices, prompt.ids) = e
                .candidates
                .iter()
                .map(|card| {
                    let brand = if card.brand().is_empty() {
                        "Card"
                    } else {
                        card.brand()
                    };
                    (
                        Choice {
                            kind: RecordKind::Card,
                            label: card.title().into(),
                            detail: if card.last_four.is_empty() {
                                brand.into()
                            } else {
                                format!("{brand} ending in {}", card.last_four)
                            },
                            note: history(hint, &card.id),
                            action: "Fill card",
                        },
                        Some(card.id.clone()),
                    )
                })
                .unzip();
        }
        ApprovalEvent::Identity(e) => {
            prompt.title = "Fill your details?".into();
            prompt.detail = format!("The page asks for: {}.", requested(&e.requested_fields));
            prompt.origin = e.origin.clone();
            prompt.caution = caution(hint);
            (prompt.choices, prompt.ids) = e
                .candidates
                .iter()
                .map(|identity| {
                    (
                        Choice {
                            kind: RecordKind::Identity,
                            label: identity.label.clone(),
                            detail: String::new(),
                            note: history(hint, &identity.id),
                            action: "Fill identity",
                        },
                        Some(identity.id.clone()),
                    )
                })
                .unzip();
        }
        ApprovalEvent::Totp(e) => {
            prompt.title = "Fill a one-time code?".into();
            prompt.detail = "Sesame puts the code into the page and does not copy it.".into();
            prompt.origin = e.origin.clone();
            prompt.caution = caution(hint);
            (prompt.choices, prompt.ids) = e
                .candidates
                .iter()
                .map(|row| {
                    (
                        Choice {
                            kind: RecordKind::Login,
                            label: if row.title.is_empty() {
                                row.username.clone()
                            } else {
                                row.title.clone()
                            },
                            detail: row.username.clone(),
                            note: joined(
                                matched(row.match_kind, &row.saved_origin),
                                history(hint, &row.id),
                            ),
                            action: "Fill code",
                        },
                        Some(row.id.clone()),
                    )
                })
                .unzip();
        }
    }
    prompt
}

#[cfg(test)]
mod tests {
    use super::*;
    use sesame_app::application::{
        browser_fill::{
            BrowserChangeRequestEvent, BrowserIdentityRequestEvent, BrowserSaveRequestEvent,
            IdentityFillCandidate,
        },
        release_record::ReleaseItemHint,
    };

    fn login(kind: &'static str) -> BrowserFillCandidate {
        BrowserFillCandidate {
            id: "one".into(),
            title: "Orchard".into(),
            username: String::new(),
            email: "reader@example.invalid".into(),
            saved_origin: "https://www.orchard.example".into(),
            match_kind: kind,
        }
    }

    fn hint(used: u32) -> ReleaseRecordHint {
        ReleaseRecordHint {
            approval_id: "ask".into(),
            host: "orchard.example".into(),
            items: vec![ReleaseItemHint {
                item_id: "one".into(),
                released_here: used,
                last_released_at: (used > 0).then_some(1_700_000_000),
            }],
            record_since: 1_600_000_000,
            incomplete: false,
            denied_recently: 0,
            last_denied_at: None,
        }
    }

    #[test]
    fn a_prompt_names_the_match_and_the_unconfirmed_change() {
        let prompt = describe(
            &ApprovalEvent::Change(BrowserChangeRequestEvent {
                approval_id: "ask".into(),
                origin: "https://orchard.example".into(),
                hostname: "orchard.example".into(),
                candidates: vec![login("site"), login("wwwAlias"), login("exact")],
                unconfirmed: vec!["one".into()],
                expires_in_seconds: 30,
                expires_at_unix_ms: 0,
            }),
            None,
        );
        assert_eq!(prompt.title, "Change the password for orchard.example?");
        let notes: Vec<_> = prompt.choices.iter().map(|row| row.note.as_str()).collect();
        assert!(notes[0].starts_with("Matched by site. Saved for https://www.orchard.example\n"));
        assert!(notes[1].contains("treated as the same site"));
        assert_eq!(
            notes[2],
            "An earlier change is not confirmed. The site may still have the older password."
        );
        assert!(
            prompt
                .choices
                .iter()
                .all(|row| row.detail == "reader@example.invalid")
        );
    }

    #[test]
    fn a_prompt_never_guesses_past_use_from_an_incomplete_record() {
        let ask = |hint: &ReleaseRecordHint| {
            describe(
                &ApprovalEvent::Identity(BrowserIdentityRequestEvent {
                    approval_id: "ask".into(),
                    origin: "https://orchard.example".into(),
                    hostname: "orchard.example".into(),
                    requested_fields: vec!["fullName".into(), "addressLine2".into()],
                    candidates: vec![IdentityFillCandidate {
                        id: "one".into(),
                        label: "Home".into(),
                    }],
                    expires_in_seconds: 30,
                    expires_at_unix_ms: 0,
                }),
                Some(hint),
            )
        };
        let mut record = hint(2);
        let prompt = ask(&record);
        assert_eq!(
            prompt.detail,
            "The page asks for: name, second address line."
        );
        assert!(prompt.choices[0].note.starts_with("Filled here 2 times"));
        assert!(prompt.caution.is_empty());
        record.incomplete = true;
        record.denied_recently = 3;
        record.last_denied_at = Some(1_700_000_000);
        let prompt = ask(&record);
        assert!(prompt.choices[0].note.is_empty());
        assert!(prompt.caution.contains("incomplete"));
        assert!(prompt.caution.contains("You denied 3 requests"));
        assert!(
            ask(&hint(0)).choices[0]
                .note
                .starts_with("No record of filling this here")
        );
    }

    #[test]
    fn only_a_save_offers_to_skip_the_site() {
        let save = |kind| {
            describe(
                &ApprovalEvent::Save(BrowserSaveRequestEvent {
                    approval_id: "ask".into(),
                    origin: "https://orchard.example".into(),
                    hostname: "orchard.example".into(),
                    kind,
                    title: "Orchard".into(),
                    username: String::new(),
                    candidates: vec![login("exact")],
                    expires_in_seconds: 30,
                    expires_at_unix_ms: 0,
                }),
                None,
            )
        };
        let new = save("new");
        assert_eq!(new.title, "Save this login?");
        assert_eq!(new.choices[0].detail, "No username captured");
        assert_eq!(new.ids, [None]);
        let update = save("update");
        assert_eq!(update.title, "Update this login?");
        assert_eq!(update.ids, [Some("one".into())]);
        assert!(new.extra.is_some() && update.extra.is_some());
    }
}
