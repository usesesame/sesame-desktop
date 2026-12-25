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
