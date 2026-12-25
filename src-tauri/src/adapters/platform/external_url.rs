//! OS browser launch behind a Rust-owned URL policy.
//! The renderer has no opener permission; this rejects non-web schemes and embedded credentials.

use tauri::{AppHandle, State, WebviewWindow};
use tauri_plugin_opener::OpenerExt;

#[cfg(test)]
use sesame_app::network::site_pages::support_link_for;
use sesame_app::network::site_pages::{
    allowed_external_url, project_page_url, sesame_page_url, support_url_matches,
};

use crate::vault::release_record::{EntryKind, Outcome, ReleaseDraft};
use crate::vault::{UnlockedVault, VaultEntry, VaultResult, VaultState};

const SAVED_LOGIN_PURPOSE: &str = "savedLogin";
const SUPPORT_PURPOSE: &str = "support";

fn saved_url(value: &str) -> Option<url::Url> {
    crate::vault::util::saved_web_url(value)
}

fn entry_owns_url(entry: &VaultEntry, requested: &url::Url) -> bool {
    std::iter::once(&entry.url)
        .chain(entry.urls.iter())
        .filter_map(|candidate| saved_url(candidate))
        .any(|candidate| candidate == *requested)
}

enum SavedMatch<T> {
    Exact(T),
    Fallback(T),
}

fn with_saved_login<T, R>(
    state: &VaultState,
    matching: impl Fn(&VaultEntry) -> Option<SavedMatch<T>>,
    action: impl FnOnce(&UnlockedVault, T) -> VaultResult<R>,
) -> VaultResult<R> {
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session.as_ref().ok_or("Unlock your vault first.")?;
    let mut fallback = None;
    for summary in &session.snapshot().entries {
        let item = session.open_item(&summary.id)?;
        let crate::vault::TaggedItem::Login(entry) = &*item else {
            return Err("That saved login no longer exists.".into());
        };
        match matching(entry) {
            Some(SavedMatch::Exact(value)) => return action(session, value),
            Some(SavedMatch::Fallback(value)) => fallback = Some(value),
            None => {}
        }
    }
    action(
        session,
        fallback.ok_or("That website is not attached to a saved login.")?,
    )
}

pub(crate) fn saved_icon_host(state: &VaultState, site: &str) -> VaultResult<String> {
    with_saved_login(
        state,
        |entry| {
            let mut fallback = None;
            for value in std::iter::once(&entry.url).chain(&entry.urls) {
                let Some(url) = saved_url(value) else {
                    continue;
                };
                let Some(host) = url.host_str() else { continue };
                if host == site {
                    return Some(SavedMatch::Exact(host.to_owned()));
                }
                if host.strip_prefix("www.") == Some(site)
                    && crate::vault::util::domain_from_url(value) == site
                {
                    fallback = Some(SavedMatch::Fallback(host.to_owned()));
                }
            }
            fallback
        },
        |_, host| Ok(host),
    )
}

fn open_saved_site(
    state: &VaultState,
    requested: url::Url,
    launch: impl FnOnce(&str) -> VaultResult<()>,
) -> VaultResult<()> {
    with_saved_login(
        state,
        |entry| entry_owns_url(entry, &requested).then_some(SavedMatch::Exact(())),
        |session, _| {
            let mut destination = requested.clone();
            destination.set_query(None);
            destination.set_fragment(None);
            launch(destination.as_str())?;
            state.release_record.append(
                session,
                ReleaseDraft::new(EntryKind::WebsiteOpened, Outcome::Noted)
                    .host(destination.host_str().unwrap_or_default()),
            );
            Ok(())
        },
    )
}

#[tauri::command]
pub fn open_external_url(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, VaultState>,
    url: String,
    purpose: String,
) -> VaultResult<()> {
    if window.label() != "main" {
        return Err("This window cannot open external websites.".into());
    }
    let parsed = allowed_external_url(url.trim())?;
    let launch = |address: &str| {
        app.opener()
            .open_url(address, None::<&str>)
            .map_err(|_| "Sesame could not open that website.".to_string())
    };
    match purpose.as_str() {
        SAVED_LOGIN_PURPOSE => {
            open_saved_site(&state, parsed, launch)?;
            crate::commands::announce_release_record(&app);
            return Ok(());
        }
        SUPPORT_PURPOSE => {
            if !support_url_matches(&parsed, option_env!("VITE_SESAME_SITE_ORIGIN")) {
                return Err("The Sesame support website is not configured for this build.".into());
            }
        }
        _ => return Err("That external website request is not supported.".into()),
    }
    launch(parsed.as_str())
}

fn require_main_window(label: &str) -> VaultResult<()> {
    if label == "main" {
        Ok(())
    } else {
        Err("This window cannot open external websites.".into())
    }
}

