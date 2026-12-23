use std::process::ExitCode;

fn main() -> ExitCode {
    if sesame_lattice::protect_helper().is_err() {
        return ExitCode::FAILURE;
    }
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    #[cfg(target_os = "linux")]
    if args
        .first()
        .is_some_and(sesame_lattice::terminal_client::is_terminal_verb)
    {
        use std::os::unix::process::CommandExt;
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe.with_file_name("sesame-lattice"))
                .args(args)
                .exec();
        }
        return ExitCode::FAILURE;
    }
    ExitCode::from(sesame_lattice::terminal_client::run_from_environment(&args) as u8)
}
