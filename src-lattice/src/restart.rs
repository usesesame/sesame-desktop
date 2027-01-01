use std::io::Error;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

static UPDATED_PROGRAM: OnceLock<PathBuf> = OnceLock::new();
const OLD_IMAGE_VARIABLES: [&str; 4] = ["APPIMAGE", "APPDIR", "ARGV0", "OWD"];

pub(crate) fn after_closing(program: &Path) {
    let _ = UPDATED_PROGRAM.set(program.to_path_buf());
}

pub fn into_the_update() -> Option<Error> {
    let program = UPDATED_PROGRAM.get()?;
    let mut command = Command::new(program);
    for name in OLD_IMAGE_VARIABLES {
        command.env_remove(name);
    }
    crate::crash_protection::end_executable_witness();
    close_everything_on_exec();
    Some(command.exec())
}

fn close_everything_on_exec() {
    const FIRST_AFTER_STANDARD_STREAMS: libc::c_uint = 3;
    // SAFETY: this only marks this process's own descriptors to close on exec.
    unsafe {
        libc::syscall(
            libc::SYS_close_range,
            FIRST_AFTER_STANDARD_STREAMS,
            libc::c_uint::MAX,
            libc::CLOSE_RANGE_CLOEXEC,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_updated_program_replaces_this_one_and_inherits_nothing_of_the_old_image() {
        const SCRIPT: &str = "SESAME_RESTART_TEST_PROGRAM";
        if let Some(script) = std::env::var_os(SCRIPT) {
            let left_open = std::fs::File::open("/dev/null").unwrap();
            // SAFETY: the descriptor belongs to the open file above.
            unsafe { libc::fcntl(left_open.as_raw_fd(), libc::F_SETFD, 0) };
            assert!(into_the_update().is_none());
            after_closing(Path::new(&script));
            panic!("{:?}", into_the_update());
        }
        let folder =
            std::env::temp_dir().join(format!("sesame-restart-test-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let script = folder.join("updated");
        std::fs::write(
            &script,
            "#!/bin/sh\necho \"updated:$APPIMAGE:$APPDIR:$KEPT:$(ls -l /proc/$$/fd | grep -c /dev/null)\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        let finished = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", std::thread::current().name().unwrap()])
            .env(SCRIPT, &script)
            .env("APPIMAGE", "/home/reader/Sesame.AppImage")
            .env("APPDIR", "/tmp/.mount_Sesame")
            .env("KEPT", "kept")
            .stdin(std::process::Stdio::piped())
            .output()
            .unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        let output = String::from_utf8_lossy(&finished.stdout);
        assert!(output.contains("updated:::kept:0"), "{output}");
    }
}
