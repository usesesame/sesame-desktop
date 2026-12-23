#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Browser {
    Chromium,
    Firefox,
}

fn launcher_allowed(first: Option<&std::ffi::OsStr>, second: Option<&std::ffi::OsStr>) -> bool {
    #[cfg(target_os = "linux")]
    let browser = linux::launching_browser();
    #[cfg(windows)]
    let browser = crate::browser_pipe::launching_browser();
    #[cfg(not(any(windows, target_os = "linux")))]
    let browser = None;
    allowed_arguments(browser, first, second)
}

fn allowed_arguments(
    browser: Option<Browser>,
    first: Option<&std::ffi::OsStr>,
    second: Option<&std::ffi::OsStr>,
) -> bool {
    match browser {
        Some(Browser::Chromium) => launcher_origin_allowed(first),
        Some(Browser::Firefox) => firefox_launcher_allowed(second),
        None => false,
    }
}

fn firefox_launcher_allowed(extension_id: Option<&std::ffi::OsStr>) -> bool {
    extension_id.is_some_and(|value| value == std::ffi::OsStr::new(PINNED_FIREFOX_EXTENSION_ID))
}

fn launcher_origin_allowed(origin: Option<&std::ffi::OsStr>) -> bool {
    // Chrome registers the origin with a trailing slash but launches it bare; accept only those two spellings.
    origin.is_some_and(|value| {
        TRUSTED_CHROMIUM_EXTENSION_IDS.iter().any(|id| {
            let bare = format!("chrome-extension://{id}");
            value == std::ffi::OsStr::new(&bare)
                || value == std::ffi::OsStr::new(&format!("{bare}/"))
        })
    })
}
