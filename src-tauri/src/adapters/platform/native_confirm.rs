use std::time::Duration;

use tauri::AppHandle;

use crate::application::browser_fill_broker::NativePrompt;

const ANSWER_DELAY: Duration = Duration::from_millis(700);
const POLL: Duration = Duration::from_millis(100);

#[cfg(target_os = "linux")]
mod gtk_dialog {
    use std::ffi::{c_char, c_int, c_uint, c_void, CString};
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Instant;

    use super::{ANSWER_DELAY, POLL};

    const GTK_DIALOG_MODAL: c_int = 1;
    const GTK_MESSAGE_WARNING: c_int = 1;
    const GTK_BUTTONS_NONE: c_int = 0;
    const GTK_RESPONSE_OK: c_int = -5;
    const GTK_RESPONSE_CANCEL: c_int = -6;

    #[link(name = "gtk-3")]
    extern "C" {
        fn gtk_message_dialog_new(
            parent: *mut c_void,
            flags: c_int,
            message_type: c_int,
            buttons: c_int,
            format: *const c_char,
            ...
        ) -> *mut c_void;
        fn gtk_dialog_add_button(
            dialog: *mut c_void,
            text: *const c_char,
            response: c_int,
        ) -> *mut c_void;
        fn gtk_dialog_set_default_response(dialog: *mut c_void, response: c_int);
        fn gtk_dialog_set_response_sensitive(dialog: *mut c_void, response: c_int, setting: c_int);
        fn gtk_dialog_response(dialog: *mut c_void, response: c_int);
        fn gtk_window_set_title(window: *mut c_void, title: *const c_char);
        fn gtk_window_set_keep_above(window: *mut c_void, setting: c_int);
        fn gtk_dialog_run(dialog: *mut c_void) -> c_int;
        fn gtk_widget_destroy(widget: *mut c_void);
        fn gtk_widget_get_mapped(widget: *mut c_void) -> c_int;
    }

    #[link(name = "glib-2.0")]
    extern "C" {
        fn g_timeout_add(
            interval: c_uint,
            function: unsafe extern "C" fn(*mut c_void) -> c_int,
            data: *mut c_void,
        ) -> c_uint;
        fn g_source_remove(tag: c_uint) -> c_int;
    }

    #[link(name = "gobject-2.0")]
    extern "C" {
        fn g_object_ref(object: *mut c_void) -> *mut c_void;
        fn g_object_unref(object: *mut c_void);
    }

    struct Watch {
        dialog: *mut c_void,
        shown: Option<Instant>,
        answerable: bool,
        closing: bool,
        stop: Arc<AtomicBool>,
    }

    unsafe extern "C" fn tick(data: *mut c_void) -> c_int {
        let watch = unsafe { &mut *(data as *mut Watch) };
        if watch.shown.is_none() && unsafe { gtk_widget_get_mapped(watch.dialog) } != 0 {
            watch.shown = Some(Instant::now());
        }
        if !watch.answerable
            && watch
                .shown
                .is_some_and(|shown| shown.elapsed() >= ANSWER_DELAY)
        {
            unsafe { gtk_dialog_set_response_sensitive(watch.dialog, GTK_RESPONSE_OK, 1) };
            watch.answerable = true;
        }
        if !watch.closing && watch.stop.load(Ordering::Acquire) {
            watch.closing = true;
            unsafe { gtk_dialog_response(watch.dialog, GTK_RESPONSE_CANCEL) };
        }
        1
    }

