use sha2::{Digest, Sha256};

use crate::application::updater::ReceiptArtifact;

pub(crate) fn installer_parameters(arguments: &[String]) -> String {
    let mut parts = vec![
        "/P".to_string(),
        "/UPDATE".to_string(),
        "/R".to_string(),
        "/ARGS".to_string(),
    ];
    parts.extend(
        arguments
            .iter()
            .map(|argument| quote_installer_argument(argument)),
    );
    parts.join(" ")
}

pub(crate) fn quote_installer_argument(argument: &str) -> String {
    let quote = argument.is_empty() || argument.contains([' ', '\t', '/']);
    let mut quoted = String::with_capacity(argument.len() + 2);
    if quote {
        quoted.push('"');
    }
    let mut backslashes = 0;
    for character in argument.chars() {
        if character == '\\' {
            backslashes += 1;
        } else {
            if character == '"' {
                quoted.extend(std::iter::repeat_n('\\', backslashes + 1));
            }
            backslashes = 0;
        }
        quoted.push(character);
    }
    if quote {
        quoted.extend(std::iter::repeat_n('\\', backslashes));
        quoted.push('"');
    }
    quoted
}

pub(crate) fn matches_receipt(bytes: &[u8], artifact: &ReceiptArtifact) -> bool {
    let digest = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    bytes.len() as u64 == artifact.bytes && digest == artifact.sha256
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstallerRefusal {
    Staging,
    Shared,
    Changed,
    Link,
    Cancelled,
    Launch(u32),
    Stopped,
}

pub(crate) fn launch_refusal(code: u32) -> InstallerRefusal {
    const ERROR_CANCELLED: u32 = 1223;
    if code == ERROR_CANCELLED {
        InstallerRefusal::Cancelled
    } else {
        InstallerRefusal::Launch(code)
    }
}

pub(crate) fn refusal_message(refusal: InstallerRefusal) -> String {
    match refusal {
        InstallerRefusal::Staging => "Sesame could not prepare the verified update for install.",
        InstallerRefusal::Shared | InstallerRefusal::Changed | InstallerRefusal::Link => {
            "Another program touched the update installer before it started, so Sesame did not run it."
        }
        InstallerRefusal::Cancelled => "The update was cancelled before it started.",
        InstallerRefusal::Launch(_) => "Sesame could not start the verified update.",
        InstallerRefusal::Stopped => "The update installer closed before it started the update.",
    }
    .to_string()
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InstallerState {
    Starting,
    Ready,
    Exited(Option<u32>),
}

#[cfg(any(windows, test))]
pub(crate) fn handoff_result(state: InstallerState) -> Result<(), InstallerRefusal> {
    match state {
        InstallerState::Ready | InstallerState::Starting | InstallerState::Exited(Some(0)) => {
            Ok(())
        }
        InstallerState::Exited(_) => Err(InstallerRefusal::Stopped),
    }
}

#[cfg(any(windows, test))]
pub(crate) fn wait_for_handoff(
    limit: std::time::Duration,
    step: std::time::Duration,
    mut poll: impl FnMut(std::time::Duration) -> InstallerState,
) -> InstallerState {
    let deadline = std::time::Instant::now() + limit;
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return poll(std::time::Duration::ZERO);
        }
        let state = poll(step.min(left));
        if state != InstallerState::Starting {
            return state;
        }
    }
}

#[cfg(windows)]
pub(crate) use held::stage_installer;

