use super::ensure_crypto_provider;
use crate::desktop_settings;
use crate::vault::VaultResult;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use rand::Rng;
use reqwest::{redirect::Policy, Client};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Cursor,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{
    async_runtime::{spawn, spawn_blocking},
    AppHandle, Manager,
};

include!("../../../sesame-app/src/network/icon_types.rs");

#[derive(Debug, Default, Serialize, PartialEq, Eq, ts_rs::TS)]
#[ts(export, optional_fields)]
#[serde(rename_all = "camelCase")]
pub struct WebsiteIconCacheStatus {
    entry_count: usize,
    icon_count: usize,
    size_bytes: u64,
}

async fn run_cache_work<T: Send + 'static>(
    work: impl FnOnce() -> VaultResult<T> + Send + 'static,
) -> VaultResult<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|_| "Sesame could not complete the website icon request.".to_string())?
}

fn read_cached_icon(path: &Path) -> Option<String> {
    read_cached_png(path).map(|png| png_data_url(&png))
}

fn png_data_url(bytes: &[u8]) -> String {
    format!("data:{PNG_MEDIA_TYPE};base64,{}", STANDARD.encode(bytes))
}

fn saved_icon_cache(
    state: &crate::vault::VaultState,
    site: &str,
    cache: impl FnOnce() -> VaultResult<PathBuf>,
) -> VaultResult<(String, PathBuf)> {
    let site = normalized_host(site)?;
    let host = crate::adapters::platform::external_url::saved_icon_host(state, &site)?;
    let host = normalized_host(&host)?;
    Ok((host, cache()?))
}

#[tauri::command]
pub async fn get_website_icon(
    app: AppHandle,
    state: tauri::State<'_, crate::vault::VaultState>,
    site: String,
) -> VaultResult<Option<String>> {
    desktop_settings::require_website_icons_enabled(&desktop_settings::settings_path(&app)?)?;
    let (host, cache_dir) = saved_icon_cache(&state, &site, || cache_dir(&app))?;
    let (paths, mut metadata, now, cached) = {
        let cache_dir = cache_dir.clone();
        let host = host.clone();
        run_cache_work(move || {
            fs::create_dir_all(&cache_dir)
                .map_err(|_| "Sesame could not create the website icon cache.".to_string())?;
            let salt = cache_salt(&cache_dir)?;
            let paths = cache_paths(&cache_dir, &salt, &host);
            let metadata = read_metadata(&paths.metadata);
            let now = unix_time();
            let cached = read_cached_icon(&paths.image);
            Ok((paths, metadata, now, cached))
        })
        .await?
    };

    if cache_is_fresh(&metadata, now) {
        if let Some(icon) = cached.clone() {
            return Ok(Some(icon));
        }
    }

    if failure_is_recent(&metadata, now) {
        return Ok(cached);
    }

    let fetched = match resolve_public_host(host).await {
        Ok(validated) => fetch_icon(validated).await,
        Err(error) => Err(error),
    };
    match fetched {
        Ok(bytes) => {
            run_cache_work(move || {
                write_atomic(&paths.image, &bytes)?;
                metadata.fetched_at = Some(now);
                metadata.failed_at = None;
                metadata.media_type = Some(PNG_MEDIA_TYPE.to_string());
                write_metadata(&paths.metadata, &metadata)?;
                prune_cache(&cache_dir, &paths.metadata, &paths.image);
                Ok(Some(png_data_url(&bytes)))
            })
            .await
        }
        Err(_) => {
            run_cache_work(move || {
                metadata.failed_at = Some(now);
                write_metadata(&paths.metadata, &metadata)?;
                prune_cache(&cache_dir, &paths.metadata, &paths.image);
                Ok(read_cached_icon(&paths.image))
            })
            .await
        }
    }
}

