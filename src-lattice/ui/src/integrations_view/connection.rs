use super::*;
use crate::approval::UpdateStep;
use crate::integrations::AboutState;
use crate::pages::setting;
use backend::{BrowserProblem, DesktopServices};

pub(super) fn advice(problem: Option<&BrowserProblem>) -> String {
    use BrowserProblem::*;
    match problem {
        Some(HelperMissing) => "The browser helper is missing. Reinstall Sesame.".into(),
        Some(ServedElsewhere) => {
            "Another Sesame is using the browser connection. Quit it, then restart this one.".into()
        }
        Some(Files) => "The browser connection files are missing or changed.".into(),
        Some(Registration(families)) => {
            let names: Vec<_> = families.iter().map(|family| family.name()).collect();
            let names = match names.as_slice() {
                [rest @ .., last] if !rest.is_empty() => {
                    format!("{} and {last}", rest.join(", "))
                }
                _ => names.concat(),
            };
            format!("Sesame isn't registered with {names}.")
        }
        Some(Stopped) | None => "The browser connection stopped. Quit and reopen Sesame.".into(),
    }
}

impl DesktopServices {
    pub(super) fn can_repair(&self) -> bool {
        self.browser_problem
            .as_ref()
            .is_some_and(BrowserProblem::can_repair)
    }
}

impl Desktop {
    pub(super) fn browser_repair(&self, connected: &DesktopServices) -> Option<El<Msg>> {
        let repairs = connected.can_repair() && !self.integrations.about.browser_waits();
        repairs.then(|| {
            el("article")
                .child(setting(
                    "Browser connection",
                    &advice(connected.browser_problem.as_ref()),
                ))
                .child(
                    self.store
                        .connected
                        .button(
                            "browser-repair",
                            "Repair connection",
                            "primary-button settings-manage",
                            ServiceAction::RepairBrowser,
                        )
                        .attr_if("disabled", "", connected.pairing.is_some()),
                )
        })
    }
}

impl AboutState {
    pub(super) fn progress_line(&self) -> Option<String> {
        let progress = self.progress.as_ref()?;
        let version = vault_text(&progress.version);
        Some(match progress.step {
            UpdateStep::Downloading(percent) => {
                format!("Downloading Sesame {version}, {percent}%.")
            }
            UpdateStep::Installing => format!("Installing Sesame {version}…"),
        })
    }

    pub(super) fn installing(&self) -> bool {
        self.progress
            .as_ref()
            .is_some_and(|progress| progress.step == UpdateStep::Installing)
    }

    pub(super) fn details(&self) -> Option<El<Msg>> {
        self.confirmed.as_ref().map(|date| {
            el("p")
                .id("update-confirmed")
                .text(format!("The newest release was last confirmed on {date}."))
        })
    }
}
