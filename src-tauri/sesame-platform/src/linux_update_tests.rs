use super::*;
use crate::application::updater_fixture::{manifest, trust};
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;

const PACKAGE: &[u8] = b"fictional package";

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("{}-{name}", staging_name("")));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

fn run_alone(test: &str, variables: &[(&str, &Path)]) -> bool {
    const ALONE: &str = "SESAME_UPDATE_TEST_ALONE";
    if std::env::var_os(ALONE).is_some() {
        return false;
    }
    let finished = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("linux_update::tests::{test}")])
        .env(ALONE, "")
        .envs(variables.iter().copied())
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&finished.stdout);
    assert!(output.contains("1 passed"), "{output}");
    true
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_administrator_part_installs_its_own_checked_copy() {
    let scratch = Scratch::new("copy");
    let signed = manifest("1.2.3", "deb", PACKAGE);
    let (handed_over, approved) = hand_over(&scratch.0, PACKAGE, &signed).unwrap();
    let (folder, file) = take_over(
        &handed_over.0,
        &approved,
        &scratch.0,
        &Installed::Deb,
        "1.2.2",
        &trust(),
    )
    .unwrap();
    fs::write(handed_over.0.join(PACKAGE_FILE), b"swapped").unwrap();
    assert_eq!(fs::read(&file).unwrap(), PACKAGE);
    assert_eq!(file.extension().unwrap(), "deb");
    assert_ne!(folder.0, handed_over.0);
    for path in [&folder.0, &handed_over.0] {
        assert_eq!(fs::metadata(path).unwrap().mode() & 0o777, 0o700);
    }
    let (ours, theirs) = (folder.0.clone(), handed_over.0.clone());
    drop((folder, handed_over));
    assert!(!ours.exists() && !theirs.exists());
}

#[test]
fn the_administrator_part_refuses_anything_but_a_newer_signed_sesame() {
    let scratch = Scratch::new("refuse");
    let signed = manifest("1.2.3", "deb", PACKAGE);
    let mut unsigned = signed.clone();
    unsigned["candidateReceipt"]["signature"] = json!("A".repeat(86));
    let attempts = [
        (&b"fictional packagE"[..], &signed, Installed::Deb, "1.2.2"),
        (
            b"fictional package and more",
            &signed,
            Installed::Deb,
            "1.2.2",
        ),
        (b"", &signed, Installed::Deb, "1.2.2"),
        (PACKAGE, &unsigned, Installed::Deb, "1.2.2"),
        (PACKAGE, &signed, Installed::Rpm, "1.2.2"),
        (PACKAGE, &signed, Installed::Deb, "1.2.3"),
        (PACKAGE, &signed, Installed::Deb, "1.3.0"),
    ];
    for (package, manifest, installed, version) in attempts {
        let (handed_over, approved) = hand_over(&scratch.0, package, manifest).unwrap();
        let taken = take_over(
            &handed_over.0,
            &approved,
            &scratch.0,
            &installed,
            version,
            &trust(),
        );
        assert!(taken.is_err(), "{package:?} {installed:?} {version}");
    }
    assert!(take_over(
        &scratch.0,
        "",
        &scratch.0,
        &Installed::Deb,
        "1.2.2",
        &trust()
    )
    .is_err());
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 0);
}

#[test]
fn the_administrator_part_installs_only_the_release_that_was_approved() {
    let scratch = Scratch::new("approved");
    let (theirs, approved) =
        hand_over(&scratch.0, PACKAGE, &manifest("1.2.0", "deb", PACKAGE)).unwrap();
    let older = b"fictional older package";
    let (other, other_digest) =
        hand_over(&scratch.0, older, &manifest("1.1.0", "deb", older)).unwrap();
    let take = |digest: &str| {
        take_over(
            &theirs.0,
            digest,
            &scratch.0,
            &Installed::Deb,
            "1.0.0",
            &trust(),
        )
        .map(|(_, file)| file)
    };
    assert!(take(&approved).is_ok());
    for name in [MANIFEST_FILE, PACKAGE_FILE] {
        fs::copy(other.0.join(name), theirs.0.join(name)).unwrap();
    }
    assert!(take(&other_digest).is_ok());
    assert_eq!(take(&approved), Err(NOT_TRUSTED.into()));
}

