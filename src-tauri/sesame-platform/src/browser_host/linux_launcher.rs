use std::path::PathBuf;

fn launcher_candidate(
    path: &std::path::Path,
    browser: Option<super::Browser>,
) -> Option<super::Browser> {
    #[cfg(not(all(feature = "wdio", debug_assertions)))]
    let _ = path;
    #[cfg(all(feature = "wdio", debug_assertions))]
    let browser = if option_env!("SESAME_BROWSER_TEST_EXECUTABLE")
        .is_some_and(|p| path == std::path::Path::new(p))
    {
        Some(super::Browser::Chromium)
    } else {
        browser
    };
    browser
}

fn installed_browser(path: &std::path::Path) -> Option<super::Browser> {
    use super::Browser;
    match path.to_str()? {
        "/opt/google/chrome/chrome"
        | "/usr/lib/chromium/chromium"
        | "/usr/lib/chromium/chrome"
        | "/usr/lib64/chromium-browser/chromium-browser"
        | "/usr/lib/chromium-browser/chromium-browser"
        | "/opt/microsoft/msedge/msedge"
        | "/opt/brave.com/brave/brave"
        | "/opt/vivaldi/vivaldi-bin"
        | "/opt/helium-browser-bin/helium"
        | "/opt/helium/helium" => Some(Browser::Chromium),
        "/usr/lib/firefox/firefox"
        | "/usr/lib/firefox/firefox-bin"
        | "/usr/lib64/firefox/firefox"
        | "/usr/lib64/firefox/firefox-bin"
        | "/usr/lib/firefox-esr/firefox-esr"
        | "/opt/firefox/firefox"
        | "/opt/firefox/firefox-bin" => Some(Browser::Firefox),
        _ => None,
    }
}

pub(super) fn launching_browser() -> Option<super::Browser> {
    use std::fs;
    use std::os::unix::fs::MetadataExt;
    let parent = unsafe { libc::getppid() };
    if parent <= 1 {
        return None;
    }
    let exe = format!("/proc/{parent}/exe");
    let path = fs::read_link(&exe).ok()?;
    let identity = fs::metadata(&exe).ok()?;
    let browser =
        installed_browser(&path).filter(|_| identity.uid() == 0 && identity.mode() & 0o022 == 0);
    let browser = launcher_candidate(&path, browser);
    let browser = browser?;
    let input = fs::read_link("/proc/self/fd/0").ok()?;
    let output = fs::read_link("/proc/self/fd/1").ok()?;
    let descriptors = fs::read_dir(format!("/proc/{parent}/fd"))
        .ok()?
        .flatten()
        .filter_map(|entry| fs::read_link(entry.path()).ok());
    browser_with_pipes(
        browser,
        input,
        output,
        descriptors,
        (parent, identity.dev(), identity.ino()),
        || {
            let current = fs::metadata(&exe).ok()?;
            Some((unsafe { libc::getppid() }, current.dev(), current.ino()))
        },
    )
}

fn browser_with_pipes(
    browser: super::Browser,
    input: PathBuf,
    output: PathBuf,
    descriptors: impl Iterator<Item = PathBuf>,
    original: (libc::pid_t, u64, u64),
    observe: impl FnOnce() -> Option<(libc::pid_t, u64, u64)>,
) -> Option<super::Browser> {
    if input == output
        || ![&input, &output]
            .iter()
            .all(|fd| fd.as_os_str().as_encoded_bytes().starts_with(b"pipe:["))
    {
        return None;
    }
    let mut reads = false;
    let mut writes = false;
    for pipe in descriptors {
        reads |= pipe == output;
        writes |= pipe == input;
        if reads && writes {
            return (observe()? == original).then_some(browser);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::Browser;
    use super::*;

    #[test]
    fn a_browser_filename_outside_an_installation_is_not_a_browser() {
        assert!(installed_browser(std::path::Path::new("/tmp/chrome")).is_none());
        assert!(installed_browser(std::path::Path::new("/tmp/usr/lib/firefox/firefox")).is_none());
        assert!(matches!(
            installed_browser(std::path::Path::new("/opt/google/chrome/chrome")),
            Some(Browser::Chromium)
        ));
    }

    #[test]
    fn recognized_browser_must_keep_both_pipes_and_its_identity() {
        let browser = installed_browser(std::path::Path::new("/usr/lib/firefox/firefox")).unwrap();
        let original = (23, 10, 52);
        let check = |input: &str, output: &str, current| {
            browser_with_pipes(
                browser,
                input.into(),
                output.into(),
                ["pipe:[1]", "pipe:[2]", "/dev/null"]
                    .into_iter()
                    .map(PathBuf::from),
                original,
                || current,
            )
        };
        assert!(check("pipe:[1]", "pipe:[2]", Some(original)).is_some());
        for (input, output) in [
            ("pipe:[1]", "pipe:[1]"),
            ("pipe:[1]", "pipe:[3]"),
            ("pipe:[4]", "pipe:[2]"),
            ("/dev/null", "pipe:[2]"),
        ] {
            assert!(check(input, output, Some(original)).is_none());
        }
        for current in [
            None,
            Some((1, 10, 52)),
            Some((23, 11, 52)),
            Some((23, 10, 53)),
        ] {
            assert!(check("pipe:[1]", "pipe:[2]", current).is_none());
        }
    }
}
