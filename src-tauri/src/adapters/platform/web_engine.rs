use serde::Serialize;

pub const WEBKITGTK_FLOOR: (u32, u32, u32) = (2, 54, 4);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ts_rs::TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct WebEngine {
    pub version: String,
    pub floor: String,
    pub current: bool,
    pub bundled: bool,
}

fn dotted((major, minor, micro): (u32, u32, u32)) -> String {
    format!("{major}.{minor}.{micro}")
}

pub fn web_engine_for(
    version: (u32, u32, u32),
    floor: (u32, u32, u32),
    bundled: bool,
) -> WebEngine {
    WebEngine {
        version: dotted(version),
        floor: dotted(floor),
        current: version >= floor,
        bundled,
    }
}

#[cfg(target_os = "linux")]
pub fn running_web_engine() -> Option<WebEngine> {
    use webkit2gtk::ffi::{
        webkit_get_major_version, webkit_get_micro_version, webkit_get_minor_version,
    };
    let version = unsafe {
        (
            webkit_get_major_version(),
            webkit_get_minor_version(),
            webkit_get_micro_version(),
        )
    };
    Some(web_engine_for(
        version,
        WEBKITGTK_FLOOR,
        crate::browser_host::appimage::running_from_appimage(),
    ))
}

#[cfg(not(target_os = "linux"))]
pub fn running_web_engine() -> Option<WebEngine> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_engine_below_the_floor_is_not_current() {
        for older in [(2, 52, 6), (2, 54, 3), (1, 99, 99), (2, 53, 92)] {
            let engine = web_engine_for(older, WEBKITGTK_FLOOR, false);
            assert!(!engine.current, "{older:?}");
        }
    }

    #[test]
    fn an_engine_at_or_above_the_floor_is_current() {
        for newer in [WEBKITGTK_FLOOR, (2, 54, 10), (2, 56, 0), (3, 0, 0)] {
            assert!(
                web_engine_for(newer, WEBKITGTK_FLOOR, true).current,
                "{newer:?}"
            );
        }
    }

    #[test]
    fn versions_compare_by_number_and_not_as_text() {
        let engine = web_engine_for((2, 54, 10), (2, 54, 9), false);
        assert!(engine.current);
        assert_eq!(engine.version, "2.54.10");
        assert_eq!(engine.floor, "2.54.9");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_running_engine_reports_the_linked_library() {
        let engine = running_web_engine().expect("Linux reports its engine");
        assert!(engine.version.starts_with("2."), "{}", engine.version);
        assert_eq!(engine.floor, dotted(WEBKITGTK_FLOOR));
    }
}
