use super::*;
use backend::{Change, Preview, Provider, Services, Version};
use store::MutationKind;
use worker::{Outcome, Request, ResultData};

#[derive(Clone, Debug)]
pub enum ServiceAction {
    CopyCode(usize),
    Preview(usize),
    Cancel,
    Restore(usize),
    Site(String),
    Exclude,
    Allow(usize),
    Alias(Provider),
    Token(Secret),
    SaveAlias,
    RemoveAlias,
    Forget,
    Backup,
    Refresh,
}

#[derive(Default)]
pub(super) struct State {
    pub data: Option<Services>,
    pub page_lifetime: Arc<()>,
    pub codes: Option<Vec<backend::CurrentCode>>,
    pub writing: bool,
    pub reading: Option<u64>,
    pub serial: u64,
    pub selection: Option<usize>,
    pub preview: Option<Preview>,
    pub site: String,
    pub provider: Option<Provider>,
    pub token: Secret,
    pub error: Option<&'static str>,
    pub success: Option<&'static str>,
}

impl State {
    pub fn reset(&mut self, data: Option<Services>) {
        *self = Self {
            data,
            serial: self.serial.wrapping_add(1),
            ..Self::default()
        };
    }
    pub fn leave(&mut self) {
        let data = self.data.take();
        self.reset(data);
    }
    pub fn msg(&self, action: ServiceAction) -> Msg {
        Msg::Service(self.serial, action)
    }
    pub fn button(&self, id: &str, label: &str, class: &str, action: ServiceAction) -> El<Msg> {
        el("button")
            .id(id)
            .attr("type", "button")
            .attr_if("disabled", "", self.writing)
            .class(class)
            .text(label)
            .on_click(self.msg(action))
    }
    pub fn status(&self, blocked: bool) -> El<Msg> {
        let mut status = el("div").attr("role", "status");
        if self.writing {
            return status.child(el("p").class("workflow-notice").text("Saving changes…"));
        }
        if let Some(message) = self.success {
            status = status.child(
                el("p")
                    .id("service-success")
                    .class("workflow-notice")
                    .text(message),
            );
        }
        if let Some(error) = self.error {
            status = status.child(
                el("p")
                    .id("service-error")
                    .class("workflow-notice")
                    .text(error),
            );
        }
        if blocked || self.error.is_some() {
            status = status.child(self.button(
                "service-refresh",
                "Refresh vault",
                "secondary-button",
                ServiceAction::Refresh,
            ));
        }
        status
    }
}

