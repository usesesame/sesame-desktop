use sesame_platform::browser_host::registration;
use std::path::{Path, PathBuf};

pub const INSTALLED: bool = !cfg!(feature = "trial");

pub fn browser_helper(desktop: &Path) -> PathBuf {
    if INSTALLED {
        desktop.with_file_name(registration::HOST_FILE_NAME)
    } else {
        desktop.with_file_name(format!(
            "sesame-lattice-browser-host{}",
            std::env::consts::EXE_SUFFIX
        ))
    }
}

pub fn terminal_client(desktop: PathBuf) -> PathBuf {
    if !cfg!(windows) {
        desktop
    } else if INSTALLED {
        desktop.with_file_name("cli").join("sesame.exe")
    } else {
        desktop.with_file_name("sesame-lattice-cli.exe")
    }
}

pub fn installer_name(version: &str) -> String {
    let arch = std::env::consts::ARCH;
    if INSTALLED {
        let arch = if arch == "aarch64" { "arm64" } else { "x64" };
        format!("Sesame_{version}_{arch}-setup.exe")
    } else {
        format!("Sesame-Native-{arch}-setup.exe")
    }
}

pub fn startup_executable() -> Result<PathBuf, String> {
    let error = "Sesame could not locate its executable.";
    #[cfg(target_os = "linux")]
    if registration::appimage::running_from_appimage() {
        return std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| error.into());
    }
    std::env::current_exe().map_err(|_| error.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_sit_where_the_package_puts_them() {
        let folder = std::env::temp_dir();
        let desktop = folder.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        let suffix = std::env::consts::EXE_SUFFIX;
        let (helper, terminal) = if INSTALLED {
            (
                format!("sesame-browser-host{suffix}"),
                folder.join("cli").join("sesame.exe"),
            )
        } else {
            (
                format!("sesame-lattice-browser-host{suffix}"),
                folder.join("sesame-lattice-cli.exe"),
            )
        };
        assert_eq!(browser_helper(&desktop), folder.join(helper));
        assert_eq!(
            terminal_client(desktop.clone()),
            if cfg!(windows) { terminal } else { desktop }
        );
    }
}
