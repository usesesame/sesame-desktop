use super::*;
use remembered::Theme;

pub(super) fn demo_password(login: &Login) -> Secret {
    let mut s = Secret::with_capacity(32);
    s.push_str("demo-");
    s.push_str(&login.initials);
    s.push_str("-correct-horse-42");
    s
}

impl Desktop {
    pub(super) fn focus_all_items(&mut self, cx: &mut Context<Msg>) {
        self.leave_settings();
        self.retire_release(cx);
        self.integrations.about.link_error = None;
        self.store.connected.leave();
        self.workflows.leave_page();
        self.page = Some(Page::Vault);
        self.list.detail = self.list.pinned_list;
        self.list.clear_filters();
        self.refresh_shown();
        cx.forget_item();
        self.sync_totp_timer(cx);
        cx.focus(self.vault_focus_target());
    }

    pub(super) fn can_focus_search(&self) -> bool {
        self.page.is_some()
            && self.quick.is_none()
            && !self.approval.visible()
            && !self.key_dialog_open()
            && self.older_vault().is_none()
            && !self.editing()
            && self.bulk.is_none()
            && self.account_menu.is_none()
            && self.list.menu.is_none()
            && !self.workflows.presence.active()
            && !self.workflows.revealed.dirty
            && self.workflows.typed_create.is_none()
            && !self.integrations.has_active_approval()
            && !self.workflows.data.delete_confirm
            && (self.page != Some(Page::Backups) || self.workflows.backup_restore_id.is_none())
            && (self.page != Some(Page::Trash)
                || (self.workflows.trash_confirm_purge.is_none()
                    && self.workflows.trash_confirm_empty.is_none()))
    }

    fn can_lock(&self) -> bool {
        self.page.is_some()
            || self.store.unlocking()
            || self.is_setup_active()
            || !self.unlock.password.is_empty()
            || !self.workflows.unlock_pin.is_empty()
            || !self.workflows.unlock_recovery.is_empty()
    }
}

pub(crate) fn interface_scale(width: f32, height: f32) -> f32 {
    if width >= 2200. && height >= 1150. {
        1.2
    } else if width >= 1700. && height >= 900. {
        1.1
    } else {
        1.
    }
}

impl Program for Desktop {
    type Msg = Msg;

    fn view(&self) -> El<Msg> {
        let screen = self.screen();
        let menu = self.list.menu.is_some();
        let selecting = self.bulk.is_some();
        let detail = self.list.detail;
        let can_lock = self.can_lock();
        let typing = self.store.typing.is_some();
        let vault = self.page == Some(Page::Vault)
            && !self.editor.active()
            && self.workflows.typed_create.is_none()
            && !self.key_dialog_open()
            && !self.integrations.has_active_approval();
        let root = el("body")
            .on_key(move |e| match e.key {
                Key::Char('l' | 'L') if can_lock => widgets::lock_key(e),
                Key::Escape if typing => Some(Msg::Workflow(WorkflowMsg::CancelPresence)),
                Key::Escape if menu => Some(Msg::Dismiss),
                Key::Escape if vault && selecting => Some(Msg::Bulk(BulkAction::Back)),
                Key::Escape if vault && detail => Some(Msg::Back),
                Key::Escape if vault => Some(Msg::ClearSearch),
                Key::Char('j' | 'J') if vault && (e.modifiers.ctrl || e.modifiers.logo) => {
                    Some(Msg::Move(None, Key::Home))
                }
                _ => None,
            })
            .child(
                el("div")
                    .id("app")
                    .child(self.chrome())
                    .child(screen.key(if self.page.is_some() {
                        "shell"
                    } else {
                        "unlock"
                    }))
                    .child(self.toasts_view()),
            );
        if let Some(dialog) = self.approval.view() {
            return root.child(dialog);
        }
        if let Some(dialog) = self.older_vault_dialog() {
            return root.child(dialog);
        }
        if let Some(dialog) = self.key_dialog() {
            return root.child(dialog);
        }
        if let Some(dialog) = self.delete_dialog() {
            return root.child(dialog);
        }
        if let Some(dialog) = self.quick_view() {
            return root.child(dialog);
        }
        if let Some(dialog) = self.editor_view() {
            return root.child(dialog);
        }
        if let Some(dialog) = self.typed_create_dialog() {
            return root.child(dialog);
        }
        if let Some(dialog) = self.approval_dialog() {
            return root.child(dialog);
        }
        if let Some(menu) = self.account_menu.filter(|menu| self.menu_applies(menu)) {
            root.child(self.account_actions(menu))
        } else {
            root
        }
    }

