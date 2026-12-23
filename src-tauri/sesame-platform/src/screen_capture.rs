#[cfg(windows)]
pub fn set_capture_allowed(allowed: bool) -> bool {
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, TRUE};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible, SetWindowDisplayAffinity,
        WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
    };

    struct Change {
        process: u32,
        affinity: u32,
        changed: usize,
        failed: usize,
    }

    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
        // SAFETY: data is the live Change passed to EnumWindows below and is used on one thread.
        let change = unsafe { &mut *(data as *mut Change) };
        let mut owner = 0;
        // SAFETY: Windows supplies a window handle that is valid during this callback.
        unsafe {
            GetWindowThreadProcessId(window, &mut owner);
            if owner == change.process && IsWindowVisible(window) != 0 {
                if SetWindowDisplayAffinity(window, change.affinity) == 0 {
                    change.failed += 1;
                } else {
                    change.changed += 1;
                }
            }
        }
        TRUE
    }

    let mut change = Change {
        // SAFETY: this call takes no arguments and only reads the current process id.
        process: unsafe { GetCurrentProcessId() },
        affinity: if allowed {
            WDA_NONE
        } else {
            WDA_EXCLUDEFROMCAPTURE
        },
        changed: 0,
        failed: 0,
    };
    // SAFETY: the callback has the documented signature and change outlives the enumeration.
    let finished = unsafe { EnumWindows(Some(visit), &mut change as *mut Change as LPARAM) } != 0;
    finished && change.failed == 0 && change.changed > 0
}

#[cfg(not(windows))]
pub fn set_capture_allowed(_allowed: bool) -> bool {
    true
}
