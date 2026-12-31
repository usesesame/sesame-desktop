use super::*;

const SESAME_TAURI_MINISIGN_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEM0MTgyNTgwRUM5RDMwQTUKUldTbE1KM3NnQ1VZeEdPYTE0SENEMlFYZnFIN3ZvRzVndGVEWUpCY2ZYSTZvVlNDNkRLdmtSWGsK";

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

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

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn minisign_pubkey_decodes_real_sesame_key_and_rejects_malformed() {
    let key = parse_minisign_pubkey(SESAME_TAURI_MINISIGN_PUBKEY).unwrap();
    assert_eq!(key.key_id, [0xA5, 0x30, 0x9D, 0xEC, 0x80, 0x25, 0x18, 0xC4]);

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
fn blake2b_512_matches_standard_vectors() {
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
fn only_a_higher_version_counts_as_newer() {
    assert_eq!(is_newer_version("0.9.1", "0.10.0"), Ok(true));
    for offered in ["0.9.1", "0.9.0", "0.8.2"] {
        assert_eq!(is_newer_version("0.9.1", offered), Ok(false), "{offered}");
    }
    for unreadable in ["", "0.10", "0.10.0.1", "0.10.0-beta", "latest"] {
        assert!(is_newer_version("0.9.1", unreadable).is_err());
    }
}

#[test]
fn an_installer_is_only_downloaded_from_a_github_release_host() {
    for host in ALLOWED_RELEASE_HOSTS {
        assert!(validate_release_download_url(&format!("https://{host}/setup.exe")).is_ok());
    }
    for refused in [
        "",
        "http://github.com/usesesame/sesame-desktop/releases/download/v0.9.0/setup.exe",
        "https://evil.example/setup.exe",
        "https://github.com.evil.example/setup.exe",
        "https://user:pass@github.com/setup.exe",
        "https://github.com:8443/setup.exe",
        "https://github.com/setup.exe\n",
    ] {
        assert!(
            validate_release_download_url(refused).is_err(),
            "{refused:?}"
        );
    }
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
