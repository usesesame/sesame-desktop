use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::key_bytes::{with_cleared_stack, KeyBytes};
use crate::VaultResult;

const TRUSTED_BINARY_DIRECTORIES: [&str; 4] = [
    "/usr/bin",
    "/bin",
    "/usr/local/bin",
    "/run/current-system/sw/bin",
];
const SECRET_TOOL: &str = "secret-tool";
const KDE_SECRET_SERVICE: &str = "ksecretd";
const GNOME_KEYRING_DAEMON: &str = "gnome-keyring-daemon";
/// `--start` asks an activatable wallet to come up and exit; a bare
/// gnome-keyring-daemon would stay in the foreground.
const WALLET_DAEMONS: [(&str, &[&str]); 2] = [
    (KDE_SECRET_SERVICE, &[]),
    (GNOME_KEYRING_DAEMON, &["--start", "--components=secrets"]),
];
const DEVICE_KEY_HEADER: &[u8] = b"sesame:linux-device-key:v1\0";
const DEVICE_KEY_AAD: &[u8] = b"sesame:linux-device-protection:v1";
const NO_SECRET_TOOL: &str =
    "Linux PIN unlock requires Secret Service support from libsecret and your desktop wallet.";
const NO_WALLET: &str = "Sesame could not reach a Linux Secret Service wallet. Start KWallet, GNOME Keyring, or another Secret Service provider and try again.";
pub const NO_DEVICE_KEY: &str = "Your system wallet does not hold a Sesame device key. If you use more than one wallet app, start the one that held it, or unlock with your master password or recovery kit.";
const WALLET_UNREADABLE: &str = "Sesame could not read your system wallet. Make sure it is running and unlocked, then try again.";
const NO_WALLET_SERVICE: [&str; 2] = [
    "The name org.freedesktop.secrets was not provided by any .service files",
    "The name is not activatable",
];
const DEVICE_KEY_CHANGED: &str = "The Sesame key in your system wallet changed, usually after a wallet reset. Unlock with your master password or recovery kit, then set your PIN again in Settings.";

const SECRET_TOOL_STDOUT_LIMIT: usize = 4096;
const SECRET_SERVICE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
const SECRET_SERVICE_TOTAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
static NO_WALLET_ANSWERED: AtomicBool = AtomicBool::new(false);

fn trusted_binary_in(directories: &[&str], name: &str) -> Option<PathBuf> {
    directories
        .iter()
        .map(|directory| Path::new(directory).join(name))
        .find(|candidate| candidate.is_file())
}

fn secret_tool_path() -> Option<PathBuf> {
    trusted_binary_in(&TRUSTED_BINARY_DIRECTORIES, SECRET_TOOL)
}

pub fn device_protection_available() -> bool {
    secret_tool_path().is_some()
}

pub fn means_no_device_key(reason: &str) -> bool {
    [NO_SECRET_TOOL, NO_WALLET, NO_DEVICE_KEY].contains(&reason)
}

struct ToolOutput {
    status: std::process::ExitStatus,
    stdout: zeroize::Zeroizing<Vec<u8>>,
    stderr: Vec<u8>,
}

fn wait_with_timeout(
    mut child: std::process::Child,
    timeout: std::time::Duration,
) -> VaultResult<ToolOutput> {
    use std::io::Read;

    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stdout =
                    zeroize::Zeroizing::new(Vec::with_capacity(SECRET_TOOL_STDOUT_LIMIT));
                let mut stderr = Vec::new();
                if let Some(pipe) = child.stdout.take() {
                    let _ = pipe
                        .take(SECRET_TOOL_STDOUT_LIMIT as u64)
                        .read_to_end(&mut stdout);
                }
                if let Some(mut pipe) = child.stderr.take() {
                    let _ = pipe.read_to_end(&mut stderr);
                }
                return Ok(ToolOutput {
                    status,
                    stdout,
                    stderr,
                });
            }
            Ok(None) => {}
            Err(_) => return Err(WALLET_UNREADABLE.into()),
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Sesame could not reach a Linux Secret Service wallet within the time allowed. Unlock your system wallet and try again.".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

