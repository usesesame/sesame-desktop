use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Page {
    Vault,
    Authenticator,
    Security,
    Tools,
    Backups,
    Activity,
    History,
    Trash,
    Settings,
}

pub(super) const GROUPS: &[(&str, &[Page])] = &[
    (
        "Workspace",
        &[
            Page::Vault,
            Page::Authenticator,
            Page::Security,
            Page::Tools,
        ],
    ),
    ("Manage", &[Page::History, Page::Backups, Page::Trash]),
    ("", &[Page::Settings]),
];

impl Page {
    pub(super) fn item(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Vault => ("vault", "Vault", "vault"),
            Self::Authenticator => ("authenticator", "Codes", "code"),
            Self::Security => ("security", "Security", "shield"),
            Self::Tools => ("tools", "Generator", "key"),
            Self::Backups => ("backups", "Backups", "archive"),
            Self::Activity => ("activity", "Activity", "eye"),
            Self::History => ("history", "History", "history"),
            Self::Trash => ("trash", "Trash", "trash"),
            Self::Settings => ("settings", "Settings", "settings"),
        }
    }

    pub(super) fn home(self) -> Self {
        match self {
            Self::Activity => Self::History,
            page => page,
        }
    }
}

impl Desktop {
    pub fn page(&self) -> Option<Page> {
        self.page
    }

    pub(super) fn screen(&self) -> El<Msg> {
        if let Some(reason) = &self.blocked {
            return self.blocked_screen(reason);
        }
        if self.is_setup_active() && !self.store.unlocking() {
            return self.setup_screen();
        }
        let Some(page) = self.page else {
            return self.unlock_screen();
        };
        let body = match page {
            Page::Vault => self.vault(),
            Page::Authenticator => self.authenticator_view(),
            Page::Security => self.checkup(),
            Page::Tools => self.tools_view(),
            Page::Backups => self.backups_view(),
            Page::Activity => self.activity_view(),
            Page::History => self.history_view(),
            Page::Trash => self.trash_view(),
            Page::Settings => self.settings(),
        };
        el("main")
            .class("app-shell")
            .child(self.sidebar())
            .child(body.key(page.home().item().0))
            .child(opening::door_opening().key("door"))
    }

    pub(super) fn enter_vault(&mut self, cx: &mut Context<Msg>) {
        self.unlock.password.wipe();
        self.unlock.error = None;
        self.unlock.note = None;
        self.workflows.unlock_pin.wipe();
        self.workflows.unlock_recovery.wipe();
        self.workflows.security_prefs.pin_attempts = 0;
        self.page = Some(Page::Vault);
        self.closing = false;
        self.home.arriving = true;
        self.workflows.log_activity(
            backend::ActivityKind::VaultUnlocked,
            "Local vault",
            "Opened",
        );
        cx.focus(self.vault_focus_target());
    }

    pub(super) fn doubt_the_pin(&mut self) {
        if self.store.may_end_the_pin() {
            self.workflows.security_prefs.pin_in_doubt = true;
        }
    }

    pub(super) fn lock(&mut self, cx: &mut Context<Msg>) {
        self.doubt_the_pin();
        self.quick = None;
        self.store.typing = None;
        self.approval.stop_sync();
        self.approval.clipboard_result(false);
        cx.reset_session();
        self.list.menu = None;
        self.home.editing = false;
        self.list.forget_recent();
        self.list.clear_filters();
        for secret in self.passwords.values_mut() {
            secret.wipe();
        }
        self.passwords.clear();
        self.bulk = None;
        self.shift_click = false;
        self.closing |= self.page.is_some();
        self.page = None;
        self.unlock.password.wipe();
        self.passwords.clear();
        self.workflows.wipe_secrets(Some(cx));
        self.integrations.wipe_transient();
        self.clear_open = false;
        self.findings = Default::default();
        self.store.item_log = None;
        self.store.activity_item = None;
        self.store.login_check = None;
        self.store.account = Default::default();
        self.store.new_vault = false;
        self.preferences.diagnostics_open = false;
        self.preferences.shortcuts_open = false;
        self.workflows.settings_tab = SettingsTab::General;
        self.list.query.clear();
        self.list.selected = None;
        self.list.detail = false;
        self.workflows
            .log_activity(backend::ActivityKind::VaultLocked, "Local vault", "Locked");
        cx.forget_item();
        self.refresh_shown();
        cx.focus(self.unlock_target());
    }
}
