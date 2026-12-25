use sesame_platform::browser_host::{
    HOST_NAME, firefox_manifest_bytes, launcher_allowed, manifest_bytes, serve,
};
use std::io;
use std::path::Path;
pub(crate) mod registration;

pub(crate) fn stage_manifests(profile: &Path, host: &Path) -> Result<(), String> {
    let error = "Sesame could not prepare the trial browser folder.";
    let root = profile.parent().ok_or(error)?.join("browser");
    let chromium = root.join("chromium");
    let hosts = chromium.join("NativeMessagingHosts");
    let firefox = root.join("firefox");
    for dir in [&root, &chromium, &hosts, &firefox] {
        if !dir.try_exists().map_err(|_| error)? {
            #[cfg_attr(windows, allow(unused_mut))]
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

pub fn run() {
    if crate::edition::INSTALLED {
        sesame_platform::browser_host::registration::run(crate::diagnostics::record_browser_helper);
        return;
    }
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    let second = args.next();
    if launcher_allowed(first.as_deref(), second.as_deref()) {
        let _ = serve(io::stdin().lock(), io::stdout().lock(), || false);
    }
}
