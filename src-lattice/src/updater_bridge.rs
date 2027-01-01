use crate::host::HostCore;
use sesame_app::network::native_updates::{self, NativeOffer};
use sesame_native_ui::approval::{AvailableUpdate, Event, UpdateProgress, UpdateStep};
use sesame_native_ui::updater;
use std::sync::{Arc, Weak, atomic::Ordering};

pub(crate) fn still_wanted(core: &HostCore, token: &Weak<()>, unlock: u64) -> bool {
    token.strong_count() > 0 && core.epoch_in(unlock).is_some()
}

pub(crate) fn start(core: Arc<HostCore>, epoch: u64, token: Weak<()>) -> bool {
    let Some((unlock, _)) = core.opened().filter(|(_, held)| *held == epoch) else {
        return false;
    };
    if core.bridge.update_active.swap(true, Ordering::AcqRel) {
        return false;
    }
    let worker = core.clone();
    let task = std::thread::Builder::new()
        .name("native-updates".into())
        .spawn(move || {
            let live = || still_wanted(&worker, &token, unlock);
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| "Sesame could not start the update check.".to_owned())
                .and_then(|runtime| {
                    let report = |progress| {
                        let update = Event::UpdateProgress(token.clone(), progress);
                        worker.bridge.send(update);
                    };
                    runtime.block_on(check(&worker, &token, &live, &report))
                });
            tell_confirmed(&worker);
            worker.bridge.update_active.store(false, Ordering::Release);
            if token.strong_count() > 0 {
                worker.bridge.send(Event::UpdateResult(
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

fn tell_confirmed(core: &HostCore) {
    if let Some(at) = native_updates::confirmed(core.paths().data_dir()) {
        let date = crate::services::when(at);
        core.bridge.send(Event::UpdateConfirmed(date));
    }
}

fn each_percent<'a>(
    version: &'a str,
    total: u64,
    report: &'a dyn Fn(UpdateProgress),
) -> impl Fn(u64) + 'a {
    let told = std::cell::Cell::new(None);
    move |received| {
        let percent = received
            .saturating_mul(100)
            .checked_div(total)
            .unwrap_or(0)
            .min(100) as u8;
        if told.replace(Some(percent)) != Some(percent) {
            report(UpdateProgress {
                version: version.into(),
                step: UpdateStep::Downloading(percent),
            });
        }
    }
}

pub(crate) fn watch(core: &Arc<HostCore>) {
    if !configured() {
        return;
    }
    tell_confirmed(core);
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
    tell_confirmed(core);
    if let Some(version) = found
        && updater::is_newer_version(installed, &version).unwrap_or(false)
    {
        let installs = place::find().is_some();
        core.bridge
            .send(Event::UpdateReady(AvailableUpdate { version, installs }));
    }
    true
}

async fn check(
    core: &HostCore,
    token: &Weak<()>,
    live: &dyn Fn() -> bool,
    report: &dyn Fn(UpdateProgress),
) -> Result<String, String> {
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
    let Some(place) = place::find() else {
        return Ok(updater::available_message(&version, false));
    };
    let update = Update {
        core,
        token,
        installed,
        version: &version,
        live,
        report,
    };
    place::install(&update, place).await
}

const CANCELLED: &str = "Update cancelled.";
const REJECTED: &str = "Sesame could not verify the native installer.";

struct Update<'a> {
    core: &'a HostCore,
    token: &'a Weak<()>,
    installed: &'a str,
    version: &'a str,
    live: &'a dyn Fn() -> bool,
    report: &'a dyn Fn(UpdateProgress),
}

impl Update<'_> {
    fn ask(&self, title: &str, detail: String, action: &str) -> Result<(), String> {
        self.core
            .bridge
            .ask(title, detail, vec![action.into()], false, self.live)
            .map(|_| ())
            .ok_or_else(|| CANCELLED.into())
    }

    async fn download(&self, offer: &NativeOffer) -> Result<Vec<u8>, String> {
        updater::validate_release_download_url(offer.url()).map_err(|_| REJECTED)?;
        if !(self.live)() {
            return Err(CANCELLED.into());
        }
        self.ask(
            "Download update",
            format!("Download Sesame {}?", self.version),
            "Download",
        )?;
        let received = each_percent(self.version, offer.artifact.bytes, self.report);
        received(0);
        offer.download(self.live, &received).await
    }

    async fn still_the_newest(&self) -> Result<(), String> {
        let profile = self.core.paths().data_dir();
        let newest = native_updates::latest(profile, self.installed).await?;
        if newest.as_deref() != Some(self.version) || !(self.live)() {
            return Err(REJECTED.into());
        }
        Ok(())
    }

    fn past_cancelling(&self) -> Result<Arc<()>, String> {
        self.token.upgrade().ok_or_else(|| CANCELLED.into())
    }

    fn installing(&self) {
        (self.report)(UpdateProgress {
            version: self.version.into(),
            step: UpdateStep::Installing,
        });
    }
}

#[cfg(windows)]
mod place {
    use super::{Update, native_updates};
    use sesame_app::application::updater::InstallerSignature;
    use sesame_native_ui::approval::Event;
    use sesame_platform::held_installer::{
        handoff_result, installer_parameters, refusal_message, stage_installer,
    };

    pub(super) struct Installer;

    pub(super) fn find() -> Option<Installer> {
        Some(Installer)
    }

    pub(super) async fn install(update: &Update<'_>, _: Installer) -> Result<String, String> {
        let version = update.version;
        let name = crate::edition::installer_name(version);
        let offer = native_updates::windows_offer(version, &name).await?;
        let signature = InstallerSignature::read(&offer.signature)?;
        let bytes = update.download(&offer.installer).await?;
        signature.verify(&bytes)?;
        if !(update.live)() {
            return Err(super::CANCELLED.into());
        }
        let held = stage_installer(&std::env::temp_dir(), &bytes)
            .map_err(refusal_message)?
            .hold(&offer.installer.artifact)
            .map_err(refusal_message)?;
        drop(bytes);
        update.ask(
            "Install update",
            format!("Sesame will lock the vault and close to install version {version}."),
            "Lock and install",
        )?;
        update.still_the_newest().await?;
        let _past_cancelling = update.past_cancelling()?;
        update.core.lock_for_update(update.live)?;
        update.installing();
        let started = held
            .launch(&installer_parameters(&[]))
            .map_err(refusal_message)?;
        handoff_result(started.hand_off(std::time::Duration::from_secs(60)))
            .map_err(refusal_message)?;
        update.core.bridge.send(Event::Quit);
        Ok("The installer has started.".into())
    }
}

#[cfg(target_os = "linux")]
mod place {
    use super::{Update, native_updates};
    use sesame_native_ui::approval::Event;
    use sesame_platform::linux_update::Installed;

    pub(super) fn find() -> Option<Installed> {
        (crate::edition::INSTALLED && native_updates::can_install())
            .then(Installed::here)
            .flatten()
    }

    pub(super) async fn install(update: &Update<'_>, place: Installed) -> Result<String, String> {
        place.can_be_replaced()?;
        let offer = native_updates::linux_offer(update.version, place.format()).await?;
        let bytes = update.download(&offer.package).await?;
        update.ask(
            "Install update",
            restart_question(update.version, place.asks_for_a_password()),
            "Install and restart",
        )?;
        update.still_the_newest().await?;
        let _past_cancelling = update.past_cancelling()?;
        update.installing();
        place.install(&bytes, &offer.manifest)?;
        crate::restart::after_closing(place.program());
        update.core.bridge.send(Event::Quit);
        Ok("Sesame is updated. Restarting now.".into())
    }

    pub(super) fn restart_question(version: &str, asks_for_a_password: bool) -> String {
        if asks_for_a_password {
            format!(
                "Your system will ask for a password to install version {version}. Sesame then locks the vault and restarts."
            )
        } else {
            format!("Sesame will lock the vault and restart to install version {version}.")
        }
    }
}

#[cfg(test)]
#[test]
fn a_download_reports_each_percent_once() {
    let seen = std::cell::RefCell::new(Vec::new());
    let report = |progress: UpdateProgress| seen.borrow_mut().push(progress);
    let received = each_percent("9.9.9", 1000, &report);
    for bytes in [0, 4, 9, 10, 500, 505, 1000] {
        received(bytes);
    }
    let steps: Vec<_> = seen.borrow().iter().map(|seen| seen.step).collect();
    assert_eq!(steps, [0, 1, 50, 100].map(UpdateStep::Downloading));
    assert_eq!(seen.borrow()[0].version, "9.9.9");
}
