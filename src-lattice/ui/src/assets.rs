use super::*;

const STYLES: [(&str, &str); 9] = [
    ("tokens", include_str!("../design/tokens.css")),
    ("base", include_str!("../design/base.css")),
    ("icons", crate::icons::SCOPED_RULE),
    ("shell", include_str!("../design/shell.css")),
    ("vault", include_str!("../design/vault.css")),
    ("pages", include_str!("../design/pages.css")),
    ("settings", include_str!("../design/settings.css")),
    ("editor", include_str!("../design/editor.css")),
    ("opening", include_str!("../design/opening.css")),
];

pub(crate) fn styles() -> String {
    STYLES.map(|(_, css)| css).join("\n")
}

#[cfg(test)]
pub(crate) fn styles_from(folder: &std::path::Path) -> String {
    STYLES
        .map(|(name, css)| {
            std::fs::read_to_string(folder.join(format!("{name}.css")))
                .unwrap_or_else(|_| css.into())
        })
        .join("\n")
}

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
    let sheet = Stylesheet::parse(&styles());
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
    fn lattice_reads_every_rule_in_the_built_in_design() {
        let warnings = Stylesheet::parse(&styles()).warnings;
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn the_built_in_design_supplies_every_font_the_stylesheet_names() {
        let sheet = Stylesheet::parse(&styles());
        assert_eq!(sheet.font_faces.len(), FONTS.len());
        let warnings =
            SystemText::new().load_font_faces(&sheet.font_faces, |source| font(&source.url));
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(font("../fonts/fraunces-latin-full-normal.woff2"), None);
        assert_eq!(font("/etc/hostname"), None);
    }
}
