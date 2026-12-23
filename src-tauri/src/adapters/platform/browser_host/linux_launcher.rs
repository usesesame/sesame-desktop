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
