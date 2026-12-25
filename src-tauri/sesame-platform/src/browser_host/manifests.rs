use std::path::Path;

use super::origins::{PINNED_FIREFOX_EXTENSION_ID, TRUSTED_CHROMIUM_EXTENSION_IDS};

pub const HOST_NAME: &str = "app.usesesame.browser";

pub fn manifest_bytes(host: &Path) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec_pretty(&serde_json::json!({
        "name": HOST_NAME,
        "description": "Sesame Browser Helper native host",
        "path": host,
        "type": "stdio",
        "allowed_origins": TRUSTED_CHROMIUM_EXTENSION_IDS
            .iter()
            .map(|id| format!("chrome-extension://{id}/"))
            .collect::<Vec<_>>()
    }))
}

pub fn firefox_manifest_bytes(host: &Path) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec_pretty(&serde_json::json!({
        "name": HOST_NAME,
        "description": "Sesame Browser Helper native host",
        "path": host,
        "type": "stdio",
        "allowed_extensions": [PINNED_FIREFOX_EXTENSION_ID]
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chromium_manifest_pins_the_host_and_each_trusted_origin() {
        let bytes = manifest_bytes(Path::new("/opt/sesame/sesame-browser-host")).unwrap();
        let manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(manifest["name"], HOST_NAME);
        assert_eq!(manifest["path"], "/opt/sesame/sesame-browser-host");
        assert_eq!(manifest["type"], "stdio");
        assert_eq!(
            manifest["allowed_origins"],
            serde_json::json!(TRUSTED_CHROMIUM_EXTENSION_IDS
                .iter()
                .map(|id| format!("chrome-extension://{id}/"))
                .collect::<Vec<_>>())
        );
    }

    #[test]
    fn the_firefox_manifest_names_the_pinned_extension() {
        let bytes = firefox_manifest_bytes(Path::new("/opt/sesame/sesame-browser-host")).unwrap();
        let manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(manifest["name"], HOST_NAME);
        assert_eq!(manifest["type"], "stdio");
        assert_eq!(
            manifest["allowed_extensions"],
            serde_json::json!([PINNED_FIREFOX_EXTENSION_ID])
        );
        assert!(manifest.get("allowed_origins").is_none());
    }
}
