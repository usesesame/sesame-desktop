fn manifest_bytes(host: &Path) -> Result<Vec<u8>, serde_json::Error> {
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

fn firefox_manifest_bytes(host: &Path) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec_pretty(&serde_json::json!({
        "name": HOST_NAME,
        "description": "Sesame Browser Helper native host",
        "path": host,
        "type": "stdio",
        "allowed_extensions": [PINNED_FIREFOX_EXTENSION_ID]
    }))
}
