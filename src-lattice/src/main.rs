#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

#[cfg(target_os = "linux")]
use sesame_platform::linux_update;
use sesame_platform::wiping_allocator::WipingAllocator;

#[global_allocator]
static ALLOCATOR: WipingAllocator = WipingAllocator(std::alloc::System);

mod launcher;
mod notes;
mod sign_in;
#[cfg(feature = "test-bridge")]
mod test_bridge;

#[cfg(any(target_os = "linux", windows))]
fn connect(
    dark: bool,
    core: std::sync::Arc<sesame_lattice::host::HostCore>,
    monitor: latticeui::platform::session::Monitor,
    create: bool,
) -> sesame_native_ui::Application {
    sesame_native_ui::Application::with_sign_in(
        dark,
        sesame_lattice::host::LatticeVaultHost::new(core.clone()),
        sign_in::NativeSignIn(core.clone()),
        Some(Box::new(notes::NativeNotes(core))),
        create,
        monitor,
    )
    .with_shell_host(sesame_native_ui::shell_bridge::BrowserHost)
}

#[cfg(test)]
mod hover_tests;
#[cfg(test)]
mod setup_tests;
#[cfg(test)]
mod test_profile;
#[cfg(test)]
mod test_window;

fn main() -> std::process::ExitCode {
    if sesame_lattice::dll_search::harden_process().is_err() {
        return std::process::ExitCode::FAILURE;
    }
    sesame_platform::certificate_environment::remove_certificate_overrides();
    #[cfg(target_os = "linux")]
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    #[cfg(target_os = "linux")]
    if args
        .first()
        .is_some_and(sesame_lattice::terminal_client::is_terminal_verb)
    {
        return std::process::ExitCode::from(sesame_lattice::run_terminal_command(&args) as u8);
    }
    #[cfg(target_os = "linux")]
    if sesame_lattice::edition::INSTALLED
        && args
            .first()
            .is_some_and(|first| first == linux_update::INSTALL_ARGUMENT)
    {
        return match linux_update::install_as_administrator(&args, env!("CARGO_PKG_VERSION")) {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                std::process::ExitCode::FAILURE
            }
        };
    }
    #[cfg(target_os = "linux")]
    if sesame_lattice::edition::INSTALLED {
        linux_update::remember_started_image();
    }
    if sesame_lattice::crash_protection::harden_process().is_err() {
        eprintln!("Sesame could not start process protection.");
        return std::process::ExitCode::FAILURE;
    }
    if let Err(error) = launcher::run() {
        eprintln!("{error}");
        return std::process::ExitCode::FAILURE;
    }
    #[cfg(target_os = "linux")]
    if let Some(error) = sesame_lattice::restart::into_the_update() {
        eprintln!("Sesame is updated but could not start again. {error}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