fn ask_linux_device_key(
    secret_tool: &Path,
    action: &str,
    timeout: std::time::Duration,
) -> VaultResult<ToolOutput> {
    use std::process::Stdio;

    let child = std::process::Command::new(secret_tool)
        .args([
            action,
            "application",
            "app.usesesame.desktop",
            "purpose",
            "device-protection-v1",
        ])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Sesame could not open the Linux credential store.".to_string())?;
    wait_with_timeout(child, timeout)
}

fn start_wallet_daemons() {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    start_wallet_daemon_in(&TRUSTED_BINARY_DIRECTORIES, &desktop);
}

fn wallet_daemon_order(desktop: &str) -> [(&'static str, &'static [&'static str]); 2] {
    let kde = desktop
        .split(':')
        .any(|name| name.eq_ignore_ascii_case("KDE"));
    if kde {
        WALLET_DAEMONS
    } else {
        [WALLET_DAEMONS[1], WALLET_DAEMONS[0]]
    }
}

fn start_wallet_daemon_in(directories: &[&str], desktop: &str) -> Option<&'static str> {
    use std::process::{Command, Stdio};

    for (daemon, arguments) in wallet_daemon_order(desktop) {
        let Some(binary) = trusted_binary_in(directories, daemon) else {
            continue;
        };
        let Ok(mut child) = Command::new(binary)
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        return Some(daemon);
    }
    None
}

fn silent(output: &[u8]) -> bool {
    output.iter().all(u8::is_ascii_whitespace)
}

fn device_key_lookup_settled(output: &ToolOutput) -> bool {
    output.status.success() || silent(&output.stderr)
}

fn has_no_wallet_service(output: &ToolOutput) -> bool {
    let said = String::from_utf8_lossy(&output.stderr);
    NO_WALLET_SERVICE.iter().any(|reason| said.contains(reason))
}

fn lookup_linux_device_key(secret_tool: &Path) -> VaultResult<ToolOutput> {
    lookup_linux_device_key_within(secret_tool, SECRET_SERVICE_TOTAL_TIMEOUT)
}

fn lookup_linux_device_key_within(
    secret_tool: &Path,
    budget: std::time::Duration,
) -> VaultResult<ToolOutput> {
    lookup_linux_device_key_within_using(
        &NO_WALLET_ANSWERED,
        budget,
        |timeout| ask_linux_device_key(secret_tool, "lookup", timeout),
        start_wallet_daemons,
    )
}

fn lookup_linux_device_key_within_using<F, R>(
    no_wallet_answered: &AtomicBool,
    budget: std::time::Duration,
    mut lookup: F,
    remediate: R,
) -> VaultResult<ToolOutput>
where
    F: FnMut(std::time::Duration) -> VaultResult<ToolOutput>,
    R: FnOnce(),
{
    let deadline = std::time::Instant::now() + budget;
    let timeout = budget / 4;
    let mut output = lookup(timeout)?;
    if !device_key_lookup_settled(&output) && !no_wallet_answered.load(Ordering::Acquire) {
        remediate();
        output = retry_device_key_lookup(output, deadline, timeout, lookup)?;
    }
    no_wallet_answered.store(!device_key_lookup_settled(&output), Ordering::Release);
    Ok(output)
}

fn retry_device_key_lookup(
    mut output: ToolOutput,
    deadline: std::time::Instant,
    timeout: std::time::Duration,
    mut lookup: impl FnMut(std::time::Duration) -> VaultResult<ToolOutput>,
) -> VaultResult<ToolOutput> {
    let pause = std::time::Duration::from_millis(100).min(timeout);
    while !device_key_lookup_settled(&output)
        && std::time::Instant::now() + pause + timeout <= deadline
    {
        std::thread::sleep(pause);
        let next = lookup(timeout)?;
        if next.status.success() || has_no_wallet_service(&output) {
            output = next;
        }
    }
    Ok(output)
}

fn read_linux_device_key(secret_tool: &Path) -> VaultResult<Option<KeyBytes>> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};

    let output = lookup_linux_device_key(secret_tool)?;
    if !output.status.success() {
        return why_no_device_key(secret_tool, &output).map(|()| None);
    }
    let encoded = std::str::from_utf8(&output.stdout)
        .map_err(|_| "The Sesame device key in the Linux credential store is invalid.")?
        .trim();
    let mut decoded = URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(|_| "The Sesame device key in the Linux credential store is invalid.")?;
    let mut key = KeyBytes::zeroed();
    let fits = decoded.len() == key.len();
    if fits {
        key.copy_from_slice(&decoded);
    }
    use zeroize::Zeroize;
    decoded.zeroize();
    if !fits {
        return Err("The Sesame device key in the Linux credential store is invalid.".into());
    }
    Ok(Some(key))
}