impl Desktop {
    pub(super) fn service_action(
        &mut self,
        serial: u64,
        action: ServiceAction,
        cx: &mut Context<Msg>,
    ) {
        use ServiceAction::*;
        if self.store.mutation_blocked() && !matches!(action, Cancel | Refresh) {
            return;
        }
        let release = self.store.allows_secret_release();
        let s = &mut self.store.connected;
        let Some(data) = s.data.as_ref().filter(|_| serial == s.serial) else {
            return;
        };
        if s.writing {
            return;
        }
        if matches!(action, Refresh) {
            self.refresh_vault(cx);
            return;
        }
        let stamp = data.stamp;
        let settings = self.page == Some(Page::Settings);
        let browser = settings && self.workflows.settings_tab == SettingsTab::Browser;
        let extras = settings && self.workflows.settings_tab == SettingsTab::Extras;
        let version = |i: usize| -> Option<Version> {
            match self.page {
                Some(Page::History) => data.history.get(i),
                Some(Page::Trash) => data.trash.get(i),
                _ => None,
            }
            .map(|v| v.version.clone())
        };
        s.error = None;
        s.success = None;
        let (request, success) = match action {
            CopyCode(i) if self.page == Some(Page::Authenticator) => {
                let now = workflows::current_unix_secs();
                if let Some(code) = s.codes.as_ref().and_then(|codes| codes.get(i))
                    && code.expires_at > now
                    && code.expires_at - now <= code.period
                    && release
                {
                    let seconds = (code.expires_at - now)
                        .min(self.workflows.security_prefs.clipboard_seconds.into());
                    self.workflows.release_armed = true;
                    cx.copy_secret(&code.value, Some(std::time::Duration::from_secs(seconds)));
                    self.copy.begin_totp(code.title.clone());
                }
                return;
            }
            Cancel => {
                s.leave();
                return;
            }
            Preview(i) => {
                let Some(v) = version(i) else { return };
                s.selection = Some(i);
                s.preview = None;
                (
                    Request::Preview(stamp, v, Arc::downgrade(&s.page_lifetime)),
                    "",
                )
            }
            Restore(i) if s.preview.is_some() && s.selection == Some(i) => {
                let Some(v) = version(i) else { return };
                (
                    Request::Change(stamp, Change::Restore(v)),
                    "Sesame restored this item.",
                )
            }
            Site(value) if browser => {
                s.site = value;
                return;
            }
            Exclude if browser && !s.site.trim().is_empty() => (
                Request::Change(stamp, Change::Exclude(s.site.trim().into())),
                "Sesame will skip this website.",
            ),
            Allow(i) if browser => {
                let Some(site) = data.excluded.get(i) else {
                    return;
                };
                (
                    Request::Change(stamp, Change::Allow(site.clone())),
                    "Sesame can offer to save this website again.",
                )
            }
            Alias(provider) if extras && data.provider.is_none() => {
                s.leave();
                s.provider = Some(provider);
                return;
            }
            Token(token) if extras && s.provider.is_some() => {
                s.token = token;
                return;
            }
            SaveAlias if extras && !s.token.is_empty() && data.provider.is_none() => {
                let Some(provider) = s.provider else { return };
                (
                    Request::Change(
                        stamp,
                        Change::SaveAlias(provider, std::mem::take(&mut s.token)),
                    ),
                    "Sesame saved the alias settings in your vault.",
                )
            }
            RemoveAlias if extras && data.provider.is_some() => (
                Request::Change(stamp, Change::RemoveAlias),
                "Sesame removed the alias settings.",
            ),
            Forget if extras && !data.terminals.is_empty() => (
                Request::Change(stamp, Change::ForgetTerminals),
                "Sesame forgot all terminal permissions.",
            ),
            Backup if self.page == Some(Page::Backups) => (
                Request::Change(stamp, Change::Backup),
                "Sesame saved an encrypted copy in the backups folder.",
            ),
            _ => return,
        };
        s.writing = matches!(&request, Request::Change(..));
        s.serial = s.serial.wrapping_add(1);
        let kind = MutationKind::Service(s.serial, success);
        if self.store.submit_mutation(request, kind, cx).is_err() {
            self.store.connected.writing = false;
            self.store.connected.error = Some("Sesame is busy. Refresh the vault and try again.");
        }
    }

    pub(super) fn finish_service(
        &mut self,
        serial: u64,
        message: &'static str,
        result: Outcome,
        cx: &mut Context<Msg>,
    ) {
        let current = serial == self.store.connected.serial;
        match result {
            Ok(ResultData::Changed(updated)) => {
                match updated {
                    Ok(rows) => self.apply_snapshot(Arc::unwrap_or_clone(rows), cx),
                    Err(_) => {
                        self.store.connected.leave();
                        self.refresh_failed(cx);
                        self.store.connected.error =
                            Some("Sesame saved the change. Refresh the vault to see it.");
                        return;
                    }
                }
                if current {
                    self.store.connected.success = Some(message)
                }
            }
            Ok(ResultData::Preview(preview)) if current => {
                self.store.connected.preview = Some(preview);
            }
            _ if current => {
                self.store.connected.leave();
                self.store.connected.error = Some(match result {
                    Err(backend::Failure::InvalidSite) => {
                        "Enter a valid website address, including https://."
                    }
                    Err(backend::Failure::Conflict) => {
                        "This item changed. Refresh the vault and try again."
                    }
                    Err(backend::Failure::Busy) => "Wait one minute between backups.",
                    _ => "Sesame couldn't complete this request. Check the details and try again.",
                });
            }
            _ => {}
        }
    }
}
