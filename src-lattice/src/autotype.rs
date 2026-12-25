use latticeui::secret::Secret;
use sesame_app::release::ReleasePresence;
use sesame_app::vault::{VaultResult, VaultState};
use sesame_native_ui::backend::Failure;
use sesame_platform::autotype::{
    ForegroundWindow, HIDDEN_KEY_MESSAGE, Typed, TypingTarget, WindowsKeyboard,
    ensure_still_focused, login_credentials, record_auto_type, type_tracked,
};

struct Destination<'a> {
    window: ForegroundWindow,
    live: &'a dyn Fn() -> bool,
}

impl TypingTarget for Destination<'_> {
    fn foreground(&self) -> Option<ForegroundWindow> {
        if !(self.live)() {
            return None;
        }
        WindowsKeyboard.foreground().filter(|w| *w == self.window)
    }
    fn own_process_id(&self) -> u32 {
        WindowsKeyboard.own_process_id()
    }
    fn type_text(&mut self, text: &[char], reached: &mut bool) -> VaultResult<()> {
        ensure_still_focused(self, self.window)?;
        WindowsKeyboard.type_text(text, reached)
    }
    fn press_tab(&mut self) -> VaultResult<()> {
        ensure_still_focused(self, self.window)?;
        WindowsKeyboard.press_tab()
    }
}

pub(crate) fn fill(
    state: &VaultState,
    presence: &ReleasePresence,
    id: &str,
    proof: Secret,
    live: &dyn Fn() -> bool,
) -> Result<Secret, Failure> {
    let epoch = state.session_epoch();
    let generation = state.lock_generation();
    let current =
        || live() && state.session_epoch() == epoch && state.lock_generation() == generation;
    if !current() {
        return Err(Failure::Conflict);
    }
    let window = WindowsKeyboard
        .foreground()
        .filter(|w| w.process_id != 0 && w.process_id != WindowsKeyboard.own_process_id())
        .ok_or(Failure::Conflict)?;
    let mut target = Destination {
        window,
        live: &current,
    };
    presence.revoke();
    let grant = presence.grant_with_password_in(state, proof.expose());
    drop(proof);
    if grant.is_err() {
        presence.revoke();
        return Err(Failure::Denied);
    }
    if target.foreground().is_none() {
        presence.revoke();
        return Err(Failure::Conflict);
    }
    let credentials = login_credentials(state, presence, id);
    presence.revoke();
    let (username, password) = credentials.map_err(|_| Failure::Denied)?;
    let mut typed = Typed::default();
    let result = type_tracked(&mut target, &username, &password, &mut typed);
    drop((username, password));
    if state.session_epoch() == epoch {
        record_auto_type(state, id, typed);
    }
    result.map_err(|error| {
        if error == HIDDEN_KEY_MESSAGE {
            Failure::Unsupported
        } else {
            Failure::Conflict
        }
    })?;
    Ok(Secret::new())
}