fn why_no_device_key(secret_tool: &Path, lookup: &ToolOutput) -> VaultResult<()> {
    if has_no_wallet_service(lookup) {
        return Err(NO_WALLET.into());
    }
    if lookup.status.code().is_some() && silent(&lookup.stderr) {
        let found = ask_linux_device_key(secret_tool, "search", SECRET_SERVICE_TIMEOUT)?;
        if found.status.success() && silent(&found.stdout) && silent(&found.stderr) {
            return Ok(());
        }
    }
    Err(WALLET_UNREADABLE.into())
}

fn create_linux_device_key(secret_tool: &Path) -> VaultResult<KeyBytes> {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    use std::io::Write;
    use std::process::{Command, Stdio};

    let key = KeyBytes::random()?;
    let mut encoded = URL_SAFE_NO_PAD.encode(key.as_slice());
    let mut child = Command::new(secret_tool)
        .args([
            "store",
            "--label=Sesame device protection",
            "application",
            "app.usesesame.desktop",
            "purpose",
            "device-protection-v1",
        ])
        .env("LC_ALL", "C")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Sesame could not open the Linux credential store.".to_string())?;
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        use zeroize::Zeroize;
        encoded.zeroize();
        return Err("Sesame could not write to the Linux credential store.".into());
    };
    let write_result = stdin.write_all(encoded.as_bytes());
    drop(stdin);
    use zeroize::Zeroize;
    encoded.zeroize();
    if write_result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Sesame could not write to the Linux credential store.".into());
    }
    if !wait_with_timeout(child, SECRET_SERVICE_TIMEOUT)?
        .status
        .success()
    {
        return Err(
            "Sesame could not save the Linux device key. Unlock your system wallet and try again."
                .into(),
        );
    }
    Ok(key)
}

fn linux_device_key(create: bool) -> VaultResult<KeyBytes> {
    linux_device_key_from(&secret_tool_path().ok_or(NO_SECRET_TOOL)?, create)
}

fn linux_device_key_from(secret_tool: &Path, create: bool) -> VaultResult<KeyBytes> {
    match read_linux_device_key(secret_tool)? {
        Some(key) => Ok(key),
        None if create => create_linux_device_key(secret_tool),
        None => Err(NO_DEVICE_KEY.into()),
    }
}

fn protect_with_linux_key(data: &[u8], key: &[u8; 32], nonce: &[u8; 24]) -> VaultResult<Vec<u8>> {
    use chacha20poly1305::{
        aead::{Aead, KeyInit, Payload},
        XChaCha20Poly1305, XNonce,
    };

    let ciphertext = with_cleared_stack(|| {
        XChaCha20Poly1305::new(key.into()).encrypt(
            &XNonce::from(*nonce),
            Payload {
                msg: data,
                aad: DEVICE_KEY_AAD,
            },
        )
    })
    .map_err(|_| "Sesame could not protect data with the Linux credential store.")?;
    let mut protected =
        Vec::with_capacity(DEVICE_KEY_HEADER.len() + nonce.len() + ciphertext.len());
    protected.extend_from_slice(DEVICE_KEY_HEADER);
    protected.extend_from_slice(nonce);
    protected.extend_from_slice(&ciphertext);
    Ok(protected)
}

