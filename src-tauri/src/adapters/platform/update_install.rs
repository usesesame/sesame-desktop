include!("update_install/held.rs");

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
