use super::*;

type Seed = (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
    bool,
    bool,
);

const SEEDS: [Seed; 14] = [
    (
        "Figma",
        "figma.com",
        "alex@studio.test",
        Some("Work"),
        false,
        true,
    ),
    (
        "Google",
        "google.com",
        "alex@home.test",
        Some("Personal"),
        false,
        true,
    ),
    (
        "Harbor Bank",
        "harbor.example",
        "alex@home.test",
        Some("Personal"),
        false,
        false,
    ),
    (
        "Spotify",
        "spotify.com",
        "alex@home.test",
        Some("Personal"),
        false,
        false,
    ),
    (
        "GitHub",
        "github.com",
        "alex-example",
        Some("Personal"),
        false,
        true,
    ),
    (
        "Google",
        "google.com",
        "alex@studio.test",
        Some("Work"),
        false,
        false,
    ),
    (
        "Willow Office",
        "",
        "alex@studio.test",
        Some("Work"),
        false,
        false,
    ),
    (
        "Slack",
        "slack.com",
        "alex@home.test",
        Some("Personal"),
        true,
        false,
    ),
    (
        "Figma",
        "figma.com",
        "alex@home.test",
        Some("Personal"),
        false,
        false,
    ),
    (
        "GitHub",
        "github.com",
        "alex-studio",
        Some("Work"),
        false,
        false,
    ),
    (
        "Linden Library",
        "linden.example",
        "alex-reader",
        Some("Personal"),
        false,
        false,
    ),
    (
        "Orbit Travel",
        "orbit.example",
        "alex@home.test",
        Some("Personal"),
        false,
        false,
    ),
    (
        "Slack",
        "slack.com",
        "alex@studio.test",
        Some("Work"),
        true,
        false,
    ),
    (
        "Studio Wiki",
        "wiki.example",
        "alex@studio.test",
        Some("Work"),
        false,
        false,
    ),
];

const LONG_FIRST: [&str; 20] = [
    "Northwind",
    "Contoso",
    "Fabrikam",
    "Tailspin",
    "Woodgrove",
    "Litware",
    "Adatum",
    "Proseware",
    "Lucerne",
    "Wingtip",
    "Alpine",
    "Coho",
    "Fourth",
    "Humongous",
    "Margie",
    "Relecloud",
    "Trey",
    "Wide World",
    "Blue Yonder",
    "Graphic",
];
const LONG_SECOND: [&str; 20] = [
    "Mail",
    "Bank",
    "Cloud",
    "Air",
    "Library",
    "Forum",
    "Energy",
    "Travel",
    "Games",
    "Studio",
    "Health",
    "Market",
    "Press",
    "Hosting",
    "Insurance",
    "School",
    "Music",
    "Photos",
    "Shop",
    "Notes",
];
const FOLDERS: [&str; 3] = ["Money", "Work", "Home"];
pub const LONG_LIST: usize = 2000;

pub(super) fn seeded() -> Vec<Rc<Login>> {
    SEEDS
        .iter()
        .enumerate()
        .map(
            |(i, (title, site, username, folder, needs_work, favourite))| {
                Rc::new(Login {
                    kind: backend::RecordKind::Login,
                    payload: backend::ItemPayload::Login,
                    options: Some(password_scored(if *needs_work { 1 } else { 4 })),
                    deleted: false,
                    has_password: true,
                    notes: String::new(),
                    tags: Vec::new(),
                    title: title.to_string(),
                    title_lower: title.to_lowercase(),
                    site: site.to_string(),
                    username: username.to_string(),
                    username_lower: username.to_lowercase(),
                    initials: widgets::initials(title),
                    folder: folder.map(Destination::Named),
                    needs_work: *needs_work,
                    favourite: *favourite,
                    used: last_used((i * 5 + 3) % 7, i),
                    changed: ((i * 3 + 1) % 7) as u32,
                    score: if *needs_work {
                        20 + i as u8
                    } else {
                        70 + i as u8
                    },
                    rev: 0,
                    icon: None,
                    icon_generation: 0,
                })
            },
        )
        .collect()
}

fn last_used(rank: usize, place: usize) -> u32 {
    const AGO: [u32; 6] = [777_600, 259_200, 90_000, 18_000, 7_200, 720];
    let now = u32::try_from(crate::workflows::current_unix_secs()).unwrap_or(u32::MAX);
    rank.checked_sub(1)
        .map_or(0, |rank| now - AGO[rank] - 60 * place as u32)
}

fn password_scored(password_score: u8) -> Box<backend::LoginOptions> {
    Box::new(backend::LoginOptions {
        password_score,
        ..Default::default()
    })
}

