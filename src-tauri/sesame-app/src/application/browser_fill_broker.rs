use std::{
    collections::{HashSet, VecDeque},
    sync::{
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use zeroize::Zeroize;

use super::approval_slot::{ApprovalSlot, SlotClaim};
use crate::vault::random_id;
use crate::vault::release_record::Outcome;

use super::browser_fill::{
    ApprovalDecision, ApprovalKind, BrowserCardRequestEvent, BrowserChangeRequestEvent,
    BrowserCreateRequestEvent, BrowserFillCandidate, BrowserFillRequestEvent,
    BrowserIdentityRequestEvent, BrowserPasskeyRequestEvent, BrowserSaveRequestEvent,
    BrowserTotpRequestEvent, NormalizedOrigin, SaveKind, SavePayload, APPROVAL_TOO_SOON,
};

pub const APPROVAL_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) const APPROVAL_FOCUS_DELAY: Duration = Duration::from_millis(750);
pub(super) const ACTIVATE_MIN_INTERVAL: Duration = Duration::from_secs(5);
const REPLAY_CACHE_SIZE: usize = 128;

pub trait Clock: Send + Sync {
    fn now(&self) -> Instant;
}

struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

pub(super) struct FocusDelay {
    clock: Arc<dyn Clock>,
    focused_since: Option<Instant>,
    shown_at: Option<Instant>,
}

impl Default for FocusDelay {
    fn default() -> Self {
        Self::new(Arc::new(SystemClock))
    }
}

impl FocusDelay {
    pub(super) fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            focused_since: None,
            shown_at: None,
        }
    }

    pub(super) fn window_focus_changed(&mut self, focused: bool) {
        if !focused {
            self.focused_since = None;
        } else if self.focused_since.is_none() {
            self.focused_since = Some(self.clock.now());
        }
    }

    pub(super) fn approval_shown(&mut self) {
        self.shown_at = Some(self.clock.now());
    }

    pub(super) fn remaining(&self) -> Duration {
        let Some(focused_since) = self.focused_since else {
            return APPROVAL_FOCUS_DELAY;
        };
        let counted_from = self
            .shown_at
            .map_or(focused_since, |shown_at| shown_at.max(focused_since));
        APPROVAL_FOCUS_DELAY
            .saturating_sub(self.clock.now().saturating_duration_since(counted_from))
    }

    pub(super) fn is_ready(&self) -> bool {
        self.remaining().is_zero()
    }
}

pub const APPROVAL_BUSY: &str = "approvalBusy";
pub const APPROVAL_NOT_CONFIRMED: &str = "approvalNotConfirmed";
pub const NATIVE_PROMPTS_PER_APPROVAL: u8 = 3;
const PROMPT_TEXT_LIMIT: usize = 120;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmedChoice {
    Selected(String),
    Create(Option<String>),
    Save(Option<String>),
}

impl ConfirmedChoice {
    fn selected(&self) -> Option<&str> {
        match self {
            Self::Selected(id) => Some(id),
            Self::Save(id) => id.as_deref(),
            Self::Create(_) => None,
        }
    }

    fn create_username(&self) -> Option<&str> {
        match self {
            Self::Create(username) => username.as_deref(),
            _ => None,
        }
    }

    fn allows(&self, decision: &ApprovalDecision) -> bool {
        match (self, decision) {
            (Self::Selected(confirmed), ApprovalDecision::Selected(decided)) => {
                confirmed == decided
            }
            (Self::Create(confirmed), ApprovalDecision::Create(decided)) => confirmed == decided,
            (Self::Save(_), ApprovalDecision::Saved) => true,
            _ => false,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_decision(decision: &ApprovalDecision) -> Option<Self> {
        match decision {
            ApprovalDecision::Selected(id) => Some(Self::Selected(id.clone())),
            ApprovalDecision::Create(username) => Some(Self::Create(username.clone())),
            ApprovalDecision::Saved => Some(Self::Save(None)),
            _ => None,
        }
    }
}

pub struct NativeConfirmation<'a> {
    state: &'a BrowserFillState,
    approval_id: String,
    choice: ConfirmedChoice,
    last_prompt: bool,
}

impl NativeConfirmation<'_> {
    pub fn is_last_prompt(&self) -> bool {
        self.last_prompt
    }

