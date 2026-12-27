use super::*;

const SESAME_TAURI_MINISIGN_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEM0MTgyNTgwRUM5RDMwQTUKUldTbE1KM3NnQ1VZeEdPYTE0SENEMlFYZnFIN3ZvRzVndGVEWUpCY2ZYSTZvVlNDNkRLdmtSWGsK";

fn build_minisign_pubkey_with_alg(alg: &[u8; 2], key_id: [u8; 8], pk: [u8; 32]) -> String {
    let mut raw = Vec::with_capacity(42);
    raw.extend_from_slice(alg);
    raw.extend_from_slice(&key_id);
    raw.extend_from_slice(&pk);
    let inner = format!(
        "untrusted comment: minisign public key: TEST\n{}\n",
        encode_base64(&raw)
    );
    encode_base64(inner.as_bytes())
}

fn build_minisign_pubkey(key_id: [u8; 8], pk: [u8; 32]) -> String {
    build_minisign_pubkey_with_alg(b"Ed", key_id, pk)
}

fn build_minisign_sig(
    alg: &[u8; 2],
    key_id: [u8; 8],
    sig: [u8; 64],
    trusted_comment: &str,
    global_sig: [u8; 64],
) -> String {
    let mut raw = Vec::with_capacity(74);
    raw.extend_from_slice(alg);
    raw.extend_from_slice(&key_id);
    raw.extend_from_slice(&sig);
    let inner = format!(
        "untrusted comment: signature from sesame test\n{}\ntrusted comment: {trusted_comment}\n{}\n",
        encode_base64(&raw),
        encode_base64(&global_sig)
    );
    encode_base64(inner.as_bytes())
}

struct HashMockVerifier;

impl Ed25519Verifier for HashMockVerifier {
    fn verify(&self, public_key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
        let mut combined = Vec::with_capacity(32 + message.len());
        combined.extend_from_slice(public_key);
        combined.extend_from_slice(message);
        let hex = sha256_hex(&combined);
        signature == hex.as_bytes()
    }
}

fn mock_sign(public_key: &[u8; 32], message: &[u8]) -> [u8; 64] {
    let mut combined = Vec::with_capacity(32 + message.len());
    combined.extend_from_slice(public_key);
    combined.extend_from_slice(message);
    let hex = sha256_hex(&combined);
    let mut out = [0u8; 64];
    out.copy_from_slice(hex.as_bytes());
    out
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

#[test]
fn minisign_pubkey_decodes_real_sesame_key_and_rejects_malformed() {
    let key = parse_minisign_pubkey(SESAME_TAURI_MINISIGN_PUBKEY).unwrap();
    assert_eq!(key.key_id_hex(), "C4182580EC9D30A5");
    assert_eq!(key.public_key.len(), 32);

    let wrong_alg_42 = build_minisign_pubkey_with_alg(b"XX", [0x11; 8], [0x22; 32]);
    assert!(parse_minisign_pubkey(&wrong_alg_42).is_err());

    assert!(decode_base64("A").is_err());
    assert!(decode_base64("====").is_err());
    assert!(decode_base64("AB=").is_err());

    for bad in [
        "",
        "not-base64!!!",
        "untrusted comment: missing key line",
        &encode_base64(b"untrusted comment: wrong len\nQUFBQQ==\n"),
    ] {
        assert!(
            parse_minisign_pubkey(bad).is_err(),
            "expected invalid key for {bad:?}"
        );
    }
}

#[test]
fn sha256_and_blake2b_512_match_standard_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );

    assert_eq!(
        hex_lower(&blake2b_512(b"")),
        "786a02f742015903c6c6fd852552d272912f4740e15847618a86e217f71f5419d25e1031afee585313896444934eb04b903a685b1448b755d56f701afe9be2ce"
    );
    assert_eq!(
        hex_lower(&blake2b_512(b"abc")),
        "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923"
    );
}

