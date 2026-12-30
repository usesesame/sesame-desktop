use sesame_app::application::release::require_secret_read_presence_in_session;
use sesame_app::application::release_record;
use sesame_app::release::ReleasePresence;
use sesame_app::vault::{
    release_record::{EntryKind, Outcome, ReleaseDraft},
    TaggedItem, VaultResult, VaultState,
};
use zeroize::Zeroizing;

pub const CHUNK_CHARS: usize = 8;

pub const NO_WINDOW_MESSAGE: &str =
    "Sesame could not find a focused window to type into. Click the target field first.";
pub const OWN_WINDOW_MESSAGE: &str =
    "Switch to the window you want to fill in, then try auto-type again.";
pub const FOCUS_MOVED_MESSAGE: &str =
    "Typing stopped because the focused window changed. Click the target field and try again.";
pub const SEND_FAILED_MESSAGE: &str =
    "Sesame could not finish typing. The target window may be running with higher privileges.";

pub const HIDDEN_KEY_MESSAGE: &str =
    "Sesame did not type this login because it contains a hidden key press, such as Enter. Check its username and password.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Typed {
    pub username: bool,
    pub password: bool,
}

pub fn record_auto_type(state: &VaultState, id: &str, typed: Typed) -> bool {
    if !typed.username && !typed.password {
        return false;
    }
    release_record::record(
        state,
        ReleaseDraft::new(EntryKind::AutoType, Outcome::Released)
            .item(id, "login")
            .fields(
                [
                    typed.username.then_some("username"),
                    typed.password.then_some("password"),
                ]
                .into_iter()
                .flatten(),
            ),
    );
    true
}

pub fn login_credentials(
    state: &VaultState,
    presence: &ReleasePresence,
    id: &str,
) -> VaultResult<(Zeroizing<String>, Zeroizing<String>)> {
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session.as_ref().ok_or("Unlock your vault first.")?;
    require_secret_read_presence_in_session(state, session, presence)?;
    let item = session.open_item(id)?;
    let TaggedItem::Login(entry) = &*item else {
        return Err("That saved login no longer exists.".into());
    };
    if entry.username.is_empty() && entry.password.is_empty() {
        return Err("This login has nothing saved to type.".to_string());
    }
    Ok((
        Zeroizing::new(entry.username.clone()),
        Zeroizing::new(entry.password.clone()),
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ForegroundWindow {
    pub window: isize,
    pub process_id: u32,
}

pub trait TypingTarget {
    fn foreground(&self) -> Option<ForegroundWindow>;
    fn own_process_id(&self) -> u32;
    fn type_text(&mut self, text: &[char], reached: &mut bool) -> VaultResult<()>;
    fn press_tab(&mut self) -> VaultResult<()>;
}

fn holds_hidden_key(value: &str) -> bool {
    value
        .chars()
        .any(|character| character.is_control() || matches!(character, '\u{2028}' | '\u{2029}'))
}

pub fn type_tracked(
    target: &mut impl TypingTarget,
    username: &str,
    password: &str,
    typed: &mut Typed,
) -> VaultResult<()> {
    if holds_hidden_key(username) || holds_hidden_key(password) {
        return Err(HIDDEN_KEY_MESSAGE.to_string());
    }
    let window = target
        .foreground()
        .ok_or_else(|| NO_WINDOW_MESSAGE.to_string())?;
    if window.process_id == target.own_process_id() {
        return Err(OWN_WINDOW_MESSAGE.to_string());
    }
    if !username.is_empty() {
        let characters = Zeroizing::new(username.chars().collect::<Vec<_>>());
        for chunk in characters.chunks(CHUNK_CHARS) {
            ensure_still_focused(target, window)?;
            target.type_text(chunk, &mut typed.username)?;
        }
        ensure_still_focused(target, window)?;
        target.press_tab()?;
    }
    let characters = Zeroizing::new(password.chars().collect::<Vec<_>>());
    for chunk in characters.chunks(CHUNK_CHARS) {
        ensure_still_focused(target, window)?;
        target.type_text(chunk, &mut typed.password)?;
    }
    Ok(())
}

pub fn ensure_still_focused(
    target: &impl TypingTarget,
    window: ForegroundWindow,
) -> VaultResult<()> {
    if target.foreground() == Some(window) {
        Ok(())
    } else {
        Err(FOCUS_MOVED_MESSAGE.to_string())
    }
}

#[cfg(windows)]
pub struct WindowsKeyboard;

#[cfg(windows)]
impl WindowsKeyboard {
    fn send(
        events: Vec<windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT>,
        reached: &mut bool,
    ) -> VaultResult<()> {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT};

        let sent = unsafe {
            SendInput(
                events.len() as u32,
                events.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            )
        };
        if sent > 0 {
            *reached = true;
        }
        if sent as usize == events.len() {
            Ok(())
        } else {
            Err(SEND_FAILED_MESSAGE.to_string())
        }
    }
}

#[cfg(windows)]
fn key_input(
    virtual_key: u16,
    scan_code: u16,
    flags: u32,
) -> windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    };

    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: virtual_key,
                wScan: scan_code,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

#[cfg(windows)]
impl TypingTarget for WindowsKeyboard {
    fn foreground(&self) -> Option<ForegroundWindow> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId,
        };

        let window = unsafe { GetForegroundWindow() };
        if window.is_null() {
            return None;
        }
        let mut process_id = 0u32;
        unsafe { GetWindowThreadProcessId(window, &mut process_id) };
        Some(ForegroundWindow {
            window: window as isize,
            process_id,
        })
    }

    fn own_process_id(&self) -> u32 {
        unsafe { windows_sys::Win32::System::Threading::GetCurrentProcessId() }
    }

    fn type_text(&mut self, text: &[char], reached: &mut bool) -> VaultResult<()> {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{KEYEVENTF_KEYUP, KEYEVENTF_UNICODE};

        let mut events = Vec::with_capacity(text.len() * 4);
        for character in text {
            let mut units = [0u16; 2];
            for unit in character.encode_utf16(&mut units).iter() {
                events.push(key_input(0, *unit, KEYEVENTF_UNICODE));
                events.push(key_input(0, *unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
            }
        }
        Self::send(events, reached)
    }

    fn press_tab(&mut self) -> VaultResult<()> {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{KEYEVENTF_KEYUP, VK_TAB};

        Self::send(
            vec![
                key_input(VK_TAB, 0, 0),
                key_input(VK_TAB, 0, KEYEVENTF_KEYUP),
            ],
            &mut false,
        )
    }
}

#[cfg(test)]
#[path = "autotype_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "autotype_focus_tests.rs"]
mod focus_tests;
