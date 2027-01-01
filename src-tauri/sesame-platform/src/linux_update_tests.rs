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

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_administrator_part_installs_its_own_checked_copy() {
    let scratch = Scratch::new("copy");
    let handed_over = hand_over(&scratch.0, PACKAGE, &manifest("1.2.3", "deb", PACKAGE)).unwrap();
    let (folder, file) = take_over(
        &handed_over.0,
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
        let handed_over = hand_over(&scratch.0, package, manifest).unwrap();
        let taken = take_over(&handed_over.0, &scratch.0, &installed, version, &trust());
        assert!(taken.is_err(), "{package:?} {installed:?} {version}");
    }
    assert!(take_over(&scratch.0, &scratch.0, &Installed::Deb, "1.2.2", &trust()).is_err());
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 0);
}

#[test]
fn only_an_image_this_program_runs_from_is_replaced() {
    let scratch = Scratch::new("image");
    let image = scratch.0.join("Sesame.AppImage");
    let mounted = scratch.0.join("mounted");
    fs::write(&image, b"old").unwrap();
    fs::create_dir(&mounted).unwrap();
    let here = |program: &Path, image: &Path, mounted: &Path| {
        running_image(program, Some(image.into()), Some(mounted.into()))
    };
    let inside = mounted.join("usr/bin/sesame");
    assert_eq!(here(&inside, &image, &mounted), Some(image.clone()));
    assert_eq!(here(Path::new(PROGRAM), &image, &mounted), None);
    assert_eq!(here(Path::new(PROGRAM), &image, Path::new("/")), None);
    assert_eq!(here(&inside, &scratch.0.join("gone"), &mounted), None);
    assert_eq!(running_image(&inside, Some(image.clone()), None), None);
    assert_eq!(running_image(&inside, None, Some(mounted.clone())), None);

    let link = scratch.0.join("link");
    std::os::unix::fs::symlink(&image, &link).unwrap();
    assert_eq!(here(&inside, &link, &mounted), Some(image));
}

#[test]
fn an_image_is_swapped_whole_and_stays_runnable() {
    let scratch = Scratch::new("swap");
    let image = scratch.0.join("Sesame_1.2.2.AppImage");
    fs::write(&image, b"old").unwrap();
    fs::set_permissions(&image, fs::Permissions::from_mode(0o755)).unwrap();
    let mut running = File::open(&image).unwrap();
    let place = Installed::AppImage(image.clone());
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
fn an_image_that_cannot_be_written_keeps_the_old_one() {
    let scratch = Scratch::new("kept");
    let image = scratch.0.join("Sesame.AppImage");
    fs::write(&image, b"old").unwrap();
    fs::create_dir(scratch.0.join(".Sesame.AppImage.new")).unwrap();
    let place = Installed::AppImage(image.clone());
    assert_eq!(
        place.install(PACKAGE, &Value::Null),
        Err(NOT_REPLACED.into())
    );
    assert_eq!(fs::read(&image).unwrap(), b"old");
    let gone = Installed::AppImage(scratch.0.join("gone/Sesame.AppImage"));
    assert_eq!(gone.can_be_replaced(), Err(FOLDER_IS_READ_ONLY.into()));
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