#[test]
fn only_an_image_this_program_runs_from_is_replaced() {
    let scratch = Scratch::new("image");
    let image = scratch.0.join("Sesame.AppImage");
    let mounted = scratch.0.join("mounted");
    fs::write(&image, b"old").unwrap();
    fs::create_dir(&mounted).unwrap();
    let here = |program: &Path, image: &Path, mounted: &Path| {
        started_image(program, Some(image.into()), Some(mounted.into())).map(|found| found.path)
    };
    let inside = mounted.join("usr/bin/sesame");
    assert_eq!(here(&inside, &image, &mounted), Some(image.clone()));
    assert_eq!(here(Path::new(PROGRAM), &image, &mounted), None);
    assert_eq!(here(Path::new(PROGRAM), &image, Path::new("/")), None);
    assert_eq!(here(&inside, &scratch.0.join("gone"), &mounted), None);
    assert_eq!(started_image(&inside, Some(image.clone()), None), None);
    assert_eq!(started_image(&inside, None, Some(mounted.clone())), None);

    let link = scratch.0.join("link");
    std::os::unix::fs::symlink(&image, &link).unwrap();
    assert_eq!(here(&inside, &link, &mounted), Some(image));
}

fn started(image: &Path) -> Installed {
    Installed::AppImage(StartedImage {
        path: image.into(),
        file: FileIdentity::at(image).unwrap(),
    })
}

#[test]
fn an_image_is_swapped_whole_and_stays_runnable() {
    let scratch = Scratch::new("swap");
    let image = scratch.0.join("Sesame_1.2.2.AppImage");
    fs::write(&image, b"old").unwrap();
    fs::set_permissions(&image, fs::Permissions::from_mode(0o755)).unwrap();
    let mut running = File::open(&image).unwrap();
    let place = started(&image);
    assert_eq!(place.can_be_replaced(), Ok(()));
    place.install(PACKAGE, &Value::Null).unwrap();
    assert_eq!(fs::read(&image).unwrap(), PACKAGE);
    assert_eq!(fs::metadata(&image).unwrap().mode() & 0o777, 0o755);
    let mut old = Vec::new();
    running.read_to_end(&mut old).unwrap();
    assert_eq!(old, b"old");
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
}

#[test]
fn an_update_never_touches_a_file_other_than_the_started_image() {
    let scratch = Scratch::new("other");
    let image = scratch.0.join("Sesame.AppImage");
    let beside = scratch.0.join(".Sesame.AppImage.new");
    fs::write(&image, b"old").unwrap();
    fs::write(&beside, b"kept").unwrap();
    let _running = File::open(&image).unwrap();

    let place = started(&image);
    fs::write(&image, b"new in place").unwrap();
    let changed = || Err(IMAGE_CHANGED.into());
    assert_eq!(place.install(PACKAGE, &Value::Null), changed());
    assert_eq!(fs::read(&image).unwrap(), b"new in place");

    let place = started(&image);
    let newer = scratch.0.join("newer");
    fs::write(&newer, b"new in place").unwrap();
    fs::rename(&newer, &image).unwrap();
    assert_eq!(place.install(PACKAGE, &Value::Null), changed());
    assert_eq!(fs::read(&image).unwrap(), b"new in place");

    let place = started(&image);
    fs::rename(&image, scratch.0.join("moved")).unwrap();
    assert_eq!(place.install(PACKAGE, &Value::Null), changed());
    assert!(!image.exists());
    assert_eq!(fs::read(&beside).unwrap(), b"kept");
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 2);

    fs::write(&image, b"old").unwrap();
    started(&image).install(PACKAGE, &Value::Null).unwrap();
    assert_eq!(fs::read(&image).unwrap(), PACKAGE);
    assert_eq!(fs::read(&beside).unwrap(), b"kept");
}