fn unprotect_with_linux_key(data: &[u8], key: &[u8; 32]) -> VaultResult<Vec<u8>> {
    use chacha20poly1305::{
        aead::{Aead, KeyInit, Payload},
        XChaCha20Poly1305, XNonce,
    };

    let payload = data
        .strip_prefix(DEVICE_KEY_HEADER)
        .ok_or("This device-protected value was created on another operating system.")?;
    let (nonce, ciphertext) = payload
        .split_at_checked(24)
        .ok_or("The Linux device-protected value is invalid.")?;
    let nonce: [u8; 24] = nonce
        .try_into()
        .map_err(|_| "The Linux device-protected value is invalid.")?;
    with_cleared_stack(|| {
        XChaCha20Poly1305::new(key.into()).decrypt(
            &XNonce::from(nonce),
            Payload {
                msg: ciphertext,
                aad: DEVICE_KEY_AAD,
            },
        )
    })
    .map_err(|_| DEVICE_KEY_CHANGED.to_string())
}

pub fn ensure_device_protection() -> VaultResult<()> {
    linux_device_key(true).map(|_| ())
}

pub fn protect_for_device(data: &[u8]) -> VaultResult<Vec<u8>> {
    use rand::Rng;

    let key = linux_device_key(false)?;
    let mut nonce = [0_u8; 24];
    rand::rng().fill_bytes(&mut nonce);
    protect_with_linux_key(data, &key, &nonce)
}

