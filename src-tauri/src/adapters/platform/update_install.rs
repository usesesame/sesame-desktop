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

    use rand::Rng;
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

    fn random_name(suffix: &str) -> String {
        let mut bytes = [0_u8; 16];
        rand::rng().fill_bytes(&mut bytes);
        let name = bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        format!("sesame-update-{name}{suffix}")
    }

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

#[cfg(test)]
mod tests {
    #![cfg_attr(test, allow(clippy::unwrap_used))]

    use super::{
        handoff_result, installer_parameters, launch_refusal, matches_receipt,
        quote_installer_argument, refusal_message, wait_for_handoff, InstallerRefusal,
        InstallerState,
    };
    use crate::application::updater::ReceiptArtifact;
    use std::time::{Duration, Instant};

    #[test]
    fn an_installer_that_closes_with_an_error_before_its_window_keeps_sesame_open() {
        assert_eq!(
            handoff_result(InstallerState::Exited(Some(2))),
            Err(InstallerRefusal::Stopped)
        );
        assert_eq!(
            handoff_result(InstallerState::Exited(None)),
            Err(InstallerRefusal::Stopped)
        );
    }

    #[test]
    fn a_ready_finished_or_slow_installer_lets_sesame_leave() {
        for state in [
            InstallerState::Ready,
            InstallerState::Starting,
            InstallerState::Exited(Some(0)),
        ] {
            assert_eq!(handoff_result(state), Ok(()));
        }
    }

    #[test]
    fn the_handoff_ends_as_soon_as_the_installer_is_ready() {
        let mut polls = 0;
        let state = wait_for_handoff(Duration::from_secs(5), Duration::from_millis(1), |_| {
            polls += 1;
            if polls == 3 {
                InstallerState::Ready
            } else {
                InstallerState::Starting
            }
        });
        assert_eq!(state, InstallerState::Ready);
        assert_eq!(polls, 3);
    }

    #[test]
    fn the_handoff_ends_when_the_installer_exits_before_it_is_ready() {
        let mut polls = 0;
        let state = wait_for_handoff(Duration::from_secs(5), Duration::from_millis(1), |_| {
            polls += 1;
            if polls == 2 {
                InstallerState::Exited(Some(2))
            } else {
                InstallerState::Starting
            }
        });
        assert_eq!(state, InstallerState::Exited(Some(2)));
        assert_eq!(polls, 2);
    }

    #[test]
    fn the_handoff_gives_up_at_its_limit_and_never_waits_past_it() {
        let limit = Duration::from_millis(80);
        let step = Duration::from_millis(30);
        let started = Instant::now();
        let mut longest = Duration::ZERO;
        let state = wait_for_handoff(limit, step, |wait| {
            longest = longest.max(wait);
            std::thread::sleep(wait);
            InstallerState::Starting
        });
        let elapsed = started.elapsed();
        assert_eq!(state, InstallerState::Starting);
        assert!(longest <= step);
        assert!(elapsed >= limit, "returned after {elapsed:?}");
        assert!(
            elapsed < limit + Duration::from_secs(2),
            "returned after {elapsed:?}"
        );
    }

    #[test]
    fn a_handoff_with_no_time_left_checks_the_installer_once_without_waiting() {
        let mut waits = Vec::new();
        let state = wait_for_handoff(Duration::ZERO, Duration::from_millis(1), |wait| {
            waits.push(wait);
            InstallerState::Exited(Some(7))
        });
        assert_eq!(state, InstallerState::Exited(Some(7)));
        assert_eq!(waits, [Duration::ZERO]);
    }

    #[test]
    fn an_installer_that_fails_during_the_last_wait_keeps_sesame_open() {
        let limit = Duration::from_millis(40);
        let state = wait_for_handoff(limit, Duration::from_millis(10), |wait| {
            if wait.is_zero() {
                InstallerState::Exited(Some(7))
            } else {
                std::thread::sleep(wait);
                InstallerState::Starting
            }
        });
        assert_eq!(state, InstallerState::Exited(Some(7)));
        assert_eq!(handoff_result(state), Err(InstallerRefusal::Stopped));
    }