#[test]
fn manifest_parser_enforces_nsis_targets_json_structure_host_allowlist_and_anti_downgrade() {
    assert_eq!(
        updater_targets_for_os("windows", "x86_64").unwrap(),
        &[WINDOWS_X64_NSIS_TARGET, WINDOWS_X64_TARGET]
    );
    assert_eq!(
        updater_targets_for_os("windows", "aarch64").unwrap(),
        &[WINDOWS_ARM64_NSIS_TARGET, WINDOWS_ARM64_TARGET]
    );
    assert!(matches!(
        updater_target_for_os("linux", "x86_64"),
        Err(UpdateError::UnsupportedPlatform(_))
    ));
    assert!(matches!(
        updater_target_for_os("macos", "aarch64"),
        Err(UpdateError::UnsupportedPlatform(_))
    ));

    let nsis_manifest = r#"{
        "version": "0.9.0",
        "notes": "Lattice native desktop release",
        "platforms": {
            "windows-x86_64-nsis": {
                "url": "https://github.com/usesesame/sesame-desktop/releases/download/v0.9.0/Sesame_0.9.0_x64-setup.exe",
                "signature": "SIGDATA"
            }
        }
    }"#;
    let entry = parse_latest_manifest_for_targets(
        nsis_manifest,
        "0.8.2",
        updater_targets_for_os("windows", "x86_64").unwrap(),
    )
    .unwrap();
    assert_eq!(entry.version, "0.9.0");
    assert_eq!(entry.signature, "SIGDATA");

    let fallback_manifest = r#"{
        "version": "0.9.0",
        "platforms": {
            "windows-x86_64": {
                "url": "https://github.com/usesesame/sesame-desktop/releases/download/v0.9.0/Sesame_0.9.0_x64-setup.exe",
                "signature": "SIGDATA"
            }
        }
    }"#;
    assert_eq!(
        parse_latest_manifest_for_targets(
            fallback_manifest,
            "0.8.2",
            updater_targets_for_os("windows", "x86_64").unwrap(),
        )
        .unwrap()
        .version,
        "0.9.0"
    );

    let spoofed_downgrade = r#"{
        "notes": "version",
        "other": "9.9.9",
        "nested": {"version": "9.9.9"},
        "version": "0.8.1",
        "platforms": {
            "windows-x86_64-nsis": {
                "url": "https://github.com/usesesame/sesame-desktop/releases/download/v0.8.1/Sesame_0.8.1_x64-setup.exe",
                "signature": "SIGDATA"
            }
        }
    }"#;
    assert_eq!(
        parse_latest_manifest_for_targets(
            spoofed_downgrade,
            "0.8.2",
            updater_targets_for_os("windows", "x86_64").unwrap(),
        ),
        Err(UpdateError::NotNewer)
    );

    assert_eq!(
        parse_latest_manifest(nsis_manifest, "0.9.0", WINDOWS_X64_NSIS_TARGET),
        Err(UpdateError::NotNewer)
    );
    assert_eq!(
        parse_latest_manifest(nsis_manifest, "0.9.1", WINDOWS_X64_NSIS_TARGET),
        Err(UpdateError::NotNewer)
    );

    for bad_url in [
        "http://github.com/usesesame/sesame-desktop/releases/download/v0.9.0/setup.exe",
        "https://evil.example/setup.exe",
        "https://user:pass@github.com/setup.exe",
        "https://github.com:8443/setup.exe",
        "https://github.com/setup.exe\n",
    ] {
        let bad_manifest = format!(
            r#"{{"version":"0.9.0","platforms":{{"windows-x86_64-nsis":{{"url":"{bad_url}","signature":"SIG"}}}}}}"#
        );
        assert!(
            parse_latest_manifest(&bad_manifest, "0.8.2", WINDOWS_X64_NSIS_TARGET).is_err(),
            "expected rejection for {bad_url:?}"
        );
    }
}

