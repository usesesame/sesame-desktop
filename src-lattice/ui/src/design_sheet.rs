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
        let backup = |name: &str, when: &str| LocalBackup {
            external: false,
            name: name.into(),
            bytes: 48_213,
            modified: 1,
            when: when.into(),
        };
        Ok(Some(Services {
            desktop: DesktopServices {
                breach: BreachSummary {
                    message: "Not checked yet. Only the first five characters of each password's SHA-1 hash leave this device.".into(),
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
                ..Default::default()
            },
            pending: Some(vec![]),
            terminal_requests: vec![],
            backups: Some(vec![
                backup("sesame-backup-2.sesame", "23 Dec 2026, 09:12"),
                backup("sesame-backup-1.sesame", "16 Dec 2026, 09:03"),
            ]),
            verified: None,
            stamp: Stamp { epoch: 3, revision: 0 },
            history: vec![version("item-1", "GitHub", Version::History("v1".into()), None)],
            trash: vec![version("item-9", "Old forum", Version::Trash("v2".into()), Some(workflows::current_unix_secs() - 400_000))],
            excluded: vec!["https://intranet.example".into()],
            alias_domain: String::new(),
            name_site: false,
            provider: None,
            terminals: Vec::new(),
        }))
    }
    fn codes(&mut self, _: Stamp, _: &dyn Fn() -> bool) -> Result<Vec<CurrentCode>, Failure> {
        Ok([(1, "482915"), (4, "073264")]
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
        folders: vec![],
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
                        options: Some(Box::new(LoginOptions {
                            record_id: format!("item-{i}"),
                            issue_kinds: match i {
                                3 => vec!["weak-password"],
                                5 | 7 => vec!["reused-password"],
                                _ => vec![],
                            },
                            password_score: if i == 3 { 1 } else { 4 },
                            has_totp: matches!(i, 1 | 4),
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

fn real_vault(dark: bool, wide: bool) -> Desktop {
    let mut model = Desktop::with_records(dark, catalog(), Shown).unwrap();
    model.wide = wide;
    model.compact_settings = !wide;
    model.store.requires_password = true;
    model.recompute_findings();
    model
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
    let node = input::node(rt, id).unwrap_or_else(|| panic!("no {id}"));
    rt.apply(vec![latticeui::view::Action::Click(node)]);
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
        title: "Fill github.com?".into(),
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

fn settle<M: TextMeasure>(rt: &mut Runtime<Desktop, M>) {
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(3));
        rt.advance(Duration::ZERO);
        rt.view_mut().update().unwrap();
    }
}

const SCENES: &str = "locked blocked setup list detail search empty sort-open authenticator tools tools-passphrase tools-strength activity history trash backups security settings-general settings-security settings-account settings-sync settings-browser settings-extras settings-data settings-about browser-approval demo-select+check-0+check-2 demo-add-item+add-card demo-add-item+add-secure-note demo-filter real-list real-detail real-account-1+edit-login real-account-1+check-breach real-nav-authenticator real-nav-security real-nav-history real-nav-history+nav-activity real-nav-history+nav-backups real-nav-trash real-approval real-quick real-synced real-sync-trouble demo-account-1+copy-password+back demo-add-item+add-login+login-matching";
const SETTINGS: &str = " real-settings-general real-settings-security real-settings-browser real-settings-data real-settings-extras";

fn draw(
    scene: &str,
    dark: bool,
    (w, h): (usize, usize),
    picture: bool,
) -> (Option<Canvas>, Vec<String>) {
    let mut loaded = load();
    if let Some(dir) = std::env::var_os("SESAME_DESIGN_CSS").map(std::path::PathBuf::from) {
        loaded.sheet = Stylesheet::parse(&assets::styles_from(&dir));
    }
    let mut warnings = loaded.sheet.warnings.clone();
    let real = scene.strip_prefix("real-");
    let demo = scene.strip_prefix("demo-");
    let model = match scene {
        _ if real.is_some() => real_vault(dark, w > 960),
        _ if demo.is_some() => Desktop::scene(dark, w > 960, "list"),
        "blocked" => Desktop::blocked(dark, sesame_core::profile_lock::PROFILE_IN_USE),
        _ => Desktop::scene(dark, w > 960, scene),
    };
    let sheet = stylist(loaded.sheet, w as f32, h as f32, dark);
    let mut rt = Runtime::new(model, sheet, loaded.text);
    start(&mut rt);
    if let Some(place) = real.or(demo) {
        visit(&mut rt, place);
    }
    crate::selection::place_markers(&mut rt);
    let canvas = picture.then(|| {
        let mut canvas = Canvas::new(w, h, 1., Rgba::WHITE);
        let _ = rt.view_mut().draw(&mut canvas);
        rt.advance(Duration::from_secs(2));
        crate::selection::place_markers(&mut rt);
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