    pub fn confirm(self) -> bool {
        let Ok(mut inner) = self.state.inner.lock() else {
            return false;
        };
        let still_pending = inner.pending.as_ref().is_some_and(|pending| {
            pending.approval_id == self.approval_id && pending.deadline > Instant::now()
        });
        if still_pending && inner.confirming.as_deref() == Some(self.approval_id.as_str()) {
            inner.confirmed = Some((self.approval_id.clone(), self.choice.clone()));
            true
        } else {
            false
        }
    }
}

impl Drop for NativeConfirmation<'_> {
    fn drop(&mut self) {
        if let Ok(mut inner) = self.state.inner.lock() {
            if inner.confirming.as_deref() == Some(self.approval_id.as_str()) {
                inner.confirming = None;
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativePrompt {
    pub title: String,
    pub message: String,
    pub action: String,
}

pub fn prompt_text(value: &str) -> String {
    prompt_text_with_limit(value, PROMPT_TEXT_LIMIT)
}

fn prompt_text_with_limit(value: &str, limit: usize) -> String {
    let cleaned: String = value
        .chars()
        .map(|character| {
            if character.is_control() || is_invisible_format(character) {
                ' '
            } else {
                character
            }
        })
        .collect();
    let trimmed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.chars().count() > limit {
        let mut short: String = trimmed.chars().take(limit).collect();
        short.push('…');
        short
    } else {
        trimmed
    }
}

fn is_invisible_format(character: char) -> bool {
    matches!(
        character,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

fn listed(fields: &[String]) -> String {
    fields
        .iter()
        .map(|field| prompt_text(field))
        .filter(|field| !field.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn prompt_host(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .filter(|character| !character.is_control() && !is_invisible_format(*character))
        .filter(|character| !character.is_whitespace())
        .collect();
    let count = cleaned.chars().count();
    if count > 253 {
        let tail: String = cleaned.chars().skip(count - 253).collect();
        format!("…{tail}")
    } else {
        cleaned
    }
}

fn saved_elsewhere(match_kind: &str, saved_origin: &str) -> String {
    if match_kind == "exact" {
        return String::new();
    }
    format!(
        " This login was saved for {}, not for this exact address.",
        prompt_host(saved_origin)
    )
}

fn named(title: &str, username: &str) -> String {
    let title = prompt_text(title);
    let username = prompt_text(username);
    match (title.is_empty(), username.is_empty()) {
        (false, false) => format!("{title} as {username}"),
        (false, true) => title,
        (true, false) => username,
        (true, true) => "an untitled login".to_string(),
    }
}

impl NativePrompt {
    fn new(title: &str, message: String, action: &str) -> Self {
        Self {
            title: title.to_string(),
            message,
            action: action.to_string(),
        }
    }

    pub fn for_device_pairing(label: &str) -> Self {
        Self::new(
            "Add a device to Sync",
            format!(
                "Add {} to this synced vault? It gets the vault key and can open every item. Add it only if you typed this code on it yourself.",
                prompt_text(label)
            ),
            "Add device",
        )
    }

    pub fn for_request(event: &ApprovalEvent, selected: Option<&str>) -> Option<Self> {
        Self::for_request_with_username(event, selected, None)
    }

    pub fn for_request_with_username(
        event: &ApprovalEvent,
        selected: Option<&str>,
        create_username: Option<&str>,
    ) -> Option<Self> {
        match event {
            ApprovalEvent::Fill(event) => {
                let login = event
                    .candidates
                    .iter()
                    .find(|login| Some(login.id.as_str()) == selected)?;
                let message = format!(
                    "Fill {} on {}? Sesame gives the browser this login's password.{}",
                    named(&login.title, &login.username),
                    prompt_host(&event.hostname),
                    saved_elsewhere(login.match_kind, &login.saved_origin)
                );
                Some(Self::new("Fill a login", message, "Fill"))
            }
            ApprovalEvent::Totp(event) => {
                let login = event
                    .candidates
                    .iter()
                    .find(|login| Some(login.id.as_str()) == selected)?;
                Some(Self::new(
                    "Fill a one-time code",
                    format!(
                        "Fill the one-time code for {} on {}?{}",
                        named(&login.title, &login.username),
                        prompt_host(&event.hostname),
                        saved_elsewhere(login.match_kind, &login.saved_origin)
                    ),
                    "Fill code",
                ))
            }
            ApprovalEvent::Identity(event) => {
                let identity = event
                    .candidates
                    .iter()
                    .find(|identity| Some(identity.id.as_str()) == selected)?;
                Some(Self::new(
                    "Fill an identity",
                    format!(
                        "Fill the identity {} on {}? The page asks for these fields: {}.",
                        prompt_text(&identity.label),
                        prompt_host(&event.hostname),
                        listed(&event.requested_fields)
                    ),
                    "Fill",
                ))
            }
            ApprovalEvent::Card(event) => {
                let card = event
                    .candidates
                    .iter()
                    .find(|card| Some(card.id.as_str()) == selected)?;
                Some(Self::new(
                    "Fill a card",
                    format!(
                        "Fill the card {} ending in {} on {}? The page asks for these fields: {}.",
                        prompt_text(card.title()),
                        prompt_text(&card.last_four),
                        prompt_host(&event.hostname),
                        listed(&event.requested_fields)
                    ),
                    "Fill card",
                ))
            }
            ApprovalEvent::Change(event) => {
                let login = event
                    .candidates
                    .iter()
                    .find(|login| Some(login.id.as_str()) == selected)?;
                let message = format!(
                    "Change the saved password of {} for {}? Sesame gives the browser the current password and a new one, and keeps the current one in history.{}",
                    named(&login.title, &login.username),
                    prompt_host(&event.hostname),
                    saved_elsewhere(login.match_kind, &login.saved_origin)
                );
                Some(Self::new("Change a saved password", message, "Change"))
            }
            ApprovalEvent::Create(event) => {
                let host = prompt_host(&event.hostname);
                let username = create_username.map(prompt_text).unwrap_or_default();
                if username.is_empty() {
                    Some(Self::new(
                        "Create a password",
                        format!(
                            "Create and save a new password for {host}? Sesame gives it to the browser."
                        ),
                        "Create",
                    ))
                } else {
                    Some(Self::new(
                        "Create a login",
                        format!(
                            "Create and save a new login for {host} as {username}? Sesame gives the email or username and password to the browser."
                        ),
                        "Create",
                    ))
                }
            }
            ApprovalEvent::Passkey(event) => {
                let chosen = event
                    .candidates
                    .iter()
                    .find(|candidate| Some(candidate.id.as_str()) == selected)?;
                let host = prompt_host(&event.hostname);
                Some(if !event.creating {
                    Self::new(
                        "Use a passkey",
                        format!(
                            "Sign in to {host} with the passkey in {}?",
                            named(&chosen.title, &chosen.username)
                        ),
                        "Sign in",
                    )
                } else if chosen.id == super::passkeys::NEW_LOGIN {
                    Self::new(
                        "Create a passkey",
                        format!("Create a passkey for {host} and save it in a new login?"),
                        "Create",
                    )
                } else {
                    Self::new(
                        "Create a passkey",
                        format!(
                            "Create a passkey for {host} and save it in {}?",
                            named(&chosen.title, &chosen.username)
                        ),
                        "Create",
                    )
                })
            }
            ApprovalEvent::Save(event) => {
                let host = prompt_host(&event.hostname);
                match selected {
                    Some(id) => {
                        let login = event.candidates.iter().find(|login| login.id == id)?;
                        Some(Self::new(
                            "Replace a saved password",
                            format!(
                                "Replace the saved password of {} with the one from {}?{}",
                                named(&login.title, &login.username),
                                host,
                                saved_elsewhere(login.match_kind, &login.saved_origin)
                            ),
                            "Replace",
                        ))
                    }
                    None if event.kind == "update" => None,
                    None => {
                        let username = prompt_text(&event.username);
                        let title = prompt_text_with_limit(&event.title, 160);
                        Some(Self::new(
                            "Save a login",
                            if username.is_empty() {
                                format!("Save a new login for {host} named \"{title}\"?")
                            } else {
                                format!("Save a new login for {host} named \"{title}\" with the username {username}?")
                            },
                            "Save",
                        ))
                    }
                }
            }
        }
    }
}

pub enum ApprovalRequest {
    Fill {
        candidate_ids: HashSet<String>,
    },
    Save {
        kind: SaveKind,
        title: String,
        username: String,
        password: zeroize::Zeroizing<String>,
        candidates: Vec<BrowserFillCandidate>,
    },
    Identity {
        candidate_ids: HashSet<String>,
    },
    Card {
        candidate_ids: HashSet<String>,
    },
    Totp {
        candidate_ids: HashSet<String>,
    },
    Change {
        candidate_ids: HashSet<String>,
    },
    Create,
    Passkey {
        creating: bool,
        candidate_ids: HashSet<String>,
    },
}

impl ApprovalRequest {
    fn offers(&self, id: &str) -> bool {
        match self {
            Self::Fill { candidate_ids }
            | Self::Identity { candidate_ids }
            | Self::Card { candidate_ids }
            | Self::Totp { candidate_ids }
            | Self::Change { candidate_ids }
            | Self::Passkey { candidate_ids, .. } => candidate_ids.contains(id),
            Self::Save { .. } | Self::Create => false,
        }
    }
}

#[derive(Clone)]
pub enum ApprovalEvent {
    Fill(BrowserFillRequestEvent),
    Save(BrowserSaveRequestEvent),
    Identity(BrowserIdentityRequestEvent),
    Card(BrowserCardRequestEvent),
    Totp(BrowserTotpRequestEvent),
    Change(BrowserChangeRequestEvent),
    Create(BrowserCreateRequestEvent),
    Passkey(BrowserPasskeyRequestEvent),
}

struct PendingApproval {
    approval_id: String,
    request_id: String,
    origin: NormalizedOrigin,
    session_epoch: u64,
    request: ApprovalRequest,
    request_event: Option<ApprovalEvent>,
    deadline: Instant,
    sender: SyncSender<ApprovalDecision>,
    native_prompts: u8,
    _slot: SlotClaim,
}

impl Drop for PendingApproval {
    fn drop(&mut self) {
        if let ApprovalRequest::Save {
            title,
            username,
            password,
            ..
        } = &mut self.request
        {
            title.zeroize();
            username.zeroize();
            password.zeroize();
        }
    }
}

#[derive(Default)]
struct FillInner {
    pending: Option<PendingApproval>,
    unlock_wait: Option<(u64, String)>,
    next_unlock_wait_id: u64,
    recent_request_ids: VecDeque<String>,
    last_activation: Option<Instant>,
    focus: FocusDelay,
    marked: Option<(String, Outcome)>,
    confirming: Option<String>,
    confirmed: Option<(String, ConfirmedChoice)>,
}

#[derive(Default)]
pub struct BrowserFillState {
    inner: Mutex<FillInner>,
    slot: ApprovalSlot,
}

impl BrowserFillState {
    pub fn sharing(slot: ApprovalSlot) -> Self {
        Self {
            inner: Mutex::default(),
            slot,
        }
    }

    #[cfg(test)]
    pub fn with_clock(clock: Arc<dyn Clock>) -> Self {
        Self {
            inner: Mutex::new(FillInner {
                focus: FocusDelay::new(clock),
                ..FillInner::default()
            }),
            slot: ApprovalSlot::default(),
        }
    }

    pub fn window_focus_changed(&self, focused: bool) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.focus.window_focus_changed(focused);
        }
    }

    pub fn approval_wait(&self) -> Duration {
        self.inner
            .lock()
            .map_or(APPROVAL_FOCUS_DELAY, |inner| inner.focus.remaining())
    }

    pub fn require_ready(&self, approval_id: &str) -> Result<(), &'static str> {
        let inner = self.inner.lock().map_err(|_| "approvalUnavailable")?;
        let bound = inner
            .pending
            .as_ref()
            .is_some_and(|pending| pending.approval_id == approval_id);
        if bound && !inner.focus.is_ready() {
            return Err(APPROVAL_TOO_SOON);
        }
        Ok(())
    }

    pub(super) fn begin_lookup(
        &self,
        request_id: &str,
    ) -> Result<std::sync::MutexGuard<'_, ()>, Outcome> {
        if let Some(lookup) = self.slot.begin_lookup() {
            return Ok(lookup);
        }
        let mut inner = self.inner.lock().map_err(|_| Outcome::Busy)?;
        Self::note_request_id(&mut inner, request_id).map_err(|_| Outcome::Replayed)?;
        Err(Outcome::Busy)
    }

    pub fn cancel_pending(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            if let Some(pending) = inner.pending.take() {
                inner.marked = Some((pending.approval_id.clone(), Outcome::Withdrawn));
                let _ = pending.sender.send(ApprovalDecision::Denied);
            }
        }
    }

    pub fn pending_subject(
        &self,
        approval_id: &str,
    ) -> Option<(NormalizedOrigin, ApprovalKind, Vec<String>)> {
        let inner = self.inner.lock().ok()?;
        let pending = inner.pending.as_ref()?;
        if pending.approval_id != approval_id || pending.deadline <= Instant::now() {
            return None;
        }
        let (kind, mut ids): (ApprovalKind, Vec<String>) = match &pending.request {
            ApprovalRequest::Fill { candidate_ids } => {
                (ApprovalKind::Fill, candidate_ids.iter().cloned().collect())
            }
            ApprovalRequest::Identity { candidate_ids } => (
                ApprovalKind::Identity,
                candidate_ids.iter().cloned().collect(),
            ),
            ApprovalRequest::Card { candidate_ids } => {
                (ApprovalKind::Card, candidate_ids.iter().cloned().collect())
            }
            ApprovalRequest::Totp { candidate_ids } => {
                (ApprovalKind::Totp, candidate_ids.iter().cloned().collect())
            }
            ApprovalRequest::Change { candidate_ids } => (
                ApprovalKind::Change,
                candidate_ids.iter().cloned().collect(),
            ),
            ApprovalRequest::Create => (ApprovalKind::Create, Vec::new()),
            ApprovalRequest::Passkey {
                creating,
                candidate_ids,
            } => (
                if *creating {
                    ApprovalKind::PasskeyCreate
                } else {
                    ApprovalKind::PasskeyUse
                },
                candidate_ids.iter().cloned().collect(),
            ),
            ApprovalRequest::Save { candidates, .. } => (
                ApprovalKind::Save,
                candidates
                    .iter()
                    .map(|candidate| candidate.id.clone())
                    .collect(),
            ),
        };
        ids.sort();
        Some((pending.origin.clone(), kind, ids))
    }

    pub fn mark_outcome(&self, approval_id: &str, outcome: Outcome) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.marked = Some((approval_id.to_string(), outcome));
        }
    }

    pub fn take_marked_outcome(&self, approval_id: &str) -> Option<Outcome> {
        let mut inner = self.inner.lock().ok()?;
        match inner.marked.take() {
            Some((marked, outcome)) if marked == approval_id => Some(outcome),
            other => {
                inner.marked = other;
                None
            }
        }
    }

    #[cfg(test)]
    pub fn expire_pending(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            if let Some(pending) = inner.pending.as_mut() {
                pending.deadline = Instant::now() - Duration::from_secs(1);
            }
        }
    }

    pub fn note_activation(&self, now: Instant) -> bool {
        let Ok(mut inner) = self.inner.lock() else {
            return false;
        };
        if inner
            .last_activation
            .is_some_and(|last| now.duration_since(last) < ACTIVATE_MIN_INTERVAL)
        {
            return false;
        }
        inner.last_activation = Some(now);
        true
    }

    pub fn begin_unlock_wait(&self, hostname: String) -> Option<u64> {
        let mut inner = self.inner.lock().ok()?;
        if inner.unlock_wait.is_some() {
            return None;
        }
        inner.next_unlock_wait_id = inner.next_unlock_wait_id.wrapping_add(1);
        let id = inner.next_unlock_wait_id;
        inner.unlock_wait = Some((id, hostname));
        Some(id)
    }

    pub fn end_unlock_wait(&self, id: u64) {
        if let Ok(mut inner) = self.inner.lock() {
            if inner
                .unlock_wait
                .as_ref()
                .is_some_and(|(current, _)| *current == id)
            {
                inner.unlock_wait = None;
            }
        }
    }

    pub fn pending_unlock_hostname(&self) -> Option<String> {
        self.inner
            .lock()
            .ok()?
            .unlock_wait
            .as_ref()
            .map(|(_, hostname)| hostname.clone())
    }

    fn note_request_id(inner: &mut FillInner, request_id: &str) -> Result<(), &'static str> {
        if inner
            .recent_request_ids
            .iter()
            .any(|recent| recent == request_id)
        {
            return Err("staleRequest");
        }
        inner.recent_request_ids.push_back(request_id.to_string());
        while inner.recent_request_ids.len() > REPLAY_CACHE_SIZE {
            inner.recent_request_ids.pop_front();
        }
        Ok(())
    }

    pub fn begin(
        &self,
        request_id: &str,
        origin: NormalizedOrigin,
        session_epoch: u64,
        request: ApprovalRequest,
    ) -> Result<(String, Instant, Receiver<ApprovalDecision>), &'static str> {
        let mut inner = self.inner.lock().map_err(|_| "approvalUnavailable")?;
        Self::note_request_id(&mut inner, request_id)?;
        if inner.pending.is_some() {
            return Err("approvalUnavailable");
        }
        let claim = self.slot.claim_for_browser().ok_or("approvalUnavailable")?;
        let approval_id = random_id();
        inner.focus.approval_shown();
        let (sender, receiver) = mpsc::sync_channel(1);
        let deadline = Instant::now() + APPROVAL_TIMEOUT;
        inner.pending = Some(PendingApproval {
            approval_id: approval_id.clone(),
            request_id: request_id.to_string(),
            origin,
            session_epoch,
            request,
            request_event: None,
            deadline,
            sender,
            native_prompts: 0,
            _slot: claim,
        });
        Ok((approval_id, deadline, receiver))
    }

    fn pending_event<T>(&self, pick: impl FnOnce(&ApprovalEvent) -> Option<T>) -> Option<T> {
        let inner = self.inner.lock().ok()?;
        let pending = inner.pending.as_ref()?;
        if pending.deadline <= Instant::now() {
            return None;
        }
        pick(pending.request_event.as_ref()?)
    }

    pub fn pending_fill_request(&self) -> Option<BrowserFillRequestEvent> {
        self.pending_event(|event| match event {
            ApprovalEvent::Fill(event) => Some(event.clone()),
            _ => None,
        })
    }

    pub fn pending_save_request(&self) -> Option<BrowserSaveRequestEvent> {
        self.pending_event(|event| match event {
            ApprovalEvent::Save(event) => Some(event.clone()),
            _ => None,
        })
    }

    pub fn pending_card_request(&self) -> Option<BrowserCardRequestEvent> {
        self.pending_event(|event| match event {
            ApprovalEvent::Card(event) => Some(event.clone()),
            _ => None,
        })
    }

    pub fn pending_totp_request(&self) -> Option<BrowserTotpRequestEvent> {
        self.pending_event(|event| match event {
            ApprovalEvent::Totp(event) => Some(event.clone()),
            _ => None,
        })
    }

    pub fn pending_change_request(&self) -> Option<BrowserChangeRequestEvent> {
        self.pending_event(|event| match event {
            ApprovalEvent::Change(event) => Some(event.clone()),
            _ => None,
        })
    }

    pub fn pending_create_request(&self) -> Option<BrowserCreateRequestEvent> {
        self.pending_event(|event| match event {
            ApprovalEvent::Create(event) => Some(event.clone()),
            _ => None,
        })
    }

    /// Credential only while bound; `decide` still releases the broker.
    pub fn save_payload_if_bound(&self, approval_id: &str) -> Option<SavePayload> {
        let inner = self.inner.lock().ok()?;
        let confirmed = inner.confirmed.as_ref().is_some_and(|(id, choice)| {
            id == approval_id && matches!(choice, ConfirmedChoice::Save(_))
        });
        if !confirmed {
            return None;
        }
        let pending = inner.pending.as_ref()?;
        if pending.approval_id != approval_id || pending.deadline <= Instant::now() {
            return None;
        }
        let ApprovalRequest::Save {
            kind,
            title,
            username,
            password,
            candidates,
        } = &pending.request
        else {
            return None;
        };
        Some(SavePayload {
            request_id: pending.request_id.clone(),
            kind: *kind,
            title: title.clone(),
            username: username.clone(),
            password: password.clone(),
            origin: pending.origin.canonical(),
            epoch: pending.session_epoch,
            candidates: candidates.clone(),
        })
    }

    pub fn save_origin_if_bound(
        &self,
        approval_id: &str,
    ) -> Option<(NormalizedOrigin, u64, String)> {
        let inner = self.inner.lock().ok()?;
        let pending = inner.pending.as_ref()?;
        if pending.approval_id != approval_id
            || pending.deadline <= Instant::now()
            || !matches!(pending.request, ApprovalRequest::Save { .. })
        {
            return None;
        }
        Some((
            pending.origin.clone(),
            pending.session_epoch,
            pending.request_id.clone(),
        ))
    }

    pub fn publish(
        &self,
        approval_id: &str,
        request_event: ApprovalEvent,
    ) -> Result<(), &'static str> {
        let mut inner = self.inner.lock().map_err(|_| "approvalUnavailable")?;
        let pending = inner.pending.as_mut().ok_or("approvalExpired")?;
        if pending.approval_id != approval_id || pending.deadline <= Instant::now() {
            return Err("approvalExpired");
        }
        pending.request_event = Some(request_event);
        Ok(())
    }

    pub fn decide(
        &self,
        approval_id: &str,
        decision: ApprovalDecision,
    ) -> Result<(), &'static str> {
        let result = self.decide_once(approval_id, decision);
        if result.is_err() {
            if let Ok(mut inner) = self.inner.lock() {
                if inner
                    .confirmed
                    .as_ref()
                    .is_some_and(|(id, _)| id == approval_id)
                {
                    inner.confirmed = None;
                }
            }
        }
        result
    }

    fn decide_once(
        &self,
        approval_id: &str,
        decision: ApprovalDecision,
    ) -> Result<(), &'static str> {
        let mut inner = self.inner.lock().map_err(|_| "approvalUnavailable")?;
        let pending = inner.pending.as_ref().ok_or("approvalExpired")?;
        if pending.approval_id != approval_id || pending.deadline <= Instant::now() {
            return Err("approvalExpired");
        }
        let approving = matches!(
            decision,
            ApprovalDecision::Create(_) | ApprovalDecision::Selected(_) | ApprovalDecision::Saved
        );
        let confirmed = inner
            .confirmed
            .as_ref()
            .is_some_and(|(id, choice)| id == approval_id && choice.allows(&decision));
        if approving && inner.confirming.as_deref() == Some(approval_id) {
            return Err(APPROVAL_BUSY);
        }
        if matches!(decision, ApprovalDecision::Create(_)) && !confirmed && !inner.focus.is_ready()
        {
            return Err(APPROVAL_TOO_SOON);
        }
        if let ApprovalDecision::Selected(id) = &decision {
            if !confirmed && !inner.focus.is_ready() {
                return Err(APPROVAL_TOO_SOON);
            }
            if !pending.request.offers(id) {
                pending
                    .sender
                    .send(ApprovalDecision::InvalidSelection)
                    .map_err(|_| "approvalExpired")?;
                inner.pending = None;
                return Err("selectionNotOffered");
            }
        }
        if approving && !confirmed {
            return Err(APPROVAL_NOT_CONFIRMED);
        }
        pending
            .sender
            .send(decision)
            .map_err(|_| "approvalExpired")?;
        inner.pending = None;
        inner.confirmed = None;
        Ok(())
    }

    pub fn begin_native_confirmation(
        &self,
        approval_id: &str,
        choice: ConfirmedChoice,
    ) -> Result<(NativeConfirmation<'_>, NativePrompt), &'static str> {
        let selected = choice.selected().map(str::to_string);
        let selected = selected.as_deref();
        let mut inner = self.inner.lock().map_err(|_| "approvalUnavailable")?;
        let pending = inner.pending.as_ref().ok_or("approvalExpired")?;
        if pending.approval_id != approval_id
            || pending.deadline <= Instant::now()
            || pending.native_prompts >= NATIVE_PROMPTS_PER_APPROVAL
        {
            return Err("approvalExpired");
        }
        if !inner.focus.is_ready() {
            return Err(APPROVAL_TOO_SOON);
        }
        let already_confirmed = inner
            .confirmed
            .as_ref()
            .is_some_and(|(id, _)| id == approval_id);
        if inner.confirming.is_some() || already_confirmed {
            return Err(APPROVAL_BUSY);
        }
        if let Some(id) = selected {
            if !matches!(pending.request, ApprovalRequest::Save { .. })
                && !pending.request.offers(id)
            {
                return Err("selectionNotOffered");
            }
        }
        let event = pending.request_event.as_ref().ok_or("approvalExpired")?;
        let prompt =
            NativePrompt::for_request_with_username(event, selected, choice.create_username())
                .ok_or("selectionNotOffered")?;
        let pending = inner.pending.as_mut().ok_or("approvalExpired")?;
        pending.native_prompts += 1;
        let last_prompt = pending.native_prompts >= NATIVE_PROMPTS_PER_APPROVAL;
        inner.confirming = Some(approval_id.to_string());
        inner.confirmed = None;
        Ok((
            NativeConfirmation {
                state: self,
                approval_id: approval_id.to_string(),
                choice,
                last_prompt,
            },
            prompt,
        ))
    }

    pub fn is_open(&self, approval_id: &str) -> bool {
        self.inner.lock().is_ok_and(|inner| {
            inner.pending.as_ref().is_some_and(|pending| {
                pending.approval_id == approval_id && pending.deadline > Instant::now()
            })
        })
    }

    pub fn is_waiting_for_confirmation(&self, approval_id: &str) -> bool {
        self.inner.lock().is_ok_and(|inner| {
            inner.confirming.as_deref() == Some(approval_id)
                && inner.pending.as_ref().is_some_and(|pending| {
                    pending.approval_id == approval_id && pending.deadline > Instant::now()
                })
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn confirm_for_tests(&self, approval_id: &str, choice: ConfirmedChoice) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.confirmed = Some((approval_id.to_string(), choice));
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn decide_as_confirmed(
        &self,
        approval_id: &str,
        decision: ApprovalDecision,
    ) -> Result<(), &'static str> {
        if let Some(choice) = ConfirmedChoice::for_decision(&decision) {
            self.confirm_for_tests(approval_id, choice);
        }
        self.decide(approval_id, decision)
    }

    pub fn revoke(&self, approval_id: &str) {
        if let Ok(mut inner) = self.inner.lock() {
            if inner
                .pending
                .as_ref()
                .is_some_and(|pending| pending.approval_id == approval_id)
            {
                inner.pending = None;
            }
        }
    }

    pub fn is_bound(
        &self,
        approval_id: &str,
        request_id: &str,
        origin: &NormalizedOrigin,
        session_epoch: u64,
    ) -> bool {
        self.inner
            .lock()
            .ok()
            .and_then(|inner| {
                inner.pending.as_ref().map(|pending| {
                    pending.approval_id == approval_id
                        && pending.request_id == request_id
                        && pending.origin == *origin
                        && pending.session_epoch == session_epoch
                })
            })
            .unwrap_or(false)
    }
}