    #[test]
    fn an_installer_still_starting_at_the_limit_lets_sesame_leave() {
        let state = wait_for_handoff(
            Duration::from_millis(20),
            Duration::from_millis(10),
            |wait| {
                std::thread::sleep(wait);
                InstallerState::Starting
            },
        );
        assert_eq!(state, InstallerState::Starting);
        assert_eq!(handoff_result(state), Ok(()));
    }

    #[test]
    fn installer_arguments_are_quoted_the_way_the_updater_plugin_quotes_them() {
        let cases = [
            ("something", "something"),
            ("--flag", "--flag"),
            ("--empty=", "--empty="),
            ("--arg=value", "--arg=value"),
            ("some space", "\"some space\""),
            ("--arg value", "\"--arg value\""),
            ("--arg=unwrapped space", "\"--arg=unwrapped space\""),
            ("--arg=\"wrapped\"", "--arg=\\\"wrapped\\\""),
            ("--arg=\"wrapped space\"", "\"--arg=\\\"wrapped space\\\"\""),
            (
                "--arg=midword\"wrapped space\"",
                "\"--arg=midword\\\"wrapped space\\\"\"",
            ),
            ("", "\"\""),
            ("C:\\path\\", "C:\\path\\"),
            ("C:\\a dir\\", "\"C:\\a dir\\\\\""),
            ("a\\\"b", "a\\\\\\\"b"),
            ("/minimized", "\"/minimized\""),
        ];
        for (argument, quoted) in cases {
            assert_eq!(quote_installer_argument(argument), quoted, "{argument}");
        }
    }

    #[test]
    fn the_installer_gets_the_passive_update_arguments_the_plugin_passed() {
        assert_eq!(installer_parameters(&[]), "/P /UPDATE /R /ARGS");
        assert_eq!(
            installer_parameters(&["--autostart".to_string(), "a b".to_string()]),
            "/P /UPDATE /R /ARGS --autostart \"a b\""
        );
    }

    #[test]
    fn a_cancelled_elevation_reads_as_cancelled_and_other_launch_errors_keep_their_code() {
        assert_eq!(launch_refusal(1223), InstallerRefusal::Cancelled);
        assert_eq!(launch_refusal(193), InstallerRefusal::Launch(193));
        assert_eq!(
            refusal_message(InstallerRefusal::Shared),
            refusal_message(InstallerRefusal::Changed)
        );
        assert_eq!(
            refusal_message(InstallerRefusal::Link),
            refusal_message(InstallerRefusal::Changed)
        );
        for refusal in [
            InstallerRefusal::Staging,
            InstallerRefusal::Cancelled,
            InstallerRefusal::Launch(2),
            InstallerRefusal::Stopped,
        ] {
            assert!(!refusal_message(refusal).is_empty());
        }
    }

    fn receipt_for(bytes: &[u8]) -> ReceiptArtifact {
        use sha2::{Digest, Sha256};
        ReceiptArtifact {
            sha256: Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
            bytes: bytes.len() as u64,
        }
    }

