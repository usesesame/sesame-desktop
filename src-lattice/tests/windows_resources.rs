#![allow(clippy::unwrap_used)]

#[path = "../build/windows_resources.rs"]
mod windows_resources;

const ICON: &[u8] = include_bytes!("../../src-tauri/icons/icon.ico");
const MANIFEST: &str = include_str!("../build/sesame.manifest");

fn word(bytes: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
}

fn long(bytes: &[u8], at: usize) -> usize {
    word(bytes, at) | word(bytes, at + 2) << 16
}

fn entries(resources: &[u8]) -> Vec<(usize, usize, &[u8])> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < resources.len() {
        assert_eq!(at % 4, 0);
        assert_eq!(long(resources, at + 4), 32);
        let data = at + 32..at + 32 + long(resources, at);
        found.push((
            word(resources, at + 10),
            word(resources, at + 14),
            &resources[data.clone()],
        ));
        at = data.end.next_multiple_of(4);
    }
    found
}

#[test]
fn windows_programs_carry_the_icon_version_and_manifest() {
    let resources = windows_resources::compile(ICON, MANIFEST, "1.2.3").unwrap();
    let found = entries(&resources);
    assert_eq!(found[0], (0, 0, &[][..]));
    let images = word(ICON, 4);
    assert_eq!(found.iter().filter(|entry| entry.0 == 3).count(), images);
    let group = found.iter().find(|entry| entry.0 == 14).unwrap();
    assert_eq!((group.1, word(group.2, 4)), (1, images));
    let version = found.iter().find(|entry| entry.0 == 16).unwrap().2;
    assert_eq!(word(version, 0), version.len());
    assert_eq!(
        (long(version, 48), long(version, 52)),
        (1 << 16 | 2, 3 << 16)
    );
    let text: Vec<u8> = "1.2.3".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert!(version.windows(text.len()).any(|part| part == text));
    assert_eq!(found.last().unwrap(), &(24, 1, MANIFEST.as_bytes()));
}

#[test]
fn a_damaged_icon_or_version_stops_the_build() {
    for icon in [&[][..], &ICON[..5], &ICON[..30], &ICON[..ICON.len() - 1]] {
        assert!(windows_resources::compile(icon, MANIFEST, "1.2.3").is_err());
    }
    for version in ["", "1.2", "1.2.3.4", "1.2.x", "1.2.70000"] {
        assert!(windows_resources::compile(ICON, MANIFEST, version).is_err());
    }
}
