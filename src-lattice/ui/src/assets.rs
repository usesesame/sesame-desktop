use super::*;

pub(super) fn fetch_font(design: &Path, url: &str) -> Option<Vec<u8>> {
    use std::io::Read;
    let relative = url.strip_prefix("./").unwrap_or(url);
    let safe = !relative.is_empty()
        && !relative.contains([':', '\\'])
        && !relative.starts_with('/')
        && relative
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    if !safe {
        return None;
    }
    let root = design.canonicalize().ok()?;
    let path = root.join(relative).canonicalize().ok()?;
    if !path.starts_with(&root) {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let mut data = Vec::new();
    file.take(latticeui::text::MAX_FONT_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .ok()?;
    Some(data)
}

pub struct Loaded {
    pub sheet: Stylesheet,
    pub text: SystemText,
    pub font_warnings: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn load(checkout: &Path) -> Result<Loaded, String> {
    let mut css = String::new();
    for file in ["design/tokens.css", "src/app.css"] {
        let text = std::fs::read_to_string(checkout.join(file))
            .map_err(|e| format!("could not read {file}: {e}"))?;
        css.push_str(&text);
        css.push('\n');
    }
    if !css.contains(".opening-frame") {
        css = css.replace(
            ":is(.app-shell, .entry-context-menu)",
            ":is(.app-shell, .entry-context-menu, .opening-frame)",
        );
    }
    css.push_str(crate::icons::SCOPED_RULE);
    css.push_str(include_str!("opening.css"));
    css.push_str(include_str!("compact.css"));
    css.push_str(include_str!("editor.css"));
    css.push_str(include_str!("workflows.css"));
    css.push_str(include_str!("pages.css"));
    if !css.contains(".segment-marker[data-moving]") {
        css.push_str(".segment-marker[data-placed]:not([data-moving]){transition:none}.sidebar nav .segment-marker[data-moving]{transition:transform var(--t-fast) var(--ease-out)}@media(prefers-reduced-motion:reduce){.segment-marker{transition:none!important}}");
    }
    css.push('\n');
    let sheet = Stylesheet::parse(&css);
    let design = checkout.join("design");
    let mut text = SystemText::new();
    let font_warnings =
        text.load_font_faces(&sheet.font_faces, |source| fetch_font(&design, &source.url));
    let mut warnings = font_warnings.clone();
    warnings.extend(sheet.warnings.iter().cloned());
    Ok(Loaded {
        sheet,
        text,
        font_warnings,
        warnings,
    })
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
