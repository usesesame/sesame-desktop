use super::*;

fn paletted_ico(bits: u16, colors_used: u32, stored_colors: usize, pixel_byte: u8) -> Vec<u8> {
    let (width, height) = (8_usize, 8_usize);
    let row = (width * usize::from(bits)).div_ceil(8).next_multiple_of(4);
    let mut image = Vec::new();
    image.extend_from_slice(&40_u32.to_le_bytes());
    image.extend_from_slice(&(width as i32).to_le_bytes());
    image.extend_from_slice(&(height as i32 * 2).to_le_bytes());
    image.extend_from_slice(&1_u16.to_le_bytes());
    image.extend_from_slice(&bits.to_le_bytes());
    image.extend_from_slice(&[0; 16]);
    image.extend_from_slice(&colors_used.to_le_bytes());
    image.extend_from_slice(&0_u32.to_le_bytes());
    for _ in 0..stored_colors {
        image.extend_from_slice(&[0x20, 0x60, 0xa0, 0]);
    }
    image.resize(image.len() + row * height, pixel_byte);
    image.resize(image.len() + 4 * height, 0);

    let mut bytes = ICO_SIGNATURE.to_vec();
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&[8, 8, 0, 0]);
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&bits.to_le_bytes());
    bytes.extend_from_slice(&(image.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&22_u32.to_le_bytes());
    bytes.extend_from_slice(&image);
    bytes
}

fn crashing_ico() -> Vec<u8> {
    paletted_ico(1, 1, 1, 0xff)
}

#[test]
fn a_small_icon_whose_pixels_miss_its_palette_is_a_failed_icon() {
    let bytes = crashing_ico();
    assert_eq!(bytes.len(), 130);
    let entry = largest_ico_entry(&bytes).expect("entry");
    let image = &bytes[entry.offset..];
    assert_eq!(
        bmp_palette_covers_pixels(entry.width, entry.height, image),
        Some(false)
    );
    assert_eq!(reencode_icon(&bytes), Err(icon_format_error()));
}

#[test]
fn a_short_palette_that_covers_every_pixel_still_decodes() {
    for (bits, colors, pixel) in [(1, 1, 0x00), (4, 3, 0x21), (8, 5, 0x04), (8, 0, 0xff)] {
        let stored = if colors == 0 { 256 } else { colors as usize };
        assert!(
            reencode_icon(&paletted_ico(bits, colors, stored, pixel)).is_ok(),
            "{bits} bits, {colors} colours"
        );
    }
}

#[test]
fn no_palette_header_makes_the_decoder_panic() {
    for bits in [0, 1, 2, 4, 8, 16, 24, 32, u16::MAX] {
        for colors in [0, 1, 2, 3, 15, 16, 17, 255, 256, 257, u32::MAX] {
            for stored in [0, 1, 16, 256] {
                for pixel in [0x00, 0x0f, 0x10, 0x7f, 0xff] {
                    let bytes = paletted_ico(bits, colors, stored, pixel);
                    let Ok(entry) = largest_ico_entry(&bytes) else {
                        continue;
                    };
                    let image = &bytes[entry.offset..];
                    let _ = decode_ico_bmp_pixels(entry.width, entry.height, image);
                }
            }
        }
    }
}

#[test]
fn a_decoder_panic_is_a_failed_icon() {
    let outcome = contain_decoder_panic::<()>(|| panic!("fictional decoder fault"));
    assert_eq!(outcome, Err(icon_format_error()));
}

#[test]
fn a_run_of_bad_icons_never_stops_a_good_one() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime");
    let good = paletted_ico(8, 0, 256, 0x01);
    runtime.block_on(async {
        for _ in 0..20 {
            let bad = crashing_ico();
            assert!(contain_panic(async move { reencode_icon(&bad) })
                .await
                .is_err());
            let fault = contain_panic::<()>(async { panic!("fictional fetch fault") });
            assert!(fault.await.is_err());
        }
        assert!(contain_panic(async move { reencode_icon(&good) })
            .await
            .is_ok());
    });
}

