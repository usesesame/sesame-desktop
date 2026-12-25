use super::origins::{PINNED_FIREFOX_EXTENSION_ID, TRUSTED_CHROMIUM_EXTENSION_IDS};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Browser {
    Chromium,
    Firefox,
}

pub fn launcher_allowed(first: Option<&std::ffi::OsStr>, second: Option<&std::ffi::OsStr>) -> bool {
    #[cfg(target_os = "linux")]
    let browser = super::linux_launcher::launching_browser();
    #[cfg(windows)]
    let browser = crate::browser_pipe::launching_browser();
    #[cfg(not(any(windows, target_os = "linux")))]
    let browser = None;
    allowed_arguments(browser, first, second)
}

fn allowed_arguments(
    browser: Option<Browser>,
    first: Option<&std::ffi::OsStr>,
    second: Option<&std::ffi::OsStr>,
) -> bool {
    match browser {
        Some(Browser::Chromium) => launcher_origin_allowed(first),
        Some(Browser::Firefox) => firefox_launcher_allowed(second),
        None => false,
    }
}

fn firefox_launcher_allowed(extension_id: Option<&std::ffi::OsStr>) -> bool {
    extension_id.is_some_and(|value| value == std::ffi::OsStr::new(PINNED_FIREFOX_EXTENSION_ID))
}

