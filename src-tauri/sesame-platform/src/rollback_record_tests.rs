use super::*;
use sesame_app::application::unlock::require_older_confirmation;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "sesame-rollback-guard-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn mark(id: &str, revision: u64) -> HighWater {
    HighWater {
        vault_id: id.to_string(),
        revision,
    }
}

#[test]
fn a_first_open_and_a_higher_revision_raise_the_record() {
    assert_eq!(
        judge(None, "vault-a", 4),
        Verdict::Raise(mark("vault-a", 4))
    );
    assert_eq!(
        judge(Some(&mark("vault-a", 4)), "vault-a", 9),
        Verdict::Raise(mark("vault-a", 9))
    );
}

#[test]
fn the_same_revision_changes_nothing() {
    assert_eq!(
        judge(Some(&mark("vault-a", 4)), "vault-a", 4),
        Verdict::Unchanged
    );
}

#[test]
fn a_lower_revision_of_the_same_vault_is_named_with_both_numbers() {
    assert_eq!(
        judge(Some(&mark("vault-a", 9)), "vault-a", 4),
        Verdict::Below(RollbackNotice {
            recorded_revision: 9,
            found_revision: 4
        })
    );
}

#[test]
fn another_vault_is_never_compared_with_the_record() {
    assert_eq!(
        judge(Some(&mark("vault-a", 9)), "vault-b", 1),
        Verdict::Raise(mark("vault-b", 1))
    );
}

#[test]
fn observing_writes_the_record_and_flags_a_rollback_without_lowering_it() {
    let dir = scratch("observe");
    assert_eq!(observe(&dir, "vault-a", 5), None);
    assert_eq!(read_record(&dir), Some(mark("vault-a", 5)));
    assert_eq!(observe(&dir, "vault-a", 8), None);
    assert_eq!(read_record(&dir), Some(mark("vault-a", 8)));

    let notice = observe(&dir, "vault-a", 3).expect("rollback");
    assert_eq!(notice.recorded_revision, 8);
    assert_eq!(notice.found_revision, 3);
    assert_eq!(read_record(&dir), Some(mark("vault-a", 8)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_confirmed_reset_lowers_the_record_so_the_next_open_is_quiet() {
    let dir = scratch("reset");
    observe(&dir, "vault-a", 8);
    reset(&dir, "vault-a", 3).unwrap();
    assert_eq!(observe(&dir, "vault-a", 3), None);
    assert_eq!(read_record(&dir), Some(mark("vault-a", 3)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn restoring_an_older_backup_needs_a_confirmation_that_names_both_revisions() {
    assert_eq!(
        require_older_confirmation(3, Some(8), false),
        Err("olderBackup:3:8".to_string())
    );
    assert_eq!(require_older_confirmation(3, Some(8), true), Ok(()));
}

#[test]
fn a_same_or_newer_backup_and_a_restore_with_no_active_vault_need_none() {
    assert_eq!(require_older_confirmation(8, Some(8), false), Ok(()));
    assert_eq!(require_older_confirmation(9, Some(8), false), Ok(()));
    assert_eq!(require_older_confirmation(1, None, false), Ok(()));
}

#[test]
fn an_edited_or_damaged_record_is_not_trusted() {
    let dir = scratch("edited");
    observe(&dir, "vault-a", 8);
    let path = record_path(&dir);
    let body = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, body.replace('8', "1")).unwrap();
    assert_eq!(read_record(&dir), None);
    let _ = std::fs::remove_dir_all(&dir);
}