    pub fn run(stop: Arc<AtomicBool>, title: &str, message: &str, action: &str) -> bool {
        let (Ok(title), Ok(message), Ok(action), Ok(cancel)) = (
            CString::new(title),
            CString::new(message),
            CString::new(action),
            CString::new("Cancel"),
        ) else {
            return false;
        };
        if stop.load(Ordering::Acquire) {
            return false;
        }
        let dialog = unsafe {
            gtk_message_dialog_new(
                null_mut(),
                GTK_DIALOG_MODAL,
                GTK_MESSAGE_WARNING,
                GTK_BUTTONS_NONE,
                c"%s".as_ptr(),
                message.as_ptr(),
            )
        };
        if dialog.is_null() {
            return false;
        }
        unsafe {
            gtk_window_set_title(dialog, title.as_ptr());
            gtk_dialog_add_button(dialog, cancel.as_ptr(), GTK_RESPONSE_CANCEL);
            gtk_dialog_add_button(dialog, action.as_ptr(), GTK_RESPONSE_OK);
            gtk_dialog_set_default_response(dialog, GTK_RESPONSE_CANCEL);
            gtk_dialog_set_response_sensitive(dialog, GTK_RESPONSE_OK, 0);
            gtk_window_set_keep_above(dialog, 1);
        }
        let watch = Box::into_raw(Box::new(Watch {
            dialog,
            shown: None,
            answerable: false,
            closing: false,
            stop,
        }));
        let source =
            unsafe { g_timeout_add(POLL.as_millis() as c_uint, tick, watch as *mut c_void) };
        let response = unsafe {
            g_object_ref(dialog);
            gtk_dialog_run(dialog)
        };
        let watch = unsafe {
            g_source_remove(source);
            Box::from_raw(watch)
        };
        unsafe {
            gtk_widget_destroy(dialog);
            g_object_unref(dialog);
        }
        response == GTK_RESPONSE_OK && watch.answerable && !watch.closing
    }
}

#[cfg(target_os = "linux")]
pub fn confirm(app: &AppHandle, prompt: &NativePrompt, still_waiting: &dyn Fn() -> bool) -> bool {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::RecvTimeoutError;
    use std::sync::Arc;

    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    let stop = Arc::new(AtomicBool::new(false));
    let dialog_stop = Arc::clone(&stop);
    let owned = prompt.clone();
    if app
        .run_on_main_thread(move || {
            let _ = sender.send(gtk_dialog::run(
                dialog_stop,
                &owned.title,
                &owned.message,
                &owned.action,
            ));
        })
        .is_err()
    {
        return false;
    }
    loop {
        match receiver.recv_timeout(POLL) {
            Ok(approved) => return approved && still_waiting(),
            Err(RecvTimeoutError::Disconnected) => return false,
            Err(RecvTimeoutError::Timeout) => {
                if !still_waiting() {
                    stop.store(true, Ordering::Release);
                }
            }
        }
    }
}

#[cfg(windows)]
mod win_dialog {
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumThreadWindows, MessageBoxW, PostMessageW, IDCANCEL, IDOK, MB_DEFBUTTON2,
        MB_ICONWARNING, MB_OKCANCEL, MB_SETFOREGROUND, MB_TOPMOST, WM_COMMAND,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16()
            .map(|unit| if unit == 0 { 0x20 } else { unit })
            .chain(std::iter::once(0))
            .collect()
    }

    pub fn ask(title: &str, message: &str) -> bool {
        let message = wide(message);
        let title = wide(title);
        let answer = unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                message.as_ptr(),
                title.as_ptr(),
                MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND,
            )
        };
        answer == IDOK
    }

    unsafe extern "system" fn cancel_window(window: HWND, _: LPARAM) -> BOOL {
        unsafe { PostMessageW(window, WM_COMMAND, IDCANCEL as WPARAM, 0) };
        1
    }

    pub fn close_thread_windows(thread_id: u32) {
        unsafe { EnumThreadWindows(thread_id, Some(cancel_window), 0) };
    }
}

