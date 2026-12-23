use serde::Serialize;
use sesame_platform::browser_host::registration;
#[cfg(target_os = "linux")]
pub(crate) use sesame_platform::browser_host::registration::appimage;
pub use sesame_platform::browser_host::registration::{
    is_supported, RegistrationError, RegistrationStatus, HOST_FILE_NAME,
};

#[derive(Debug, Serialize, ts_rs::TS)]
#[ts(export, optional_fields)]
#[serde(rename_all = "camelCase")]
pub struct BrowserIntegrationStatus {
    supported: bool,
    host_available: bool,
    manifest_ready: bool,
    chrome_registered: bool,
    edge_registered: bool,
    firefox_registered: bool,
    ready: bool,
    served_elsewhere: bool,
    #[ts(
        type = "'ready' | 'hostMissing' | 'manifestMissing' | 'registrationMissing' | 'unsupported'"
    )]
    code: &'static str,
}

pub fn install() -> Result<BrowserIntegrationStatus, RegistrationError> {
    registration::install()?;
    Ok(status())
}

pub fn status() -> BrowserIntegrationStatus {
    browser_status(
        registration::status(),
        is_supported() && crate::browser_pipe::served_elsewhere(),
    )
}

pub fn run() {
    registration::run(crate::diagnostics::record_browser_host_process);
}

fn browser_status(
    registration: RegistrationStatus,
    served_elsewhere: bool,
) -> BrowserIntegrationStatus {
    let ready = registration.is_ready();
    let RegistrationStatus {
        supported,
        host_available,
        manifest_ready,
        chrome_registered,
        edge_registered,
        firefox_registered,
    } = registration;
    let code = if !supported {
        "unsupported"
    } else if !host_available {
        "hostMissing"
    } else if !manifest_ready {
        "manifestMissing"
    } else if !ready {
        "registrationMissing"
    } else {
        "ready"
    };
    BrowserIntegrationStatus {
        supported,
        host_available,
        manifest_ready,
        chrome_registered,
        edge_registered,
        firefox_registered,
        ready,
        served_elsewhere,
        code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registered() -> RegistrationStatus {
        RegistrationStatus {
            supported: true,
            host_available: true,
            manifest_ready: true,
            chrome_registered: true,
            edge_registered: true,
            firefox_registered: true,
        }
    }

    #[test]
    fn a_connection_that_another_sesame_holds_does_not_make_the_registration_look_broken() {
        let held = browser_status(registered(), true);
        assert!(held.served_elsewhere);
        assert!(held.ready);
        assert_eq!(held.code, "ready");
    }

    #[test]
    fn a_registered_connection_that_nobody_else_holds_says_nothing_extra() {
        let free = browser_status(registered(), false);
        assert!(!free.served_elsewhere);
        assert!(free.ready);
    }
}
