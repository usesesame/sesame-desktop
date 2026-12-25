const ICON: u16 = 3;
const ICON_GROUP: u16 = 14;
const VERSION: u16 = 16;
const MANIFEST: u16 = 24;
const ENGLISH: u16 = 0x0409;
const UNICODE: u16 = 1200;

fn pad(bytes: &mut Vec<u8>) {
    while !bytes.len().is_multiple_of(4) {
        bytes.push(0);
    }
}

fn resource(output: &mut Vec<u8>, kind: u16, name: u16, language: u16, data: &[u8]) {
    pad(output);
    output.extend((data.len() as u32).to_le_bytes());
    output.extend(32u32.to_le_bytes());
    for id in [kind, name] {
        output.extend(0xffffu16.to_le_bytes());
        output.extend(id.to_le_bytes());
    }
    output.extend(0u32.to_le_bytes());
    output.extend(if kind == 0 { 0u16 } else { 0x1030 }.to_le_bytes());
    output.extend(language.to_le_bytes());
    output.extend([0; 8]);
    output.extend(data);
    pad(output);
}

fn icons(output: &mut Vec<u8>, icon: &[u8]) -> Result<(), String> {
    let invalid = || "The application icon is not a valid .ico file.".to_string();
    let word = |at: usize| {
        icon.get(at..at + 2)
            .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
            .ok_or_else(invalid)
    };
    let long = |at: usize| {
        icon.get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
            .ok_or_else(invalid)
    };
    let count = word(4)?;
    if word(0)? != 0 || word(2)? != 1 || count == 0 {
        return Err(invalid());
    }
    let mut group = icon[..6].to_vec();
    for index in 0..count {
        let entry = 6 + usize::from(index) * 16;
        let (length, start) = (long(entry + 8)?, long(entry + 12)?);
        let image = start
            .checked_add(length)
            .and_then(|end| icon.get(start..end))
            .ok_or_else(invalid)?;
        resource(output, ICON, index + 1, ENGLISH, image);
        group.extend(&icon[entry..entry + 12]);
        group.extend((index + 1).to_le_bytes());
    }
    resource(output, ICON_GROUP, 1, ENGLISH, &group);
    Ok(())
}

fn block(key: &str, value: &[u8], value_length: u16, text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = vec![0, 0];
    bytes.extend(value_length.to_le_bytes());
    bytes.extend(u16::from(text).to_le_bytes());
    bytes.extend(wide(key));
    pad(&mut bytes);
    bytes.extend(value);
    for child in children {
        pad(&mut bytes);
        bytes.extend(child);
    }
    let length = (bytes.len() as u16).to_le_bytes();
    bytes[..2].copy_from_slice(&length);
    bytes
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn version_information(version: &str) -> Result<Vec<u8>, String> {
    let release = version.split(['-', '+']).next().unwrap_or_default();
    let parts = release
        .split('.')
        .map(str::parse::<u16>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "The package version is not a release number.")?;
    let [major, minor, patch] = parts[..] else {
        return Err("The package version needs three numbers.".into());
    };
    let high = u32::from(major) << 16 | u32::from(minor);
    let low = u32::from(patch) << 16;
    let fixed: Vec<u8> = [
        0xfeef_04bd,
        0x0001_0000,
        high,
        low,
        high,
        low,
        0x3f,
        0,
        0x0004_0004,
        1,
        0,
        0,
        0,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let strings: Vec<Vec<u8>> = [
        ("CompanyName", "usesesame"),
        ("FileDescription", "Sesame"),
        ("FileVersion", version),
        ("ProductName", "Sesame"),
        ("ProductVersion", version),
    ]
    .into_iter()
    .map(|(name, value)| {
        let length = value.encode_utf16().count() as u16 + 1;
        block(name, &wide(value), length, true, &[])
    })
    .collect();
    let table = block(
        &format!("{ENGLISH:04x}{UNICODE:04x}"),
        &[],
        0,
        true,
        &strings,
    );
    let translation: Vec<u8> = [ENGLISH, UNICODE]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
    Ok(block(
        "VS_VERSION_INFO",
        &fixed,
        fixed.len() as u16,
        false,
        &[
            block("StringFileInfo", &[], 0, true, &[table]),
            block(
                "VarFileInfo",
                &[],
                0,
                true,
                &[block("Translation", &translation, 4, false, &[])],
            ),
        ],
    ))
}

pub fn compile(icon: &[u8], manifest: &str, version: &str) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    resource(&mut output, 0, 0, 0, &[]);
    icons(&mut output, icon)?;
    resource(
        &mut output,
        VERSION,
        1,
        ENGLISH,
        &version_information(version)?,
    );
    resource(&mut output, MANIFEST, 1, ENGLISH, manifest.as_bytes());
    Ok(output)
}
