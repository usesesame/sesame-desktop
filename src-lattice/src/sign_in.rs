use latticeui::secret::Secret;
use sesame_app::application::{DesktopEffects, lifecycle, unlock};
use sesame_app::vault::{RemoveUnlockPinRequest, SetUnlockPinRequest};
use sesame_lattice::host::HostCore;
use sesame_lattice::services::unproven;
use sesame_native_ui::backend::{Admission, Failure, PinChange, PinOutcome, SignIn};
use std::sync::Arc;
use zeroize::Zeroizing;

pub struct NativeSignIn(pub Arc<HostCore>);

fn status(core: &HostCore) -> Result<(bool, bool), Failure> {
    let guard = core.state.session.lock().map_err(|_| Failure::Storage)?;
    let session = guard.as_ref().ok_or(Failure::Denied)?;
    Ok((session.setup_complete, session.pin_wrap.is_some()))
}

fn owned(value: Secret) -> Zeroizing<String> {
    Zeroizing::new(value.expose().to_owned())
}

impl SignIn for NativeSignIn {
    fn open(&mut self, password: Secret, live: &dyn Fn() -> bool) -> Result<Admission, Failure> {
        self.0.write_session(live, |core| {
            lifecycle::unlock_vault_in_state(&core.state, &core.presence, core, owned(password))
                .map_err(unproven)?;
            match status(core) {
                Ok((true, _)) => Ok(Admission::Complete),
                Ok((false, _)) => Ok(Admission::NeedsKit),
                Err(error) => {
                    lifecycle::lock_and_notify(&core.state, core).map_err(|_| Failure::Storage)?;
                    Err(error)
                }
            }
        })
    }

    fn create(&mut self, password: Secret, live: &dyn Fn() -> bool) -> Result<Secret, Failure> {
        self.0.write_session(live, |core| {
            sesame_core::password_analysis::check_new_master_password(password.expose())
                .map_err(|_| Failure::Denied)?;
            let setup = unlock::create_vault_in_state(&core.state, core, owned(password))
                .map_err(|_| Failure::Storage)?;
            core.record_profile_created();
            Ok(setup.recovery_kit.into())
        })
    }

    fn save_kit(
        &mut self,
        kit: Secret,
        password: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        self.0.save_kit(None, kit, password, live)
    }
    fn restore_new(&mut self, secret: Secret, live: &dyn Fn() -> bool) -> Result<(), Failure> {
        self.0.restore_new_profile(secret, live)
    }
    fn replace_pending_kit(&mut self, live: &dyn Fn() -> bool) -> Result<Secret, Failure> {
        self.0.write_session(live, |core| {
            unlock::resume_recovery_setup_in_state(&core.state)
                .map(Secret::from)
                .map_err(|_| Failure::Storage)
        })
    }

    fn confirm(&mut self, kit: Secret, live: &dyn Fn() -> bool) -> Result<(), Failure> {
        self.0.write_session(live, |core| {
            unlock::complete_recovery_setup_in_state(&core.state, owned(kit)).map_err(|error| {
                if error == sesame_core::storage::WRONG_RECOVERY_KIT {
                    Failure::Denied
                } else {
                    Failure::Storage
                }
            })
        })
    }

    fn pin_enabled(&self) -> Result<bool, Failure> {
        match status(&self.0)? {
            (true, enabled) => Ok(enabled),
            _ => Err(Failure::Denied),
        }
    }

    fn pin_ready(&self) -> bool {
        unlock::get_vault_status_in_state(&self.0.state, self.0.as_ref())
            .is_ok_and(|status| status.pin_unlock_available)
    }

    fn change_pin(
        &mut self,
        change: PinChange,
        live: &dyn Fn() -> bool,
    ) -> Result<PinOutcome, Failure> {
        self.0.write_session(live, |core| {
            let (true, enabled) = status(core)? else {
                return Err(Failure::Denied);
            };
            match change {
                PinChange::Set { password, pin } if !enabled => {
                    sesame_core::storage::validate_new_unlock_pin(pin.expose())
                        .map_err(|error| Failure::Said(error.into()))?;
                    core.read_pin_throttle_state()
                        .map_err(|_| Failure::Storage)?;
                    unlock::set_unlock_pin_in_state(
                        &core.state,
                        &core.presence,
                        core,
                        SetUnlockPinRequest {
                            master_password: password.expose().to_owned(),
                            pin: pin.expose().to_owned(),
                        },
                    )
                    .map_err(|error| {
                        if error == sesame_core::storage::WRONG_CURRENT_PASSWORD {
                            Failure::Denied
                        } else if error.starts_with("Too many") {
                            unproven(error)
                        } else {
                            Failure::Storage
                        }
                    })?;
                    core.read_pin_throttle_state()
                        .map_err(|_| Failure::Storage)?
                        .filter(|record| record.failures == 0)
                        .ok_or(Failure::Storage)?;
                    Ok(PinOutcome::Enabled)
                }
                PinChange::Remove { password, kit } if enabled => {
                    let result = unlock::remove_unlock_pin_in_state(
                        &core.state,
                        &core.presence,
                        core,
                        RemoveUnlockPinRequest {
                            master_password: password.expose().to_owned(),
                            recovery_kit: kit.expose().to_owned(),
                        },
                    )
                    .map_err(|error| match error.as_str() {
                        sesame_core::storage::WRONG_RECOVERY_KIT
                        | sesame_core::storage::WRONG_CURRENT_PASSWORD => Failure::Denied,
                        message if message.starts_with("Too many") => Failure::Said(message.into()),
                        _ => Failure::Storage,
                    })?;
                    Ok(PinOutcome::Removed {
                        key_changed: result.key_changed,
                        backups_remaining: result.backups_remaining,
                    })
                }
                _ => Err(Failure::Conflict),
            }
        })
    }
}
