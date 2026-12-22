#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod launcher;
mod notes;
mod sign_in;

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
    if let Err(error) = launcher::run() {
        eprintln!("{error}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