#[test]
fn the_image_is_remembered_as_it_was_when_sesame_started() {
    let program = std::env::current_exe().unwrap();
    let scratch = Scratch::new("started");
    let image = scratch.0.join("Sesame.AppImage");
    fs::write(&image, b"old").unwrap();
    let variables = [
        ("APPIMAGE", image.as_path()),
        ("APPDIR", program.parent().unwrap()),
    ];
    if run_alone(
        "the_image_is_remembered_as_it_was_when_sesame_started",
        &variables,
    ) {
        return;
    }
    let image = PathBuf::from(std::env::var_os("APPIMAGE").unwrap());
    remember_started_image();
    let newer = image.with_extension("newer");
    fs::write(&newer, b"put there by hand").unwrap();
    fs::rename(&newer, &image).unwrap();
    let place = Installed::here().unwrap();
    assert_eq!(place.format(), "appimage");
    assert_eq!(
        place.install(PACKAGE, &Value::Null),
        Err(IMAGE_CHANGED.into())
    );
    assert_eq!(fs::read(&image).unwrap(), b"put there by hand");
}

#[test]
fn an_update_that_cannot_be_written_leaves_the_old_image_alone() {
    if run_alone(
        "an_update_that_cannot_be_written_leaves_the_old_image_alone",
        &[],
    ) {
        return;
    }
    let scratch = Scratch::new("full");
    let image = scratch.0.join("Sesame.AppImage");
    fs::write(&image, b"old").unwrap();
    let almost_full = libc::rlimit {
        rlim_cur: PACKAGE.len() as libc::rlim_t - 1,
        rlim_max: libc::RLIM_INFINITY,
    };
    // SAFETY: both calls change only this process, which runs this test alone.
    unsafe {
        libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
        assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &almost_full), 0);
    }
    assert_eq!(
        started(&image).install(PACKAGE, &Value::Null),
        Err(NOT_REPLACED.into())
    );
    assert_eq!(fs::read(&image).unwrap(), b"old");
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
}

#[test]
fn an_image_in_a_folder_that_cannot_be_listed_is_updated() {
    let scratch = Scratch::new("unlisted");
    let image = scratch.0.join("Sesame.AppImage");
    fs::write(&image, b"old").unwrap();
    let place = started(&image);
    let allow = |mode| fs::set_permissions(&scratch.0, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o300);
    let installed = place.install(PACKAGE, &Value::Null);
    allow(0o700);
    assert_eq!(installed, Ok(()));
    assert_eq!(fs::read(&image).unwrap(), PACKAGE);
}

#[test]
fn an_image_in_a_folder_that_is_gone_is_not_updated() {
    let scratch = Scratch::new("gone");
    let image = scratch.0.join("folder/Sesame.AppImage");
    fs::create_dir(scratch.0.join("folder")).unwrap();
    fs::write(&image, b"old").unwrap();
    let place = started(&image);
    fs::remove_dir_all(scratch.0.join("folder")).unwrap();
    assert_eq!(place.can_be_replaced(), Err(FOLDER_IS_READ_ONLY.into()));
}

#[test]
fn a_closed_password_prompt_is_a_cancelled_update() {
    assert_eq!(answer(Some(0)), Ok(()));
    assert_eq!(answer(Some(126)), Err(CANCELLED.into()));
    assert_eq!(answer(Some(127)), Err(NOT_ASKED.into()));
    for code in [Some(1), Some(100), None] {
        assert_eq!(answer(code), Err(NOT_INSTALLED.into()));
    }
}

#[test]
fn a_program_outside_the_packages_is_not_updated() {
    assert_eq!(Installed::here(), None);
    for package in Installed::ALL_PACKAGES {
        assert!(package.installer(Path::new("/tmp/sesame")).is_some());
    }
}

#[test]
fn apt_is_told_to_stop_instead_of_removing_other_programs() {
    let apt = Installed::Deb.installer(Path::new("/tmp/sesame")).unwrap();
    assert!(apt.get_args().any(|argument| argument == "--no-remove"));
}