    fn document_root(&self) -> latticeui::dom::Element {
        latticeui::dom::Element::new("html")
            .attr("data-theme", if self.dark { "dark" } else { "light" })
    }

    fn idle_reset(&self) -> Option<(std::time::Duration, Msg)> {
        let secs = u64::from(self.workflows.security_prefs.auto_lock_minutes).max(1) * 60;
        self.can_lock()
            .then_some((std::time::Duration::from_secs(secs), Msg::Lock))
    }

    fn allow_view_clipboard_export(&self) -> bool {
        !self.store.backed_by_vault()
    }

    fn allow_clipboard_export(&self) -> bool {
        !self.store.backed_by_vault()
            || (!self.editor.active()
                && self.workflows.typed_create.is_none()
                && !self.integrations.has_active_approval()
                && !self.workflows.presence.active()
                && self.store.allows_secret_release()
                && self.workflows.release_armed)
    }

    fn clipboard_drained(&mut self) {
        self.workflows.release_armed = false;
    }

    fn document_retired(&mut self) {
        self.quick = None;
        let unlocking = self.store.unlocking();
        self.doubt_the_pin();
        self.store.retire();
        self.approval.close();
        self.approval.clipboard_result(false);
        self.approval.stop_sync();
        self.idle.stop();
        self.copy = Default::default();
        if self.window_command != Some(WindowCommand::Close) {
            self.window_command = None;
        }
        self.editor.retire();
        if unlocking && self.is_setup_active() {
            self.workflows.setup = Default::default();
        }
        for secret in self.passwords.values_mut() {
            secret.wipe();
        }
        self.passwords.clear();
        self.bulk = None;
        self.shift_click = false;
        self.account_menu = None;
        self.items = Default::default();
        self.clear_open = false;
        self.findings = Default::default();
        self.home.editing = false;
        self.list.forget_recent();
        self.list.query.clear();
        self.list.menu = None;
        self.list.kind_filter = None;
        if self.store.backed_by_vault() {
            self.workflows.retire_all();
            self.integrations.retire_all();
        } else {
            self.workflows.wipe_secrets(None);
            self.integrations.wipe_transient();
        }
        self.unlock.password.wipe();
        self.unlock.error = None;
        if self.store.backed_by_vault() {
            self.page = None;
            self.list.collection = Collection::All;
            self.list.selected = None;
            self.list.detail = false;
            self.logins = Rc::new(Vec::new());
            self.findings_count = 0;
        }
        self.refresh_shown();
    }

    fn resized(&mut self, width: f32, height: f32) -> bool {
        let wide = width > 960.0;
        let compact = width <= 860.;
        let scale = interface_scale(width, height);
        let changed = wide != self.wide || compact != self.compact_settings || scale != self.scale;
        let shape = self.home_shape();
        self.scale = scale;
        self.room = width / scale;
        let changed = changed || shape != self.home_shape();
        self.compact_settings = compact;
        if !compact {
            self.workflows.settings_picker.dismiss();
        }
        self.markers_dirty = true;
        self.flow.asked = true;
        self.hops.asked = true;
        if std::mem::replace(&mut self.wide, wide) != wide {
            self.refresh_shown();
        }
        if changed {
            self.account_menu = None;
        }
        changed
    }

    fn update(&mut self, msg: Msg, cx: &mut Context<Self::Msg>) {
        let before = self.shown_secrets();
        let redrawn =
            cx.from_input() && !msg.opens_or_closes_a_list() && self.edits_or_filters_secrets();
        self.flow.asked = true;
        self.hops.asked = true;
        self.handle(msg, cx);
        self.unlock.peek &= self.can_peek();
        self.show_held(cx);
        self.tend_home(cx);
        self.watch_item_log(cx);
        self.watch_account(cx);
        self.tell_editing();
        self.settle_toast(cx);
        let after = self.shown_secrets();
        if redrawn || before.iter().any(|secret| !after.contains(secret)) {
            cx.forget_text();
        }
    }
}

impl Desktop {
    fn go_home(&mut self) {
        self.list.detail = self.list.pinned_list;
        self.list.selected = None;
        self.list.query.clear();
        self.list.flagged = false;
        self.list.kind_filter = None;
        self.list.collection = Collection::All;
        self.store.matches = None;
        self.refresh_shown();
    }