#[tauri::command]
pub async fn clear_website_icon_cache(app: AppHandle) -> VaultResult<()> {
    let path = cache_dir(&app)?;
    run_cache_work(move || {
        if path.exists() {
            fs::remove_dir_all(path)
                .map_err(|_| "Sesame could not clear the website icon cache.".to_string())?;
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn get_website_icon_cache_status(app: AppHandle) -> VaultResult<WebsiteIconCacheStatus> {
    let path = cache_dir(&app)?;
    run_cache_work(move || {
        cleanup_stale_temporary_files(&path);
        Ok(cache_status_at(&path))
    })
    .await
}

fn cache_dir(app: &AppHandle) -> VaultResult<PathBuf> {
    app.path()
        .app_cache_dir()
        .map(|path| path.join("website-icons-v1"))
        .map_err(|_| "Sesame could not locate its website icon cache.".to_string())
}

include!("../../../sesame-app/src/network/icon_io.rs");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::release::ReleasePresence;
    use crate::vault::VaultState;

    fn page(url: &str) -> url::Url {
        url::Url::parse(url).unwrap()
    }

    fn declared(html: &str) -> Vec<String> {
        declared_icon_urls(html, &page("https://www.example.test/"), "example.test")
            .into_iter()
            .map(|candidate| candidate.to_string())
            .collect()
    }

    #[test]
    fn exact_saved_hosts_win_over_earlier_www_alternates() {
        let vault =
            sesame_app::test_support::TestVault::with_login("example", "https://first.test");
        vault.seed(|payload| {
            let first = &mut payload.entries[0];
            first.urls.push("https://www.example.test".into());
            let mut other = first.clone();
            other.id = "later".into();
            other.title = "Zulu".into();
            other.url = "https://example.test".into();
            other.urls.clear();
            payload.entries.push(other);
        });
        let (host, _) = saved_icon_cache(&vault.state, "example.test", || Ok(PathBuf::new()))
            .expect("exact host");
        assert_eq!(host, "example.test");
        vault.seed(|payload| {
            payload.entries.pop();
            payload.entries[0].urls.push("https://example.test".into());
        });
        let (host, _) = saved_icon_cache(&vault.state, "example.test", || Ok(PathBuf::new()))
            .expect("exact alternate");
        assert_eq!(host, "example.test");
    }

    #[test]
    fn only_a_saved_host_reaches_the_icon_cache() {
        let vault =
            sesame_app::test_support::TestVault::with_login("example", "https://www.example.test");
        let site = vault
            .state
            .session
            .lock()
            .expect("lock")
            .as_ref()
            .expect("session")
            .snapshot()
            .entries[0]
            .site
            .clone();
        let (host, _) =
            saved_icon_cache(&vault.state, &site, || Ok(PathBuf::new())).expect("saved icon");
        assert_eq!(host, "www.example.test");
        assert!(saved_icon_cache(&vault.state, "unsaved.test", || unreachable!()).is_err());
        vault.state.session.lock().expect("lock").take();
        assert!(saved_icon_cache(&vault.state, &site, || unreachable!()).is_err());
    }

    #[test]
    fn a_relative_icon_resolves_against_the_page() {
        assert_eq!(
            declared(
                r#"<head><link rel="icon" type="image/x-icon" href="/res/favicon.ico?v1" /></head>"#
            ),
            ["https://www.example.test/res/favicon.ico?v1"]
        );
    }

    #[test]
    fn a_subdomain_of_the_saved_site_is_allowed() {
        assert_eq!(
            declared(
                r#"<link rel="shortcut icon" href="https://cdn-resources.example.test/static/favicon.ico">"#
            ),
            ["https://cdn-resources.example.test/static/favicon.ico"]
        );
        assert_eq!(
            declared(r#"<link rel="icon" href="//static.example.test/icon.png">"#),
            ["https://static.example.test/icon.png"]
        );
    }

    #[test]
    fn a_foreign_or_lookalike_host_is_refused() {
        assert!(declared(r#"<link rel="icon" href="https://evil.test/favicon.ico">"#).is_empty());
        assert!(
            declared(r#"<link rel="icon" href="https://evilexample.test/favicon.ico">"#).is_empty()
        );
        assert!(
            declared(r#"<link rel="icon" href="https://example.test.evil.test/favicon.ico">"#)
                .is_empty()
        );
        assert!(
            declared(r#"<link rel="icon" href="https://93.184.216.34/favicon.ico">"#).is_empty()
        );
    }

    #[test]
    fn insecure_schemes_ports_and_credentials_are_refused() {
        for href in [
            "http://www.example.test/favicon.ico",
            "javascript:alert(1)",
            "data:image/png;base64,AAAA",
            "file:///etc/passwd",
            "https://www.example.test:8443/favicon.ico",
            "https://user:secret@www.example.test/favicon.ico",
        ] {
            assert!(
                declared(&format!(r#"<link rel="icon" href="{href}">"#)).is_empty(),
                "{href}"
            );
        }
    }

    #[test]
    fn vector_icons_and_unrelated_links_are_skipped() {
        assert!(declared(r#"<link rel="icon" type="image/svg+xml" href="/icon.svg">"#).is_empty());
        assert!(declared(r#"<link rel="icon" href="/logo.SVG">"#).is_empty());
        assert!(declared(
            r#"<link rel="mask-icon" href="/mask.png"><link rel="stylesheet" href="/site.css">"#
        )
        .is_empty());
    }

    #[test]
    fn icons_are_ranked_by_kind_then_size() {
        let html = r#"
            <LINK REL="apple-touch-icon" HREF="/apple.png">
            <link rel='icon' sizes='16x16' href='/16.png'>
            <link rel=icon sizes=64x64 href=/64.png>
            <link rel="icon" sizes="32x32" href="/32.png">
        "#;
        assert_eq!(
            declared(html),
            [
                "https://www.example.test/64.png",
                "https://www.example.test/32.png",
                "https://www.example.test/16.png",
                "https://www.example.test/apple.png",
            ]
        );
    }

    #[test]
    fn links_after_the_head_and_duplicates_are_ignored() {
        let html = r#"<link rel="icon" href="/a.ico"><link rel="icon" href="/a.ico"></head><link rel="icon" href="/body.ico">"#;
        assert_eq!(declared(html), ["https://www.example.test/a.ico"]);
    }

    #[test]
    fn entities_in_the_address_are_decoded() {
        assert_eq!(
            declared(r#"<link rel="icon" href="/favicon.ico?a=1&amp;b=2">"#),
            ["https://www.example.test/favicon.ico?a=1&b=2"]
        );
    }

    #[test]
    fn malformed_markup_never_panics() {
        for html in [
            "<link",
            "<link rel=\"icon\" href=\"/unterminated",
            "<link rel=\"icon\" href=\"/a.ico\"",
            "<link ==== rel icon href>",
            "<link rel=\"icon\" href=\"\u{00e9}\u{1f600}/icon.png\">",
            "\u{1f600}<LiNk rel=icon href=/x.ico>",
            "",
        ] {
            let _ = declared(html);
        }
    }

    #[test]
    fn the_number_of_link_tags_read_is_bounded() {
        let mut html = String::new();
        for index in 0..(MAX_LINK_TAGS + 10) {
            html.push_str(&format!("<link rel=\"stylesheet\" href=\"/{index}.css\">"));
        }
        html.push_str(r#"<link rel="icon" href="/late.ico">"#);
        assert!(declared(&html).is_empty());
    }

    #[test]
    fn a_www_saved_site_accepts_the_bare_domain_and_its_subdomains() {
        let page_url = page("https://www.example.test/");
        let found = declared_icon_urls(
            r#"<link rel="icon" href="https://example.test/i.ico">"#,
            &page_url,
            "www.example.test",
        );
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn redirects_follow_only_the_bare_and_www_forms() {
        assert_eq!(
            redirect_target("example.test", "https://www.example.test/favicon.ico").unwrap(),
            "www.example.test"
        );
        assert!(redirect_target("example.test", "https://cdn.evil.test/favicon.ico").is_err());
        assert!(redirect_target("example.test", "http://www.example.test/favicon.ico").is_err());
    }

    #[test]
    fn private_and_reserved_addresses_are_not_public() {
        for address in [
            "127.0.0.1",
            "10.0.0.1",
            "192.168.1.1",
            "169.254.1.1",
            "100.64.0.1",
            "192.0.0.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "fec0::1",
            "::ffff:10.0.0.1",
            "::a00:1",
            "64:ff9b::a00:1",
            "64:ff9b::c0a8:101",
            "64:ff9b:1::c0a8:101",
            "64:ff9b:1:c0a8:101::",
            "64:ff9b:2::1",
            "2002:c0a8:101::1",
            "2001::1",
            "100::1",
        ] {
            assert!(!is_public_ip(address.parse().unwrap()), "{address}");
        }
        assert!(is_public_ip("93.184.216.34".parse().unwrap()));
        assert!(is_public_ip("2606:4700:4700::1111".parse().unwrap()));
        assert!(is_public_ip("64:ff9b::101:101".parse().unwrap()));
        assert!(is_public_ip("64:ff9b::808:808".parse().unwrap()));
        assert!(is_public_ip("64:ff9b:1:808:808::".parse().unwrap()));
        assert!(is_public_ip("2002:5db8:d822::1".parse().unwrap()));
    }

    #[test]
    fn a_nat64_48_prefix_judges_the_embedded_ipv4_in_the_right_segments() {
        assert!(!is_public_ip("64:ff9b:1:c0a8:101::".parse().unwrap()));
        assert!(!is_public_ip("64:ff9b:1:a00:1::".parse().unwrap()));
        assert!(is_public_ip("64:ff9b:1:808:808::".parse().unwrap()));
        assert!(!is_public_ip("64:ff9b:1::c0a8:101".parse().unwrap()));
        assert!(!is_public_ip("64:ff9b:1:808:808:1::".parse().unwrap()));
    }

    #[test]
    fn saved_sites_that_cannot_be_fetched_are_refused() {
        for site in [
            "",
            "localhost",
            "printer.local",
            "192.168.1.1",
            "intranet",
            "-bad.example.test",
        ] {
            assert!(normalized_host(site).is_err(), "{site}");
        }
        assert_eq!(normalized_host(" Example.TEST. ").unwrap(), "example.test");
    }

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sesame-website-icons-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("test directory");
        dir
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn png_fixture(width: u32, height: u32, srgb: bool) -> Vec<u8> {
        let pixels = (0..(width as usize * height as usize))
            .flat_map(|index| [index as u8, 0x40, 0x80, 0xff])
            .collect::<Vec<_>>();
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        if srgb {
            encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        }
        let mut writer = encoder.write_header().expect("png header");
        writer.write_image_data(&pixels).expect("png data");
        writer.finish().expect("png finish");
        bytes
    }

    fn grayscale_png_fixture(width: u32, height: u32) -> Vec<u8> {
        let pixels = (0..(width as usize * height as usize))
            .map(|index| index as u8)
            .collect::<Vec<_>>();
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("png header");
        writer.write_image_data(&pixels).expect("png data");
        writer.finish().expect("png finish");
        bytes
    }

    fn bmp_fixture(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(BMP_HEADER_BYTES as u32).to_le_bytes());
        bytes.extend_from_slice(&(width as i32).to_le_bytes());
        bytes.extend_from_slice(&((height as i32) * 2).to_le_bytes());
        bytes.extend_from_slice(&1_u16.to_le_bytes());
        bytes.extend_from_slice(&32_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(&(width * height * 4).to_le_bytes());
        bytes.extend_from_slice(&[0; 16]);
        for _ in 0..(width * height) {
            bytes.extend_from_slice(&[0x20, 0x60, 0xa0, 0xff]);
        }
        bytes
    }

    fn ico_fixture(entries: &[(u32, u32, Vec<u8>)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&ICO_SIGNATURE);
        bytes.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        let mut offset = (ICO_DIRECTORY_BYTES + ICO_ENTRY_BYTES * entries.len()) as u32;
        for (width, height, data) in entries {
            bytes.push(if *width == MAX_ICON_DIMENSION {
                0
            } else {
                *width as u8
            });
            bytes.push(if *height == MAX_ICON_DIMENSION {
                0
            } else {
                *height as u8
            });
            bytes.extend_from_slice(&[0, 0]);
            bytes.extend_from_slice(&1_u16.to_le_bytes());
            bytes.extend_from_slice(&32_u16.to_le_bytes());
            bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&offset.to_le_bytes());
            offset += data.len() as u32;
        }
        for (_, _, data) in entries {
            bytes.extend_from_slice(data);
        }
        bytes
    }

    fn png_header_fixture(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = PNG_SIGNATURE.to_vec();
        bytes.extend_from_slice(&13_u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes.extend_from_slice(&[0; 4]);
        bytes
    }

    fn png_metadata(bytes: &[u8]) -> (u32, u32, png::ColorType, png::BitDepth) {
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        let info = decoder.read_header_info().expect("png header info");
        (info.width, info.height, info.color_type, info.bit_depth)
    }

    fn png_chunk_types(bytes: &[u8]) -> Vec<[u8; 4]> {
        let mut types = Vec::new();
        let mut offset = 8;
        while let Some(length) = bytes.get(offset..offset + 4) {
            let length = u32::from_be_bytes(length.try_into().expect("chunk length")) as usize;
            let kind: [u8; 4] = bytes
                .get(offset + 4..offset + 8)
                .expect("chunk kind")
                .try_into()
                .expect("chunk kind");
            types.push(kind);
            offset += 12 + length;
            if &kind == b"IEND" {
                break;
            }
        }
        types
    }

    fn assert_reencoded_png(source: &[u8], width: u32, height: u32) {
        let output = reencode_icon(source).expect("icon reencoded");
        assert!(output.starts_with(&PNG_SIGNATURE));
        let decoded = decode_png(&output).expect("output decodes");
        assert_eq!((decoded.width, decoded.height), (width, height));
        let (output_width, output_height, color_type, bit_depth) = png_metadata(&output);
        assert_eq!((output_width, output_height), (width, height));
        assert_eq!(color_type, png::ColorType::Rgba);
        assert_eq!(bit_depth, png::BitDepth::Eight);
        assert!(png_chunk_types(&output)
            .iter()
            .all(|kind| matches!(kind, b"IHDR" | b"IDAT" | b"IEND")));
    }

    const _: () = assert!(MAX_ICON_BYTES <= 512 * 1024);

    #[test]
    fn icon_fetch_is_refused_when_the_opt_in_is_off() {
        let settings = test_dir("opt-in").join("desktop-settings.json");
        assert!(desktop_settings::require_website_icons_enabled(&settings).is_err());
        desktop_settings::write_settings_at(
            &settings,
            &desktop_settings::DesktopSettings {
                website_icons_enabled: true,
                ..desktop_settings::DesktopSettings::default()
            },
        )
        .expect("enable setting");
        assert!(desktop_settings::require_website_icons_enabled(&settings).is_ok());
        desktop_settings::write_settings_at(
            &settings,
            &desktop_settings::DesktopSettings {
                website_icons_enabled: false,
                ..desktop_settings::DesktopSettings::default()
            },
        )
        .expect("disable setting");
        assert!(desktop_settings::require_website_icons_enabled(&settings).is_err());
        let _ = fs::remove_dir_all(settings.parent().expect("settings parent"));
    }

    #[test]
    fn the_icon_opt_in_requires_presence_only_to_enable() {
        let settings = test_dir("opt-in-presence").join("desktop-settings.json");
        let state = VaultState::default();
        let presence = ReleasePresence::default();
        assert!(
            desktop_settings::set_website_icons_enabled_at(&settings, true, &state, &presence)
                .is_err()
        );
        assert!(desktop_settings::require_website_icons_enabled(&settings).is_err());
        desktop_settings::write_settings_at(
            &settings,
            &desktop_settings::DesktopSettings {
                website_icons_enabled: true,
                ..desktop_settings::DesktopSettings::default()
            },
        )
        .expect("enable setting");
        assert!(desktop_settings::set_website_icons_enabled_at(
            &settings, false, &state, &presence
        )
        .is_ok());
        assert!(desktop_settings::require_website_icons_enabled(&settings).is_err());
        let _ = fs::remove_dir_all(settings.parent().expect("settings parent"));
    }

    #[test]
    fn a_non_image_body_is_refused() {
        assert!(accepted_icon_body(Some("text/html"), b"<!doctype html>").is_err());
        assert!(accepted_icon_body(Some("application/json"), b"{}").is_err());
        assert!(accepted_icon_body(Some("application/octet-stream"), b"\x00\x00\x01\x00").is_err());
        assert!(accepted_icon_body(None, b"fictional not an icon").is_err());
        assert_eq!(
            accepted_icon_body(Some("image/png; charset=binary"), b"\x89PNG\r\n\x1a\n")
                .expect("png accepted"),
            "image/png"
        );
        assert_eq!(
            accepted_icon_body(Some("image/x-icon"), b"\x00\x00\x01\x00").expect("icon accepted"),
            "image/x-icon"
        );
    }

    #[test]
    fn webp_and_gif_icons_are_refused_by_type_and_by_content() {
        let webp = b"RIFF\x24\x00\x00\x00WEBPVP8 ";
        let gif = b"GIF89a\x01\x00\x01\x00";
        for media_type in ["image/webp", "image/gif"] {
            assert!(
                accepted_icon_media_type(Some(media_type)).is_err(),
                "{media_type}"
            );
        }
        assert!(accepted_icon_body(Some("image/png"), webp).is_err());
        assert!(accepted_icon_body(Some("image/png"), gif).is_err());
        assert!(accepted_icon_body(None, webp).is_err());
        assert!(accepted_icon_body(None, gif).is_err());
        assert_eq!(detect_image_type(webp), None);
        assert_eq!(detect_image_type(gif), None);
    }

    #[test]
    fn ico_and_png_media_types_are_accepted() {
        for (media_type, bytes, detected) in [
            ("image/x-icon", &b"\x00\x00\x01\x00"[..], "image/x-icon"),
            (
                "image/vnd.microsoft.icon",
                &b"\x00\x00\x01\x00"[..],
                "image/x-icon",
            ),
            ("image/png", &b"\x89PNG\r\n\x1a\n"[..], "image/png"),
        ] {
            assert_eq!(
                accepted_icon_body(Some(media_type), bytes).expect(media_type),
                detected
            );
        }
    }

    #[test]
    fn jpeg_icons_are_refused_by_type_and_by_content() {
        let jpeg = b"\xff\xd8\xff\xe0\x00\x10JFIF\x00";
        for media_type in ["image/jpeg", "image/jpg"] {
            assert!(
                accepted_icon_media_type(Some(media_type)).is_err(),
                "{media_type}"
            );
            assert!(
                accepted_icon_body(Some(media_type), jpeg).is_err(),
                "{media_type}"
            );
        }
        assert!(accepted_icon_body(None, jpeg).is_err());
        assert_eq!(detect_image_type(jpeg), None);
        assert!(reencode_icon(jpeg).is_err());
    }

    #[test]
    fn a_png_icon_is_reencoded_as_rgba_png() {
        assert_reencoded_png(&png_fixture(32, 24, false), 32, 24);
    }

    #[test]
    fn a_grayscale_png_is_reencoded_as_rgba_png() {
        assert_reencoded_png(&grayscale_png_fixture(20, 12), 20, 12);
    }

    #[test]
    fn an_ico_holding_a_bmp_is_reencoded_from_the_largest_entry() {
        let source = ico_fixture(&[
            (16, 16, bmp_fixture(16, 16)),
            (64, 64, bmp_fixture(64, 64)),
            (32, 32, bmp_fixture(32, 32)),
        ]);
        assert_reencoded_png(&source, 64, 64);
    }

    #[test]
    fn an_ico_holding_a_png_is_reencoded() {
        let source = ico_fixture(&[(48, 40, png_fixture(48, 40, false))]);
        assert_reencoded_png(&source, 48, 40);
    }

    #[test]
    fn an_ico_entry_larger_than_the_limit_is_skipped() {
        let source = ico_fixture(&[
            (16, 16, bmp_fixture(16, 16)),
            (256, 256, png_fixture(512, 512, false)),
        ]);
        assert_reencoded_png(&source, 16, 16);
    }

    #[test]
    fn an_ico_entry_at_the_size_limit_is_accepted() {
        let source = ico_fixture(&[(256, 256, png_fixture(256, 256, false))]);
        assert_reencoded_png(&source, 256, 256);
    }

    #[test]
    fn a_truncated_png_is_refused() {
        let mut source = png_fixture(16, 16, false);
        source.truncate(source.len() / 2);
        assert!(reencode_icon(&source).is_err());
    }

    #[test]
    fn a_png_header_that_declares_huge_dimensions_is_refused() {
        assert!(reencode_icon(&png_header_fixture(4096, 4096)).is_err());
        assert!(reencode_icon(&png_header_fixture(256, 257)).is_err());
    }

    #[test]
    fn png_magic_without_png_content_is_refused() {
        let mut source = PNG_SIGNATURE.to_vec();
        source.extend_from_slice(b"fictional bytes that are not a png");
        assert!(reencode_icon(&source).is_err());
    }

    #[test]
    fn an_ico_without_a_usable_entry_is_refused() {
        assert!(reencode_icon(&ico_fixture(&[])).is_err());
        assert!(reencode_icon(&ico_fixture(&[(16, 16, b"fictional bytes".to_vec())])).is_err());
        assert!(reencode_icon(&[
            0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ])
        .is_err());
    }

    #[test]
    fn an_old_raw_cache_entry_is_deleted_instead_of_served() {
        let dir = test_dir("old-cache");
        let ico_path = dir.join("ico.img");
        let jpeg_path = dir.join("jpeg.img");
        fs::write(&ico_path, ico_fixture(&[(32, 32, bmp_fixture(32, 32))])).expect("old ico");
        fs::write(&jpeg_path, b"\xff\xd8\xff\xe0\x00\x10JFIF\x00").expect("old jpeg");
        assert!(read_cached_icon(&ico_path).is_none());
        assert!(read_cached_icon(&jpeg_path).is_none());
        assert!(!ico_path.exists());
        assert!(!jpeg_path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cached_png_is_reencoded_before_it_is_served() {
        let dir = test_dir("cached-png");
        let path = dir.join("entry.img");
        fs::write(&path, png_fixture(16, 16, true)).expect("cached png");
        let url = read_cached_icon(&path).expect("cached png served");
        assert!(url.starts_with("data:image/png;base64,"));
        let stored = fs::read(&path).expect("stored png");
        let (stored_width, stored_height, _, _) = png_metadata(&stored);
        assert_eq!((stored_width, stored_height), (16, 16));
        assert!(!png_chunk_types(&stored).contains(b"sRGB"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cached_png_with_huge_dimensions_is_deleted() {
        let dir = test_dir("cached-huge");
        let path = dir.join("entry.img");
        fs::write(&path, png_header_fixture(1024, 1024)).expect("huge cache entry");
        assert!(read_cached_icon(&path).is_none());
        assert!(!path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_oversized_body_is_refused() {
        let mut png = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
        png.resize(MAX_ICON_BYTES + 1, 0);
        assert!(accepted_icon_body(Some("image/png"), &png).is_err());
        assert_eq!(
            accepted_icon_body(Some("image/png"), &png[..MAX_ICON_BYTES])
                .expect("boundary accepted"),
            "image/png"
        );
    }

    #[test]
    fn the_cache_name_is_salted_and_stable_for_this_device() {
        let dir = test_dir("salt");
        let salt = cache_salt(&dir).expect("cache salt");
        assert_eq!(salt, cache_salt(&dir).expect("persisted salt"));
        let paths = cache_paths(&dir, &salt, "example.test");
        assert_eq!(paths, cache_paths(&dir, &salt, "example.test"));

        let plain = hex(&Sha256::digest(b"example.test"));
        assert_ne!(
            paths.metadata.file_stem().and_then(|value| value.to_str()),
            Some(plain.as_str())
        );
        assert_ne!(
            paths.image.file_stem().and_then(|value| value.to_str()),
            Some(plain.as_str())
        );

        let mut other = salt;
        other[0] ^= 0xff;
        assert_ne!(cache_paths(&dir, &other, "example.test"), paths);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.join(CACHE_SALT_FILE))
                .expect("salt metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn creating_the_salt_removes_unsalted_entries() {
        let dir = test_dir("legacy");
        let legacy = hex(&Sha256::digest(b"legacy.test"));
        let legacy_metadata = dir.join(format!("{legacy}.json"));
        let legacy_image = dir.join(format!("{legacy}.img"));
        fs::write(&legacy_metadata, b"{}").expect("legacy metadata");
        fs::write(&legacy_image, b"png").expect("legacy image");
        let _ = cache_salt(&dir).expect("cache salt");
        assert!(!legacy_metadata.exists());
        assert!(!legacy_image.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_eviction_ignores_the_salt_file() {
        let dir = test_dir("eviction");
        let salt = cache_salt(&dir).expect("cache salt");
        let first = cache_paths(&dir, &salt, "first.example.test");
        fs::write(&first.metadata, b"{}").expect("first metadata");
        fs::write(&first.image, b"png").expect("first image");
        std::thread::sleep(Duration::from_millis(20));
        let second = cache_paths(&dir, &salt, "second.example.test");
        fs::write(&second.metadata, b"{}").expect("second metadata");
        fs::write(&second.image, b"png").expect("second image");

        prune_cache_to_limits(&dir, &second.metadata, &second.image, 1, u64::MAX);

        assert!(dir.join(CACHE_SALT_FILE).exists());
        let remaining = fs::read_dir(&dir)
            .expect("cache directory")
            .flatten()
            .filter(|item| item.path().extension().and_then(|value| value.to_str()) == Some("json"))
            .count();
        assert_eq!(remaining, 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