#[test]
fn signed_size_guard_prehashed_ed_and_full_update_pipeline_verify_and_reject_tampering() {
    let mut guard = SignedSizeGuard::new(10);
    assert!(guard.check_announced_length(Some(11)).is_err());
    assert!(guard.check_announced_length(Some(10)).is_ok());
    assert_eq!(guard.push_chunk(6).unwrap(), 6);
    assert!(guard.finish().is_err());
    assert!(guard.push_chunk(5).is_err());

    let mut exact = SignedSizeGuard::new(10);
    assert_eq!(exact.push_chunk(4).unwrap(), 4);
    assert_eq!(exact.push_chunk(6).unwrap(), 10);
    assert!(exact.finish().is_ok());

    let key_id = [0xA5, 0x30, 0x9D, 0xEC, 0x80, 0x25, 0x18, 0xC4];
    let pk = [0x42u8; 32];
    let pubkey = parse_minisign_pubkey(&build_minisign_pubkey(key_id, pk)).unwrap();
    let payload = b"MZ-fictional-lattice-nsis-installer-payload";
    let sha = sha256_hex(payload);
    let prehashed_digest = blake2b_512(payload);
    let data_sig_ed = mock_sign(&pk, &prehashed_digest);
    let trusted = "timestamp:1766275200\tfile:Sesame_0.9.0_x64-setup.exe";
    let mut global_msg = Vec::new();
    global_msg.extend_from_slice(&data_sig_ed);
    global_msg.extend_from_slice(trusted.as_bytes());
    let global_sig_ed = mock_sign(&pk, &global_msg);
    let encoded_sig_ed = build_minisign_sig(b"ED", key_id, data_sig_ed, trusted, global_sig_ed);

    let parsed_ed = parse_minisign_signature(&encoded_sig_ed).unwrap();
    assert_eq!(
        parsed_ed.algorithm,
        MinisignAlgorithm::PrehashedBlake2bEd25519
    );
    assert!(verify_minisign_signature(&pubkey, &parsed_ed, payload, &HashMockVerifier).is_ok());

    let mut tampered_payload = payload.to_vec();
    tampered_payload[0] ^= 0xff;
    assert_eq!(
        verify_minisign_signature(&pubkey, &parsed_ed, &tampered_payload, &HashMockVerifier),
        Err(UpdateError::SignatureVerificationFailed)
    );

    let pure_sig = mock_sign(&pk, payload);
    let mut pure_global_msg = Vec::new();
    pure_global_msg.extend_from_slice(&pure_sig);
    pure_global_msg.extend_from_slice(trusted.as_bytes());
    let pure_global_sig = mock_sign(&pk, &pure_global_msg);
    let parsed_pure = parse_minisign_signature(&build_minisign_sig(
        b"Ed",
        key_id,
        pure_sig,
        trusted,
        pure_global_sig,
    ))
    .unwrap();
    assert!(verify_minisign_signature(&pubkey, &parsed_pure, payload, &HashMockVerifier).is_ok());
    assert_eq!(
        verify_minisign_signature(&pubkey, &parsed_pure, &tampered_payload, &HashMockVerifier),
        Err(UpdateError::SignatureVerificationFailed)
    );

    struct MockTransport {
        manifest: String,
        receipt: SignedReceiptExpectation,
        bytes: Vec<u8>,
        downloaded: bool,
    }
    impl UpdateTransport for MockTransport {
        fn fetch_manifest(&mut self) -> Result<String, UpdateError> {
            Ok(self.manifest.clone())
        }
        fn confirm_freshness(
            &mut self,
            _offered: &str,
        ) -> Result<SignedReceiptExpectation, UpdateError> {
            Ok(self.receipt.clone())
        }
        fn download_artifact(
            &mut self,
            _url: &str,
            guard: &mut SignedSizeGuard,
        ) -> Result<Vec<u8>, UpdateError> {
            self.downloaded = true;
            guard.check_announced_length(Some(self.bytes.len() as u64))?;
            for chunk in self.bytes.chunks(11) {
                guard.push_chunk(chunk.len())?;
            }
            Ok(self.bytes.clone())
        }
    }

    let manifest = format!(
        r#"{{"version":"0.9.0","notes":"Lattice migration","platforms":{{"windows-x86_64-nsis":{{"url":"https://release-assets.githubusercontent.com/sesame/Sesame_0.9.0_x64-setup.exe","signature":"{encoded_sig_ed}"}}}}}}"#
    );
    let mut transport = MockTransport {
        manifest: manifest.clone(),
        receipt: SignedReceiptExpectation {
            expected_bytes: payload.len() as u64,
            expected_sha256: sha.clone(),
        },
        bytes: payload.to_vec(),
        downloaded: false,
    };
    let verified = check_and_verify_update(
        "windows",
        "x86_64",
        "0.8.2",
        &pubkey,
        &mut transport,
        &HashMockVerifier,
        &["--minimized".into()],
    )
    .unwrap();
    assert_eq!(verified.version, "0.9.0");
    assert_eq!(verified.bytes, payload);
    assert_eq!(
        verified.installer_args,
        vec!["/P", "/UPDATE", "/R", "/ARGS", "--minimized"]
    );

    let wrong_key_sig = build_minisign_sig(b"ED", [0x11; 8], data_sig_ed, trusted, global_sig_ed);
    let wrong_key_manifest = format!(
        r#"{{"version":"0.9.0","platforms":{{"windows-x86_64-nsis":{{"url":"https://github.com/usesesame/sesame-desktop/releases/download/v0.9.0/setup.exe","signature":"{wrong_key_sig}"}}}}}}"#
    );
    let mut skipped_download = MockTransport {
        manifest: wrong_key_manifest,
        receipt: SignedReceiptExpectation {
            expected_bytes: payload.len() as u64,
            expected_sha256: sha.clone(),
        },
        bytes: payload.to_vec(),
        downloaded: false,
    };
    assert_eq!(
        check_and_verify_update(
            "windows",
            "x86_64",
            "0.8.2",
            &pubkey,
            &mut skipped_download,
            &HashMockVerifier,
            &[],
        ),
        Err(UpdateError::KeyIdMismatch)
    );
    assert!(!skipped_download.downloaded);

    let mut tampered = MockTransport {
        manifest,
        receipt: SignedReceiptExpectation {
            expected_bytes: payload.len() as u64,
            expected_sha256: sha,
        },
        bytes: tampered_payload,
        downloaded: false,
    };
    assert_eq!(
        check_and_verify_update(
            "windows",
            "x86_64",
            "0.8.2",
            &pubkey,
            &mut tampered,
            &HashMockVerifier,
            &[],
        ),
        Err(UpdateError::DigestMismatch)
    );

    let tampered_comment_sig =
        build_minisign_sig(b"ED", key_id, data_sig_ed, "tampered", global_sig_ed);
    let parsed_tampered = parse_minisign_signature(&tampered_comment_sig).unwrap();
    assert_eq!(
        verify_minisign_signature(&pubkey, &parsed_tampered, payload, &HashMockVerifier),
        Err(UpdateError::SignatureVerificationFailed)
    );
}

