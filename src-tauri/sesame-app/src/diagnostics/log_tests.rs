use super::*;
use sesame_core::random_id;

fn test_directory(name: &str) -> PathBuf {
    let directory = std::env::temp_dir().join(format!("sesame-diagnostics-{name}-{}", random_id()));
    fs::create_dir_all(&directory).unwrap();
    directory
}

fn log_line(index: usize) -> String {
    format!(
        "{{\"timestamp\":{index},\"version\":\"0.0.0\",\"platform\":\"linux\",\"session\":\"fictional\",\"operation\":\"app\",\"code\":\"started\",\"level\":\"info\"}}\n"
    )
}

#[cfg(unix)]
fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
}

#[cfg(unix)]
#[test]
fn the_log_folder_and_file_are_private() {
    use std::os::unix::fs::PermissionsExt;

    let root = test_directory("modes");
    let folder = root.join("logs");
    prepare_directory(&folder).unwrap();
    let log = folder.join(DIAGNOSTIC_FILE);
    append_event(&log, "0.6.0", "app", "started").unwrap();

    assert_eq!(mode_of(&folder), 0o700);
    assert_eq!(mode_of(&log), 0o600);

    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    fs::set_permissions(&log, fs::Permissions::from_mode(0o644)).unwrap();
    prepare_directory(&folder).unwrap();
    append_event(&log, "0.6.0", "app", "started").unwrap();

    assert_eq!(mode_of(&folder), 0o700);
    assert_eq!(mode_of(&log), 0o600);
    assert_eq!(fs::read_to_string(&log).unwrap().lines().count(), 2);
    fs::remove_dir_all(&root).unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn a_symlink_at_the_log_path_is_refused_everywhere() {
    use std::os::unix::fs::symlink;

    let root = test_directory("symlink");
    let canary = root.join("canary.txt");
    fs::write(&canary, "fictional canary\n").unwrap();
    let log = root.join(DIAGNOSTIC_FILE);
    symlink(&canary, &log).unwrap();

    assert!(append_event(&log, "0.6.0", "app", "started").is_err());
    assert!(prune_stale_at(&log, u64::MAX).is_err());
    assert!(ensure_not_link(&log).is_err());

    assert_eq!(fs::read_to_string(&canary).unwrap(), "fictional canary\n");
    assert!(fs::symlink_metadata(&log).unwrap().file_type().is_symlink());
    fs::remove_dir_all(&root).unwrap();
}

#[cfg(unix)]
#[test]
fn rotation_replaces_a_planted_symlink_instead_of_writing_through_it() {
    use std::os::unix::fs::symlink;

    let root = test_directory("rotate-link");
    let canary = root.join("canary.txt");
    fs::write(&canary, "fictional canary\n").unwrap();
    let log = root.join(DIAGNOSTIC_FILE);
    symlink(&canary, &log).unwrap();

    rewrite_log(&log, "kept line\n").unwrap();

    assert_eq!(fs::read_to_string(&canary).unwrap(), "fictional canary\n");
    let metadata = fs::symlink_metadata(&log).unwrap();
    assert!(metadata.file_type().is_file());
    assert_eq!(mode_of(&log), 0o600);
    assert_eq!(fs::read_to_string(&log).unwrap(), "kept line\n");
    let leftovers: Vec<_> = fs::read_dir(&root)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty());
    fs::remove_dir_all(&root).unwrap();
}

#[cfg(unix)]
#[test]
fn rotation_keeps_the_newest_half_in_a_private_file() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let root = test_directory("rotate");
    let log = root.join(DIAGNOSTIC_FILE);
    let lines = (MAX_DIAGNOSTIC_BYTES as usize / log_line(0).len()) + 10;
    let content: String = (0..lines).map(log_line).collect();
    fs::write(&log, &content).unwrap();
    fs::set_permissions(&log, fs::Permissions::from_mode(0o644)).unwrap();
    let before = fs::metadata(&log).unwrap().ino();

    append_event(&log, "0.6.0", "app", "started").unwrap();

    let rotated = fs::read_to_string(&log).unwrap();
    assert_ne!(fs::metadata(&log).unwrap().ino(), before);
    assert_eq!(mode_of(&log), 0o600);
    assert_eq!(rotated.lines().count(), lines - lines / 2 + 1);
    assert!(rotated.starts_with(&log_line(lines / 2)));
    fs::remove_dir_all(&root).unwrap();
}

#[cfg(unix)]
#[test]
fn pruning_rewrites_through_a_private_file() {
    use std::os::unix::fs::PermissionsExt;

    let root = test_directory("prune");
    let log = root.join(DIAGNOSTIC_FILE);
    let failure = "{\"timestamp\":1,\"version\":\"0.0.0\",\"platform\":\"linux\",\"session\":\"fictional\",\"operation\":\"vault_open\",\"code\":\"failed\",\"level\":\"error\"}\n";
    fs::write(&log, format!("{failure}{}", log_line(2))).unwrap();
    fs::set_permissions(&log, fs::Permissions::from_mode(0o644)).unwrap();

    prune_stale_at(&log, 10 * 24 * 60 * 60).unwrap();

    assert_eq!(fs::read_to_string(&log).unwrap(), failure);
    assert_eq!(mode_of(&log), 0o600);
    fs::remove_dir_all(&root).unwrap();
}
