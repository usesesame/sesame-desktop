use crate::host::HostCore;
use sesame_app::network::website_icons::IconCache;
use sesame_native_ui::{
    approval::Event,
    backend::{Failure, SiteIcons, Stamp},
};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[derive(Default)]
pub(crate) struct Icons {
    cache: IconCache,
    current: Mutex<(u64, SiteIcons)>,
}
impl Icons {
    pub fn stop(&self) {
        let _ = self.cache.invalidate();
        if let Ok(mut state) = self.current.lock() {
            *state = Default::default();
        }
    }
}

impl HostCore {
    pub(crate) fn remove_icon_cache(&self) -> Result<(), Failure> {
        self.icons.stop();
        self.icons
            .cache
            .clear(&self.icon_path())
            .map_err(|_| Failure::Storage)
    }

    pub(crate) fn clear_icon_cache(&self, epoch: u64) -> Result<(), Failure> {
        let kept = self
            .icons
            .current
            .lock()
            .ok()
            .filter(|state| state.0 == epoch && state.1.enabled)
            .map(|state| state.1.generation);
        self.remove_icon_cache()?;
        if let Some(generation) = kept
            && let Ok(mut state) = self.icons.current.lock()
        {
            *state = (
                epoch,
                SiteIcons {
                    enabled: true,
                    generation: generation.wrapping_add(1),
                    ..Default::default()
                },
            );
        }
        Ok(())
    }

    fn icon_path(&self) -> PathBuf {
        self.paths().website_icons_dir()
    }

    pub(crate) fn icon_snapshot(&self, epoch: u64) -> SiteIcons {
        let mut view = self
            .icons
            .current
            .lock()
            .ok()
            .filter(|s| s.0 == epoch)
            .map(|s| s.1.clone())
            .unwrap_or_default();
        if let Ok(status) = self.icons.cache.status(&self.icon_path()) {
            view.bytes = status.size_bytes;
            view.count = status.icon_count;
        }
        view
    }

    pub(crate) fn enable_icons(
        self: &Arc<Self>,
        stamp: Stamp,
        proof: latticeui::secret::Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        self.confirm_change(stamp, proof, live, || self.start_icon_worker(stamp, live))
    }

    pub(crate) fn resume_icons(self: &Arc<Self>) {
        if !self.preferences().site_icons {
            return;
        }
        let Ok((stamp, _)) = self.current() else {
            return;
        };
        let started = self
            .icons
            .current
            .lock()
            .is_ok_and(|state| state.0 == stamp.epoch && state.1.enabled);
        if !started {
            let _ = self.start_icon_worker(stamp, &|| true);
        }
    }

    fn start_icon_worker(
        self: &Arc<Self>,
        stamp: Stamp,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        let (now, snapshot) = self.current()?;
        if now != stamp || !live() {
            return Err(Failure::Conflict);
        }
        self.icons.stop();
        let dir = self.icon_path();
        let logins = snapshot
            .entries
            .into_iter()
            .map(|r| r.id)
            .collect::<Vec<_>>();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| Failure::Storage)?;
        let generation = self
            .icons
            .cache
            .invalidate()
            .map_err(|_| Failure::Storage)?;
        let epoch = stamp.epoch;
        let mut view = SiteIcons {
            enabled: true,
            loading: true,
            generation,
            ..Default::default()
        };
        *self.icons.current.lock().map_err(|_| Failure::Storage)? = (epoch, view.clone());
        let core = self.clone();
        let task = std::thread::Builder::new()
            .name("website-icons".into())
            .spawn(move || {
                let current = || core.state.session_epoch() == epoch;
                let publish = |view: &SiteIcons| {
                    let Ok(mut active) = core.icons.current.lock() else {
                        return false;
                    };
                    if !current() || active.0 != epoch || active.1.generation != generation {
                        return false;
                    }
                    active.1 = view.clone();
                    drop(active);
                    core.bridge.send(Event::Icons(epoch, view.clone()));
                    true
                };
                let mut hosts = BTreeSet::new();
                for id in logins {
                    if hosts.len() >= 500 {
                        break;
                    }
                    if !current()
                        || !core
                            .icons
                            .current
                            .lock()
                            .is_ok_and(|s| s.1.generation == generation)
                    {
                        return;
                    }
                    let host = core.state.session.lock().ok().and_then(|guard| {
                        let session = guard.as_ref().filter(|_| current())?;
                        let item = session.open_item(&id).ok()?;
                        let sesame_app::vault::TaggedItem::Login(login) = &*item else {
                            return None;
                        };
                        sesame_core::saved_web_url(&login.url)?
                            .host_str()
                            .map(str::to_owned)
                    });
                    let Some(host) = host else { continue };
                    if !hosts.insert(host.clone()) {
                        continue;
                    }
                    let i = hosts.len() - 1;
                    if let Ok(Some(icon)) =
                        runtime.block_on(core.icons.cache.load(&dir, generation, &host, current))
                        && let Some(image) =
                            sesame_native_ui::site_graphic(icon.width, icon.height, &icon.rgba)
                    {
                        view.images.insert(host, image);
                    }
                    if (i == 0 || i % 16 == 15) && !publish(&view) {
                        return;
                    }
                }
                view.loading = false;
                if let Ok(status) = core.icons.cache.status(&dir) {
                    view.count = status.icon_count;
                    view.bytes = status.size_bytes;
                }
                publish(&view);
            });
        if task.is_err() {
            self.icons.stop();
            return Err(Failure::Storage);
        }
        Ok(())
    }
}
