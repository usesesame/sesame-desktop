use super::*;

const STYLES: [&str; 8] = [
    include_str!("../design/tokens.css"),
    include_str!("../design/app.css"),
    crate::icons::SCOPED_RULE,
    include_str!("../design/opening.css"),
    include_str!("../design/compact.css"),
    include_str!("../design/editor.css"),
    include_str!("../design/workflows.css"),
    include_str!("../design/pages.css"),
];

const FONTS: [(&str, &[u8]); 3] = [
    (
        "./fonts/fraunces-latin-full-normal.woff2",
        include_bytes!("../design/fonts/fraunces-latin-full-normal.woff2"),
    ),
    (
        "./fonts/schibsted-grotesk-latin-wght-normal.woff2",
        include_bytes!("../design/fonts/schibsted-grotesk-latin-wght-normal.woff2"),
    ),
    (
        "./fonts/spline-sans-mono-latin-wght-normal.woff2",
        include_bytes!("../design/fonts/spline-sans-mono-latin-wght-normal.woff2"),
    ),
];

fn font(url: &str) -> Option<Vec<u8>> {
    FONTS
        .iter()
        .find(|(name, _)| *name == url)
        .map(|(_, bytes)| bytes.to_vec())
}

pub struct Loaded {
    pub sheet: Stylesheet,
    pub text: SystemText,
    pub warnings: Vec<String>,
}

pub fn load() -> Loaded {
    let sheet = Stylesheet::parse(&STYLES.join("\n"));
    let mut text = SystemText::new();
    let mut warnings = text.load_font_faces(&sheet.font_faces, |source| font(&source.url));
    warnings.extend(sheet.warnings.iter().cloned());
    Loaded {
        sheet,
        text,
        warnings,
    }
}

pub fn stylist(sheet: Stylesheet, width: f32, height: f32, dark: bool) -> Stylist {
    let mut stylist = Stylist::new(MediaEnv {
        width,
        height,
        dark,
        ..MediaEnv::default()
    });
    stylist.add_stylesheet(sheet);
    stylist
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_design_supplies_every_font_the_stylesheet_names() {
        let sheet = Stylesheet::parse(&STYLES.join("\n"));
        assert_eq!(sheet.font_faces.len(), FONTS.len());
        let warnings =
            SystemText::new().load_font_faces(&sheet.font_faces, |source| font(&source.url));
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(font("../fonts/fraunces-latin-full-normal.woff2"), None);
        assert_eq!(font("/etc/hostname"), None);
    }
}
