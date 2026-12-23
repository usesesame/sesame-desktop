use std::io::{self, ErrorKind, Read, Write};
use std::path::Path;
use zeroize::Zeroizing;
pub(crate) mod registration;
const HOST_NAME: &str = "app.usesesame.browser";
include!("../../src-tauri/src/adapters/platform/browser_host/manifests.rs");

pub(crate) fn stage_manifests(profile: &Path, host: &Path) -> Result<(), String> {
    let error = "Sesame could not prepare the trial browser folder.";
    let root = profile.parent().ok_or(error)?.join("browser");
    let chromium = root.join("chromium");
    let hosts = chromium.join("NativeMessagingHosts");
    let firefox = root.join("firefox");
    for dir in [&root, &chromium, &hosts, &firefox] {
        if !dir.try_exists().map_err(|_| error)? {
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(dir).map_err(|_| error)?;
        }
        if !registration::ordinary(dir) || !dir.is_dir() {
            return Err(error.into());
        }
    }
    for (folder, manifest) in [
        (hosts, manifest_bytes(host)),
        (firefox, firefox_manifest_bytes(host)),
    ] {
        let file = folder.join(format!("{HOST_NAME}.json"));
        if file.is_symlink() {
            return Err(error.into());
        }
        let bytes = manifest.map_err(|_| error)?;
        if file.try_exists().map_err(|_| error)? {
            if !registration::ordinary(&file) || !file.is_file() {
                return Err(error.into());
            }
            if std::fs::read(&file).map_err(|_| error)? == bytes {
                continue;
            }
            #[cfg(windows)]
            return Err(error.into());
        }
        sesame_core::storage::atomic_replace(&file, &bytes)?;
    }
    Ok(())
}

use crate::browser_protocol::{
    BrowserRequest, BrowserResponse, MAX_NATIVE_MESSAGE_BYTES, supported_protocol_version,
};

include!("../../src-tauri/src/adapters/platform/browser_host/origins.rs");
include!("../../src-tauri/src/adapters/platform/browser_host/launcher.rs");
include!("../../src-tauri/src/adapters/platform/browser_host/relay.rs");

#[cfg(target_os = "linux")]
mod linux {
    use std::path::PathBuf;
    fn launcher_candidate(
        _: &std::path::Path,
        browser: Option<super::Browser>,
    ) -> Option<super::Browser> {
        browser
    }
    include!("../../src-tauri/src/adapters/platform/browser_host/linux_launcher.rs");
}

#[cfg(target_os = "linux")]
pub(crate) mod appimage {
    use sha2::{Digest, Sha256};
    use std::{
        fs::File,
        io::{self, ErrorKind, Read, Seek, SeekFrom},
        path::Path,
    };
    include!("../../src-tauri/src/adapters/platform/browser_host/identity.rs");
}

fn launch_desktop_app() -> bool {
    false
}

pub fn run() {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    let second = args.next();
    if launcher_allowed(first.as_deref(), second.as_deref()) {
        let _ = serve(io::stdin().lock(), io::stdout().lock());
    }
}
