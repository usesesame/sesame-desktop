use std::{fs, path::PathBuf};

use sesame_core::{
    api::{self, OpenedVault},
    random_id,
    storage::{
        commit_payload_change, persist_session, remove_pin_for_session,
        rotate_master_password_for_session, write_vault_file, RotationCredentials,
        VAULT_CHANGED_ON_DISK,
    },
    PinWrap, UnlockedVault, VaultFile,
};

const PASSWORD: &str = "fictional shared vault password";
const NEW_PASSWORD: &str = "fictional replacement vault password";

struct Profile {
    directory: PathBuf,
    kit: String,
}

impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

impl Profile {
    fn new() -> Self {
        let directory = std::env::temp_dir().join(format!("sesame-save-conflict-{}", random_id()));
        let (mut opened, kit) =
            api::create_vault(PASSWORD, "Fictional vault").expect("fictional vault");
        opened.file.setup_complete = true;
        let path = directory.join("vault.sesame");
        let mut session = UnlockedVault::from_opened(path, &opened).expect("session");
        persist_session(&mut session).expect("first save");
        Self { directory, kit }
    }

    fn path(&self) -> PathBuf {
        self.directory.join("vault.sesame")
    }

    fn previous(&self) -> PathBuf {
        self.path().with_extension("sesame.prev")
    }

    fn bytes(&self) -> Vec<u8> {
        fs::read(self.path()).expect("vault bytes")
    }

    fn opened(&self) -> OpenedVault {
        let file: VaultFile = serde_json::from_slice(&self.bytes()).expect("vault file");
        api::open_vault_with_password(&file, PASSWORD).expect("opened vault")
    }

    fn unlock(&self) -> UnlockedVault {
        UnlockedVault::from_opened(self.path(), &self.opened()).expect("session")
    }
}

fn rename(session: &mut UnlockedVault, name: &str) -> Result<(), String> {
    let mut payload = session.open_payload()?.clone();
    payload.vault_name = name.to_string();
    commit_payload_change(session, payload)
}

fn fictional_pin(session: &UnlockedVault) -> PinWrap {
    serde_json::from_value(serde_json::json!({
        "kdf": session.kdf,
        "protectedPepper": "fictional",
        "keyWrap": session.key_wrap,
    }))
    .expect("fictional PIN")
}

fn name(session: &UnlockedVault) -> String {
    session.open_payload().expect("payload").vault_name.clone()
}

#[test]
fn a_save_never_replaces_an_edit_from_another_program() {
    let profile = Profile::new();
    let mut first = profile.unlock();
    let mut second = profile.unlock();
    rename(&mut second, "Edited by the second app").expect("second app saves");
    let saved = profile.bytes();
    let previous = fs::read(profile.previous()).ok();
    let before = name(&first);

    assert_eq!(
        rename(&mut first, "Edited by the first app")
            .err()
            .as_deref(),
        Some(VAULT_CHANGED_ON_DISK)
    );

    assert_eq!(profile.bytes(), saved);
    assert_eq!(fs::read(profile.previous()).ok(), previous);
    assert_eq!(name(&first), before);
    let mut reopened = profile.unlock();
    assert_eq!(name(&reopened), "Edited by the second app");
    rename(&mut reopened, "Edited after reopening").expect("saves after reopening");
}

#[test]
fn a_refused_pin_or_password_change_keeps_the_keys_that_open_the_file() {
    let profile = Profile::new();
    let mut first = profile.unlock();
    let mut second = profile.unlock();
    rename(&mut second, "Edited by the second app").expect("second app saves");
    let saved = profile.bytes();
    let key_wrap = serde_json::to_vec(&first.key_wrap).expect("key wrap");

    first.pin_wrap = Some(fictional_pin(&first));
    assert_eq!(
        remove_pin_for_session(&mut first).err().as_deref(),
        Some(VAULT_CHANGED_ON_DISK)
    );
    assert!(first.pin_wrap.is_some());
    let rotation = rotate_master_password_for_session(
        &mut first,
        RotationCredentials {
            current_password: Some(PASSWORD),
            recovery_kit: Some(&profile.kit),
        },
        NEW_PASSWORD,
    );
    assert_eq!(rotation.err().as_deref(), Some(VAULT_CHANGED_ON_DISK));
    assert_eq!(
        serde_json::to_vec(&first.key_wrap).expect("key wrap"),
        key_wrap
    );
    assert_eq!(profile.bytes(), saved);
}

#[test]
fn repeated_saves_and_a_reformatted_file_still_save() {
    let profile = Profile::new();
    let mut session = profile.unlock();
    rename(&mut session, "First edit").expect("first save");
    rename(&mut session, "Second edit").expect("second save");

    let value: serde_json::Value = serde_json::from_slice(&profile.bytes()).expect("json");
    fs::write(
        profile.path(),
        serde_json::to_vec_pretty(&value).expect("spaced json"),
    )
    .expect("reformatted file");
    rename(&mut session, "Third edit").expect("same vault in another layout");
    assert_eq!(name(&profile.unlock()), "Third edit");
}

#[test]
fn a_missing_or_damaged_file_is_written_again() {
    let profile = Profile::new();
    let mut session = profile.unlock();
    fs::remove_file(profile.path()).expect("removed");
    rename(&mut session, "Saved after removal").expect("missing file");

    for damaged in [&b""[..], b"not a vault", br#"{"unrelated":true}"#] {
        fs::write(profile.path(), damaged).expect("damaged file");
        rename(&mut session, "Saved over damage").expect("damaged file");
        assert_eq!(fs::read(profile.previous()).expect("kept copy"), damaged);
        assert_eq!(name(&profile.unlock()), "Saved over damage");
    }
}

#[test]
fn a_file_in_a_newer_format_is_left_alone() {
    let profile = Profile::new();
    let mut session = profile.unlock();
    let newer = br#"{"formatVersion":200,"somethingNew":true}"#;
    fs::write(profile.path(), newer).expect("newer file");
    assert_eq!(
        rename(&mut session, "Refused").err().as_deref(),
        Some(VAULT_CHANGED_ON_DISK)
    );
    assert_eq!(profile.bytes(), newer);
}

#[test]
fn a_vault_put_in_place_from_outside_is_left_alone() {
    let profile = Profile::new();
    let mut session = profile.unlock();
    let (other, _) = api::create_vault(NEW_PASSWORD, "Other vault").expect("other vault");
    write_vault_file(&profile.path(), &other.file).expect("replaced outside this session");
    let saved = profile.bytes();
    assert!(rename(&mut session, "Refused").is_err());
    assert_eq!(profile.bytes(), saved);
}

#[cfg(unix)]
#[test]
fn a_vault_that_cannot_be_read_is_never_replaced() {
    use std::os::unix::fs::PermissionsExt;
    let profile = Profile::new();
    let mut session = profile.unlock();
    let saved = profile.bytes();
    let before = name(&session);
    let mode =
        |bits| fs::set_permissions(profile.path(), fs::Permissions::from_mode(bits)).expect("mode");
    mode(0o000);
    let edit = rename(&mut session, "Written over an unreadable file");
    session.pin_wrap = Some(fictional_pin(&session));
    let pin = remove_pin_for_session(&mut session);
    mode(0o600);
    for refused in [edit, pin] {
        assert!(refused
            .expect_err("refused")
            .contains("could not read the local vault before saving"));
    }
    assert_eq!(profile.bytes(), saved);
    assert_eq!(name(&session), before);
    assert!(session.pin_wrap.is_some());
}
