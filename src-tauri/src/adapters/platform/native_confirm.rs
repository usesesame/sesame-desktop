use std::time::Duration;

use tauri::AppHandle;

use crate::application::browser_fill_broker::NativePrompt;

const ANSWER_DELAY: Duration = Duration::from_millis(700);
const POLL: Duration = Duration::from_millis(100);

#[cfg(target_os = "linux")]
mod approval_button;

#[cfg(target_os = "linux")]
mod gtk_dialog {
    use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void, CString};
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::SyncSender;
    use std::sync::Arc;
    use std::time::Instant;

    use super::{ANSWER_DELAY, POLL};

    const GTK_DIALOG_NOT_MODAL: c_int = 0;
    const GTK_MESSAGE_WARNING: c_int = 1;
    const GTK_BUTTONS_NONE: c_int = 0;
    const GTK_RESPONSE_OK: c_int = -5;
    const GTK_RESPONSE_CANCEL: c_int = -6;

    type Callback = Option<unsafe extern "C" fn()>;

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
        fn gtk_window_present(window: *mut c_void);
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
        fn g_idle_add(
            function: unsafe extern "C" fn(*mut c_void) -> c_int,
            data: *mut c_void,
        ) -> c_uint;
        fn g_source_remove(tag: c_uint) -> c_int;
    }

    #[link(name = "gobject-2.0")]
    extern "C" {
        fn g_signal_connect_data(
            instance: *mut c_void,
            signal: *const c_char,
            handler: Callback,
            data: *mut c_void,
            destroy: *mut c_void,
            flags: c_int,
        ) -> c_ulong;
        fn g_signal_handler_disconnect(instance: *mut c_void, handler: c_ulong);
        fn g_object_ref(object: *mut c_void) -> *mut c_void;
        fn g_object_unref(object: *mut c_void);
    }

    struct Watch {
        dialog: *mut c_void,
        shown: Option<Instant>,
        answerable: bool,
        closing: bool,
        stop: Arc<AtomicBool>,
        answer: Option<SyncSender<bool>>,
        timer: c_uint,
        handlers: Vec<c_ulong>,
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

    unsafe extern "C" fn responded(_dialog: *mut c_void, response: c_int, data: *mut c_void) {
        let watch = unsafe { &mut *(data as *mut Watch) };
        let Some(answer) = watch.answer.take() else {
            return;
        };
        let _ = answer.send(response == GTK_RESPONSE_OK && watch.answerable && !watch.closing);
        unsafe {
            g_source_remove(watch.timer);
            g_idle_add(finish, data);
        }
    }

    unsafe extern "C" fn deleted(
        dialog: *mut c_void,
        _event: *mut c_void,
        _data: *mut c_void,
    ) -> c_int {
        unsafe { gtk_dialog_response(dialog, GTK_RESPONSE_CANCEL) };
        1
    }

    unsafe extern "C" fn finish(data: *mut c_void) -> c_int {
        let watch = unsafe { Box::from_raw(data as *mut Watch) };
        unsafe {
            for handler in &watch.handlers {
                g_signal_handler_disconnect(watch.dialog, *handler);
            }
            gtk_widget_destroy(watch.dialog);
            g_object_unref(watch.dialog);
        }
        0
    }

    fn connect(
        dialog: *mut c_void,
        signal: &std::ffi::CStr,
        handler: Callback,
        data: *mut c_void,
    ) -> c_ulong {
        unsafe { g_signal_connect_data(dialog, signal.as_ptr(), handler, data, null_mut(), 0) }
    }

    pub fn open(
        stop: Arc<AtomicBool>,
        title: &str,
        message: &str,
        action: &str,
        answer: SyncSender<bool>,
    ) {
        open_with(
            stop,
            title,
            message,
            action,
            answer,
            super::approval_button::add,
        );
    }

    pub(super) fn open_with(
        stop: Arc<AtomicBool>,
        title: &str,
        message: &str,
        action: &str,
        answer: SyncSender<bool>,
        install: unsafe fn(*mut c_void, &std::ffi::CStr, c_int) -> bool,
    ) {
        let (Ok(title), Ok(message), Ok(action), Ok(cancel)) = (
            CString::new(title),
            CString::new(message),
            CString::new(action),
            CString::new("Cancel"),
        ) else {
            let _ = answer.send(false);
            return;
        };
        if stop.load(Ordering::Acquire) {
            let _ = answer.send(false);
            return;
        }
        let dialog = unsafe {
            gtk_message_dialog_new(
                null_mut(),
                GTK_DIALOG_NOT_MODAL,
                GTK_MESSAGE_WARNING,
                GTK_BUTTONS_NONE,
                c"%s".as_ptr(),
                message.as_ptr(),
            )
        };
        if dialog.is_null() {
            let _ = answer.send(false);
            return;
        }
        unsafe {
            g_object_ref(dialog);
            gtk_window_set_title(dialog, title.as_ptr());
            gtk_dialog_add_button(dialog, cancel.as_ptr(), GTK_RESPONSE_CANCEL);
            if !install(dialog, &action, GTK_RESPONSE_OK) {
                gtk_widget_destroy(dialog);
                g_object_unref(dialog);
                let _ = answer.send(false);
                return;
            }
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
            answer: Some(answer),
            timer: 0,
            handlers: Vec::new(),
        }));
        let data = watch as *mut c_void;
        let on_response: unsafe extern "C" fn(*mut c_void, c_int, *mut c_void) = responded;
        let on_delete: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> c_int =
            deleted;
        unsafe {
            let response = connect(
                dialog,
                c"response",
                Some(std::mem::transmute(on_response)),
                data,
            );
            let delete = connect(
                dialog,
                c"delete-event",
                Some(std::mem::transmute(on_delete)),
                data,
            );
            (*watch).handlers = vec![response, delete];
            (*watch).timer = g_timeout_add(POLL.as_millis() as c_uint, tick, data);
            gtk_window_present(dialog);
        }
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
            gtk_dialog::open(
                dialog_stop,
                &owned.title,
                &owned.message,
                &owned.action,
                sender,
            );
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
    use std::ffi::{c_char, c_int, c_ulong, c_void, CString};
    use std::process::Command;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{sync_channel, Receiver};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::gtk_dialog;

    const MESSAGE: &str = "Fill Northwind as fictional-user on northwind.example? Sesame gives the browser this login's password.";

    #[link(name = "gtk-3")]
    extern "C" {
        fn gtk_window_list_toplevels() -> *mut glib::ffi::GList;
        fn gtk_window_get_title(window: *mut c_void) -> *const c_char;
        fn gtk_dialog_get_widget_for_response(dialog: *mut c_void, response: c_int) -> *mut c_void;
        fn gtk_widget_get_accessible(widget: *mut c_void) -> *mut c_void;
        fn gtk_widget_get_sensitive(widget: *mut c_void) -> c_int;
        fn gtk_widget_get_allocated_width(widget: *mut c_void) -> c_int;
        fn gtk_widget_get_allocated_height(widget: *mut c_void) -> c_int;
        fn gtk_widget_translate_coordinates(
            from: *mut c_void,
            to: *mut c_void,
            x: c_int,
            y: c_int,
            dx: *mut c_int,
            dy: *mut c_int,
        ) -> c_int;
        fn atk_action_do_action(action: *mut c_void, index: c_int) -> c_int;
        fn atk_action_get_n_actions(action: *mut c_void) -> c_int;
        fn atk_object_get_name(accessible: *mut c_void) -> *const c_char;
        fn gtk_init_check(argc: *mut c_int, argv: *mut *mut *mut c_char) -> c_int;
        fn gtk_window_new(kind: c_int) -> *mut c_void;
        fn gtk_window_set_title(window: *mut c_void, title: *const c_char);
        fn gtk_window_set_default_size(window: *mut c_void, width: c_int, height: c_int);
        fn gtk_window_move(window: *mut c_void, x: c_int, y: c_int);
        fn gtk_button_new_with_label(label: *const c_char) -> *mut c_void;
        fn gtk_container_add(container: *mut c_void, widget: *mut c_void);
        fn gtk_widget_show_all(widget: *mut c_void);
        fn gtk_widget_destroy(widget: *mut c_void);
    }

    #[link(name = "glib-2.0")]
    extern "C" {
        fn g_main_context_iteration(context: *mut c_void, may_block: c_int) -> c_int;
    }

    #[link(name = "gobject-2.0")]
    extern "C" {
        fn g_signal_connect_data(
            instance: *mut c_void,
            signal: *const c_char,
            handler: Option<unsafe extern "C" fn()>,
            data: *mut c_void,
            destroy: *mut c_void,
            flags: c_int,
        ) -> c_ulong;
    }

    fn xdotool(args: &[&str]) {
        let xdotool = std::env::var("SESAME_XDOTOOL").unwrap_or_else(|_| "xdotool".to_string());
        let status = Command::new(xdotool)
            .args(args)
            .status()
            .expect("xdotool runs");
        assert!(status.success(), "xdotool {args:?}");
    }

    fn press_after(
        title: &'static str,
        wait: Duration,
        keys: &'static [&'static str],
    ) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            xdotool(&["search", "--sync", "--name", title]);
            std::thread::sleep(wait);
            let mut args = vec!["search", "--name", title, "windowfocus", "--sync", "key"];
            args.extend_from_slice(keys);
            xdotool(&args);
        })
    }

    fn init() {
        assert_eq!(
            unsafe { gtk_init_check(null_mut(), null_mut()) },
            1,
            "GTK needs a display"
        );
    }

    fn open(stop: Arc<AtomicBool>, title: &str) -> Receiver<bool> {
        let (sender, receiver) = sync_channel(1);
        gtk_dialog::open(stop, title, MESSAGE, "Fill", sender);
        receiver
    }

    fn settle() {
        for _ in 0..20 {
            unsafe { g_main_context_iteration(null_mut(), 0) };
        }
    }

    fn wait_for(receiver: &Receiver<bool>) -> bool {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Ok(answer) = receiver.try_recv() {
                settle();
                return answer;
            }
            assert!(Instant::now() < deadline, "the dialog gave no answer");
            unsafe { g_main_context_iteration(null_mut(), 0) };
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn dialog_window() -> *mut c_void {
        unsafe {
            let windows = gtk_window_list_toplevels();
            let mut item = windows;
            let mut window = null_mut();
            while !item.is_null() {
                let name = gtk_window_get_title((*item).data);
                if !name.is_null() && std::ffi::CStr::from_ptr(name) == c"Fill a login" {
                    window = (*item).data;
                    break;
                }
                item = (*item).next;
            }
            glib::ffi::g_list_free(windows);
            window
        }
    }

    #[test]
    #[ignore = "opens the real dialog under Xvfb"]
    fn only_approval_loses_its_action_and_both_labels_remain_readable() {
        init();
        for pointer in [true, false] {
            let receiver = open(Arc::new(AtomicBool::new(false)), "Fill a login");
            let dialog = dialog_window();
            assert!(!dialog.is_null());
            unsafe {
                let button = gtk_dialog_get_widget_for_response(dialog, -5);
                let until = Instant::now() + Duration::from_secs(5);
                while gtk_widget_get_sensitive(button) == 0 {
                    assert!(Instant::now() < until);
                    settle();
                    std::thread::sleep(Duration::from_millis(10));
                }
                let approve = gtk_widget_get_accessible(button);
                let cancel =
                    gtk_widget_get_accessible(gtk_dialog_get_widget_for_response(dialog, -6));
                assert_eq!(
                    {
                        let name = atk_object_get_name(approve);
                        assert!(!name.is_null());
                        std::ffi::CStr::from_ptr(name)
                    },
                    c"Fill"
                );
                assert_eq!(
                    {
                        let name = atk_object_get_name(cancel);
                        assert!(!name.is_null());
                        std::ffi::CStr::from_ptr(name)
                    },
                    c"Cancel"
                );
                assert_eq!(atk_action_get_n_actions(approve), 0);
                assert_eq!(atk_action_do_action(approve, 0), 0);
                assert_eq!(atk_action_do_action(approve, 1), 0);
                settle();
                assert!(matches!(
                    receiver.try_recv(),
                    Err(std::sync::mpsc::TryRecvError::Empty)
                ));
                assert_eq!(atk_action_get_n_actions(cancel), 1);
                if pointer {
                    let (mut x, mut y) = (0, 0);
                    assert_ne!(
                        gtk_widget_translate_coordinates(
                            button,
                            dialog,
                            gtk_widget_get_allocated_width(button) / 2,
                            gtk_widget_get_allocated_height(button) / 2,
                            &mut x,
                            &mut y
                        ),
                        0
                    );
                    xdotool(&[
                        "search",
                        "--name",
                        "Fill a login",
                        "mousemove",
                        "--window",
                        "%1",
                        &x.to_string(),
                        &y.to_string(),
                        "click",
                        "1",
                    ]);
                } else {
                    assert_eq!(atk_action_do_action(cancel, 0), 1);
                }
            }
            assert_eq!(wait_for(&receiver), pointer);
        }
    }

    #[test]
    #[ignore = "opens the real dialog under Xvfb"]
    fn a_failed_protected_button_refuses_and_leaves_no_window() {
        init();
        let (sender, receiver) = sync_channel(1);
        gtk_dialog::open_with(
            Arc::new(AtomicBool::new(false)),
            "Fill a login",
            MESSAGE,
            "Fill",
            sender,
            |_, _, _| false,
        );
        assert_eq!(receiver.try_recv(), Ok(false));
        settle();
        assert!(dialog_window().is_null());
    }

    fn open_dialog(stop: Arc<AtomicBool>) -> bool {
        init();
        let receiver = open(stop, "Fill a login");
        wait_for(&receiver)
    }

    unsafe extern "C" fn pressed(_button: *mut c_void, data: *mut c_void) {
        unsafe { &*(data as *const AtomicBool) }.store(true, Ordering::Release);
    }

    #[test]
    #[ignore = "opens a real dialog; run under Xvfb with SESAME_XDOTOOL set"]
    fn pressing_enter_in_the_native_dialog_chooses_cancel() {
        let presser = press_after("Fill a login", Duration::from_millis(1000), &["Return"]);
        let answer = open_dialog(Arc::new(AtomicBool::new(false)));
        presser.join().expect("keys sent");
        assert!(!answer);
    }

    #[test]
    #[ignore = "opens a real dialog; run under Xvfb with SESAME_XDOTOOL set"]
    fn the_action_cannot_be_chosen_in_its_first_moments() {
        let presser = press_after("Fill a login", Duration::from_millis(0), &["Tab", "Return"]);
        let answer = open_dialog(Arc::new(AtomicBool::new(false)));
        presser.join().expect("keys sent");
        assert!(!answer);
    }

    #[test]
    #[ignore = "opens a real dialog; run under Xvfb with SESAME_XDOTOOL set"]
    fn the_dialog_enables_its_action_by_itself() {
        let presser = press_after(
            "Fill a login",
            Duration::from_millis(1100),
            &["Tab", "Return"],
        );
        let answer = open_dialog(Arc::new(AtomicBool::new(false)));
        presser.join().expect("keys sent");
        assert!(answer);
    }

    #[test]
    #[ignore = "opens a real dialog; run under Xvfb with SESAME_XDOTOOL set"]
    fn escape_answers_no_and_closes_the_dialog() {
        let presser = std::thread::spawn(|| {
            xdotool(&["search", "--sync", "--name", "Fill a login"]);
            std::thread::sleep(Duration::from_millis(1100));
            let xdotool = std::env::var("SESAME_XDOTOOL").unwrap_or_else(|_| "xdotool".to_string());
            let _ = Command::new(xdotool)
                .args([
                    "search",
                    "--name",
                    "Fill a login",
                    "windowfocus",
                    "--sync",
                    "key",
                    "Escape",
                ])
                .status();
        });
        let started = Instant::now();
        let answer = open_dialog(Arc::new(AtomicBool::new(false)));
        presser.join().expect("keys sent");
        assert!(!answer);
        assert!(started.elapsed() < Duration::from_secs(5));
        let xdotool = std::env::var("SESAME_XDOTOOL").unwrap_or_else(|_| "xdotool".to_string());
        let left = Command::new(xdotool)
            .args(["search", "--name", "Fill a login"])
            .stdout(std::process::Stdio::null())
            .status()
            .expect("xdotool runs");
        assert!(!left.success(), "the dialog is still open");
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

    #[test]
    #[ignore = "opens a real dialog; run under Xvfb with SESAME_XDOTOOL set"]
    fn another_window_still_takes_clicks_while_the_dialog_is_open() {
        init();
        let clicked = Arc::new(AtomicBool::new(false));
        let title = CString::new("Sesame main window").expect("title");
        let label = CString::new("Press").expect("label");
        let window = unsafe {
            let window = gtk_window_new(0);
            gtk_window_set_title(window, title.as_ptr());
            gtk_window_set_default_size(window, 200, 120);
            gtk_window_move(window, 420, 340);
            let button = gtk_button_new_with_label(label.as_ptr());
            let handler: unsafe extern "C" fn(*mut c_void, *mut c_void) = pressed;
            g_signal_connect_data(
                button,
                c"clicked".as_ptr(),
                Some(std::mem::transmute::<
                    unsafe extern "C" fn(*mut c_void, *mut c_void),
                    unsafe extern "C" fn(),
                >(handler)),
                Arc::as_ptr(&clicked) as *mut c_void,
                null_mut(),
                0,
            );
            gtk_container_add(window, button);
            gtk_widget_show_all(window);
            window
        };
        let stop = Arc::new(AtomicBool::new(false));
        let stopper = Arc::clone(&stop);
        let seen = Arc::clone(&clicked);
        let clicker = std::thread::spawn(move || {
            xdotool(&["search", "--sync", "--name", "Fill a login"]);
            xdotool(&[
                "search",
                "--sync",
                "--onlyvisible",
                "--name",
                "Sesame main window",
            ]);
            std::thread::sleep(Duration::from_millis(300));
            xdotool(&[
                "search",
                "--onlyvisible",
                "--name",
                "Sesame main window",
                "mousemove",
                "--window",
                "%1",
                "100",
                "60",
                "click",
                "1",
            ]);
            let deadline = Instant::now() + Duration::from_secs(3);
            while !seen.load(Ordering::Acquire) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(50));
            }
            stopper.store(true, Ordering::Release);
        });
        let receiver = open(stop, "Fill a login");
        let answer = wait_for(&receiver);
        clicker.join().expect("clicked");
        unsafe { gtk_widget_destroy(window) };
        settle();
        assert!(!answer);
        assert!(
            clicked.load(Ordering::Acquire),
            "the other window took no click"
        );
    }

    #[test]
    #[ignore = "opens a real dialog; run under Xvfb with SESAME_XDOTOOL set"]
    fn two_dialogs_open_at_once_each_return_their_own_answer() {
        init();
        let first_stop = Arc::new(AtomicBool::new(false));
        let stopper = Arc::clone(&first_stop);
        let first = open(first_stop, "Fill a login");
        let second = open(Arc::new(AtomicBool::new(false)), "Pair a device");
        let presser = std::thread::spawn(move || {
            xdotool(&["search", "--sync", "--name", "Pair a device"]);
            std::thread::sleep(Duration::from_millis(1100));
            xdotool(&[
                "search",
                "--name",
                "Pair a device",
                "windowfocus",
                "--sync",
                "key",
                "Tab",
                "Return",
            ]);
        });
        let second_answer = wait_for(&second);
        presser.join().expect("keys sent");
        stopper.store(true, Ordering::Release);
        let first_answer = wait_for(&first);
        assert!(second_answer);
        assert!(!first_answer);
    }
}