    fn handle(&mut self, msg: Msg, cx: &mut Context<Msg>) {
        match msg {
            Msg::Live(event) => {
                self.live_event(event, cx);
                return;
            }
            Msg::CopyResult(id, success) => {
                self.workflows.release_armed = false;
                if let Some((key, kind)) = self.copy.finish(id, success, cx, &mut self.workflows) {
                    self.record_use(key, kind, cx);
                }
                if let Some(copied) = self.copy.report.take() {
                    self.tell_copied(copied);
                }
                return;
            }
            Msg::Toast(message) => {
                if cx.from_input() == (message == toasts::ToastMsg::Close) {
                    self.toasts.hear(message, cx);
                }
                return;
            }
            Msg::Home(HomeMsg::Minute) => {
                if !cx.from_input() {
                    self.home.minute = None;
                }
                return;
            }
            Msg::Item(timer @ (ItemMsg::Used(..) | ItemMsg::DropUndo(_))) => {
                if !cx.from_input() {
                    self.item_action(timer, cx);
                }
                return;
            }
            Msg::Edit(serial, action @ editor::Action::Conceal(_)) => {
                self.editor_action(serial, action, cx);
                return;
            }
            Msg::ClearCopy(id) => {
                self.workflows.release_armed = false;
                self.copy.expire(id, cx);
                return;
            }
            Msg::Theme(dark) if !cx.from_input() => {
                self.dark = dark;
                return;
            }
            Msg::TitleBar(state) => {
                if !cx.from_input() {
                    self.title_bar = state;
                }
                return;
            }
            Msg::Window(command) => {
                if cx.from_input() {
                    if self.store.typing.is_some() {
                        self.retire_release(cx);
                    }
                    self.window_command = Some(
                        if command == WindowCommand::Close && self.closes_to_tray() {
                            WindowCommand::Hide
                        } else {
                            command
                        },
                    );
                }
                return;
            }
            _ => {}
        }
        let background = match &msg {
            Msg::Workflow(WorkflowMsg::TickTotp(_)) => true,
            Msg::Finished(reply) => self.store.answers_in_background(reply.0),
            _ => false,
        };
        if !background {
            self.copy.clear(cx);
        }
        self.workflows.release_armed = false;
        if let Msg::Finished(reply) = msg {
            self.finish_request(reply, cx);
            self.arm_idle_warning(cx);
            self.markers_dirty = true;
            return;
        }
        if let Msg::TypeAfter(ticket) = msg {
            if !cx.from_input() {
                self.finish_countdown(ticket, cx)
            }
            return;
        }
        if self.store.typing.is_some()
            && cx.from_input()
            && !matches!(msg, Msg::Lock | Msg::Workflow(WorkflowMsg::CancelPresence))
        {
            self.retire_release(cx);
            return;
        }
        if let Msg::Quick(serial, action) = msg {
            if cx.from_input() && !self.approval.visible() {
                self.quick_action(serial, action, cx);
            }
            return;
        }
        if matches!(msg, Msg::OpenQuick) {
            if !cx.from_input() {
                self.open_quick(cx);
            }
            return;
        }
        if self.quick.is_some() && cx.from_input() && !matches!(msg, Msg::Lock) {
            return;
        }
        if self.approval.visible() && cx.from_input() && !matches!(msg, Msg::Lock) {
            return;
        }
        if self.older_vault().is_some()
            && cx.from_input()
            && !matches!(
                msg,
                Msg::Lock | Msg::Theme(_) | Msg::Service(_, ServiceAction::KeepOlderVault)
            )
        {
            return;
        }
        if self.store.backed_by_vault() {
            let setup_message = matches!(
                msg,
                Msg::Workflow(
                    workflows::WorkflowMsg::SetupCopyKit
                        | workflows::WorkflowMsg::SetupProof(_)
                        | workflows::WorkflowMsg::SetupPassword(_)
                        | workflows::WorkflowMsg::SetupConfirm(_)
                        | workflows::WorkflowMsg::SetupSaveKit
                        | workflows::WorkflowMsg::SetupStart
                        | workflows::WorkflowMsg::SetupRestoreMode(_)
                        | workflows::WorkflowMsg::SetupRestore
                        | workflows::WorkflowMsg::SetupCreateVault
                        | workflows::WorkflowMsg::SetupInterruptRecovery
                        | workflows::WorkflowMsg::SetupResumeRecovery
                        | workflows::WorkflowMsg::SetupCompleteRecovery
                )
            );
            if !matches!(msg, Msg::Lock | Msg::Theme(_))
                && (setup_message != self.is_setup_active()
                    || (self.store.unlocking() && self.is_setup_active()))
            {
                return;
            }
        }
        if matches!(msg, Msg::Refresh) {
            self.refresh_vault(cx);
            return;
        }
        if matches!(msg, Msg::Reopen) {
            if cx.from_input() && !self.store.requires_password {
                self.reopen_vault(cx);
            }
            return;
        }
        if self.store.backed_by_vault()
            && matches!(msg, Msg::Unlock | Msg::Password(_))
            && (!self.store.requires_password
                || !cx.from_input()
                || self.page.is_some()
                || self.store.unlocking())
        {
            return;
        }
        if !self.store.allows_bulk_and_favourite()
            && matches!(
                msg,
                Msg::Bulk(_) | Msg::ToggleFavourite(_) | Msg::Context(..)
            )
        {
            return;
        }
        if !self.store.allows_secret_release()
            && matches!(
                msg,
                Msg::CopyWebsite(_) | Msg::CopyPassword(_) | Msg::CopyUsername(_)
            )
        {
            return;
        }
        if matches!(msg, Msg::ShellQuickAccess | Msg::FocusSearch) && !self.can_focus_search() {
            return;
        }
        if self.editor.active()
            && !matches!(
                msg,
                Msg::Edit(..) | Msg::Lock | Msg::Workflow(workflows::WorkflowMsg::HideRevealed(_))
            )
        {
            return;
        }
        if self.workflows.typed_create.is_some()
            && !matches!(
                msg,
                Msg::Lock
                    | Msg::Workflow(
                        workflows::WorkflowMsg::OpenTypedCreate(_)
                            | workflows::WorkflowMsg::TypedTitle(_)
                            | workflows::WorkflowMsg::ItemField(_)
                            | workflows::WorkflowMsg::TypedPrimary(_)
                            | workflows::WorkflowMsg::TypedSecondary(_)
                            | workflows::WorkflowMsg::TypedExtra(_)
                            | workflows::WorkflowMsg::TypedSecret(_)
                            | workflows::WorkflowMsg::TypedProof(_)
                            | workflows::WorkflowMsg::TypedToggleLocked
                            | workflows::WorkflowMsg::SaveTypedCreate
                            | workflows::WorkflowMsg::CancelTypedCreate
                            | workflows::WorkflowMsg::KeepTyping
                            | workflows::WorkflowMsg::HideRevealed(_)
                    )
            )
        {
            return;
        }
        if self.integrations.has_active_approval()
            && !matches!(
                msg,
                Msg::Lock
                    | Msg::Workflow(
                        workflows::WorkflowMsg::HideRevealed(_)
                            | workflows::WorkflowMsg::Integration(
                                integrations::IntegrationMsg::BrowserResolveApproval(..)
                                    | integrations::IntegrationMsg::TerminalResolve(..)
                            )
                    )
            )
        {
            return;
        }
        let allowed_while_locked = matches!(
            msg,
            Msg::Password(_)
                | Msg::Unlock
                | Msg::Theme(_)
                | Msg::Lock
                | Msg::Workflow(
                    workflows::WorkflowMsg::SelectUnlockMethod(_)
                        | workflows::WorkflowMsg::UnlockPinInput(_)
                        | workflows::WorkflowMsg::Peek
                        | workflows::WorkflowMsg::PinKey(_)
                        | workflows::WorkflowMsg::UnlockRecoveryInput(_)
                        | workflows::WorkflowMsg::SubmitPinUnlock
                        | workflows::WorkflowMsg::SubmitRecoveryUnlock
                        | workflows::WorkflowMsg::SubmitWindowsHello
                        | workflows::WorkflowMsg::SetupCopyKit
                        | workflows::WorkflowMsg::SetupProof(_)
                        | workflows::WorkflowMsg::SetupPassword(_)
                        | workflows::WorkflowMsg::SetupConfirm(_)
                        | workflows::WorkflowMsg::SetupSaveKit
                        | workflows::WorkflowMsg::SetupStart
                        | workflows::WorkflowMsg::SetupRestoreMode(_)
                        | workflows::WorkflowMsg::SetupRestore
                        | workflows::WorkflowMsg::SetupCreateVault
                        | workflows::WorkflowMsg::SetupInterruptRecovery
                        | workflows::WorkflowMsg::SetupResumeRecovery
                        | workflows::WorkflowMsg::SetupCompleteRecovery
                        | workflows::WorkflowMsg::HideRevealed(_)
                        | workflows::WorkflowMsg::SecurityFinishScan(_)
                        | workflows::WorkflowMsg::TickTotp(_)
                )
        );
        if self.page.is_none() && !allowed_while_locked {
            return;
        }
        let is_timer_workflow = matches!(
            msg,
            Msg::Workflow(
                workflows::WorkflowMsg::HideRevealed(_)
                    | workflows::WorkflowMsg::SecurityFinishScan(_)
                    | workflows::WorkflowMsg::TickTotp(_)
            )
        );
        if self.items.deleting.is_some()
            && !matches!(msg, Msg::Lock | Msg::Theme(_) | Msg::Item(_))
            && !is_timer_workflow
        {
            return;
        }
        if (matches!(
            msg,
            Msg::BeginEdit(_)
                | Msg::NewLogin
                | Msg::AddSearched
                | Msg::Service(..)
                | Msg::Edit(..)
                | Msg::Bulk(_)
                | Msg::Context(..)
                | Msg::Account(..)
                | Msg::Back
                | Msg::Move(..)
                | Msg::Select(_)
                | Msg::Recent(_)
                | Msg::CopyWebsite(_)
                | Msg::CopyPassword(_)
                | Msg::CopyUsername(_)
                | Msg::OpenLogin(_)
                | Msg::OpenPass(_)
                | Msg::OpenFinding(..)
                | Msg::Home(_)
                | Msg::Item(_)
        ) || (matches!(msg, Msg::Workflow(_)) && !is_timer_workflow))
            && !cx.from_input()
        {
            return;
        }
        if let Msg::Workflow(tick @ WorkflowMsg::TickTotp(_)) = msg {
            self.handle_workflow(tick, cx);
            return;
        }
        let sliding = matches!(msg, Msg::Workflow(WorkflowMsg::ToolsSlide(_)));
        if !sliding {
            cx.cancel_press();
        }
        self.workflows.tools.sizing &= sliding;
        if matches!(
            msg,
            Msg::Account(..)
                | Msg::Context(..)
                | Msg::NewLogin
                | Msg::AddSearched
                | Msg::BeginEdit(_)
                | Msg::Bulk(_)
                | Msg::FocusSearch
                | Msg::Move(..)
                | Msg::Search(_)
                | Msg::ClearSearch
                | Msg::Collection(_)
                | Msg::KindFilter(_)
                | Msg::ClearFilters
                | Msg::ShowFlagged
                | Msg::Sort(_)
                | Msg::Workflow(WorkflowMsg::OpenTypedEdit(_))
        ) {
            self.retire_release(cx);
        }
        let previous = self.account_menu.take();
        if let Msg::Account(serial, command) = msg {
            if let Some(menu) = previous.filter(|m| m.serial == serial && self.menu_applies(m)) {
                self.run_command(menu, command, cx);
            } else {
                self.account_menu = previous;
            }
            return;
        }
        if let Msg::Edit(serial, action) = msg {
            self.editor_action(serial, action, cx);
            return;
        }
        self.store.notice = None;
        self.markers_dirty |= !matches!(
            msg,
            Msg::Search(_) | Msg::Password(_) | Msg::Move(Some(_), _) | Msg::MenuFocus(..)
        );
        let was_detail = self.list.detail;
        let previous_menu = self.list.menu.take();
        if cx.from_input() {
            self.home.arriving = false;
            self.home.editing &= matches!(msg, Msg::Home(_));
        }
        match msg {
            Msg::Live(_)
            | Msg::TitleBar(_)
            | Msg::CopyResult(..)
            | Msg::ClearCopy(_)
            | Msg::Toast(_)
            | Msg::Window(_)
            | Msg::Account(..)
            | Msg::Edit(..)
            | Msg::TypeAfter(_)
            | Msg::OpenQuick
            | Msg::Quick(..)
            | Msg::Finished(_)
            | Msg::Reopen
            | Msg::Refresh => {
                unreachable!()
            }
            Msg::BeginEdit(key) => self.begin_edit(key),
            Msg::NewLogin => {
                if self.page != Some(Page::Vault) {
                    self.update(Msg::Navigate(Page::Vault), cx);
                }
                self.begin_edit(None);
            }
            Msg::AddSearched => {
                let title: String = self.list.query.trim().chars().take(100).collect();
                self.begin_edit(None);
                self.editor.name(title);
            }
            Msg::Bulk(action) => self.bulk_action(action, cx),
            Msg::Item(message) => self.item_action(message, cx),
            Msg::Home(message) => self.home_message(message, cx),
            Msg::Context(index, request) => {
                if self.bulk.is_none()
                    && self.shows_results()
                    && self.result_position(index).is_some()
                {
                    self.menu_serial += 1;
                    self.account_menu = Some(AccountMenu {
                        index,
                        request: Some(request),
                        folders: false,
                        serial: self.menu_serial,
                    });
                    cx.focus("account-open");
                }
            }
            Msg::Password(value) => {
                self.unlock.password = value;
                self.unlock.error = None;
            }
            Msg::Unlock if self.unlock.password.is_empty() => {
                self.unlock.error = Some("Enter your master password.".into());
                cx.focus(PASSWORD_ID);
            }
            Msg::Unlock if self.store.requires_password => self.reopen_vault(cx),
            Msg::Unlock => self.enter_vault(cx),
            Msg::Lock => self.lock(cx),
            Msg::OpenSync => self.open_sync_settings(cx),
            Msg::ListWidth(width) => {
                self.list_width = width.clamp(
                    *crate::remembered::LIST_WIDTHS.start(),
                    *crate::remembered::LIST_WIDTHS.end(),
                );
                if !self.list_drag.active() {
                    let width = self.list_width;
                    self.remember(|choice| choice.list_width = width);
                }
            }
            Msg::OpenImport => {
                self.handle(Msg::Navigate(Page::Settings), cx);
                self.handle_workflow(WorkflowMsg::SelectSettingsTab(SettingsTab::Data), cx);
            }
            Msg::OpenSecurity => {
                self.handle(Msg::Navigate(Page::Settings), cx);
                self.handle_workflow(WorkflowMsg::SelectSettingsTab(SettingsTab::Security), cx);
            }
            Msg::OpenAbout => {
                self.handle(Msg::Navigate(Page::Settings), cx);
                self.handle_workflow(WorkflowMsg::SelectSettingsTab(SettingsTab::About), cx);
            }
            Msg::ShellQuickAccess => self.focus_all_items(cx),
            Msg::Navigate(view) => {
                let home = view == Page::Vault && self.page == Some(Page::Vault);
                self.leave_settings();
                self.bulk = None;
                self.retire_release(cx);
                self.integrations.about.link_error = None;
                cx.forget_item();
                self.store.connected.leave();
                self.workflows.leave_page();
                self.page = Some(view);
                if home {
                    self.go_home();
                }
                self.store.activity_item = None;
                self.sync_totp_timer(cx);
                self.load_activity(cx);
            }
            Msg::FocusSearch => {
                self.list.detail = self.list.pinned_list;
                cx.focus(self.vault_focus_target());
            }
            Msg::Search(_)
            | Msg::ClearSearch
            | Msg::KindFilter(_)
            | Msg::Collection(_)
            | Msg::ClearFilters
            | Msg::ShowFlagged
            | Msg::Sort(_) => {
                let sorted = matches!(msg, Msg::Sort(_));
                let kind_filter = matches!(msg, Msg::KindFilter(_));
                let clicked_collection = self.pointer_action && matches!(msg, Msg::Collection(_));
                let typing = matches!(msg, Msg::Search(_));
                match msg {
                    Msg::Search(query) => self.list.query = query,
                    Msg::ClearSearch => self.list.query.clear(),
                    Msg::Collection(c) => {
                        if self.store.folders.is_some()
                            && !matches!(c, Collection::Tag(_))
                            && !self.collections().contains(&c)
                        {
                            return;
                        }
                        self.list.flagged = false;
                        self.list.collection = c;
                    }
                    Msg::KindFilter(kind) => self.list.kind_filter = kind,
                    Msg::ClearFilters => self.list.clear_filters(),
                    Msg::ShowFlagged => {
                        self.store.connected.leave();
                        self.workflows.leave_page();
                        self.page = Some(Page::Vault);
                        self.list.flagged = true;
                        self.list.kind_filter = None;
                        self.list.collection = Collection::All;
                    }
                    Msg::Sort(i) => {
                        let sort = i.min(SORT_MODES.len() - 1);
                        self.list.sort = sort;
                        self.remember(|choice| choice.sort = sort);
                    }
                    _ => unreachable!(),
                }
                self.list.detail = self.list.pinned_list;
                if !kind_filter {
                    self.search_vault(cx);
                }
                cx.forget_item();
                self.refresh_shown();
                if self
                    .list
                    .selected
                    .is_some_and(|i| self.result_position(i).is_none())
                {
                    self.list.selected = None;
                }
                if sorted
                    && let Some(i) = self
                        .bulk
                        .as_ref()
                        .and_then(|b| b.selection.focused())
                        .filter(|&i| self.result_position(i).is_some())
                {
                    focus_account(cx, i);
                } else if sorted {
                    cx.focus("sort")
                } else if kind_filter || previous_menu == Some(VaultMenu::Filter) {
                    cx.focus("filter")
                } else if !clicked_collection && (!typing || !self.list.pinned_list) {
                    cx.focus(SEARCH_ID)
                }
            }
            Msg::Move(from, key) => {
                if from.is_none() {
                    self.list.detail = false;
                }
                let Some(&first) = self.list.order.keys().first() else {
                    return;
                };
                let Some(target) = self.list.order.navigate(from.unwrap_or(first), 1, &key) else {
                    return;
                };
                if let Some(b) = &mut self.bulk {
                    b.selection.apply(
                        &self.list.order,
                        self.list.revision,
                        SelectionChange::Focus(target),
                    );
                } else if self.list.detail {
                    if self.list.selected != Some(target) {
                        self.retire_release(cx);
                        self.integrations.about.link_error = None;
                        self.list.open(target);
                    }
                } else {
                    self.list.selected = Some(target);
                }
                focus_account(cx, target);
            }
            Msg::Select(i) if self.bulk.is_some() => self.bulk_action(BulkAction::Toggle(i), cx),
            Msg::Select(i) | Msg::Recent(i) => {
                let recent = matches!(msg, Msg::Recent(_));
                let available = if recent {
                    self.bulk.is_none() && self.recent_item(i).is_some()
                } else {
                    self.result_position(i).is_some()
                };
                if self.page == Some(Page::Vault) && available {
                    if self.list.selected != Some(i) {
                        self.store.connected.leave();
                        self.retire_release(cx);
                        self.integrations.about.link_error = None;
                    }
                    if !self.list.detail || recent {
                        cx.remember_item("results", i);
                        cx.focus("back");
                    }
                    self.list.open(i);
                }
            }
            Msg::Back if self.list.detail && self.list.fix.is_some() => {
                let opened = self.list.selected;
                self.list.fix = None;
                self.list.detail = false;
                self.handle(Msg::Navigate(Page::Security), cx);
                if let Some(key) = opened {
                    self.focus_finding(key, cx);
                }
            }
            Msg::Back => {
                self.store.connected.leave();
                self.list.detail = false;
                self.retire_release(cx);
                self.integrations.about.link_error = None;
                if self
                    .list
                    .selected
                    .is_some_and(|i| self.result_position(i).is_none())
                {
                    self.list.selected = None;
                    self.store.notice = Some("This item doesn't match the current filters.");
                }
                if let Some(i) = self
                    .list
                    .selected
                    .filter(|&i| self.result_position(i).is_some())
                {
                    focus_account(cx, i);
                } else {
                    cx.forget_item();
                    cx.focus(SEARCH_ID);
                }
            }
            Msg::ToggleMenu(menu) => {
                if previous_menu == Some(menu) {
                    cx.focus(menu.id())
                } else if (self.page == Some(Page::Vault) || menu == VaultMenu::More)
                    && self.page.is_some()
                    && (menu != VaultMenu::Add || self.bulk.is_none() && !self.store.login_only())
                {
                    self.list.menu = Some(menu);
                    cx.focus(&menu.initial(self.list.sort));
                }
            }
            Msg::MenuFocus(menu, id) => {
                if previous_menu == Some(menu) {
                    self.list.menu = Some(menu);
                    cx.focus(&id);
                }
            }
            Msg::Dismiss => {
                if let Some(menu) = previous_menu {
                    cx.focus(menu.id());
                }
            }
            Msg::ToggleFavourite(i) => {
                if self.bulk.is_none()
                    && let Some(current) = self
                        .logins
                        .get(i)
                        .filter(|l| !l.deleted)
                        .map(|l| l.favourite)
                {
                    if self.store.backed_by_vault() {
                        let _ = self.store.submit_favourite(i, !current, cx);
                    } else if let Some(slot) = Rc::make_mut(&mut self.logins).get_mut(i) {
                        let login = Rc::make_mut(slot);
                        login.favourite = !login.favourite;
                        login.rev += 1;
                        if !self.list.pinned_list {
                            self.refresh_shown();
                        }
                        if self.list.collection == Collection::Favourites {
                            if self.list.selected == Some(i) {
                                self.list.detail = false;
                                self.list.selected = None;
                            }
                            cx.focus(SEARCH_ID);
                        }
                    }
                }
            }
            Msg::OpenLogin(i) => {
                if self.logins.get(i).is_some_and(|l| !l.deleted) {
                    self.retire_release(cx);
                    self.integrations.about.link_error = None;
                    self.list.query.clear();
                    self.list.clear_filters();
                    self.search_vault(cx);
                    self.refresh_shown();
                    self.list.open(i);
                    self.store.connected.leave();
                    self.workflows.leave_page();
                    self.page = Some(Page::Vault);
                    cx.focus("back");
                }
            }
            Msg::OpenPass(key) => {
                if self.result_position(key).is_none() {
                    self.handle(Msg::OpenLogin(key), cx);
                } else {
                    self.handle(Msg::Select(key), cx);
                }
            }
            Msg::OpenFinding(key, name) => {
                self.handle(Msg::OpenLogin(key), cx);
                if self.list.selected == Some(key) {
                    self.list.fix = Some(name);
                }
            }
            Msg::ToggleClear => self.clear_open = !self.clear_open,
            Msg::ShowFindings(kind) => self.choose_findings(kind),
            Msg::MoreFindings => self.more_findings(cx),
            Msg::Theme(dark) => {
                self.follow_system = false;
                self.dark = dark;
                self.remember(|choice| {
                    choice.theme = if dark { Theme::Dark } else { Theme::Light };
                });
            }
            Msg::FollowSystem => {
                self.follow_system = true;
                self.dark = self.system_dark;
                self.remember(|choice| choice.theme = Theme::System);
            }
            Msg::ToggleShortcuts => {
                self.preferences.shortcuts_open = !self.preferences.shortcuts_open
            }
            Msg::ToggleDiagnostics => {
                self.preferences.diagnostics_open = !self.preferences.diagnostics_open
            }
            Msg::Service(serial, action) => self.service_action(serial, action, cx),
            Msg::Key(message) => self.key_action(message, cx),
            Msg::Workflow(action) => self.handle_workflow(action, cx),
            Msg::CopyUsername(i) | Msg::CopyPassword(i) | Msg::CopyWebsite(i) => {
                let opened = self.list.detail && self.list.selected == Some(i);
                let on_home = !self.store.backed_by_vault() && self.on_home(i);
                if self.page != Some(Page::Vault) || !opened && !on_home {
                    return;
                }
                let Some(login) = self.logins.get(i) else {
                    return;
                };
                if self.store.backed_by_vault() {
                    let field = match msg {
                        Msg::CopyUsername(_) if !login.username.is_empty() => {
                            Some(backend::SecretField::Username)
                        }
                        Msg::CopyWebsite(_) if !login.site.is_empty() => {
                            Some(backend::SecretField::Website)
                        }
                        Msg::CopyPassword(_) if login.has_password => {
                            Some(backend::SecretField::Password)
                        }
                        _ => None,
                    };
                    if let Some(field) = field {
                        self.request_attached_release(
                            i,
                            field,
                            backend::ReleaseKind::Copy,
                            None,
                            cx,
                        );
                    }
                    return;
                }
                match msg {
                    Msg::CopyUsername(_) if !login.username.is_empty() => {
                        cx.copy_text(&login.username);
                        self.copy.begin_from(
                            "Username copied",
                            details::CopiedFrom::Secret(i, backend::SecretField::Username),
                        );
                    }
                    Msg::CopyWebsite(_) if !login.site.is_empty() => {
                        cx.copy_text(&login.site);
                        self.copy.begin_from(
                            "Website copied",
                            details::CopiedFrom::Secret(i, backend::SecretField::Website),
                        );
                    }
                    Msg::CopyPassword(_) if login.has_password => {
                        if self.workflows.security_prefs.strict_presence {
                            self.workflows.presence.key = i;
                            self.workflows.presence.field = Some(backend::SecretField::Password);
                            self.workflows.presence.kind = Some(backend::ReleaseKind::Copy);
                            self.workflows.presence.proof.wipe();
                            self.workflows.presence.error = None;
                            cx.focus("presence-proof");
                            return;
                        }
                        let clear_after = std::time::Duration::from_secs(u64::from(
                            self.workflows.security_prefs.clipboard_seconds,
                        ));
                        if let Some(secret) = self.passwords.get(&i) {
                            if secret.is_empty() {
                                return;
                            }
                            cx.copy_secret(secret, Some(clear_after));
                        } else {
                            cx.copy_secret(&demo_password(login), Some(clear_after));
                        }
                        self.copy.begin_from(
                            "Password copied",
                            details::CopiedFrom::Secret(i, backend::SecretField::Password),
                        );
                        self.copy.clears_after(clear_after.as_secs());
                    }
                    _ => {}
                }
            }
        }
        self.markers_dirty |= was_detail != self.list.detail;
        if self.page == Some(Page::Vault)
            && self.workflows.auth.totp_timer.is_none()
            && self.wants_codes()
        {
            self.sync_totp_timer(cx);
        }
    }
}