#[cfg(windows)]
pub fn confirm(_app: &AppHandle, prompt: &NativePrompt, still_waiting: &dyn Fn() -> bool) -> bool {
    use std::sync::mpsc::RecvTimeoutError;
    use std::time::Instant;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;

    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    let (thread_sender, thread_receiver) = std::sync::mpsc::sync_channel(1);
    let title = prompt.title.clone();
    let message = format!(
        "{}\n\nChoose OK to {}.",
        prompt.message,
        prompt.action.to_lowercase()
    );
    if std::thread::Builder::new()
        .name("sesame-native-confirm".to_string())
        .spawn(move || {
            let _ = thread_sender.send(unsafe { GetCurrentThreadId() });
            let shown = Instant::now();
            let approved = win_dialog::ask(&title, &message);
            let _ = sender.send(approved && shown.elapsed() >= ANSWER_DELAY);
        })
        .is_err()
    {
        return false;
    }
    let Ok(thread_id) = thread_receiver.recv() else {
        return false;
    };
    loop {
        match receiver.recv_timeout(POLL) {
            Ok(approved) => return approved && still_waiting(),
            Err(RecvTimeoutError::Disconnected) => return false,
            Err(RecvTimeoutError::Timeout) => {
                if !still_waiting() {
                    win_dialog::close_thread_windows(thread_id);
                }
            }
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub fn confirm(
    _app: &AppHandle,
    _prompt: &NativePrompt,
    _still_waiting: &dyn Fn() -> bool,
) -> bool {
    false
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::ffi::{c_char, c_int};
    use std::process::Command;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::gtk_dialog;

    #[link(name = "gtk-3")]
    extern "C" {
        fn gtk_init_check(argc: *mut c_int, argv: *mut *mut *mut c_char) -> c_int;
    }

    fn xdotool(args: &[&str]) {
        let xdotool = std::env::var("SESAME_XDOTOOL").unwrap_or_else(|_| "xdotool".to_string());
        let status = Command::new(xdotool)
            .args(args)
            .status()
            .expect("xdotool runs");
        assert!(status.success(), "xdotool {args:?}");
    }

    fn press_after(wait: Duration, keys: &'static [&'static str]) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            xdotool(&["search", "--sync", "--name", "Fill a login"]);
            std::thread::sleep(wait);
            let mut args = vec![
                "search",
                "--name",
                "Fill a login",
                "windowfocus",
                "--sync",
                "key",
            ];
            args.extend_from_slice(keys);
            xdotool(&args);
        })
    }

    fn open_dialog(stop: Arc<AtomicBool>) -> bool {
        assert_eq!(
            unsafe { gtk_init_check(null_mut(), null_mut()) },
            1,
            "GTK needs a display"
        );
        gtk_dialog::run(
            stop,
            "Fill a login",
            "Fill Northwind as fictional-user on northwind.example? Sesame gives the browser this login's password.",
            "Fill",
        )
    }

    #[test]
    #[ignore = "opens a real dialog; run under Xvfb with SESAME_XDOTOOL set"]
    fn pressing_enter_in_the_native_dialog_chooses_cancel() {
        let presser = press_after(Duration::from_millis(1000), &["Return"]);
        let answer = open_dialog(Arc::new(AtomicBool::new(false)));
        presser.join().expect("keys sent");
        assert!(!answer);
    }

    #[test]
    #[ignore = "opens a real dialog; run under Xvfb with SESAME_XDOTOOL set"]
    fn the_action_cannot_be_chosen_in_its_first_moments() {
        let presser = press_after(Duration::from_millis(0), &["Tab", "Return"]);
        let answer = open_dialog(Arc::new(AtomicBool::new(false)));
        presser.join().expect("keys sent");
        assert!(!answer);
    }

    #[test]
    #[ignore = "opens a real dialog; run under Xvfb with SESAME_XDOTOOL set"]
    fn the_dialog_enables_its_action_by_itself() {
        let presser = press_after(Duration::from_millis(1100), &["Tab", "Return"]);
        let answer = open_dialog(Arc::new(AtomicBool::new(false)));
        presser.join().expect("keys sent");
        assert!(answer);
    }

    #[test]
    #[ignore = "opens a real dialog; run under Xvfb with SESAME_XDOTOOL set"]
    fn the_dialog_closes_itself_when_its_request_stops_waiting() {
        let stop = Arc::new(AtomicBool::new(false));
        let stopper = Arc::clone(&stop);
        let closer = std::thread::spawn(move || {
            xdotool(&["search", "--sync", "--name", "Fill a login"]);
            std::thread::sleep(Duration::from_millis(1200));
            stopper.store(true, Ordering::Release);
        });
        let started = Instant::now();
        let answer = open_dialog(stop);
        closer.join().expect("closed");
        assert!(!answer);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