#[test]
fn every_icon_decoder_and_fetch_runs_inside_its_panic_guard() {
    let source = include_str!("icon_io.rs");
    for (function, guard) in [
        ("async fn fetch_icon(", "contain_panic("),
        ("fn decode_png(", "contain_decoder_panic("),
        ("fn decode_ico_bmp(", "contain_decoder_panic("),
    ] {
        let start = source.find(function).expect("the guarded function");
        let body = source[start..].split("\n}").next().expect("its body");
        assert!(body.contains(guard), "{function} runs without {guard}");
    }
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const CLEAR_GREEN: [u8; 4] = [0, 255, 0, 0];

fn icon(width: u32, height: u32, at: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let rgba = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| at(x, y))
        .collect();
    encode_icon_png(DecodedIcon {
        width,
        height,
        rgba,
    })
    .expect("icon")
}

fn plain(side: u32) -> Vec<u8> {
    icon(side, side, |_, _| RED)
}

fn now<T>(work: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime")
        .block_on(work)
}

fn addresses(names: &[&str]) -> Vec<url::Url> {
    let site = url::Url::parse("https://example.test/").expect("site");
    names
        .iter()
        .map(|name| site.join(name).expect("address"))
        .collect()
}

#[test]
fn a_small_logo_is_shown_exactly_as_the_site_drew_it() {
    let drawn = |x: u32, y: u32| [x as u8 * 7, y as u8 * 5, 40, 255 - x as u8];
    let shown = shown_icon(&icon(32, 24, drawn)).expect("shown");
    assert_eq!((shown.width, shown.height), (32, 24));
    let expected: Vec<u8> = (0..24)
        .flat_map(|y| (0..32).flat_map(move |x| drawn(x, y)))
        .collect();
    assert_eq!(shown.rgba, expected);
}

#[test]
fn a_large_logo_is_averaged_and_keeps_its_shape() {
    let striped = icon(192, 192, |x, _| if x % 2 == 0 { RED } else { BLUE });
    let shown = shown_icon(&striped).expect("shown");
    assert_eq!((shown.width, shown.height), (96, 96));
    for pixel in shown.rgba.as_chunks::<4>().0 {
        assert_eq!(*pixel, [128, 0, 128, 255]);
    }
    for (width, height, expected) in [
        (180, 180, (96, 96)),
        (256, 128, (96, 48)),
        (128, 256, (48, 96)),
        (256, 1, (96, 1)),
        (1, 256, (1, 96)),
        (97, 97, (96, 96)),
    ] {
        let shown = shown_icon(&icon(width, height, |_, _| RED)).expect("shown");
        assert_eq!((shown.width, shown.height), expected);
        assert_eq!(shown.rgba.len() as u32, shown.width * shown.height * 4);
        for pixel in shown.rgba.as_chunks::<4>().0 {
            assert_eq!(*pixel, RED, "{width} by {height}");
        }
    }
}

#[test]
fn clear_parts_of_a_large_logo_never_colour_its_edge() {
    let half = icon(180, 180, |x, _| if x < 91 { BLUE } else { CLEAR_GREEN });
    let shown = shown_icon(&half).expect("shown");
    let row = &shown.rgba.as_chunks::<4>().0[..96];
    assert!(row.iter().all(|pixel| pixel[1] == 0));
    assert_eq!((row[40], row[60][3]), (BLUE, 0));
    let empty = shown_icon(&icon(180, 180, |_, _| CLEAR_GREEN)).expect("shown");
    assert!(empty.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0));
}

#[test]
fn a_sharp_usual_icon_asks_the_site_for_nothing_more() {
    let asked = std::cell::Cell::new(false);
    let more = async {
        asked.set(true);
        Ok(plain(180))
    };
    let kept = now(sharpest_icon(async { Ok(plain(48)) }, more)).expect("icon");
    assert_eq!((icon_side(&kept), asked.get()), (48, false));
}

