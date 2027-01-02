use super::{AppPaths, NOT_APART, create_profile};
use sesame_app::carried_preferences::{CARRIED_PREFERENCES_FILE, CarriedPreferences};
use sesame_app::vault::random_id;
use sesame_core::generator::{PasswordStyle, generate_password};
use sesame_core::{Folder, TaggedItem, UnlockedVault, VaultEntry, VaultPayload, VaultResult};

pub(super) const PASSWORD: &str = "open sesame demo";
pub(super) const HINT: &str = "The demo password is \u{201c}open sesame demo\u{201d}. Use made-up data, and close the window to remove this vault.";

const DAY: u64 = 86_400;
const PERSONAL: &str = "personal";
const WORK: &str = "work";

type Sample = (&'static str, &'static str, &'static str, &'static str, u64);

const LOGINS: [Sample; 14] = [
    ("Figma", "figma.com", "alex@studio.test", WORK, 72 * 60),
    ("Google", "google.com", "alex@home.test", PERSONAL, 25 * 60),
    (
        "Harbor Bank",
        "harbor.example",
        "alex@home.test",
        PERSONAL,
        14,
    ),
    ("Spotify", "spotify.com", "alex@home.test", PERSONAL, 5 * 60),
    ("GitHub", "github.com", "alex-example", PERSONAL, 3 * 60),
    ("Google", "google.com", "alex@studio.test", WORK, 48 * 60),
    ("Willow Office", "", "alex@studio.test", WORK, 126),
    ("Slack", "slack.com", "alex@home.test", PERSONAL, 90 * 60),
    ("Figma", "figma.com", "alex@home.test", PERSONAL, 96 * 60),
    ("GitHub", "github.com", "alex-studio", WORK, 21),
    (
        "Linden Library",
        "linden.example",
        "alex-reader",
        PERSONAL,
        200 * 60,
    ),
    (
        "Orbit Travel",
        "orbit.example",
        "alex@home.test",
        PERSONAL,
        216 * 60,
    ),
    ("Slack", "slack.com", "alex@studio.test", WORK, 6 * 60),
    ("Studio Wiki", "wiki.example", "alex@studio.test", WORK, 133),
];
const FAVOURITES: [usize; 3] = [0, 1, 4];
const WITHOUT_CODES: [usize; 2] = [5, 9];
const WEAK: [usize; 2] = [7, 12];

pub(super) struct Demo {
    pub paths: AppPaths,
}

impl Drop for Demo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.paths.data_dir());
    }
}

impl Demo {
    pub fn open() -> Result<Self, String> {
        let folder = std::env::temp_dir().join(format!("sesame-demo-{}", random_id()));
        let paths = AppPaths::from_data_dir(folder);
        if !paths.is_apart_from_the_installed_profile() {
            return Err(NOT_APART.into());
        }
        create_profile(paths.data_dir())?;
        let demo = Self { paths };
        demo.fill()?;
        Ok(demo)
    }

    fn fill(&self) -> VaultResult<()> {
        CarriedPreferences {
            sync_notice_seen: true,
            ..Default::default()
        }
        .write_at(&self.paths.data_dir().join(CARRIED_PREFERENCES_FILE))?;
        let (opened, _) = sesame_core::api::create_vault(PASSWORD, "Demo vault")?;
        let mut vault = UnlockedVault::from_opened(self.paths.vault_path(), &opened)?;
        vault.setup_complete = true;
        let mut items = vault.open_payload()?.clone();
        add_samples(&mut items, sesame_core::unix_timestamp())?;
        sesame_core::commit_payload_change(&mut vault, items)
    }
}

fn login(sample: &Sample, length: u16, now: u64) -> VaultResult<VaultEntry> {
    let &(title, site, username, folder, minutes_ago) = sample;
    let mut entry = VaultEntry::default();
    entry.id = random_id();
    entry.title = title.into();
    entry.url = if site.is_empty() {
        String::new()
    } else {
        format!("https://{site}")
    };
    entry.username = username.into();
    entry.password = generate_password(PasswordStyle::Characters(length))?.to_string();
    entry.folder_id = Some(folder.into());
    entry.last_used_at = Some(now - minutes_ago * 60);
    entry.recovery_not_applicable = true;
    entry.created_at = now - 40 * DAY;
    entry.updated_at = now - 9 * DAY;
    entry.password_updated_at = now - 9 * DAY;
    entry.revision = 1;
    Ok(entry)
}

fn code_secret() -> VaultResult<String> {
    let mut letters = [0; 32];
    sesame_core::fill_secret(&mut letters)?;
    Ok(letters
        .map(|byte| char::from(b'A' + byte % 26))
        .iter()
        .collect())
}

fn add_samples(items: &mut VaultPayload, now: u64) -> VaultResult<()> {
    items.folders = [(PERSONAL, "Personal"), (WORK, "Work")]
        .map(|(id, name)| Folder {
            id: id.into(),
            name: name.into(),
        })
        .into();
    for (index, sample) in LOGINS.iter().enumerate() {
        let length = if WEAK.contains(&index) { 6 } else { 20 };
        let mut entry = login(sample, length, now)?;
        entry.favourite = FAVOURITES.contains(&index);
        if !WITHOUT_CODES.contains(&index) {
            entry.totp = Some(code_secret()?);
        }
        items.entries.push(entry);
    }
    let mut older = items.entries[0].clone();
    older.username = "alex@old.test".into();
    older.password = generate_password(PasswordStyle::Characters(16))?.to_string();
    sesame_core::capture_history(items, TaggedItem::Login(older));
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_vault_opens_with_the_password_it_shows() {
        let demo = Demo::open().unwrap();
        let saved = std::fs::read(demo.paths.vault_path()).unwrap();
        let opened = sesame_core::api::open_vault_bytes(&saved, PASSWORD).unwrap();
        assert!(HINT.contains(PASSWORD));
        assert!(opened.file.setup_complete);
        assert_eq!(opened.payload.entries.len(), LOGINS.len());
        assert_eq!(opened.payload.history.len(), 1);
    }

    #[test]
    fn each_demo_has_its_own_folder_and_takes_only_that_one_away() {
        let first = Demo::open().unwrap();
        let second = Demo::open().unwrap();
        let folder = first.paths.data_dir().to_owned();
        assert!(first.paths.is_apart_from_the_installed_profile());
        drop(first);
        assert!(!folder.exists());
        assert!(second.paths.vault_path().is_file());
    }

    #[test]
    fn only_the_two_slack_logins_have_a_weak_password() {
        let mut items = VaultPayload::default();
        add_samples(&mut items, sesame_core::unix_timestamp()).unwrap();
        let weak: Vec<_> = items
            .entries
            .iter()
            .filter(|entry| {
                sesame_core::password_analysis::analyse_password(entry, false).has("weak-password")
            })
            .map(|entry| entry.title.as_str())
            .collect();
        assert_eq!(weak, ["Slack", "Slack"]);
    }

    #[test]
    fn two_demos_share_no_password_and_no_code_secret() {
        let secrets = || {
            let mut items = VaultPayload::default();
            add_samples(&mut items, sesame_core::unix_timestamp()).unwrap();
            let TaggedItem::Login(older) = &items.history[0].item else {
                panic!("the older version is a login");
            };
            items
                .entries
                .iter()
                .chain([older])
                .flat_map(|entry| [Some(entry.password.clone()), entry.totp.clone()])
                .flatten()
                .collect::<Vec<_>>()
        };
        let first = secrets();
        assert!(secrets().iter().all(|secret| !first.contains(secret)));
    }
}
