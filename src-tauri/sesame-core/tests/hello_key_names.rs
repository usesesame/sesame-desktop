use std::fs;
use std::path::PathBuf;

use sesame_core::api::{create_vault, open_vault_bytes};
use sesame_core::backup::read_backup_file;
use sesame_core::loader::VaultLoader;
use sesame_core::storage::persist_session;
use sesame_core::{random_id, HelloWrap, UnlockedVault, VaultFile, HELLO_KEY_NAME_PREFIX};

const PASSWORD: &str = "fictional master password";

const FOREIGN_NAMES: &[&str] = &[
    "victim-app//someone-elses-key",
    "sesame-vault-hello-",
    "sesame-vault-hello-AbCd//other",
    "SESAME-VAULT-HELLO-AbCdEfGh01234567",
];

fn test_directory() -> PathBuf {
    let directory = std::env::temp_dir().join(format!("sesame-hello-names-{}", random_id()));
    fs::create_dir_all(&directory).expect("test directory");
    directory
}

fn vault_with_hello_name(key_name: &str) -> VaultFile {
    let (opened, _) = create_vault(PASSWORD, "Fictional vault").expect("created vault");
    let mut file = opened.file.clone();
    file.hello_wrap = Some(HelloWrap {
        key_name: key_name.to_string(),
        ciphertext: "ZmljdGlvbmFsIGhlbGxvIGNpcGhlcnRleHQ".to_string(),
    });
    file
}

fn bytes_of(file: &VaultFile) -> Vec<u8> {
    serde_json::to_vec(file).expect("serialized vault file")
}

#[test]
fn a_hello_wrap_naming_another_key_is_dropped_when_the_file_is_read() {
    for name in FOREIGN_NAMES {
        let bytes = bytes_of(&vault_with_hello_name(name));
        let parsed = VaultLoader::parse(&bytes).expect("the vault still parses");
        assert!(parsed.hello_wrap.is_none(), "{name:?} was kept");
        let opened = open_vault_bytes(&bytes, PASSWORD).expect("the password still opens it");
        assert!(
            opened.file.hello_wrap.is_none(),
            "{name:?} reached the session"
        );
    }
}

#[test]
fn a_hello_wrap_sesame_wrote_is_kept() {
    let name = format!("{HELLO_KEY_NAME_PREFIX}{}", random_id());
    let bytes = bytes_of(&vault_with_hello_name(&name));
    let parsed = VaultLoader::parse(&bytes).expect("parsed vault");
    assert_eq!(
        parsed.hello_wrap.map(|wrap| wrap.key_name),
        Some(name.clone())
    );
}

#[test]
fn saving_after_reading_a_foreign_hello_wrap_writes_none() {
    let directory = test_directory();
    let path = directory.join("vault.sesame");
    fs::write(&path, bytes_of(&vault_with_hello_name(FOREIGN_NAMES[0]))).expect("planted vault");

    let bytes = VaultLoader::read_bytes(&path).expect("vault bytes");
    let opened = open_vault_bytes(&bytes, PASSWORD).expect("opened vault");
    let mut session = UnlockedVault::from_opened(path.clone(), &opened).expect("session");
    assert!(session.hello_wrap.is_none());
    session.setup_complete = true;
    persist_session(&mut session).expect("saved vault");

    let raw: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("saved bytes")).expect("saved json");
    assert!(
        raw.get("helloWrap").is_none_or(serde_json::Value::is_null),
        "the saved file kept the foreign Hello wrap: {raw}"
    );
    fs::remove_dir_all(&directory).expect("removed test directory");
}

#[test]
fn a_backup_naming_another_key_is_read_without_its_hello_wrap() {
    let directory = test_directory();
    let path = directory.join("backup.sesame");
    fs::write(&path, bytes_of(&vault_with_hello_name(FOREIGN_NAMES[0]))).expect("planted backup");
    let file = read_backup_file(&path).expect("read backup");
    assert!(file.hello_wrap.is_none());
    fs::remove_dir_all(&directory).expect("removed test directory");
}