#[cfg(windows)]
mod held {
    use std::ffi::OsStr;
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Read, Write};
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_SHARING_VIOLATION, HANDLE, WAIT_FAILED, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, WaitForInputIdle, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW;

    use super::{
        launch_refusal, matches_receipt, wait_for_handoff, InstallerRefusal, InstallerState,
    };
    use crate::application::updater::ReceiptArtifact;

    pub(crate) struct StagedInstaller {
        folder: Option<File>,
        folder_path: PathBuf,
        path: PathBuf,
        file_created: bool,
    }

    pub(crate) struct HeldInstaller {
        file: Option<File>,
        staged: StagedInstaller,
    }

    pub(crate) struct StartedInstaller {
        process: HANDLE,
    }

    use crate::application::updater::staging_name as random_name;

    fn is_reparse_point(metadata: &fs::Metadata) -> bool {
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }

    pub(crate) fn stage_installer(
        root: &Path,
        bytes: &[u8],
    ) -> Result<StagedInstaller, InstallerRefusal> {
        stage_named(root, &random_name(""), &random_name(".exe"), bytes)
    }

    pub(super) fn stage_named(
        root: &Path,
        folder_name: &str,
        file_name: &str,
        bytes: &[u8],
    ) -> Result<StagedInstaller, InstallerRefusal> {
        let folder_path = root.join(folder_name);
        fs::create_dir(&folder_path).map_err(|_| InstallerRefusal::Staging)?;
        let mut staged = StagedInstaller {
            folder: None,
            path: folder_path.join(file_name),
            file_created: false,
            folder_path,
        };
        staged.folder = Some(open_folder(&staged.folder_path)?);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&staged.path)
            .map_err(|_| InstallerRefusal::Staging)?;
        staged.file_created = true;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|_| InstallerRefusal::Staging)?;
        Ok(staged)
    }

    pub(super) fn open_folder(path: &Path) -> Result<File, InstallerRefusal> {
        let folder = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)
            .map_err(|error| sharing_refusal(&error, InstallerRefusal::Staging))?;
        let metadata = folder.metadata().map_err(|_| InstallerRefusal::Staging)?;
        if !metadata.is_dir() || is_reparse_point(&metadata) {
            return Err(InstallerRefusal::Link);
        }
        Ok(folder)
    }

    fn sharing_refusal(error: &io::Error, otherwise: InstallerRefusal) -> InstallerRefusal {
        if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) {
            InstallerRefusal::Shared
        } else {
            otherwise
        }
    }

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(Some(0)).collect()
    }

    impl StagedInstaller {
        #[cfg(test)]
        pub(crate) fn path(&self) -> &Path {
            &self.path
        }

        #[cfg(test)]
        pub(crate) fn folder_path(&self) -> &Path {
            &self.folder_path
        }

        pub(crate) fn hold(
            self,
            artifact: &ReceiptArtifact,
        ) -> Result<HeldInstaller, InstallerRefusal> {
            let mut held = HeldInstaller {
                file: None,
                staged: self,
            };
            let file = OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&held.staged.path)
                .map_err(|error| sharing_refusal(&error, InstallerRefusal::Changed))?;
            let metadata = file.metadata().map_err(|_| InstallerRefusal::Changed)?;
            held.file = Some(file);
            if !metadata.is_file() || is_reparse_point(&metadata) {
                return Err(InstallerRefusal::Link);
            }
            let mut contents = Vec::new();
            held.file
                .as_ref()
                .ok_or(InstallerRefusal::Changed)?
                .take(artifact.bytes.saturating_add(1))
                .read_to_end(&mut contents)
                .map_err(|_| InstallerRefusal::Changed)?;
            if !matches_receipt(&contents, artifact) {
                return Err(InstallerRefusal::Changed);
            }
            Ok(held)
        }
    }

    impl Drop for StagedInstaller {
        fn drop(&mut self) {
            self.folder = None;
            if self.file_created {
                let _ = fs::remove_file(&self.path);
            }
            let _ = fs::remove_dir(&self.folder_path);
        }
    }

    impl HeldInstaller {
        #[cfg(test)]
        pub(crate) fn path(&self) -> &Path {
            &self.staged.path
        }

        #[cfg(test)]
        pub(crate) fn folder_path(&self) -> &Path {
            &self.staged.folder_path
        }

        pub(crate) fn start<T>(&self, launcher: impl FnOnce(&Path) -> T) -> T {
            launcher(&self.staged.path)
        }

        pub(crate) fn launch(
            &self,
            parameters: &str,
        ) -> Result<StartedInstaller, InstallerRefusal> {
            self.start(|path| launch_path(path, parameters))
        }
    }

    impl Drop for HeldInstaller {
        fn drop(&mut self) {
            self.file = None;
        }
    }

    fn launch_path(path: &Path, parameters: &str) -> Result<StartedInstaller, InstallerRefusal> {
        let verb = wide(OsStr::new("open"));
        let file = wide(path.as_os_str());
        let parameters = wide(OsStr::new(parameters));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: verb.as_ptr(),
            lpFile: file.as_ptr(),
            lpParameters: parameters.as_ptr(),
            nShow: SW_SHOW,
            ..Default::default()
        };
        if unsafe { ShellExecuteExW(&mut info) } == 0 {
            return Err(launch_refusal(unsafe { GetLastError() }));
        }
        Ok(StartedInstaller {
            process: info.hProcess,
        })
    }

    impl StartedInstaller {
        pub(crate) fn hand_off(&self, limit: Duration) -> InstallerState {
            if self.process.is_null() {
                return InstallerState::Exited(None);
            }
            wait_for_handoff(limit, Duration::from_millis(100), |step| self.poll(step))
        }

        fn poll(&self, step: Duration) -> InstallerState {
            if unsafe { WaitForSingleObject(self.process, 0) } == WAIT_OBJECT_0 {
                let mut code = 0_u32;
                let exited = unsafe { GetExitCodeProcess(self.process, &mut code) } != 0;
                return InstallerState::Exited(exited.then_some(code));
            }
            let milliseconds = u32::try_from(step.as_millis()).unwrap_or(u32::MAX - 1);
            match unsafe { WaitForInputIdle(self.process, milliseconds) } {
                0 => InstallerState::Ready,
                WAIT_FAILED => {
                    std::thread::sleep(step);
                    InstallerState::Starting
                }
                _ => InstallerState::Starting,
            }
        }

        #[cfg(test)]
        pub(crate) fn wait(&self, limit: Duration) -> Option<u32> {
            if self.process.is_null() {
                return None;
            }
            let milliseconds = u32::try_from(limit.as_millis()).unwrap_or(u32::MAX - 1);
            if unsafe { WaitForSingleObject(self.process, milliseconds) } != WAIT_OBJECT_0 {
                return None;
            }
            let mut code = 0_u32;
            (unsafe { GetExitCodeProcess(self.process, &mut code) } != 0).then_some(code)
        }
    }

    impl Drop for StartedInstaller {
        fn drop(&mut self) {
            if !self.process.is_null() {
                unsafe {
                    CloseHandle(self.process);
                }
            }
        }
    }
}
