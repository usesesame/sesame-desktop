use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::layout::TextMeasure;
use latticeui::platform::{Event, Key, KeyEvent, Reply, TitleBarState, WindowCommand};
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::svg::{Graphic, Paint, Shape, ViewBox};
use latticeui::text::SystemText;
use latticeui::ui::{
    Child, Choice, Context, El, Picker, PickerEvent, PickerView, Program, RowHeight, Runtime, el,
    memo, virtual_list,
};
use std::rc::Rc;
use std::sync::Arc;

mod account_menu;
pub mod approval;
mod assets;
pub mod backend;
mod bulk;
mod collection;
mod connected;
pub use connected::ServiceAction;
pub mod crypto_util;
#[cfg(test)]
mod design_sheet;
mod details;
pub mod editor;
mod findings;
pub mod flow;
mod home_drag;
mod hop;
mod icons;
mod input;
mod item_actions;
mod item_activity;
mod list_drag;
mod marks;
mod pending_changes;
pub use item_actions::{ItemMsg, Plain, Shortcut};
mod account;
pub mod integrations;
mod integrations_view;
pub mod item_form;
mod item_side;
mod login_check;
mod navigation;
mod notices;
mod opening;
mod pages;
mod program;
mod quick;
pub mod remembered;
mod report;
pub use quick::QuickAction;
mod sample;
mod security;
mod security_fix;
pub mod selection;
mod settings;
mod shell;
pub mod shell_bridge;
mod shown_secrets;
mod store;
mod toasts;
pub mod updater;
mod vault;
mod vault_key;
pub use vault::VaultMenu;
use vault::home::Home;
pub use vault::home::{HomeMsg, Layout as HomeLayout, Section as HomeSection};
pub use vault_key::{KeyForm, KeyMsg};
mod views;
mod widgets;
pub use widgets::{SiteImage, drawn_icon, glyph, record_avatar, site_graphic};
mod window;
mod worker;
pub mod workflows;

use account_menu::{AccountMenu, Command};
use backend::Destination;
use bulk::{Action as BulkAction, Bulk};
use latticeui::{
    ui::{Anchor, CollectionOrder, SelectionChange},
    view::ContextRequest,
};
use selection::marker;
use widgets::{Dialog, brand_mark, chevron_down, icon, window_glyph};

pub use assets::{Loaded, load, stylist};
pub use collection::Collection;
pub use input::{apply_theme, dispatch, start};
pub use integrations::IntegrationMsg;
pub use navigation::Page;
pub use sample::LONG_LIST;
pub use window::{Application, Window};
pub use worker::ReplyMessage;
pub use workflows::{SettingsTab, WorkflowMsg};

#[derive(Clone, Default)]
struct Login {
    icon: Option<Arc<SiteImage>>,
    icon_generation: u64,
    kind: backend::RecordKind,
    payload: backend::ItemPayload,
    options: Option<Box<backend::LoginOptions>>,
    notes: String,
    has_password: bool,
    deleted: bool,
    tags: Vec<String>,
    title: String,
    title_lower: String,
    site: String,
    username: String,
    username_lower: String,
    initials: String,
    folder: Option<Destination>,
    needs_work: bool,
    favourite: bool,
    used: u32,
    changed: u32,
    score: u8,
    rev: u64,
}

const SEARCH_ID: &str = "vault-search";
const PASSWORD_ID: &str = "master-password";

