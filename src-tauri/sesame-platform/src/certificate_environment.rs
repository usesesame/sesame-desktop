pub const CERTIFICATE_OVERRIDES: [&str; 2] = ["SSL_CERT_FILE", "SSL_CERT_DIR"];

pub fn remove_certificate_overrides() {
    for name in CERTIFICATE_OVERRIDES {
        std::env::remove_var(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHILD: &str = "SESAME_CERTIFICATE_TEST_CHILD";

    #[test]
    fn the_process_environment_loses_only_the_certificate_overrides() {
        if std::env::var_os(CHILD).is_some() {
            remove_certificate_overrides();
            assert!(std::env::var_os("SSL_CERT_FILE").is_none());
            assert!(std::env::var_os("SSL_CERT_DIR").is_none());
            assert_eq!(std::env::var("SSL_CERT_FILE_BACKUP").as_deref(), Ok("kept"));
            return;
        }
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--test-threads=1"])
            .arg("certificate_environment::tests::the_process_environment_loses_only_the_certificate_overrides")
            .env(CHILD, "1")
            .env("SSL_CERT_FILE", "/tmp/fictional-ca.pem")
            .env("SSL_CERT_DIR", "/tmp/fictional-certs")
            .env("SSL_CERT_FILE_BACKUP", "kept")
            .output()
            .unwrap();
        let report = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && report.contains("1 passed"),
            "{report}"
        );
    }
}
