use crate::release::ReleasePresence;
use crate::vault::{UnlockedVault, VaultResult, VaultState};

pub fn require_release_presence(state: &VaultState, presence: &ReleasePresence) -> VaultResult<()> {
    presence.require(state.session_epoch())
}

pub fn require_secret_read_presence(
    state: &VaultState,
    presence: &ReleasePresence,
) -> VaultResult<()> {
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    let session = session.as_ref().ok_or("Unlock your vault first.")?;
    require_secret_read_presence_in_session(state, session, presence)
}

pub fn require_secret_read_presence_in_session(
    state: &VaultState,
    _session: &UnlockedVault,
    presence: &ReleasePresence,
) -> VaultResult<()> {
    presence.require_everyday_release(state.session_epoch(), state.lock_generation())
}

pub fn check_secret_read_presence(
    state: &VaultState,
    presence: &ReleasePresence,
) -> VaultResult<()> {
    let session = state
        .session
        .lock()
        .map_err(|_| "Sesame could not read the vault session.".to_string())?;
    if session.is_none() {
        return Err("Unlock your vault first.".into());
    }
    presence.check_everyday_release(state.session_epoch(), state.lock_generation())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::backups::{
        export_backup_in_state, export_recovery_kit_in_state, export_vault_csv_in_state,
        export_vault_json_in_state, restore_backup_in_state,
    };
    use crate::application::file_choices::{FilePurpose, FileSelectionState};
    use crate::application::logins::{record_item_use_in_state, reveal_login_secret_in_state};
    use crate::application::quick_access::quick_access_field_in_state;
    use crate::application::record_writes::set_secure_note_lock_in_state;
    use crate::application::recovery_replacement::{
        begin_recovery_replacement_completion_in_state, begin_recovery_replacement_request_in_state,
    };
    use crate::application::release_record::{
        clear_release_record_in_state, set_release_record_retention_in_state,
    };
    use crate::application::reveal::{
        item_field_in_state, terminal_item_field_in_state, TerminalField,
    };
    use crate::application::tests::FakeEffects;
    use crate::release::{PRESENCE_REQUIRED, SECRET_BURST_SHORT_LIMIT};
    use crate::test_support::TestVault;
    use crate::vault::{RestoreBackupRequest, SecureNote};

    #[test]
    fn high_impact_actions_still_require_presence_when_strict_mode_is_off() {
        let vault = TestVault::with_login("login-a", "https://northwind.example");
        vault.seed(|payload| {
            let mut note = SecureNote::default();
            note.id = "locked-note".to_string();
            note.title = "Fictional locked note".to_string();
            note.content = "fictional-locked-body".to_string();
            note.locked = true;
            payload.secure_notes.push(note);
        });
        let presence = ReleasePresence::default();
        assert!(!presence.strict_secret_presence());
        let effects = FakeEffects::new(vault.path().to_path_buf());
        let selection = FileSelectionState::default();

        assert_eq!(
            export_backup_in_state(&vault.state, &presence, &effects, &selection, None, None),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(
            export_vault_csv_in_state(&vault.state, &presence, &selection, None, None),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(
            export_vault_json_in_state(&vault.state, &presence, &selection, None, None),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(
            export_recovery_kit_in_state(
                &vault.state,
                &presence,
                &selection,
                "FICTIONAL-KIT".to_string(),
                None,
                None
            ),
            Err(PRESENCE_REQUIRED.to_string())
        );
        let restore_token = selection
            .issue(FilePurpose::BackupRead, vault.path().to_path_buf())
            .expect("restore token");
        assert_eq!(
            restore_backup_in_state(
                &vault.state,
                &presence,
                &effects,
                &selection,
                RestoreBackupRequest {
                    source: None,
                    token: Some(restore_token),
                    secret: "fictional master password".to_string(),
                    confirm_older: false,
                }
            )
            .map(|_| ()),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(
            begin_recovery_replacement_request_in_state(&vault.state, &presence, &effects)
                .map(|_| ()),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(
            begin_recovery_replacement_completion_in_state(&vault.state, &presence, &effects),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(
            clear_release_record_in_state(&vault.state, &presence).map(|_| ()),
            Err(PRESENCE_REQUIRED.to_string())
        );
        vault.state.release_record.set_retention_days(180);
        assert_eq!(
            set_release_record_retention_in_state(&vault.state, &presence, 30).map(|_| ()),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(
            item_field_in_state(
                &vault.state,
                &presence,
                "locked-note",
                "secure_note",
                "content"
            )
            .map(|value| value.to_string()),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(
            set_secure_note_lock_in_state("locked-note", false, &vault.state, &presence)
                .map(|_| ()),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(
            terminal_item_field_in_state(
                &vault.state,
                &presence,
                TerminalField {
                    epoch: vault.state.session_epoch(),
                    source: "terminal",
                    id: "login-a",
                    kind: "login",
                    field: "password",
                },
                &|_| true
            )
            .map(|_| ()),
            Err(PRESENCE_REQUIRED.to_string())
        );
    }

    #[test]
    fn mixed_everyday_reads_share_the_burst_guard_and_item_writes_cannot_reset_it() {
        let vault = TestVault::with_login("login-a", "https://northwind.example");
        let presence = ReleasePresence::default();

        for i in 0..SECRET_BURST_SHORT_LIMIT {
            match i % 3 {
                0 => {
                    reveal_login_secret_in_state(&vault.state, &presence, "login-a")
                        .expect("reveal within burst");
                }
                1 => {
                    item_field_in_state(&vault.state, &presence, "login-a", "login", "password")
                        .expect("item field within burst");
                }
                _ => {
                    quick_access_field_in_state(&vault.state, &presence, "login-a", "password")
                        .expect("quick access within burst");
                }
            }
            record_item_use_in_state(&vault.state, "login-a").expect("epoch advanced");
        }

        assert_eq!(
            check_secret_read_presence(&vault.state, &presence),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(
            reveal_login_secret_in_state(&vault.state, &presence, "login-a")
                .map(|value| value.to_string()),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(
            item_field_in_state(&vault.state, &presence, "login-a", "login", "password")
                .map(|value| value.to_string()),
            Err(PRESENCE_REQUIRED.to_string())
        );
        assert_eq!(
            quick_access_field_in_state(&vault.state, &presence, "login-a", "password")
                .map(|value| value.to_string()),
            Err(PRESENCE_REQUIRED.to_string())
        );

        record_item_use_in_state(&vault.state, "login-a").expect("epoch advanced again");
        assert_eq!(
            reveal_login_secret_in_state(&vault.state, &presence, "login-a")
                .map(|value| value.to_string()),
            Err(PRESENCE_REQUIRED.to_string())
        );
    }

    #[test]
    fn locked_vault_does_not_consume_burst_budget() {
        let vault = TestVault::with_login("login-a", "https://northwind.example");
        let presence = ReleasePresence::default();
        vault.state.lock_for_lifecycle().expect("locked");

        for _ in 0..(SECRET_BURST_SHORT_LIMIT + 5) {
            assert!(require_secret_read_presence(&vault.state, &presence).is_err());
            assert!(check_secret_read_presence(&vault.state, &presence).is_err());
        }

        vault.reopen();
        assert!(check_secret_read_presence(&vault.state, &presence).is_ok());
        assert!(reveal_login_secret_in_state(&vault.state, &presence, "login-a").is_ok());
    }

    #[test]
    fn lock_generation_change_isolates_burst_state_after_destructive_lock_transitions() {
        let vault = TestVault::with_login("login-a", "https://northwind.example");
        let presence = ReleasePresence::default();

        for _ in 0..SECRET_BURST_SHORT_LIMIT {
            reveal_login_secret_in_state(&vault.state, &presence, "login-a").expect("within burst");
        }
        assert_eq!(
            reveal_login_secret_in_state(&vault.state, &presence, "login-a")
                .map(|value| value.to_string()),
            Err(PRESENCE_REQUIRED.to_string())
        );

        let before = vault.state.lock_generation();
        vault.state.lock_for_lifecycle().expect("locked");
        presence.revoke();
        assert!(vault.state.lock_generation() > before);

        vault.reopen();
        assert!(reveal_login_secret_in_state(&vault.state, &presence, "login-a").is_ok());
    }
}