    #[test]
    fn a_held_installer_must_match_both_the_signed_digest_and_size() {
        let installer = b"fictional installer bytes";
        let receipt = receipt_for(installer);
        assert!(matches_receipt(installer, &receipt));
        assert!(!matches_receipt(b"fictional installer bytez", &receipt));
        assert!(!matches_receipt(
            &installer[..installer.len() - 1],
            &receipt
        ));
        let wrong_size = ReceiptArtifact {
            sha256: receipt.sha256.clone(),
            bytes: receipt.bytes + 1,
        };
        assert!(!matches_receipt(installer, &wrong_size));
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    #![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    use super::held::{open_folder, stage_named};
    use super::{stage_installer, InstallerRefusal, InstallerState};
    use crate::application::updater::ReceiptArtifact;

    const BODY: &[u8] = b"MZ fictional installer body for the held-file tests";

    fn receipt_for(bytes: &[u8]) -> ReceiptArtifact {
        use sha2::{Digest, Sha256};
        ReceiptArtifact {
            sha256: Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
            bytes: bytes.len() as u64,
        }
    }

    struct Root(PathBuf);

    impl Root {
        fn new() -> Self {
            let mut bytes = [0_u8; 8];
            rand::Rng::fill_bytes(&mut rand::rng(), &mut bytes);
            let name = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
            let path = std::env::temp_dir().join(format!("sesame-held-test-{name}"));
            fs::create_dir(&path).expect("test root");
            Self(path)
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn is_sharing_violation(error: &std::io::Error) -> bool {
        error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32)
    }

    fn assert_locked(path: &Path, folder: &Path) {
        let aside = path.with_extension("aside");
        assert!(
            fs::rename(path, &aside).is_err(),
            "the installer was renamed"
        );
        assert!(fs::remove_file(path).is_err(), "the installer was deleted");
        let writer = OpenOptions::new()
            .write(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(path);
        assert!(writer.is_err(), "the installer was opened for writing");
        let folder_aside = folder.with_extension("aside");
        assert!(
            fs::rename(folder, &folder_aside).is_err(),
            "the installer folder was renamed"
        );
        assert!(path.exists());
    }

    #[test]
    fn a_held_installer_cannot_be_renamed_deleted_or_written() {
        let root = Root::new();
        let held = stage_installer(&root.0, BODY)
            .expect("stage")
            .hold(&receipt_for(BODY))
            .expect("hold");
        assert_locked(held.path(), held.folder_path());
        let parent_aside = root.0.with_extension("aside");
        assert!(
            fs::rename(&root.0, &parent_aside).is_err(),
            "a folder above the installer was renamed"
        );
    }

    #[test]
    fn the_launcher_runs_while_the_handle_still_forbids_rename_and_delete() {
        let root = Root::new();
        let held = stage_installer(&root.0, BODY)
            .expect("stage")
            .hold(&receipt_for(BODY))
            .expect("hold");
        let folder = held.folder_path().to_path_buf();
        let launched = held.start(|path| {
            assert_locked(path, &folder);
            path.to_path_buf()
        });
        assert_eq!(launched, held.path());
    }

    #[test]
    fn hold_refuses_while_another_program_keeps_a_write_handle() {
        let root = Root::new();
        let staged = stage_installer(&root.0, BODY).expect("stage");
        let _writer = OpenOptions::new()
            .write(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(staged.path())
            .expect("writer");
        assert_eq!(
            staged.hold(&receipt_for(BODY)).err(),
            Some(InstallerRefusal::Shared)
        );
    }

    #[test]
    fn hold_refuses_while_another_program_keeps_a_delete_handle() {
        let root = Root::new();
        let staged = stage_installer(&root.0, BODY).expect("stage");
        let deleter = OpenOptions::new()
            .access_mode(windows_sys::Win32::Storage::FileSystem::DELETE)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(staged.path());
        let _deleter = deleter.expect("delete handle");
        let refused = staged.hold(&receipt_for(BODY)).err();
        assert_eq!(refused, Some(InstallerRefusal::Shared));
    }

    #[test]
    fn hold_refuses_bytes_changed_after_staging() {
        let root = Root::new();
        let staged = stage_installer(&root.0, BODY).expect("stage");
        let mut tampered = BODY.to_vec();
        tampered[3] ^= 0x20;
        fs::write(staged.path(), &tampered).expect("tamper");
        assert_eq!(
            staged.hold(&receipt_for(BODY)).err(),
            Some(InstallerRefusal::Changed)
        );
    }

    #[test]
    fn hold_refuses_a_file_swapped_in_after_staging() {
        let root = Root::new();
        let staged = stage_installer(&root.0, BODY).expect("stage");
        fs::rename(staged.path(), staged.path().with_extension("original")).expect("rename aside");
        fs::write(staged.path(), b"MZ a different program").expect("swap");
        assert_eq!(
            staged.hold(&receipt_for(BODY)).err(),
            Some(InstallerRefusal::Changed)
        );
    }

    #[test]
    fn hold_refuses_a_link_swapped_in_after_staging() {
        let root = Root::new();
        let genuine = root.0.join("genuine-copy.exe");
        fs::write(&genuine, BODY).expect("genuine copy");
        let staged = stage_installer(&root.0, BODY).expect("stage");
        fs::remove_file(staged.path()).expect("remove");
        if let Err(error) = std::os::windows::fs::symlink_file(&genuine, staged.path()) {
            const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;
            assert!(
                error.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD)
                    && std::env::var_os("CI").is_none(),
                "CI must be able to create a symbolic link: {error}"
            );
            eprintln!(
                "This account cannot create symbolic links, so the link refusal runs only in CI."
            );
            return;
        }
        assert_eq!(
            staged.hold(&receipt_for(BODY)).err(),
            Some(InstallerRefusal::Link)
        );
    }

    #[test]
    fn staging_refuses_a_folder_that_already_exists() {
        let root = Root::new();
        fs::create_dir(root.0.join("taken")).expect("planted folder");
        assert_eq!(
            stage_named(&root.0, "taken", "setup.exe", BODY).err(),
            Some(InstallerRefusal::Staging)
        );
    }

    #[test]
    fn staging_refuses_a_folder_swapped_for_a_junction() {
        let root = Root::new();
        let elsewhere = root.0.join("elsewhere");
        fs::create_dir(&elsewhere).expect("elsewhere");
        let junction = root.0.join("junction");
        let status = std::process::Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(&junction)
            .arg(&elsewhere)
            .status()
            .expect("mklink");
        assert!(status.success());
        assert_eq!(open_folder(&junction).err(), Some(InstallerRefusal::Link));
        assert!(open_folder(&elsewhere).is_ok());
    }

    #[test]
    fn a_failed_or_refused_install_removes_its_folder() {
        let root = Root::new();
        let staged = stage_installer(&root.0, BODY).expect("stage");
        let folder = staged.folder_path().to_path_buf();
        assert!(staged.hold(&receipt_for(b"another body")).is_err());
        assert!(!folder.exists());

        let held = stage_installer(&root.0, BODY)
            .expect("stage")
            .hold(&receipt_for(BODY))
            .expect("hold");
        let folder = held.folder_path().to_path_buf();
        let launched: Result<(), InstallerRefusal> =
            held.start(|_| Err(InstallerRefusal::Launch(2)));
        assert!(launched.is_err());
        drop(held);
        assert!(!folder.exists());
    }

    #[test]
    fn a_real_program_starts_from_a_held_file_and_gets_its_arguments() {
        let root = Root::new();
        let system = std::env::var_os("SystemRoot").expect("SystemRoot");
        let program = fs::read(Path::new(&system).join("System32").join("cmd.exe")).expect("cmd");
        let held = stage_installer(&root.0, &program)
            .expect("stage")
            .hold(&receipt_for(&program))
            .expect("hold");
        let started = held.launch("/d /c exit 7").expect("launch");
        assert_eq!(started.wait(Duration::from_secs(30)), Some(7));
        assert_locked(held.path(), held.folder_path());
    }

    #[test]
    fn staging_leaves_alone_a_file_it_did_not_create() {
        let root = Root::new();
        let other = root.0.join("other-program.exe");
        fs::write(&other, b"MZ fictional file another program owns").expect("other file");
        let refused = stage_named(&root.0, "staging", "..\\other-program.exe", BODY);
        assert!(matches!(refused, Err(InstallerRefusal::Staging)));
        assert_eq!(
            fs::read(&other).expect("the other file is still there"),
            b"MZ fictional file another program owns"
        );
        assert!(!root.0.join("staging").exists());
    }

    #[test]
    fn the_handoff_returns_when_a_program_exits_before_it_has_a_window() {
        let root = Root::new();
        let system = std::env::var_os("SystemRoot").expect("SystemRoot");
        let program = fs::read(Path::new(&system).join("System32").join("cmd.exe")).expect("cmd");
        let held = stage_installer(&root.0, &program)
            .expect("stage")
            .hold(&receipt_for(&program))
            .expect("hold");
        let started = held.launch("/d /c exit 7").expect("launch");
        let begun = std::time::Instant::now();
        assert_eq!(
            started.hand_off(Duration::from_secs(30)),
            InstallerState::Exited(Some(7))
        );
        assert!(begun.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn a_write_handle_on_the_staged_file_is_refused_by_the_sharing_rules() {
        let root = Root::new();
        let staged = stage_installer(&root.0, BODY).expect("stage");
        let mut writer = OpenOptions::new()
            .write(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(staged.path())
            .expect("a writer before the hold is possible");
        writer.write_all(b"MZ").expect("write");
        drop(writer);
        let held = staged
            .hold(&receipt_for(BODY))
            .expect("unchanged bytes still hold");
        let error = OpenOptions::new()
            .write(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(held.path())
            .expect_err("a writer after the hold");
        assert!(is_sharing_violation(&error));
    }
}