pub fn unprotect_for_device(data: &[u8]) -> VaultResult<Vec<u8>> {
    let key = linux_device_key(false)?;
    unprotect_with_linux_key(data, &key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn linux_device_protection_round_trips_and_authenticates() -> VaultResult<()> {
        let key = [7_u8; 32];
        let nonce = [9_u8; 24];
        let protected = protect_with_linux_key(b"pepper", &key, &nonce)?;
        assert_eq!(unprotect_with_linux_key(&protected, &key)?, b"pepper");

        let mut tampered = protected;
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(unprotect_with_linux_key(&tampered, &key).is_err());
        Ok(())
    }

    #[test]
    fn wait_with_timeout_returns_output_from_a_process_that_exits_in_time() -> VaultResult<()> {
        use std::process::{Command, Stdio};

        let child = Command::new("printf")
            .arg("hello")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| "could not spawn printf".to_string())?;
        let output = wait_with_timeout(child, std::time::Duration::from_secs(5))?;
        assert!(output.status.success());
        assert_eq!(output.stdout.as_slice(), b"hello");
        Ok(())
    }

    #[test]
    fn a_wallet_binary_is_found_outside_usr_bin() -> VaultResult<()> {
        let directory = std::env::temp_dir().join(format!("sesame-trusted-{}", std::process::id()));
        fs::create_dir_all(&directory)
            .map_err(|_| "could not create the probe directory".to_string())?;
        let binary = directory.join("secret-tool");
        fs::write(&binary, b"#!/bin/sh\n")
            .map_err(|_| "could not write the probe binary".to_string())?;

        let directories = [directory.to_string_lossy().into_owned()];
        let borrowed: Vec<&str> = directories.iter().map(String::as_str).collect();
        assert_eq!(trusted_binary_in(&borrowed, "secret-tool"), Some(binary));
        assert_eq!(trusted_binary_in(&borrowed, "ksecretd"), None);

        let _ = fs::remove_dir_all(&directory);
        Ok(())
    }

    fn probe_wallets(name: &str, daemons: &[&str]) -> VaultResult<PathBuf> {
        let directory =
            std::env::temp_dir().join(format!("sesame-wallets-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory)
            .map_err(|_| "could not create the probe directory".to_string())?;
        let true_binary = ["/usr/bin/true", "/bin/true"]
            .into_iter()
            .find(|path| Path::new(path).is_file())
            .ok_or("could not find the true binary")?;
        for daemon in daemons {
            std::os::unix::fs::symlink(true_binary, directory.join(daemon))
                .map_err(|_| "could not link the probe binary".to_string())?;
        }
        Ok(directory)
    }

    #[test]
    fn wallet_remediation_starts_only_the_desktop_wallet() -> VaultResult<()> {
        let directory = probe_wallets("both", &[KDE_SECRET_SERVICE, GNOME_KEYRING_DAEMON])?;
        let directories = [directory.to_string_lossy().into_owned()];
        let borrowed: Vec<&str> = directories.iter().map(String::as_str).collect();

        assert_eq!(
            start_wallet_daemon_in(&borrowed, "KDE"),
            Some(KDE_SECRET_SERVICE)
        );
        assert_eq!(
            start_wallet_daemon_in(&borrowed, "ubuntu:GNOME"),
            Some(GNOME_KEYRING_DAEMON)
        );
        assert_eq!(
            start_wallet_daemon_in(&borrowed, "Hyprland"),
            Some(GNOME_KEYRING_DAEMON)
        );
        assert_eq!(
            start_wallet_daemon_in(&borrowed, ""),
            Some(GNOME_KEYRING_DAEMON)
        );

        let _ = fs::remove_dir_all(&directory);
        Ok(())
    }

    #[test]
    fn wallet_remediation_falls_back_to_the_only_installed_wallet() -> VaultResult<()> {
        let directory = probe_wallets("kde-only", &[KDE_SECRET_SERVICE])?;
        let directories = [directory.to_string_lossy().into_owned()];
        let borrowed: Vec<&str> = directories.iter().map(String::as_str).collect();

        assert_eq!(
            start_wallet_daemon_in(&borrowed, "GNOME"),
            Some(KDE_SECRET_SERVICE)
        );
        let _ = fs::remove_dir_all(&directory);

        let empty = probe_wallets("none", &[])?;
        let directories = [empty.to_string_lossy().into_owned()];
        let borrowed: Vec<&str> = directories.iter().map(String::as_str).collect();
        assert_eq!(start_wallet_daemon_in(&borrowed, "KDE"), None);
        let _ = fs::remove_dir_all(&empty);
        Ok(())
    }

    #[test]
    fn a_value_protected_under_another_device_key_explains_the_recovery() -> VaultResult<()> {
        let protected = protect_with_linux_key(b"pepper", &[7_u8; 32], &[9_u8; 24])?;
        assert_eq!(
            unprotect_with_linux_key(&protected, &[8_u8; 32]),
            Err(DEVICE_KEY_CHANGED.to_string())
        );
        Ok(())
    }

    #[test]
    fn a_settled_lookup_is_one_that_succeeded_or_failed_quietly() {
        use std::os::unix::process::ExitStatusExt;

        let settled = ToolOutput {
            status: std::process::ExitStatus::from_raw(256),
            stdout: zeroize::Zeroizing::new(Vec::new()),
            stderr: b"  \n".to_vec(),
        };
        assert!(device_key_lookup_settled(&settled));

        let unsettled = ToolOutput {
            status: std::process::ExitStatus::from_raw(256),
            stdout: zeroize::Zeroizing::new(Vec::new()),
            stderr: b"The name is not activatable".to_vec(),
        };
        assert!(!device_key_lookup_settled(&unsettled));
    }

    #[test]
    fn a_retry_that_fails_after_the_wallet_was_started_is_reported() {
        use std::os::unix::process::ExitStatusExt;

        let mut calls = 0;
        let answer = lookup_linux_device_key_within_using(
            &AtomicBool::new(false),
            std::time::Duration::from_millis(400),
            |_| {
                calls += 1;
                if calls > 1 {
                    return Err("The wallet took too long.".into());
                }
                Ok(ToolOutput {
                    status: std::process::ExitStatus::from_raw(256),
                    stdout: zeroize::Zeroizing::new(Vec::new()),
                    stderr: NO_WALLET_SERVICE[0].into(),
                })
            },
            || {},
        );

        assert_eq!(answer.err(), Some("The wallet took too long.".into()));
        assert_eq!(calls, 2);
    }

    #[test]
    fn a_refusal_is_kept_when_another_wallet_answers_without_a_key() -> VaultResult<()> {
        use std::os::unix::process::ExitStatusExt;

        let missing = NO_WALLET_SERVICE[0];
        for (answers, found, kept) in [
            (["denied", "", ""], false, "denied"),
            ([missing, "denied", ""], false, "denied"),
            (["denied", "", "key"], true, ""),
            ([missing, "", ""], false, ""),
        ] {
            let mut calls = 0;
            let output = lookup_linux_device_key_within_using(
                &AtomicBool::new(false),
                std::time::Duration::from_millis(800),
                |_| {
                    let said = answers[calls.min(2)];
                    calls += 1;
                    let holds_key = said == "key";
                    Ok(ToolOutput {
                        status: std::process::ExitStatus::from_raw(if holds_key { 0 } else { 256 }),
                        stdout: zeroize::Zeroizing::new(Vec::new()),
                        stderr: if holds_key { Vec::new() } else { said.into() },
                    })
                },
                || {},
            )?;
            assert_eq!(output.status.success(), found, "{answers:?}");
            assert_eq!(output.stderr, kept.as_bytes(), "{answers:?}");
        }
        Ok(())
    }

    #[test]
    fn a_wallet_that_never_starts_is_asked_with_full_time_inside_the_budget() -> VaultResult<()> {
        use std::os::unix::process::ExitStatusExt;

        let budget = std::time::Duration::from_millis(400);
        let mut given = Vec::new();
        lookup_linux_device_key_within_using(
            &AtomicBool::new(false),
            budget,
            |timeout| {
                given.push(timeout);
                Ok(ToolOutput {
                    status: std::process::ExitStatus::from_raw(256),
                    stdout: zeroize::Zeroizing::new(Vec::new()),
                    stderr: NO_WALLET_SERVICE[0].into(),
                })
            },
            || {},
        )?;

        assert!(given.len() > 1);
        assert!(given.iter().all(|timeout| *timeout == budget / 4));
        Ok(())
    }

    #[test]
    fn a_missing_wallet_is_waited_for_once_and_found_again_when_it_starts() -> VaultResult<()> {
        use std::os::unix::process::ExitStatusExt;

        let budget = std::time::Duration::from_millis(250);
        let unanswered = AtomicBool::new(false);
        let ask = |wallet_runs: bool| {
            let mut calls = 0;
            let mut started = 0;
            let output = lookup_linux_device_key_within_using(
                &unanswered,
                budget,
                |_| {
                    calls += 1;
                    Ok(ToolOutput {
                        status: std::process::ExitStatus::from_raw(if wallet_runs {
                            0
                        } else {
                            256
                        }),
                        stdout: zeroize::Zeroizing::new(Vec::new()),
                        stderr: if wallet_runs {
                            Vec::new()
                        } else {
                            b"not activatable".to_vec()
                        },
                    })
                },
                || started += 1,
            )?;
            VaultResult::Ok((output.status.success(), calls, started))
        };

        let (found, calls, started) = ask(false)?;
        assert!(!found && calls > 1 && started == 1);
        assert_eq!(ask(false)?, (false, 1, 0));
        assert_eq!(ask(true)?, (true, 1, 0));
        let (found, calls, started) = ask(false)?;
        assert!(!found && calls > 1 && started == 1);
        Ok(())
    }

    fn fake_secret_tool(name: &str, script: &str) -> VaultResult<PathBuf> {
        use std::os::unix::fs::PermissionsExt;

        let directory =
            std::env::temp_dir().join(format!("sesame-fake-tool-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory)
            .map_err(|_| "could not create the fake tool directory".to_string())?;
        let source = directory.join("secret-tool.sh");
        fs::write(&source, format!("#!/bin/sh\n{script}\n"))
            .map_err(|_| "could not write the fake tool".to_string())?;
        let binary = directory.join("secret-tool");
        let copied = std::process::Command::new("cp")
            .arg(&source)
            .arg(&binary)
            .status()
            .map_err(|_| "could not copy the fake tool".to_string())?;
        if !copied.success() {
            return Err("could not copy the fake tool".into());
        }
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700))
            .map_err(|_| "could not mark the fake tool executable".to_string())?;
        Ok(binary)
    }

    #[test]
    fn a_stored_device_key_is_read_from_the_tool_output() -> VaultResult<()> {
        use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};

        let expected: [u8; 32] = std::array::from_fn(|index| index as u8);
        let binary = fake_secret_tool(
            "stored",
            &format!("printf '%s\\n' '{}'", URL_SAFE_NO_PAD.encode(expected)),
        )?;

        let key = read_linux_device_key(&binary)?;

        assert_eq!(key.as_deref(), Some(&expected));
        if let Some(directory) = binary.parent() {
            let _ = fs::remove_dir_all(directory);
        }
        Ok(())
    }

    #[test]
    fn a_missing_device_key_is_none_and_a_wrong_length_key_is_refused() -> VaultResult<()> {
        let missing = fake_secret_tool("missing", "[ $1 = search ]")?;
        assert!(read_linux_device_key(&missing)?.is_none());

        let short = fake_secret_tool("short", "printf 'AAAA'")?;
        assert!(read_linux_device_key(&short).is_err());
        for binary in [missing, short] {
            if let Some(directory) = binary.parent() {
                let _ = fs::remove_dir_all(directory);
            }
        }
        Ok(())
    }

    #[test]
    fn only_a_wallet_that_answers_without_a_key_counts_as_holding_none() -> VaultResult<()> {
        let says = |words: &str| format!("echo 'secret-tool: {words}' >&2; exit 1");
        for (name, script, holds_none) in [
            ("no-key", "[ $1 = search ]".into(), true),
            ("no-service", says(NO_WALLET_SERVICE[0]), true),
            ("no-service-broker", says(NO_WALLET_SERVICE[1]), true),
            ("denied", says("Access denied"), false),
            ("unknown", says("Process exited with status 1"), false),
            ("locked", "[ $1 = search ] && echo '[/1]'".into(), false),
            ("search-fails", "exit 1".into(), false),
            (
                "interrupted",
                "[ $1 = search ] || kill -TERM $$".into(),
                false,
            ),
            ("damaged", "printf 'AAAA'".into(), false),
        ] {
            let binary = fake_secret_tool(name, &script)?;
            let reason = linux_device_key_from(&binary, false)
                .err()
                .ok_or("a key was found")?;
            assert_eq!(means_no_device_key(&reason), holds_none, "{name}");
            if let Some(directory) = binary.parent() {
                let _ = fs::remove_dir_all(directory);
            }
        }
        assert!(means_no_device_key(NO_SECRET_TOOL) && means_no_device_key(NO_WALLET));
        assert!(!means_no_device_key(DEVICE_KEY_CHANGED));
        Ok(())
    }

    #[test]
    fn tool_output_is_read_into_one_bounded_buffer_that_never_regrows() -> VaultResult<()> {
        use std::process::{Command, Stdio};

        let child = Command::new("sh")
            .args(["-c", "head -c 20000 /dev/zero | tr '\\0' A"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| "could not spawn sh".to_string())?;
        let output = wait_with_timeout(child, std::time::Duration::from_secs(5))?;

        assert_eq!(output.stdout.len(), SECRET_TOOL_STDOUT_LIMIT);
        assert_eq!(output.stdout.capacity(), SECRET_TOOL_STDOUT_LIMIT);
        Ok(())
    }

    #[test]
    fn an_oversized_tool_reply_is_not_accepted_as_a_device_key() -> VaultResult<()> {
        let binary = fake_secret_tool("oversized", "head -c 20000 /dev/zero | tr '\\0' A")?;

        assert!(read_linux_device_key(&binary).is_err());
        if let Some(directory) = binary.parent() {
            let _ = fs::remove_dir_all(directory);
        }
        Ok(())
    }

    #[test]
    fn wait_with_timeout_kills_and_errors_on_a_process_that_never_exits() -> VaultResult<()> {
        use std::process::{Command, Stdio};

        let child = Command::new("sleep")
            .arg("30")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| "could not spawn sleep".to_string())?;
        let pid = child.id();
        let started = std::time::Instant::now();
        let result = wait_with_timeout(child, std::time::Duration::from_millis(200));
        assert!(result.is_err());
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        assert!(!Path::new(&format!("/proc/{pid}")).exists());
        Ok(())
    }
}
