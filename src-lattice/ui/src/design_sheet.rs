use super::*;
use crate::backend::*;
use latticeui::raster::Canvas;
use latticeui::style::value::Rgba;
use std::time::Duration;

struct Shown;

impl RecordVault for Shown {
    fn capabilities(&self) -> VaultCapabilities {
        VaultCapabilities {
            folders: true,
            bulk_and_favourite: true,
            secret_release: true,
            extended_records: true,
            create_notes: true,
            create_items: true,
            lifecycle: true,
        }
    }
    fn services(&self) -> Result<Option<Services>, Failure> {
        let version = |id: &str, title: &str, version, deleted_at| SavedVersion {
            item_id: id.into(),
            kind: Some(RecordKind::Login),
            restored: false,
            removed: false,
            in_trash: false,
            deleted_at,
            version,
            title: title.into(),
            when: "20 Dec 2026, 15:23".into(),
            changed: "Name, website".into(),
        };
        let edited = |id: &str, title: &str, key: &str, changed: &str, when: &str| SavedVersion {
            changed: changed.into(),
            when: when.into(),
            ..version(id, title, Version::History(key.into()), None)
        };
        let backup = |name: &str, when: &str, days: u64| LocalBackup {
            external: false,
            name: name.into(),
            bytes: 48_213,
            modified: u128::from(workflows::current_unix_secs() - days * 86_400 - 60)
                * 1_000_000_000,
            when: when.into(),
        };
        let checked = backend::BackupInfo {
            file: backup("sesame-backup-2.sesame", "23 Dec 2026, 09:12", 2),
            revision: 0,
            logins: 12,
        };
        Ok(Some(Services {
            desktop: DesktopServices {
                breach: BreachSummary {
                    message: "Not checked yet. Your passwords stay on this computer.".into(),
                    ..Default::default()
                },
                browser_ready: true,
                screen_capture: Some(false),
                timeouts: Some((5, 30)),
                pin_enabled: Some(false),
                update_checks: Some(true),
                diagnostics: Some(0),
                two_factor: vec!["item-3".into(), "item-5".into()],
                two_factor_total: 2,
                good_logins: 9,
                row_keys: (0..NAMES.len())
                    .map(|i| (std::sync::Arc::from(format!("item-{i}")), i))
                    .collect(),
                sync: Some(SyncDetails {
                    linked: Some("Home desktop".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            pending: Some(vec![]),
            terminal_requests: vec![],
            backups: Some(vec![
                backup("sesame-backup-2.sesame", "23 Dec 2026, 09:12", 2),
                backup("sesame-backup-1.sesame", "16 Dec 2026, 09:03", 9),
                backup("sesame-backup-0.sesame", "9 Dec 2026, 18:40", 16),
            ]),
            verified: Some(checked),
            stamp: Stamp {
                epoch: 3,
                revision: 0,
            },
            history: vec![
                edited(
                    "item-1",
                    "GitHub",
                    "v1",
                    "Username, password",
                    "20 Dec 2026, 15:23",
                ),
                edited("item-9", "Spotify", "v3", "Password", "18 Dec 2026, 09:10"),
                edited(
                    "item-4",
                    "Harbor Bank",
                    "v4",
                    "Password, 2FA code",
                    "12 Dec 2026, 20:41",
                ),
                edited("item-6", "Orbit Travel", "v5", "Notes", "2 Dec 2026, 11:05"),
            ],
            trash: [
                (RecordKind::Login, 3, "22 Dec 2026, 18:04"),
                (RecordKind::Card, 11, "14 Dec 2026, 10:31"),
                (RecordKind::Login, 19, "6 Dec 2026, 21:12"),
                (RecordKind::SecureNote, 26, "29 Nov 2026, 08:47"),
            ]
            .iter()
            .enumerate()
            .map(|(i, &(kind, days, when))| {
                let deleted = workflows::current_unix_secs() - days * 86_400 - 60;
                let id = Version::Trash(format!("t{i}"));
                SavedVersion {
                    kind: Some(kind),
                    in_trash: true,
                    when: when.into(),
                    ..version(&format!("gone-{i}"), kind.label(), id, Some(deleted))
                }
            })
            .collect(),
            excluded: vec!["https://intranet.example".into()],
            alias_domain: String::new(),
            name_site: false,
            provider: None,
            terminals: Vec::new(),
        }))
    }
    fn codes(&mut self, _: Stamp, _: &dyn Fn() -> bool) -> Result<Vec<CurrentCode>, Failure> {
        Ok([
            (0, "318447"),
            (1, "482915"),
            (2, "906121"),
            (4, "073264"),
            (6, "551830"),
            (9, "264709"),
        ]
        .map(|(i, value)| CurrentCode {
            id: format!("item-{i}"),
            title: NAMES[i].0.into(),
            site: NAMES[i].1.into(),
            value: value.into(),
            period: 30,
            expires_at: workflows::current_unix_secs() + 22,
        })
        .into())
    }
    fn preview(
        &mut self,
        _: Stamp,
        version: Version,
        _: &dyn Fn() -> bool,
    ) -> Result<backend::Preview, Failure> {
        Ok(backend::Preview {
            title: match version {
                Version::History(_) => "GitHub",
                _ => "Old forum",
            }
            .into(),
            detail: "alex@old.test".into(),
        })
    }
    fn activity(
        &mut self,
        _: Stamp,
        query: ActivityQuery,
        _: &dyn Fn() -> bool,
    ) -> Result<ActivityPage, Failure> {
        let row = |seq, day: &str, time: &str, before: &str, title: &str, after: Option<&str>| {
            ActivityRow {
                seq,
                day: day.into(),
                date: "23 December".into(),
                time: time.into(),
                before: before.into(),
                title: title.into(),
                after: after.map(Into::into),
                note: String::new(),
                refused: false,
                item: None,
            }
        };
        let of_item = query.item.is_some();
        let mut rows = vec![
            row(
                3,
                "Today",
                "14:02",
                "Filled ",
                "GitHub",
                Some(" in Firefox"),
            ),
            row(
                2,
                "Today",
                "09:41",
                "Copied the password for ",
                "Harbor Bank",
                Some(""),
            ),
            row(1, "Yesterday", "18:20", "Changed ", "Spotify", Some("")),
            row(
                0,
                "Yesterday",
                "18:02",
                "Filled ",
                "Orbit Travel",
                Some(" in Firefox"),
            ),
            row(
                4,
                "Yesterday",
                "08:15",
                "Copied the code for ",
                "Google",
                Some(""),
            ),
        ];
        if of_item {
            rows.truncate(1);
        }
        Ok(ActivityPage {
            query,
            since: None,
            total: rows.len() as u32,
            rows,
            notice: None,
            retention_days: 90,
        })
    }
    fn save(
        &mut self,
        _: Draft<String, String>,
        _: Option<latticeui::secret::Secret>,
        _: &dyn Fn() -> bool,
    ) -> Result<Record, Failure> {
        Err(Failure::Unsupported)
    }
    fn search(&mut self, _: &str) -> Result<Vec<String>, Failure> {
        Ok(vec![])
    }
    fn refresh(&mut self) -> Result<Snapshot, Failure> {
        Ok(catalog())
    }
    fn lock(&mut self) {}
}

struct Shell;

impl crate::shell_bridge::ShellHost for Shell {
    fn capabilities(&self) -> latticeui::platform::shell::ShellCapabilities {
        latticeui::platform::shell::ShellCapabilities {
            autostart: true,
            system_tray: true,
            global_shortcuts: true,
            ..latticeui::platform::shell::capabilities()
        }
    }
    fn registers_in_background(&self) -> bool {
        true
    }
    fn open_external_url(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn set_autostart(&mut self, _: bool, _: bool) -> Result<(), String> {
        Ok(())
    }
    fn apply_quick_access_shortcut(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

const NAMES: [(&str, &str); 12] = [
    ("Figma", "figma.com"),
    ("GitHub", "github.com"),
    ("Google", "google.com"),
    ("Slack", "slack.com"),
    ("Harbor Bank", "harbor.example"),
    ("Linden Library", "linden.example"),
    ("Orbit Travel", "orbit.example"),
    ("Studio Wiki", "wiki.example"),
    ("Willow Office", ""),
    ("Spotify", "spotify.com"),
    (
        "Northwind Energy and Water Customer Portal",
        "northwind.example",
    ),
    ("Maple Clinic", "maple.example"),
];

fn catalog() -> Snapshot {
    Snapshot {
        folders: [("home", "Personal"), ("work", "Work")]
            .map(|(id, name)| Folder {
                id: id.into(),
                name: name.into(),
            })
            .into(),
        records: NAMES
            .iter()
            .enumerate()
            .map(|(i, (name, site))| Record {
                id: format!("item-{i}"),
                row: Row {
                    has_password: true,
                    fields: Fields {
                        name: name.to_string(),
                        website: site.to_string(),
                        username: "alex@home.test".into(),
                        folder: Some(if i % 5 < 3 { "home" } else { "work" }.into()),
                        options: Some(Box::new(LoginOptions {
                            record_id: format!("item-{i}"),
                            issue_kinds: match i {
                                3 => vec!["weak-password"],
                                5 | 7 => vec!["reused-password"],
                                _ => vec![],
                            },
                            password_score: if i == 3 { 1 } else { 4 },
                            has_totp: matches!(i, 0 | 1 | 2 | 4 | 6 | 9),
                            ..Default::default()
                        })),
                        notes: if i == 1 {
                            "Backup codes are in the blue folder.".into()
                        } else {
                            String::new()
                        },
                        ..Default::default()
                    },
                    revision: 0,
                    favourite: i < 2,
                },
            })
            .collect(),
    }
}

pub(super) fn real_vault(dark: bool, wide: bool) -> Desktop {
    let mut model = Desktop::with_records(dark, catalog(), Shown)
        .unwrap()
        .with_shell_host(Shell);
    model.integrations.shell.tray_enabled = true;
    model.wide = wide;
    model.compact_settings = !wide;
    model.store.requires_password = true;
    model.store.supports_notes = true;
    model.recompute_findings();
    model
}

const TOWNS: [&str; 16] = [
    "Alder", "Birch", "Cedar", "Dune", "Elm", "Fern", "Grove", "Heath", "Iris", "Juniper", "Kelp",
    "Lark", "Moss", "Nettle", "Oak", "Pine",
];
const TRADES: [&str; 4] = ["Bank", "Books", "Travel", "Garden Club Members"];

fn fill_busy<M: TextMeasure>(rt: &mut Runtime<Desktop, M>) {
    let named = |index: usize| {
        let (town, trade) = (TOWNS[index % 16], TRADES[index / 16]);
        let site = format!("{}-{}.example", town.to_lowercase(), index / 16);
        (format!("{town} {trade}"), site)
    };
    let logins = (0..64).map(|index| {
        let (title, site) = named(index);
        let issues = [
            ("weak-password", index % 9 == 2),
            ("reused-password", index % 5 == 2),
            ("old-password", index % 3 == 0),
            ("duplicate", index % 16 == 4),
            ("url", index % 21 == 7),
            ("totp", index % 8 != 1),
            ("recovery", index % 7 != 1),
        ];
        Rc::new(Login {
            initials: title.chars().take(1).collect(),
            title,
            username: ["alex@home.test", "alex", "alex.meadow@studio.test"][index % 3].into(),
            site: if index % 21 == 7 { String::new() } else { site },
            has_password: true,
            kind: RecordKind::Login,
            options: Some(Box::new(LoginOptions {
                record_id: format!("item-{index}"),
                issue_kinds: issues
                    .into_iter()
                    .filter_map(|(kind, found)| found.then_some(kind))
                    .collect(),
                ..Default::default()
            })),
            ..Default::default()
        })
    });
    rt.program.logins = Rc::new(logins.collect());
    let data = rt.program.store.connected.data.as_mut().unwrap();
    let desktop = &mut data.desktop;
    desktop.row_keys = (0..64)
        .map(|index| (format!("item-{index}").into(), index))
        .collect();
    desktop.good_logins = rt
        .program
        .logins
        .iter()
        .filter(|login| login.options.as_ref().unwrap().issue_kinds.is_empty())
        .count();
    desktop.breach = BreachSummary {
        finished: true,
        message: "2 passwords appear in known breaches. Replace these first.".into(),
        findings: vec![("item-12".into(), 4), ("item-31".into(), 1)],
        ..Default::default()
    };
    desktop.two_factor = (0..64)
        .step_by(6)
        .map(|index| format!("item-{index}"))
        .collect();
    desktop.duplicates = [[4, 20], [36, 52]]
        .map(|pair| {
            pair.map(|index| DuplicateLogin {
                id: format!("item-{index}"),
                title: named(index).0,
                site: named(index).1,
                username: "alex".into(),
                reason: "",
            })
            .into()
        })
        .into();
    rt.program.recompute_findings();
    rt.program.refresh_shown();
}

fn visit<M: TextMeasure>(rt: &mut Runtime<Desktop, M>, place: &str) {
    if let Some(tab) = place.strip_prefix("settings-") {
        press(rt, "nav-settings");
        press(rt, &format!("settings-tab-{tab}"));
    } else if place == "detail" {
        press(rt, "account-1");
    } else if place != "list" {
        for id in place.split('+') {
            match id {
                "approval" => {
                    announce(rt, approval::Event::Focus(true));
                    announce(rt, approval::Event::Show(fill_request()));
                }
                "new-passkey" => {
                    announce(rt, approval::Event::Focus(true));
                    announce(rt, approval::Event::Show(passkey_request(true)));
                }
                "passkey-sign-in" => {
                    announce(rt, approval::Event::Focus(true));
                    announce(rt, approval::Event::Show(passkey_request(false)));
                }
                "passkey" => {
                    let logins = Rc::make_mut(&mut rt.program.logins);
                    let login = Rc::make_mut(&mut logins[1]);
                    login.options.get_or_insert_default().passkeys =
                        ["github.com", "id.github.com"]
                            .map(|site| backend::LoginPasskey {
                                site: site.into(),
                                username: "alex".into(),
                                created: "28 May 2026".into(),
                            })
                            .into();
                }
                "synced" => announce(rt, sync_headline("Up to date", SyncTone::Fine)),
                "sync-trouble" => announce(
                    rt,
                    sync_headline("Payment did not go through", SyncTone::Trouble),
                ),
                "quick" => {
                    rt.sender().send(Msg::OpenQuick).unwrap();
                    settle(rt);
                }
                id => press(rt, id),
            }
        }
    }
}

fn press<M: TextMeasure>(rt: &mut Runtime<Desktop, M>, id: &str) {
    rt.view_mut().update().unwrap();
    if input::node(rt, id).is_none()
        && let Some(at) = workflows::SettingsTab::ALL
            .iter()
            .position(|tab| tab.id() == id)
    {
        press(rt, "settings-picker");
        return press(rt, &format!("settings-picker-option-{at}"));
    }
    let node = input::node(rt, id).unwrap_or_else(|| panic!("no {id}"));
    let middle = rt
        .view()
        .visible_bounds(node)
        .map(|area| (area.x + area.width / 2., area.y + area.height / 2.))
        .filter(|&(x, y)| {
            let view = rt.view();
            view.hit_test(x, y)
                .is_some_and(|hit| hit == node || view.doc.ancestors(hit).any(|up| up == node))
        });
    match middle {
        Some((x, y)) => {
            crate::dispatch(rt, &Event::PointerMoved { x, y });
            for pressed in [true, false] {
                crate::dispatch(
                    rt,
                    &Event::PointerButton {
                        button: latticeui::platform::Button::Left,
                        pressed,
                    },
                );
            }
            crate::dispatch(rt, &Event::PointerLeft);
        }
        None => {
            rt.apply(vec![latticeui::view::Action::Click(node)]);
        }
    }
    settle(rt);
}

fn announce<M: TextMeasure>(rt: &mut Runtime<Desktop, M>, event: approval::Event) {
    rt.sender().send(Msg::Live(event)).unwrap();
    settle(rt);
}

fn sync_headline(label: &str, tone: SyncTone) -> approval::Event {
    approval::Event::Sync(
        3,
        Box::new(SyncDetails {
            linked: Some("Desk".into()),
            enrolled: true,
            holds_records: true,
            revision: 4,
            headline: Some(SyncHeadline {
                label: format!("Synced vault · {label}"),
                needs_attention: tone == SyncTone::Trouble,
                tone,
            }),
            ..Default::default()
        }),
    )
}

fn fill_request() -> std::sync::Arc<approval::Offer> {
    let login = |account: &str, note: &str| approval::Choice {
        kind: backend::RecordKind::Login,
        label: "GitHub".into(),
        detail: account.into(),
        note: note.into(),
        action: "Fill login",
    };
    std::sync::Arc::new(approval::Offer {
        id: 1,
        title: "Fill a login?".into(),
        detail: String::new(),
        origin: "https://github.com".into(),
        caution: String::new(),
        choices: vec![
            login(
                "alex@home.test",
                "Filled here 12 times, last on 23 Dec 2026",
            ),
            login("alex@studio.test", ""),
        ],
        entry: None,
        extra: None,
        ends: Some(std::time::Instant::now() + Duration::from_secs(52)),
        proof: false,
        sync: false,
        decline: "Decline",
        display: None,
        remember: None,
        active: true.into(),
        reply: std::sync::mpsc::sync_channel(1).0,
    })
}

fn passkey_request(creating: bool) -> std::sync::Arc<approval::Offer> {
    let login = |label: &str, account: &str| approval::Choice {
        kind: backend::RecordKind::Login,
        label: label.into(),
        detail: account.into(),
        note: String::new(),
        action: if creating {
            "Create passkey"
        } else {
            "Sign in"
        },
    };
    let mut choices = vec![login("GitHub", "alex@home.test")];
    if creating {
        choices.push(login("New login", "alex@home.test"));
    } else {
        choices[0].note = "Created 30 Dec 2026, 14:32".into();
        let mut older = login("GitHub", "alex@home.test");
        older.note = "Created 28 May 2026, 09:05".into();
        choices.push(older);
    }
    std::sync::Arc::new(approval::Offer {
        id: 1,
        title: if creating {
            "Create a passkey for github.com?"
        } else {
            "Sign in to github.com?"
        }
        .into(),
        detail: if creating {
            "Sesame saves the passkey in the login you choose."
        } else {
            "Sesame signs in with your passkey."
        }
        .into(),
        origin: "https://github.com".into(),
        caution: String::new(),
        choices,
        entry: None,
        extra: None,
        ends: Some(std::time::Instant::now() + Duration::from_secs(29)),
        proof: creating,
        sync: false,
        decline: "Not now",
        display: None,
        remember: None,
        active: true.into(),
        reply: std::sync::mpsc::sync_channel(1).0,
    })
}

fn settle<M: TextMeasure>(rt: &mut Runtime<Desktop, M>) {
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(3));
        rt.advance(Duration::ZERO);
        rt.view_mut().update().unwrap();
    }
}

const SCENES: &str = "locked blocked setup list detail search empty sort-open authenticator tools tools-passphrase tools-strength activity history trash backups security settings-general settings-security settings-account settings-sync settings-browser settings-extras settings-data settings-about browser-approval demo-select+check-0+check-2 demo-select+check-0+move demo-add-item+add-card demo-add-item+add-secure-note demo-filter real-list real-detail real-account-1+edit-login real-account-1+check-breach real-nav-authenticator real-nav-security busy-nav-security busy-nav-security+show-duplicates real-nav-history real-nav-history+nav-activity real-nav-backups real-nav-trash real-approval real-new-passkey real-passkey-sign-in real-quick real-synced real-sync-trouble real-nav-settings+settings-tab-sync+sync-create demo-account-1+copy-password+back demo-add-item+add-login+login-matching real-passkey+account-1 real-passkey+nav-settings+settings-tab-data+export-file-1";
const SETTINGS: &str = " real-settings-general real-settings-security real-settings-browser real-settings-data real-settings-extras";

fn draw(
    scene: &str,
    dark: bool,
    (w, h): (usize, usize),
    picture: bool,
) -> (Option<Canvas>, Vec<String>) {
    workflows::HELD_CLOCK.set(None);
    workflows::HELD_CLOCK.set(Some(workflows::current_unix_secs()));
    let mut loaded = load();
    if let Some(dir) = std::env::var_os("SESAME_DESIGN_CSS").map(std::path::PathBuf::from) {
        loaded.sheet = Stylesheet::parse(&assets::styles_from(&dir));
    }
    let mut warnings = loaded.sheet.warnings.clone();
    let real = scene.strip_prefix("real-");
    let demo = scene.strip_prefix("demo-");
    let busy = scene.strip_prefix("busy-");
    let mut model = match scene {
        _ if real.is_some() || busy.is_some() => real_vault(dark, w > 960),
        _ if demo.is_some() => Desktop::scene(dark, w > 960, "list"),
        "blocked" => Desktop::blocked(dark, sesame_core::profile_lock::PROFILE_IN_USE),
        _ => Desktop::scene(dark, w > 960, scene),
    };
    let sheet = stylist(loaded.sheet, w as f32, h as f32, dark);
    model.scale = crate::program::interface_scale(w as f32, h as f32);
    model.room = w as f32 / model.scale;
    let mut rt = Runtime::new(model, sheet, loaded.text);
    start(&mut rt);
    if busy.is_some() {
        fill_busy(&mut rt);
    }
    if let Some(place) = real.or(demo).or(busy) {
        visit(&mut rt, place);
    }
    crate::selection::place_markers(&mut rt);
    let canvas = picture.then(|| {
        let mut canvas = Canvas::new(w, h, 1., Rgba::WHITE);
        let _ = rt.view_mut().draw(&mut canvas);
        rt.advance(Duration::from_secs(2));
        crate::selection::place_markers(&mut rt);
        rt.view_mut().update().unwrap();
        rt.advance(Duration::from_secs(2));
        let _ = rt.view_mut().draw(&mut canvas);
        canvas
    });
    rt.view_mut().update().unwrap();
    warnings.extend(rt.view().frame().unwrap().warnings.iter().cloned());
    (canvas, warnings)
}

fn save(canvas: &Canvas, (w, h): (usize, usize), path: &std::path::Path) {
    let mut bytes = format!("P6\n{w} {h}\n255\n").into_bytes();
    for y in 0..h {
        for x in 0..w {
            let [r, g, b, _] = canvas.pixel(x, y);
            bytes.extend_from_slice(&[r, g, b]);
        }
    }
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn design_sheet_draws_every_screen_without_a_style_warning() {
    let chosen = |name: &str| std::env::var(name).ok();
    let out = chosen("SESAME_DESIGN_OUT").map(std::path::PathBuf::from);
    let sizes = match chosen("SESAME_DESIGN_SIZE") {
        Some(size) => {
            let (w, h) = size.split_once('x').unwrap();
            vec![(w.parse().unwrap(), h.parse().unwrap())]
        }
        None => vec![(1120, 720), (390, 720)],
    };
    if let Some(out) = &out {
        std::fs::create_dir_all(out).unwrap();
    }
    let mut jobs = Vec::new();
    for size in sizes {
        let scenes = chosen("SESAME_DESIGN_SCENES").unwrap_or_else(|| match size.0 {
            961.. => SCENES.to_owned() + SETTINGS,
            _ => SCENES.into(),
        });
        for scene in scenes.split_whitespace() {
            let themes = [false, true].into_iter();
            let wanted = themes.filter(|dark| out.is_some() || *dark == (size.0 < 961));
            jobs.extend(wanted.map(|dark| (scene.to_owned(), dark, size)));
        }
    }
    std::thread::scope(|scope| {
        for part in jobs.chunks(jobs.len().div_ceil(4)) {
            let out = &out;
            scope.spawn(move || {
                for (scene, dark, size) in part {
                    let (canvas, warnings) = draw(scene, *dark, *size, out.is_some());
                    assert!(warnings.is_empty(), "{scene} {size:?}: {warnings:?}");
                    if let (Some(out), Some(canvas)) = (out, canvas) {
                        let theme = if *dark { "dark" } else { "light" };
                        save(
                            &canvas,
                            *size,
                            &out.join(format!("{scene}-{}-{theme}.ppm", size.0)),
                        );
                    }
                }
            });
        }
    });
}