#[derive(Clone, Debug)]
pub enum Msg {
    Live(approval::Event),
    TitleBar(TitleBarState),
    Window(WindowCommand),
    BeginEdit(Option<usize>),
    NewLogin,
    OpenFirst,
    AddSearched,
    Edit(u64, editor::Action),
    Finished(ReplyMessage),
    Reopen,
    Refresh,
    Bulk(BulkAction),
    Password(Secret),
    Unlock,
    Lock,
    OpenSync,
    OpenSecurity,
    OpenImport,
    OpenBrowser,
    ListWidth(u32),
    OpenAbout,
    Navigate(Page),
    Search(String),
    ClearSearch,
    Select(usize),
    Recent(usize),
    FocusSearch,
    Move(Option<usize>, Key),
    Collection(Collection),
    KindFilter(Option<backend::RecordKind>),
    Item(ItemMsg),
    Home(HomeMsg),
    Context(usize, ContextRequest),
    Account(u64, Command),
    ToggleMenu(VaultMenu),
    MenuFocus(VaultMenu, String),
    Dismiss,
    ClearFilters,
    Back,
    CopyUsername(usize),
    CopyPassword(usize),
    CopyWebsite(usize),
    CopyResult(u64, bool),
    ClearCopy(u64),
    Sort(usize),
    ToggleFavourite(usize),
    ShowFlagged,
    OpenLogin(usize),
    OpenPass(usize),
    OpenFinding(usize, &'static str),
    ShowFindings(Option<&'static str>),
    MoreFindings,
    ToggleClear,
    ToggleDiagnostics,
    ToggleShortcuts,
    Theme(bool),
    FollowSystem,
    ShellQuickAccess,
    OpenQuick,
    TypeAfter(u64),
    Quick(u64, QuickAction),
    Service(u64, ServiceAction),
    Key(KeyMsg),
    Workflow(WorkflowMsg),
    Toast(toasts::ToastMsg),
}

const SORT_MODES: [&str; 4] = ["Name", "Recently used", "Recently changed", "Weakest first"];

fn vault_text(value: &str) -> String {
    value.replace(|c| matches!(c,'\u{61c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'),"?")
}

fn copies(event: &KeyEvent) -> bool {
    let held = event.modifiers;
    event.pressed && !event.repeat && !held.alt && (held.ctrl != held.logo)
}

fn plain(event: &KeyEvent) -> bool {
    event.pressed && event.modifiers == Default::default()
}

pub type SiteImages = std::collections::HashMap<String, Arc<SiteImage>>;

pub struct Desktop {
    approval: approval::Panel,
    copy: details::CopyFeedback,
    toasts: toasts::Toasts,
    title_bar: TitleBarState,
    window_command: Option<WindowCommand>,
    editor: editor::Session,
    store: store::Store,
    preferences: settings::Panels,
    unlock: shell::Unlock,
    list: collection::VaultList,
    passwords: std::collections::HashMap<usize, Secret>,
    bulk: Option<Bulk>,
    shift_click: bool,
    account_menu: Option<AccountMenu>,
    items: item_actions::ItemActions,
    menu_serial: u64,
    quick: Option<quick::PickerState>,
    quick_host: Option<std::sync::Weak<dyn approval::Bridge>>,
    page: Option<Page>,
    closing: bool,
    folders: [&'static str; 2],
    pointer_action: bool,
    markers_dirty: bool,
    flow: flow::Flow,
    clear_open: bool,
    findings: findings::Shown,
    logins: Rc<Vec<Rc<Login>>>,
    findings_count: usize,
    workflows: workflows::Workflows,
    integrations: integrations::Integrations,
    shell_host: Option<Box<dyn shell_bridge::ShellHost>>,
    memory: Option<remembered::Memory>,
    blocked: Option<String>,
    unwatched_screen: Option<latticeui::platform::session::HostSession>,
    hide_into_tray: bool,
    list_width: u32,
    home: Home,
    list_drag: list_drag::ListDrag,
    home_drag: home_drag::HomeDrag,
    hops: hop::Hops,
    idle: notices::Idle,
    sample_icons: SiteImages,
    told_editing: bool,
    system_dark: bool,
    follow_system: bool,
    pub dark: bool,
    pub wide: bool,
    pub scale: f32,
    pub(crate) room: f32,
    compact_settings: bool,
}

impl Desktop {
    pub fn with_shell_host(mut self, host: impl shell_bridge::ShellHost) -> Self {
        let prefs = &mut self.integrations.shell;
        prefs.tray_enabled = false;
        (prefs.autostart_enabled, prefs.start_minimized) = host.startup();
        self.shell_host = Some(Box::new(host));
        self
    }

    pub fn screen_lock_is_unwatched(&self) -> bool {
        self.unwatched_screen.is_some()
    }

    pub fn blocked(dark: bool, reason: impl Into<String>) -> Self {
        Self {
            blocked: Some(reason.into()),
            ..Self::from_logins(dark, Vec::new(), ["Personal", "Work"])
        }
    }

    fn from_logins(dark: bool, logins: Vec<Rc<Login>>, folders: [&'static str; 2]) -> Self {
        let findings_count = logins.iter().filter(|l| l.needs_work).count();
        let mut p = Desktop {
            copy: Default::default(),
            toasts: Default::default(),
            title_bar: TitleBarState::default(),
            window_command: None,
            editor: Default::default(),
            store: Default::default(),
            preferences: Default::default(),
            unlock: Default::default(),
            list: Default::default(),
            passwords: Default::default(),
            bulk: None,
            shift_click: false,
            account_menu: None,
            items: Default::default(),
            menu_serial: 0,
            quick: None,
            quick_host: None,
            page: None,
            closing: false,
            folders,
            pointer_action: false,
            markers_dirty: true,
            flow: Default::default(),
            clear_open: false,
            findings: Default::default(),
            logins: Rc::new(logins),
            findings_count,
            workflows: Default::default(),
            integrations: Default::default(),
            approval: Default::default(),
            shell_host: None,
            memory: None,
            blocked: None,
            unwatched_screen: None,
            hide_into_tray: false,
            list_width: remembered::LIST_WIDTH,
            home: Default::default(),
            list_drag: Default::default(),
            home_drag: Default::default(),
            hops: Default::default(),
            sample_icons: Default::default(),
            idle: Default::default(),
            told_editing: false,
            system_dark: dark,
            follow_system: false,
            dark,
            wide: true,
            scale: 1.,
            room: 1280.,
            compact_settings: false,
        };
        p.refresh_shown();
        p
    }
}
fn focus_account(cx: &mut Context<Msg>, i: usize) {
    cx.focus_item("results", i, &format!("account-{i}"), SEARCH_ID);
}

#[cfg(test)]
mod tests {
    use super::*;
    use input::node;

    #[test]
    fn directional_controls_and_long_duplicate_titles_never_identify_a_row() {
        use latticeui::platform::App;
        let mut p = Desktop::scene(false, true, "list");
        let title = format!("{}\u{202e}<button>", "A".repeat(256));
        for login in Rc::make_mut(&mut p.logins).iter_mut().take(2) {
            let login = Rc::make_mut(login);
            login.title = title.clone();
            login.title_lower = title.to_lowercase();
            login.username.push('\u{2066}');
        }
        p.refresh_shown();
        let style = stylist(
            Stylesheet::parse(
                ".app-chrome,.sidebar,.sr-only,.panel-heading,.vault-list-tools,.security-summary-button,.add-item-menu,.entry-select-box{display:none}.vault-view-header{height:48px}.entry-list{height:320px;display:grid;overflow:auto;--space-3:12px;grid-template-columns:repeat(2,minmax(0,1fr))}.entry-row{display:flex;min-width:0;height:72px;overflow:hidden}.entry-row-main{flex:1;min-width:0;height:40px}",
            ),
            1260.,
            772.,
            false,
        );
        let mut rt = Runtime::new(p, style, latticeui::layout::FixedAdvance);
        start(&mut rt);
        rt.view_mut().update().unwrap();
        let tree = rt.accessibility("Preview", true);
        for (i, user) in [(0, "alex@studio.test"), (1, "alex@home.test")] {
            let n = node(&rt, &format!("account-{i}")).unwrap();
            let label = format!("{}?<button>, {user}?", "A".repeat(256));
            assert_eq!(
                rt.view().doc.element(n).unwrap().get_attr("aria-label"),
                Some(label.as_str())
            );
            assert!(
                tree.nodes
                    .iter()
                    .any(|(_, n)| n.label() == Some(label.as_str()))
            );
        }
        assert!(rt.warnings().is_empty());
        let target = node(&rt, "account-1").unwrap();
        let request =
            |target, action| Event::Access(latticeui::platform::AccessRequest { target, action });
        use latticeui::platform::AccessAction;
        assert!(rt.view().visible_bounds(target).is_some());
        let generation = rt.view().doc.handle(target).unwrap().generation();
        dispatch(&mut rt, &request(generation, AccessAction::ShowContextMenu));
        let menu = rt.program.account_menu.unwrap();
        assert_eq!(menu.index, 1);
        assert!(
            rt.sender()
                .send(Msg::Account(menu.serial, Command::Open))
                .is_ok()
        );
        rt.advance(std::time::Duration::ZERO);
        assert!(!rt.program.detail_open());
        let action = rt
            .accessibility("Preview", true)
            .nodes
            .into_iter()
            .find(|(_, n)| n.label() == Some("Open details"))
            .unwrap()
            .0;
        dispatch(&mut rt, &request(action.0, AccessAction::Click));
        assert_eq!(rt.program.selected_index(), Some(1));
        assert!(rt.program.detail_open());
        assert!(rt.take_clipboard().is_empty());
    }
}
