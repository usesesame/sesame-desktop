//! Account-independent discovery for signed desktop updates.

use std::time::Duration;

use reqwest::{redirect, ClientBuilder};
use tauri::{AppHandle, Runtime};
use tauri_plugin_updater::{Update, UpdaterBuilder, UpdaterExt};

use crate::vault::VaultResult;

include!("../../../sesame-app/src/network/update_transport.rs");

pub(crate) fn updater_builder<R: Runtime>(
    app: &AppHandle<R>,
    endpoint: url::Url,
    limits: TransferLimits,
) -> VaultResult<UpdaterBuilder> {
    Ok(app
        .updater_builder()
        .endpoints(vec![endpoint])
        .map_err(|_| "Sesame could not prepare the signed updater.".to_string())?
        .timeout(limits.manifest_total)
        .configure_client(move |client| bounded_client(client, limits)))
}

pub(crate) async fn check(app: &AppHandle) -> VaultResult<Option<Update>> {
    check_endpoint(app, configured_endpoint()?, TRANSFER_LIMITS).await
}

pub(crate) async fn check_endpoint<R: Runtime>(
    app: &AppHandle<R>,
    endpoint: url::Url,
    limits: TransferLimits,
) -> VaultResult<Option<Update>> {
    let update = updater_builder(app, endpoint, limits)?
        .build()
        .map_err(|_| "Sesame could not prepare the signed updater.".to_string())?
        .check()
        .await
        .map_err(|_| {
            "Sesame could not check for updates. Check your connection and try again.".to_string()
        })?;
    Ok(update.map(|mut update| {
        update.timeout = Some(limits.download_total);
        update
    }))
}

#[cfg(test)]
mod tests {
    use super::redirect_allowed;

    fn parse(value: &str) -> url::Url {
        url::Url::parse(value).expect("url")
    }

    #[test]
    fn follows_a_redirect_inside_one_origin() {
        let origin = parse("https://releases.example.test/a/latest.json");
        assert!(redirect_allowed(
            &origin,
            &parse("https://releases.example.test/b/latest.json")
        ));
    }

    #[test]
    fn refuses_a_redirect_to_another_host_port_or_scheme() {
        let origin = parse("https://releases.example.test/latest.json");
        for target in [
            "https://other.example.test/latest.json",
            "https://releases.example.test.other.example/latest.json",
            "https://releases.example.test:8443/latest.json",
            "http://releases.example.test/latest.json",
            "https://user:secret@releases.example.test/latest.json",
            "https://127.0.0.1/latest.json",
        ] {
            assert!(!redirect_allowed(&origin, &parse(target)), "{target}");
        }
    }

    #[test]
    fn follows_the_release_host_to_its_asset_hosts_only() {
        let origin = parse("https://github.com/fictional/app/releases/download/v1.2.3/Setup.exe");
        for target in [
            "https://release-assets.githubusercontent.com/github-production-release-asset/1/2",
            "https://objects.githubusercontent.com/github-production-release-asset/1/2",
        ] {
            assert!(redirect_allowed(&origin, &parse(target)), "{target}");
        }
        for target in [
            "https://githubusercontent.com/x",
            "https://evil.githubusercontent.com/x",
            "https://release-assets.githubusercontent.com.evil.example/x",
            "http://release-assets.githubusercontent.com/x",
            "https://gist.github.com/x",
        ] {
            assert!(!redirect_allowed(&origin, &parse(target)), "{target}");
        }
    }

    #[test]
    fn grants_no_asset_host_exception_to_other_origins() {
        let origin = parse("https://releases.example.test/Setup.exe");
        assert!(!redirect_allowed(
            &origin,
            &parse("https://release-assets.githubusercontent.com/x")
        ));
    }
}
