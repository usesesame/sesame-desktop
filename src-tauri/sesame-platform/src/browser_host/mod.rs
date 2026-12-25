mod launcher;
#[cfg(target_os = "linux")]
mod linux_launcher;
mod manifests;
mod origins;
mod relay;

pub mod identity;
pub mod registration;

pub use launcher::{launcher_allowed, Browser};
pub use manifests::{firefox_manifest_bytes, manifest_bytes, HOST_NAME};
pub use relay::serve;