#[tauri::command]
pub fn open_sesame_page(app: AppHandle, window: WebviewWindow, page: String) -> VaultResult<()> {
    require_main_window(window.label())?;
    let link = project_page_url(&page)
        .or_else(|| sesame_page_url(&page, option_env!("VITE_SESAME_SITE_ORIGIN")))
        .ok_or("The Sesame website is not configured for this build.")?;
    app.opener()
        .open_url(link.as_str(), None::<&str>)
        .map_err(|_| "Sesame could not open that website.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_saved_address_opens_and_activity_omits_the_path_and_parameters() {
        use sesame_app::application::release_record::{
            release_record_page_in_state, ReleaseRecordQuery,
        };
        let address = "https://example.test:8443/private/path?data=fictional#fragment";
        let vault = sesame_app::test_support::TestVault::with_login("example", address);
        vault.seed(|payload| {
            let mut other = payload.entries[0].clone();
            other.id = "other".into();
            other.title = "Another login".into();
            payload.entries.push(other);
        });
        let parsed = allowed_external_url(address).expect("url");
        assert!(allowed_external_url("https://user@example.test").is_err());
        let mut changed = parsed.clone();
        changed.set_query(Some("different"));
        assert!(open_saved_site(&vault.state, changed, |_| unreachable!()).is_err());
        assert!(
            open_saved_site(&vault.state, parsed.clone(), |_| Err("no browser".into())).is_err()
        );
        open_saved_site(&vault.state, parsed.clone(), |url| {
            assert_eq!(url, "https://example.test:8443/private/path");
            Ok(())
        })
        .expect("open");
        let page = release_record_page_in_state(&vault.state, ReleaseRecordQuery::default())
            .expect("activity");
        assert_eq!(page.entries.len(), 1);
        assert_eq!(page.entries[0].kind, EntryKind::WebsiteOpened);
        assert!(page.entries[0].item_id.is_none());
        assert_eq!(page.entries[0].host.as_deref(), Some("example.test"));
        let text = serde_json::to_string(&page.entries).expect("serialized");
        for private in ["private/path", "fictional", "fragment"] {
            assert!(!text.contains(private));
        }
        vault.state.session.lock().expect("lock").take();
        assert!(open_saved_site(&vault.state, parsed, |_| unreachable!()).is_err());
    }

    #[test]
    fn icon_hosts_must_belong_to_a_current_login() {
        let vault =
            sesame_app::test_support::TestVault::with_login("example", "https://www.example.test");
        vault.seed(|payload| {
            payload.entries[0]
                .urls
                .push("https://other.test/path".into())
        });
        let allowed =
            |host: &str| saved_icon_host(&vault.state, host).is_ok_and(|saved| saved == host);
        assert!(allowed("www.example.test"));
        assert!(allowed("other.test"));
        assert!(!allowed("example.test"));
        assert!(!allowed("example.test.example"));
        vault.seed(|payload| payload.entries[0].urls.clear());
        assert!(!allowed("other.test"));
        vault.state.session.lock().expect("lock").take();
        assert!(!allowed("www.example.test"));
    }

    const SITE: &str = "https://site.example.test";

    #[test]
    fn a_report_code_becomes_an_allowlisted_support_link() {
        let link = support_link_for("SD-7K2MQ-X9P4T", Some(SITE)).unwrap();
        assert_eq!(
            link,
            "https://site.example.test/support?diagnosticCode=SD-7K2MQ-X9P4T"
        );
        assert!(support_url_matches(
            &url::Url::parse(&link).unwrap(),
            Some(SITE)
        ));
    }

    #[test]
    fn no_support_link_is_made_without_a_site_or_for_an_unsafe_code() {
        assert_eq!(support_link_for("SD-7K2MQ-X9P4T", None), None);
        assert_eq!(
            support_link_for("SD-7K2MQ-X9P4T", Some("ftp://site.example.test")),
            None
        );
        for code in ["", "SD 7K2MQ", "SD-7K2MQ&appVersion=1", &"A".repeat(65)] {
            assert_eq!(support_link_for(code, Some(SITE)), None, "{code}");
        }
    }

    #[test]
    fn only_the_fixed_account_pages_open_and_only_on_the_configured_site() {
        assert_eq!(
            sesame_page_url("account", Some(SITE)).map(String::from),
            Some("https://site.example.test/account".to_string())
        );
        assert_eq!(
            sesame_page_url("billing", Some(SITE)).map(String::from),
            Some("https://site.example.test/account/billing".to_string())
        );
        for page in [
            "",
            "Account",
            "billing ",
            "../admin",
            "https://elsewhere.example.test",
            "support",
        ] {
            assert_eq!(sesame_page_url(page, Some(SITE)), None, "{page:?}");
        }
        assert_eq!(sesame_page_url("account", None), None);
        assert_eq!(
            sesame_page_url("account", Some("http://site.example.test")),
            None
        );
        assert_eq!(
            sesame_page_url("account", Some("https://user:secret@site.example.test")),
            None
        );
        assert_eq!(
            sesame_page_url("billing", Some("https://site.example.test/base/")).map(String::from),
            Some("https://site.example.test/account/billing".to_string())
        );
    }

    #[test]
    fn the_project_pages_are_fixed_addresses() {
        assert_eq!(
            project_page_url("changelog").map(String::from).as_deref(),
            Some("https://github.com/usesesame/sesame-desktop/blob/main/CHANGELOG.md")
        );
        assert_eq!(
            project_page_url("releases").map(String::from).as_deref(),
            Some("https://github.com/usesesame/sesame-desktop/releases")
        );
        assert_eq!(
            project_page_url("source").map(String::from).as_deref(),
            Some("https://github.com/usesesame/sesame-desktop")
        );
        for page in ["", "Releases", "account", "https://github.com/elsewhere"] {
            assert_eq!(project_page_url(page), None, "{page:?}");
        }
    }

    #[test]
    fn only_the_main_window_opens_a_page() {
        assert!(require_main_window("main").is_ok());
        for label in ["quick-access", "Main", "", "main "] {
            assert!(require_main_window(label).is_err(), "{label:?}");
        }
    }

    #[test]
    fn only_the_parsed_destination_is_owned() {
        let mut entry = VaultEntry::default();
        entry.url = r"https://other.test\@site.test".into();
        assert!(entry_owns_url(
            &entry,
            &allowed_external_url("https://other.test/@site.test").expect("url")
        ));
        assert!(!entry_owns_url(
            &entry,
            &allowed_external_url("https://site.test").expect("url")
        ));
        entry.url = "https://[".into();
        assert!(!entry_owns_url(
            &entry,
            &allowed_external_url("https://site.test").expect("url")
        ));
    }
}
