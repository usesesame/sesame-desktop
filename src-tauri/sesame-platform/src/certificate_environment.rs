pub const CERTIFICATE_OVERRIDES: [&str; 2] = ["SSL_CERT_FILE", "SSL_CERT_DIR"];

pub fn remove_certificate_overrides() {
    for name in CERTIFICATE_OVERRIDES {
        std::env::remove_var(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_process_environment_loses_only_the_certificate_overrides() {
        std::env::set_var("SSL_CERT_FILE", "/tmp/fictional-ca.pem");
        std::env::set_var("SSL_CERT_DIR", "/tmp/fictional-certs");
        std::env::set_var("SSL_CERT_FILE_BACKUP", "kept");

        remove_certificate_overrides();

        assert!(std::env::var_os("SSL_CERT_FILE").is_none());
        assert!(std::env::var_os("SSL_CERT_DIR").is_none());
        assert_eq!(std::env::var("SSL_CERT_FILE_BACKUP").as_deref(), Ok("kept"));
        std::env::remove_var("SSL_CERT_FILE_BACKUP");
    }
}
