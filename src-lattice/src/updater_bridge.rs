use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use sesame_app::application::updater as app_updater;
use sesame_native_ui::updater::{
    self, Ed25519Verifier, MinisignPublicKey, UpdateError, UpdateTransport, VerifiedUpdatePackage,
};

pub const PINNED_MINISIGN_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEM0MTgyNTgwRUM5RDMwQTUKUldTbE1KM3NnQ1VZeEdPYTE0SENEMlFYZnFIN3ZvRzVndGVEWUpCY2ZYSTZvVlNDNkRLdmtSWGsK";

pub struct DalekEd25519Verifier;

impl Ed25519Verifier for DalekEd25519Verifier {
    fn verify(&self, public_key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
        let Ok(verifying_key) = VerifyingKey::from_bytes(public_key) else {
            return false;
        };
        let sig = Signature::from_bytes(signature);
        verifying_key.verify(message, &sig).is_ok()
    }
}

pub fn pinned_release_pubkey() -> Result<MinisignPublicKey, UpdateError> {
    updater::parse_minisign_pubkey(PINNED_MINISIGN_PUBKEY)
}

pub fn verify_update_for_host(
    os: &str,
    arch: &str,
    current_version: &str,
    pubkey: &MinisignPublicKey,
    transport: &mut impl UpdateTransport,
    relaunch_args: &[String],
) -> Result<VerifiedUpdatePackage, UpdateError> {
    app_updater::updater_platform_for(os).map_err(|_| {
        UpdateError::UnsupportedPlatform("In-app updates are disabled on this platform.")
    })?;
    let verified = updater::check_and_verify_update(
        os,
        arch,
        current_version,
        pubkey,
        transport,
        &DalekEd25519Verifier,
        relaunch_args,
    )?;
    Ok(verified)
}

use crate::host::HostCore;
use sesame_app::network::native_updates;
use sesame_native_ui::approval::Event;
use std::sync::{Arc, Weak, atomic::Ordering};

#[cfg(windows)]
use sesame_platform::held_installer as installer;

pub(crate) fn start(core: Arc<HostCore>, epoch: u64, token: Weak<()>) -> bool {
    if core.bridge.update_active.swap(true, Ordering::AcqRel) {
        return false;
    }
    let generation = core.bridge.generation.load(Ordering::Acquire);
    let worker = core.clone();
    let task = std::thread::Builder::new()
        .name("native-updates".into())
        .spawn(move || {
            let live = || {
                token.strong_count() > 0
                    && worker.state.session_epoch() == epoch
                    && worker.bridge.generation.load(Ordering::Acquire) == generation
            };
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Sesame could not start the update check.".to_owned())
                .and_then(|runtime| runtime.block_on(check(&worker, &live)));
            worker.bridge.update_active.store(false, Ordering::Release);
            if token.strong_count() > 0 && worker.state.session_epoch() == epoch {
                worker.bridge.send(Event::UpdateResult(
                    epoch,
                    token,
                    result.unwrap_or_else(|message| message),
                ));
            }
        });
    if task.is_err() {
        core.bridge.update_active.store(false, Ordering::Release);
        return false;
    }
    true
}

const DAY: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
const HOUR: std::time::Duration = std::time::Duration::from_secs(60 * 60);

pub(crate) fn configured() -> bool {
    native_updates::configured()
}

pub(crate) fn watch(core: &Arc<HostCore>) {
    if !configured() {
        return;
    }
    let core = Arc::downgrade(core);
    let _ = std::thread::Builder::new()
        .name("update-watch".into())
        .spawn(move || {
            while let Some(host) = core.upgrade() {
                let wait = if host.preferences().update_checks && look(&host) {
                    DAY
                } else {
                    HOUR
                };
                drop(host);
                std::thread::sleep(wait);
            }
        });
}

fn look(core: &HostCore) -> bool {
    let installed = env!("CARGO_PKG_VERSION");
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return false;
    };
    let Ok(found) = runtime.block_on(native_updates::latest(core.paths().data_dir(), installed))
    else {
        return false;
    };
    if let Some(version) = found
        && updater::is_newer_version(installed, &version).unwrap_or(false)
    {
        core.bridge.send(Event::UpdateReady(version));
    }
    true
}

async fn check(core: &HostCore, live: &dyn Fn() -> bool) -> Result<String, String> {
    if !live() {
        return Err("Update check cancelled.".into());
    }
    let installed = env!("CARGO_PKG_VERSION");
    let Some(version) = native_updates::latest(core.paths().data_dir(), installed).await? else {
        return Ok(format!("Sesame {installed} is up to date."));
    };
    if !updater::is_newer_version(installed, &version).unwrap_or(false) || !live() {
        return Err("Sesame could not confirm the update version.".into());
    }
    #[cfg(not(windows))]
    return Ok(format!(
        "Sesame {version} is available. Get it where you downloaded Sesame, or through your package manager."
    ));
    #[cfg(windows)]
    install(core, installed, &version, live).await
}

#[cfg(windows)]
async fn install(
    core: &HostCore,
    installed: &str,
    version: &str,
    live: &dyn Fn() -> bool,
) -> Result<String, String> {
    use installer::{refusal_message, stage_installer};
    let rejected = "Sesame could not verify the native installer.";
    let cancelled = "Update cancelled.";
    let offer = native_updates::offer(version, &crate::edition::installer_name(version)).await?;
    let key = pinned_release_pubkey().map_err(|_| rejected)?;
    let configured =
        updater::parse_minisign_pubkey(option_env!("SESAME_UPDATER_PUBLIC_KEY").ok_or(rejected)?)
            .map_err(|_| rejected)?;
    if configured != key || !live() {
        return Err(rejected.into());
    }
    updater::validate_release_download_url(offer.url()).map_err(|_| rejected)?;
    let signature = updater::parse_minisign_signature(&offer.signature).map_err(|_| rejected)?;
    if signature.key_id != key.key_id {
        return Err(rejected.into());
    }
    core.bridge
        .ask(
            "Download update",
            format!("Download Sesame {version} for Windows?"),
            vec!["Download".into()],
            false,
            live,
        )
        .ok_or(cancelled)?;
    let bytes = offer.download(live).await?;
    updater::verify_downloaded_artifact(&bytes, offer.artifact.bytes, &offer.artifact.sha256)
        .map_err(|_| rejected)?;
    updater::verify_minisign_signature(&key, &signature, &bytes, &DalekEd25519Verifier)
        .map_err(|_| rejected)?;
    if !live() {
        return Err(cancelled.into());
    }
    let held = stage_installer(&std::env::temp_dir(), &bytes)
        .map_err(refusal_message)?
        .hold(&offer.artifact)
        .map_err(refusal_message)?;
    drop(bytes);
    core.bridge
        .ask(
            "Install update",
            format!("Sesame will lock the vault and close to install version {version}."),
            vec!["Lock and install".into()],
            false,
            live,
        )
        .ok_or(cancelled)?;
    if native_updates::latest(core.paths().data_dir(), installed)
        .await?
        .as_deref()
        != Some(version)
        || !live()
    {
        return Err(rejected.into());
    }
    core.lock_for_update(live)?;
    let started = held
        .launch(&installer::installer_parameters(&[]))
        .map_err(refusal_message)?;
    installer::handoff_result(started.hand_off(std::time::Duration::from_secs(60)))
        .map_err(refusal_message)?;
    core.bridge.send(Event::Quit);
    Ok("The installer has started.".into())
}
