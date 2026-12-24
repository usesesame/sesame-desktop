use sesame_native_ui::shell_bridge::SystemStartup;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_SET_VALUE, REG_BINARY, RRF_RT_ANY,
    RRF_RT_REG_BINARY, RegCloseKey, RegDeleteKeyValueW, RegGetValueW, RegOpenKeyExW,
    RegSetValueExW,
};

const ALLOWED: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

pub struct WindowsStartup {
    run: String,
    approved: String,
    name: String,
}

impl Default for WindowsStartup {
    fn default() -> Self {
        Self {
            run: r"Software\Microsoft\Windows\CurrentVersion\Run".into(),
            approved: r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
                .into(),
            name: "Sesame".into(),
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

impl WindowsStartup {
    fn listed(&self, root: HKEY) -> bool {
        let status = unsafe {
            RegGetValueW(
                root,
                wide(&self.run).as_ptr(),
                wide(&self.name).as_ptr(),
                RRF_RT_ANY,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        status == ERROR_SUCCESS
    }

    fn turned_off(&self, root: HKEY) -> bool {
        let mut value = [0u8; 64];
        let mut length = value.len() as u32;
        let status = unsafe {
            RegGetValueW(
                root,
                wide(&self.approved).as_ptr(),
                wide(&self.name).as_ptr(),
                RRF_RT_REG_BINARY,
                std::ptr::null_mut(),
                value.as_mut_ptr().cast(),
                &mut length,
            )
        };
        status == ERROR_SUCCESS
            && value[..length as usize]
                .last_chunk::<8>()
                .is_some_and(|since| since != &[0; 8])
    }

    fn allow(&self) -> bool {
        let mut key: HKEY = std::ptr::null_mut();
        let opened = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                wide(&self.approved).as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut key,
            )
        };
        if opened != ERROR_SUCCESS {
            return opened == ERROR_FILE_NOT_FOUND;
        }
        let written = unsafe {
            RegSetValueExW(
                key,
                wide(&self.name).as_ptr(),
                0,
                REG_BINARY,
                ALLOWED.as_ptr(),
                ALLOWED.len() as u32,
            )
        };
        unsafe { RegCloseKey(key) };
        written == ERROR_SUCCESS
    }
}

impl SystemStartup for WindowsStartup {
    fn enabled(&self, entry: bool) -> bool {
        (entry || self.listed(HKEY_LOCAL_MACHINE))
            && !self.turned_off(HKEY_LOCAL_MACHINE)
            && !self.turned_off(HKEY_CURRENT_USER)
    }

    fn apply(&self, enabled: bool) -> Result<(), String> {
        let written = if enabled {
            self.allow()
        } else {
            unsafe {
                RegDeleteKeyValueW(
                    HKEY_LOCAL_MACHINE,
                    wide(&self.run).as_ptr(),
                    wide(&self.name).as_ptr(),
                )
            };
            true
        };
        if written && self.enabled(enabled) == enabled {
            Ok(())
        } else {
            Err("Windows didn't change the startup setting.".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::{RegDeleteTreeW, RegSetKeyValueW};

    struct Keys(WindowsStartup, String);

    impl Drop for Keys {
        fn drop(&mut self) {
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(&self.1).as_ptr()) };
        }
    }

    fn keys() -> Keys {
        let root = format!(
            r"Software\SesameStartupTest-{}",
            sesame_app::vault::random_id()
        );
        let startup = WindowsStartup {
            run: format!(r"{root}\Run"),
            approved: format!(r"{root}\Approved"),
            name: "Sesame".into(),
        };
        Keys(startup, root)
    }

    fn task_manager(startup: &WindowsStartup, value: &[u8]) {
        let status = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                wide(&startup.approved).as_ptr(),
                wide(&startup.name).as_ptr(),
                REG_BINARY,
                value.as_ptr().cast(),
                value.len() as u32,
            )
        };
        assert_eq!(status, ERROR_SUCCESS);
    }

    #[test]
    fn startup_turned_off_in_task_manager_shows_as_off_and_can_be_turned_on_again() {
        let keys = keys();
        let startup = &keys.0;
        assert!(startup.enabled(true));
        assert!(!startup.enabled(false));
        startup.apply(true).unwrap();

        task_manager(startup, &[3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(!startup.enabled(true));
        startup.apply(true).unwrap();
        assert!(startup.enabled(true));
        startup.apply(false).unwrap();
        assert!(!startup.enabled(false));
    }

    #[test]
    fn an_entry_for_the_whole_computer_counts_as_on() {
        let machine = WindowsStartup {
            run: r"SOFTWARE\Microsoft\Windows NT\CurrentVersion".into(),
            approved: r"Software\SesameStartupTest-missing".into(),
            name: "SystemRoot".into(),
        };
        assert!(machine.listed(HKEY_LOCAL_MACHINE));
        assert!(machine.enabled(false));
        let missing = keys();
        assert!(!missing.0.listed(HKEY_LOCAL_MACHINE));
    }
}