#[test]
fn a_small_usual_icon_gives_way_only_to_a_larger_one() {
    for (usual, declared, side) in [
        (Ok(plain(16)), Ok(plain(180)), Some(180)),
        (Ok(plain(32)), Ok(plain(16)), Some(32)),
        (Ok(plain(32)), Err("offline".to_owned()), Some(32)),
        (Err("missing".to_owned()), Ok(plain(24)), Some(24)),
        (Err("missing".to_owned()), Err("offline".to_owned()), None),
    ] {
        let kept = now(sharpest_icon(async { usual }, async { declared }));
        assert_eq!(kept.ok().map(|icon| icon_side(&icon)), side);
    }
}

#[test]
fn declared_icons_are_tried_until_one_is_sharp_and_never_more_than_three_times() {
    for (sides, asked, best) in [
        (vec![Some(180), Some(200)], 1, Some(180)),
        (vec![Some(16), None, Some(96), Some(200)], 3, Some(96)),
        (vec![Some(32), Some(47), Some(16), Some(200)], 3, Some(47)),
        (vec![None, None, None, Some(200)], 3, None),
        (vec![], 0, None),
    ] {
        let names: Vec<String> = (0..sides.len()).map(|n| format!("/{n}.png")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let seen = std::cell::RefCell::new(Vec::new());
        let found = now(sharpest_candidate(addresses(&names), |address| {
            let side = sides[seen.borrow().len()];
            seen.borrow_mut().push(address.path().to_owned());
            async move { side.map(plain).ok_or_else(icon_format_error) }
        }));
        assert_eq!(*seen.borrow(), names[..asked]);
        assert_eq!(found.ok().map(|icon| icon_side(&icon)), best);
    }
}

#[test]
fn the_page_is_asked_for_its_sharpest_icon_first() {
    let page = url::Url::parse("https://example.test/").expect("page");
    let order = |html: &str| {
        declared_icon_urls(html, &page, "example.test")
            .iter()
            .map(|address| address.path().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        order(
            r#"<link rel="icon" sizes="16x16" href="/16.png">
            <link rel="icon" sizes="16x16 32x32 48x48" href="/many.ico">
            <link rel="apple-touch-icon" href="/touch.png">
            <link rel="icon" sizes="512x512" href="/huge.png">
            <link rel="icon" sizes="256x256 1024x1024" href="/largest.png">
            <link rel="icon" sizes="192x192" href="/192.png">
            <link rel="icon" sizes="any" href="/any.ico">"#
        ),
        [
            "/many.ico",
            "/192.png",
            "/largest.png",
            "/any.ico",
            "/touch.png",
            "/16.png"
        ]
    );
    let odd = ["x", "0x0", "-1x-1", "99999999999x1", "64", "é", ""];
    for sizes in odd {
        let html = format!(r#"<link rel="icon" sizes="{sizes}" href="/a.png">"#);
        assert_eq!(order(&html), ["/a.png"], "{sizes}");
    }
}

#[test]
fn an_address_is_asked_for_once_even_after_a_redirect() {
    let html = r#"<link rel="icon" href="/favicon.ico">
        <link rel="icon" sizes="32x32" href="/32.png">
        <link rel="icon" sizes="64x64" href="/favicon.ico#v2">
        <link rel="icon" sizes="16x16" href="/favicon.ico?v=2">"#;
    let left = |asked: &[&str], page: &str| {
        let known = Asked::default();
        for address in asked {
            assert_eq!(known.note((*address).to_owned()), *address);
        }
        let page = url::Url::parse(page).expect("page");
        known
            .leave_out(declared_icon_urls(html, &page, "example.test"))
            .iter()
            .map(|address| address.path().to_owned())
            .collect::<Vec<_>>()
    };
    let bare = "https://example.test/favicon.ico";
    let www = "https://www.example.test/favicon.ico";
    let others = ["/32.png", "/favicon.ico"];
    assert_eq!(left(&[bare], "https://example.test/"), others);
    assert_eq!(left(&[bare, www], "https://www.example.test/"), others);
    assert_eq!(left(&[bare], "https://www.example.test/").len(), 3);
}

#[test]
fn a_redirect_is_followed_only_to_the_other_spelling_of_the_site_name() {
    for location in [
        "/static/favicon.ico",
        "/en/",
        "https://example.test/favicon.ico",
        "https://EXAMPLE.test/other",
        "http://www.example.test/",
        "https://www.example.test:8443/",
        "https://cdn.example.test/",
        "https://www.www.example.test/",
        "https://evilexample.test/",
        "https://other.test/",
    ] {
        assert!(
            redirect_target("example.test", location).is_err(),
            "{location}"
        );
    }
    for (saved, location, host) in [
        (
            "example.test",
            "https://www.example.test/",
            "www.example.test",
        ),
        ("www.example.test", "https://example.test/", "example.test"),
    ] {
        assert_eq!(redirect_target(saved, location).as_deref(), Ok(host));
    }
}

const DAY: u64 = 24 * 60 * 60;

#[test]
fn a_small_icon_from_an_older_version_is_looked_up_once_more() {
    let at = 400 * DAY;
    let older: CacheMetadata = serde_json::from_str(&format!(
        r#"{{"fetchedAt":{},"mediaType":"image/png"}}"#,
        at - DAY
    ))
    .expect("metadata from an older version");
    assert!(!cache_is_fresh(&older, &plain(16), at));
    assert!(cache_is_fresh(&older, &plain(180), at));
}

#[test]
fn a_saved_small_icon_is_shown_for_thirty_days_without_asking_the_site() {
    let folder = std::env::temp_dir().join(format!("sesame-site-icon-{}", std::process::id()));
    fs::create_dir_all(&folder).expect("folder");
    let salt = cache_salt(&folder).expect("salt");
    let paths = cache_paths(&folder, &salt, "example.test");
    let load = || {
        let icons = IconCache::default();
        let shown = now(icons.load(&folder, 0, "example.test", || true));
        let failed = read_metadata(&paths.metadata).failed_at;
        (shown.expect("loaded").map(|icon| icon.width), failed)
    };
    save_icon(&paths, &plain(16), unix_time() - 29 * DAY).expect("saved");
    assert_eq!(load(), (Some(16), None));
    let stored = read_metadata(&paths.metadata);
    let png = read_cached_png(&paths.image).expect("icon");
    assert!(!cache_is_fresh(&stored, &png, unix_time() + 2 * DAY));
    fs::remove_dir_all(&folder).expect("removed");
}

#[test]
fn both_apps_look_for_a_sharp_icon_and_remember_the_lookup() {
    let lookup = include_str!("icon_io.rs");
    let start = lookup.find("async fn fetch_site_icon(").expect("lookup");
    let body = lookup[start..].split("\n}").next().expect("its body");
    assert!(body.contains("sharpest_icon(") && body.contains("fetch_declared_icon("));
    assert_eq!(lookup.matches("asked.note(").count(), 2);
    assert_eq!(lookup.matches("asked.leave_out(").count(), 1);
    assert_eq!(lookup.matches("Asked::default()").count(), 1);
    for app in [
        include_str!("website_icons.rs"),
        include_str!("../../../src/adapters/network/website_icons.rs"),
    ] {
        let app = app.split("mod tests {").next().expect("the app code");
        assert_eq!(app.matches("save_icon(").count(), 1);
        assert_eq!(app.matches("cache_is_fresh(").count(), 1);
        assert_eq!(app.matches("write_metadata(").count(), 1);
        assert!(!app.contains("write_atomic(") && !app.contains("fetched_at"));
    }
}