fn launcher_origin_allowed(origin: Option<&std::ffi::OsStr>) -> bool {
    // Chrome registers the origin with a trailing slash but launches it bare; accept only those two spellings.
    origin.is_some_and(|value| {
        TRUSTED_CHROMIUM_EXTENSION_IDS.iter().any(|id| {
            let bare = format!("chrome-extension://{id}");
            value == std::ffi::OsStr::new(&bare)
                || value == std::ffi::OsStr::new(&format!("{bare}/"))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn public_ids_do_not_authorize_a_non_browser_launcher() {
        for id in TRUSTED_CHROMIUM_EXTENSION_IDS {
            let origin = format!("chrome-extension://{id}/");
            assert!(!launcher_allowed(Some(OsStr::new(&origin)), None));
        }
        assert!(!launcher_allowed(
            Some(OsStr::new("host.json")),
            Some(OsStr::new(PINNED_FIREFOX_EXTENSION_ID))
        ));
    }

    #[test]
    fn one_browser_cannot_supply_the_other_browsers_argument() {
        let origin = format!("chrome-extension://{}/", TRUSTED_CHROMIUM_EXTENSION_IDS[0]);
        assert!(!allowed_arguments(
            Some(Browser::Firefox),
            Some(OsStr::new(&origin)),
            None
        ));
        assert!(!allowed_arguments(
            Some(Browser::Chromium),
            Some(OsStr::new("host.json")),
            Some(OsStr::new(PINNED_FIREFOX_EXTENSION_ID))
        ));
    }

    #[test]
    fn every_trusted_chromium_origin_is_accepted_bare_and_with_a_slash() {
        for id in TRUSTED_CHROMIUM_EXTENSION_IDS {
            let bare = format!("chrome-extension://{id}");
            assert!(allowed_arguments(
                Some(Browser::Chromium),
                Some(OsStr::new(&bare)),
                None
            ));
            assert!(allowed_arguments(
                Some(Browser::Chromium),
                Some(OsStr::new(&format!("{bare}/"))),
                None
            ));
        }
    }

    #[test]
    fn the_side_loaded_and_the_store_extension_are_the_only_trusted_chromium_ids() {
        let expected = [
            "idbkfhhjnniibleeanchljhakfhecnlg",
            "aodkkjabifjcbppgccgjidcmaiamddla",
        ];
        assert_eq!(TRUSTED_CHROMIUM_EXTENSION_IDS, &expected[..]);
        for id in expected {
            let bare = format!("chrome-extension://{id}");
            assert!(allowed_arguments(
                Some(Browser::Chromium),
                Some(OsStr::new(&bare)),
                None
            ));
            assert!(allowed_arguments(
                Some(Browser::Chromium),
                Some(OsStr::new(&format!("{bare}/"))),
                None
            ));
        }
    }

    #[test]
    fn an_unrelated_chromium_id_is_refused_even_with_the_right_shape() {
        for id in [
            "aaaabbbbccccddddeeeeffffgggghhhh",
            "aodkkjabifjcbppgccgjidcmaiamddlb",
            "bodkkjabifjcbppgccgjidcmaiamddla",
        ] {
            assert!(!allowed_arguments(
                Some(Browser::Chromium),
                Some(OsStr::new(&format!("chrome-extension://{id}"))),
                None
            ));
        }
    }

    #[test]
    fn trusted_chromium_ids_are_exact_unique_extension_ids() {
        let mut seen = std::collections::HashSet::new();
        for id in TRUSTED_CHROMIUM_EXTENSION_IDS {
            assert_eq!(id.len(), 32, "{id} is not 32 characters");
            assert!(
                id.bytes().all(|byte| (b'a'..=b'p').contains(&byte)),
                "{id} has characters outside a to p"
            );
            assert!(seen.insert(*id), "{id} is listed twice");
        }
    }

    #[test]
    fn near_miss_chromium_origins_are_refused() {
        for id in TRUSTED_CHROMIUM_EXTENSION_IDS {
            let upper = format!("chrome-extension://{}", id.to_uppercase());
            let truncated = format!("chrome-extension://{}", &id[..31]);
            let extended = format!("chrome-extension://{id}a");
            let with_path = format!("chrome-extension://{id}/popup.html");
            let double_slash = format!("chrome-extension://{id}//");
            let other_scheme = format!("moz-extension://{id}");
            let https = format!("https://{id}");
            let bare_id = (*id).to_string();
            let suffixed = format!("chrome-extension://{id}.example.test");
            let wildcard = "chrome-extension://*".to_string();
            let empty = String::new();
            for candidate in [
                upper,
                truncated,
                extended,
                with_path,
                double_slash,
                other_scheme,
                https,
                bare_id,
                suffixed,
                wildcard,
                empty,
            ] {
                assert!(
                    !allowed_arguments(Some(Browser::Chromium), Some(OsStr::new(&candidate)), None),
                    "{candidate} was accepted"
                );
            }
        }
    }

    /// Firefox passes the manifest path first and the extension id second.
    #[test]
    fn the_pinned_firefox_extension_id_is_accepted_in_the_second_argument() {
        assert!(allowed_arguments(
            Some(Browser::Firefox),
            Some(OsStr::new(
                r"C:\Users\someone\AppData\Local\Sesame\host.json"
            )),
            Some(OsStr::new(PINNED_FIREFOX_EXTENSION_ID)),
        ));
    }

    #[test]
    fn another_extension_is_refused_in_either_position() {
        assert!(!allowed_arguments(
            Some(Browser::Chromium),
            Some(OsStr::new(
                "chrome-extension://aaaabbbbccccddddeeeeffffgggghhhh"
            )),
            None
        ));
        assert!(!allowed_arguments(
            Some(Browser::Firefox),
            Some(OsStr::new("/path/to/host.json")),
            Some(OsStr::new("someone-else@example.test")),
        ));
    }

    #[test]
    fn a_launch_with_no_arguments_is_refused() {
        assert!(!allowed_arguments(Some(Browser::Chromium), None, None));
    }

    /// The firefox id must not be honoured where Chromium states its origin.
    #[test]
    fn the_firefox_id_is_not_accepted_in_the_chromium_position() {
        assert!(!allowed_arguments(
            Some(Browser::Chromium),
            Some(OsStr::new(PINNED_FIREFOX_EXTENSION_ID)),
            None
        ));
    }

    #[test]
    fn the_verb_words_are_never_valid_launcher_arguments() {
        assert!(!allowed_arguments(
            Some(Browser::Chromium),
            Some(std::ffi::OsStr::new("register")),
            None
        ));
        assert!(!allowed_arguments(
            Some(Browser::Chromium),
            Some(std::ffi::OsStr::new("unregister")),
            None
        ));
    }
}