#[test]
fn whats_new_opens_the_changelog_and_releases_opens_the_release_page() {
    assert_eq!(
        release_link(true),
        (
            "What's new",
            "https://github.com/usesesame/sesame-desktop/blob/main/CHANGELOG.md"
        )
    );
    assert_eq!(
        release_link(false),
        (
            "Releases",
            "https://github.com/usesesame/sesame-desktop/releases"
        )
    );
}

#[test]
fn standalone_packaging_kit_preserves_security_and_upgrade_contracts() {
    let nsis = include_str!("../../packaging/windows/installer.nsi").replace("\r\n", "\n");
    assert!(nsis.contains("app.usesesame.desktop"));
    assert!(nsis.contains("perMachine"));
    assert!(nsis.contains("SkipIfPassive"));
    assert!(nsis.contains("\"/P\""));
    assert!(nsis.contains("\"/UPDATE\""));
    assert!(nsis.contains("\"/R\""));
    assert!(nsis.contains("\"/ARGS\""));
    assert!(nsis.contains("ShellExecAsUser::ShellExecAsUser"));
    assert!(nsis.contains("SetAutoClose true"));
    assert!(nsis.contains("Function .onInstSuccess"));
    assert!(nsis.contains("SetErrorLevel 3\n      Quit"));
    assert!(nsis.contains("sesame-browser-host.exe\" unregister"));
    assert!(nsis.contains("verify-updater-artifact.exe"));
    assert!(nsis.contains("cli\\sesame.exe"));
    assert!(!nsis.contains("MUI_PAGE_DIRECTORY"));
    assert!(!nsis.contains("InstallDirRegKey"));
    assert!(!nsis.contains("--unregister-native-host"));
    assert!(!nsis.to_ascii_lowercase().contains("webview2"));
    assert!(!nsis.contains("$APPDATA"));
    assert!(!nsis.contains("$LOCALAPPDATA"));
    assert!(!nsis.to_ascii_lowercase().contains("rmdir /r"));

    let linux_build = include_str!("../../packaging/linux/build-packages.sh");
    assert!(linux_build.contains("License: AGPL-3.0-or-later"));
    assert!(linux_build.contains("sesame-browser-host unregister"));
    assert!(linux_build.contains("pre-remove.sh"));
    assert!(!linux_build.contains("--unregister-native-host"));
    assert!(!linux_build.to_ascii_lowercase().contains("webkit"));
    assert!(!linux_build.to_ascii_lowercase().contains("bubblewrap"));
    assert!(!linux_build.to_ascii_lowercase().contains("xdg-dbus-proxy"));

    let desktop_entry = include_str!("../../packaging/linux/sesame.desktop");
    assert!(desktop_entry.contains("StartupWMClass=Sesame"));

    let pre_remove = include_str!("../../packaging/linux/pre-remove.sh");
    assert!(pre_remove.contains("\"${1:-}\" = \"remove\""));
    assert!(pre_remove.contains("\"${1:-}\" = \"0\""));
    assert!(pre_remove.contains("/usr/bin/sesame-browser-host unregister"));
    assert!(!pre_remove.contains("--unregister-native-host"));

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;

        let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("packaging/linux/build-packages.sh");
        let status = std::process::Command::new("bash")
            .arg("-n")
            .arg(&script)
            .status()
            .expect("bash -n syntax check");
        assert!(status.success());

        let scratch = std::env::temp_dir().join(format!(
            "lattice-pkg-check-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let bin_dir = scratch.join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        for name in ["sesame", "sesame-browser-host"] {
            let path = bin_dir.join(name);
            std::fs::write(&path, b"#!/bin/sh\nexit 0\n").unwrap();
            let mut perms = std::fs::metadata(&path).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&path, perms).unwrap();
        }
        const MINIMAL_PNG: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0x60, 0x00, 0x02, 0x00, 0x00, 0x05, 0x00, 0x01, 0xE2, 0x26, 0x05, 0x9B,
            0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        let icons = bin_dir.join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        std::fs::write(icons.join("128x128.png"), MINIMAL_PNG).unwrap();
        let licences = bin_dir.join("licenses");
        std::fs::create_dir_all(&licences).unwrap();
        std::fs::write(licences.join("LICENSE"), b"A fictional licence\n").unwrap();

        let run = std::process::Command::new("bash")
            .arg(&script)
            .args(["0.9.0", "./bin", "./out"])
            .current_dir(&scratch)
            .output()
            .expect("run build-packages.sh with relative paths");
        assert!(
            run.status.success(),
            "build-packages.sh failed on relative paths: {}",
            String::from_utf8_lossy(&run.stderr)
        );
        let out_dir = scratch.join("out");
        let tool_exists = |name: &str| {
            std::process::Command::new("sh")
                .args(["-c", &format!("command -v {name} >/dev/null 2>&1")])
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        };
        let (deb, rpm, appimage) = match std::env::consts::ARCH {
            "aarch64" => ("arm64", "aarch64", "aarch64"),
            _ => ("amd64", "x86_64", "amd64"),
        };
        for (tool, package) in [
            ("dpkg-deb", format!("deb/Sesame_0.9.0_{deb}.deb")),
            ("rpmbuild", format!("rpm/Sesame-0.9.0-1.{rpm}.rpm")),
            (
                "appimagetool",
                format!("appimage/Sesame_0.9.0_{appimage}.AppImage"),
            ),
        ] {
            if tool_exists(tool) {
                assert!(out_dir.join(&package).is_file(), "expected {package}");
            }
        }
        if tool_exists("makensis")
            && std::process::Command::new("makensis")
                .args(["-V4", "-"])
                .output()
                .expect("query NSIS plugins")
                .stdout
                .windows(b"ShellExecAsUser::ShellExecAsUser".len())
                .any(|plugin| plugin == b"ShellExecAsUser::ShellExecAsUser")
        {
            let win_bin = scratch.join("win-bin");
            std::fs::create_dir_all(&win_bin).unwrap();
            std::fs::write(win_bin.join("sesame.exe"), b"MZ-fictional-sesame").unwrap();
            std::fs::write(
                win_bin.join("sesame-browser-host.exe"),
                b"MZ-fictional-browser-host",
            )
            .unwrap();
            let nsis_script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("packaging/windows/installer.nsi");
            let out_exe = scratch.join("Sesame_0.9.0_x64-setup.exe");
            let nsis_run = std::process::Command::new("makensis")
                .arg("-DVERSION=0.9.0")
                .arg(format!("-DBIN_DIR={}", win_bin.display()))
                .arg(format!("-DOUTFILE={}", out_exe.display()))
                .arg(&nsis_script)
                .output()
                .expect("run makensis");
            assert!(
                nsis_run.status.success(),
                "makensis failed: {}\n{}",
                String::from_utf8_lossy(&nsis_run.stdout),
                String::from_utf8_lossy(&nsis_run.stderr)
            );
            let setup_bytes = std::fs::read(&out_exe).expect("read compiled NSIS setup.exe");
            assert!(setup_bytes.starts_with(b"MZ"));
            assert!(setup_bytes.len() > 32_768);
        }
        let _ = std::fs::remove_dir_all(&scratch);
    }
}

#[test]
fn manifest_unicode_escapes_preserve_pairs_and_reject_unpaired_surrogates() {
    assert_eq!(
        JsonScanner::new(r#""Launch \uD83D\uDE80""#)
            .parse_string()
            .as_deref(),
        Some("Launch 🚀")
    );
    for raw in [r#""\uD83D""#, r#""\uDE80""#, r#""\uD83D\u0041""#] {
        assert!(JsonScanner::new(raw).parse_string().is_none());
    }
}