pub(super) fn fictional_list(count: usize) -> Vec<Rc<Login>> {
    (0..count)
        .map(|i| {
            let first = LONG_FIRST[i % 20];
            let second = LONG_SECOND[(i / 20) % 20];
            let round = i / 400 + 1;
            let slug: String = first
                .chars()
                .chain(second.chars())
                .filter(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
                .to_lowercase();
            let initials: String = [first, second]
                .iter()
                .filter_map(|w| w.chars().next())
                .collect();
            let title = format!("{first} {second} {round}");
            let title_lower = title.to_lowercase();
            let username = format!("user{i:04}");
            let username_lower = username.clone();
            Rc::new(Login {
                kind: backend::RecordKind::Login,
                payload: backend::ItemPayload::Login,
                options: Some(password_scored(if i % 11 == 0 { 1 } else { 4 })),
                deleted: false,
                has_password: true,
                notes: String::new(),
                tags: Vec::new(),
                title,
                title_lower,
                site: format!("{slug}{round}.example"),
                username,
                username_lower,
                initials,
                folder: (i % 3 == 0).then_some(Destination::Named(FOLDERS[i % 9 / 3])),
                needs_work: i % 11 == 0,
                favourite: i % 17 == 0,
                used: ((i * 7919) % 2003) as u32,
                changed: ((i * 104729) % 2011) as u32,
                score: ((i * 37) % 100) as u8,
                rev: 0,
                icon: None,
                icon_generation: 0,
            })
        })
        .collect()
}

pub(super) fn long_list() -> Vec<Rc<Login>> {
    fictional_list(LONG_LIST)
}

impl Desktop {
    pub fn with_site_images(mut self, images: SiteImages) -> Self {
        self.sample_icons = images;
        self.apply_icons();
        self
    }

    pub fn new(dark: bool) -> Desktop {
        Desktop::with_logins(dark, false)
    }

    pub fn with_logins(dark: bool, long: bool) -> Desktop {
        let logins = if long { long_list() } else { seeded() };
        let mut p = Self::from_logins(
            dark,
            logins,
            if long {
                ["Money", "Work"]
            } else {
                ["Personal", "Work"]
            },
        );
        p.recompute_findings();
        p.refresh_shown();
        p
    }

    pub fn overview(dark: bool, wide: bool, count: usize) -> Self {
        let mut p = Self::from_logins(dark, fictional_list(count), ["Money", "Work"]);
        p.wide = wide;
        p.compact_settings = !wide;
        p.page = Some(Page::Vault);
        p
    }

    pub fn with_count(dark: bool, wide: bool, count: usize) -> Self {
        let mut p = Self::overview(dark, wide, count);
        p.list.pinned_list = true;
        p.refresh_shown();
        p.list.selected = p.list.order.keys().first().copied();
        p.list.detail = p.list.selected.is_some();
        p
    }

    pub fn scene(dark: bool, wide: bool, name: &str) -> Desktop {
        let mut p = if name.starts_with("long") {
            Self::overview(dark, wide, LONG_LIST)
        } else {
            Self::new(dark)
        };
        p.recompute_findings();
        p.page = Some(Page::Vault);
        p.wide = wide;
        p.compact_settings = !wide;
        match name {
            "locked" => p.page = None,
            "pin" | "pin-typed" | "pin-long" | "pin-wrong" => {
                p.page = None;
                p.workflows.security_prefs.pin_enabled = true;
                p.workflows.unlock_method = backend::UnlockMethod::Pin;
                match name {
                    "pin-typed" => p.workflows.unlock_pin = Secret::from("271"),
                    "pin-long" => p.workflows.unlock_pin = Secret::from("271828182845"),
                    "pin-wrong" => p.unlock.error = Some("Incorrect PIN. Try again.".into()),
                    _ => {}
                }
            }
            "detail" | "long-detail" => {
                p.list.selected = Some(1);
                p.list.detail = true;
            }
            "search" => p.list.query = "go".into(),
            "empty" => p.list.query = "zzz".into(),
            "sort" => p.list.sort = 2,
            "sort-open" => p.list.menu = Some(VaultMenu::Sort),
            "setup" => return Self::setup(dark),
            "authenticator" => p.page = Some(Page::Authenticator),
            "tools" => p.page = Some(Page::Tools),
            "tools-strength" => {
                p.page = Some(Page::Tools);
                p.workflows.tools.mode = workflows::Tool::Strength;
            }
            "tools-passphrase" => {
                p.page = Some(Page::Tools);
                p.workflows.tools.mode = workflows::Tool::Passphrase;
                p.regenerate_tool_secret();
            }
            "activity" => p.page = Some(Page::Activity),
            "history" => p.page = Some(Page::History),
            "trash" => {
                Rc::make_mut(&mut Rc::make_mut(&mut p.logins)[1]).deleted = true;
                p.page = Some(Page::Trash);
            }
            "backups" => p.page = Some(Page::Backups),
            "security" => p.page = Some(Page::Security),
            "settings" | "settings-general" => p.page = Some(Page::Settings),
            "settings-security" => {
                p.page = Some(Page::Settings);
                p.workflows.settings_tab = workflows::SettingsTab::Security;
            }
            "settings-account" => {
                p.page = Some(Page::Settings);
                p.workflows.settings_tab = workflows::SettingsTab::Account;
            }
            "settings-sync" => {
                p.page = Some(Page::Settings);
                p.workflows.settings_tab = workflows::SettingsTab::Sync;
            }
            "settings-browser" => {
                p.page = Some(Page::Settings);
                p.workflows.settings_tab = workflows::SettingsTab::Browser;
            }
            "settings-extras" => {
                p.page = Some(Page::Settings);
                p.workflows.settings_tab = workflows::SettingsTab::Extras;
            }
            "settings-data" => {
                p.page = Some(Page::Settings);
                p.workflows.settings_tab = workflows::SettingsTab::Data;
                p.preferences.data_tab = true;
            }
            "settings-about" => {
                p.page = Some(Page::Settings);
                p.workflows.settings_tab = workflows::SettingsTab::About;
            }
            "browser-approval" => {
                p.page = Some(Page::Vault);
                p.trigger_sample_browser_approval();
            }
            _ => {}
        }
        p.refresh_shown();
        p
    }
}
