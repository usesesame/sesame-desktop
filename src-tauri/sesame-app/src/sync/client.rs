use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::rngs::SysRng;
use rand::TryRng;
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use crate::network::account_service::ServiceTarget;
use crate::network::capabilities::{
    fetch_signed_document, official_capability_key, official_capability_public_key,
    require_sync_enabled,
};
use crate::network::ensure_crypto_provider;
use crate::network::server_trust::{refresh_server_proof, verified_pinned_document, ServerFailure};
use crate::sync::checkpoint::Checkpoint;
use crate::sync::devicelist::DeviceListEntry;
use crate::sync::engine::{ServedCheckpoint, ServedHeader};
use crate::sync::failure::SyncFailure;
use crate::sync::header::Header;
use crate::sync::identity::DeviceIdentity;
use crate::sync::request::KeyPackageV3;
use crate::vault::types::CustomServerPin;
use sesame_sync::canonical::REQUEST_NONCE_BYTES;
use sesame_sync::wire::{
    classify, device_list_path, encode, headers_path, name_the_old_server,
    name_the_server_without_the_route, pairing_answer_path, pairing_cancel_path, parse,
    request_signature_header, PATH_ACTIVATE, PATH_CHECKPOINTS, PATH_DEVICES, PATH_DEVICES_KEY,
    PATH_DEVICES_REMOVE, PATH_DEVICES_ROTATE, PATH_KEY_PACKAGE, PATH_PAIRINGS,
    PATH_PAIRING_CONFIRM, PATH_PAIRING_MINE, PATH_RESET, PATH_SNAPSHOT, PATH_SNAPSHOTS, PATH_STATE,
    PATH_VAULT,
};

pub use sesame_sync::wire::{
    Accepted, ActivateBody, ApproveBody, BeginPairingBody, CheckpointBody, Checkpoints,
    CreateVaultBody, DevicesView, Entries, Headers, MessageBody, PackageBody, PairingRecord,
    PairingStatus, RemoveBody, ResetBody, ServedSnapshot, StateView, SyncError, SyncResult,
    UpgradeKeyBody, UploadBody, HEADER_PAGE_SIZE, MAX_HEADERS, MAX_RESPONSE_BYTES,
};

#[cfg(test)]
pub(crate) use sesame_sync::wire::SERVER_NEEDS_UPDATE;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const TRANSFER_BASE_TIMEOUT: Duration = Duration::from_secs(60);
const TRANSFER_SLOWEST_BYTES_PER_SECOND: usize = 32 * 1024;
const TRANSFER_MAX_TIMEOUT: Duration = Duration::from_secs(30 * 60);

fn transfer_timeout(bytes: usize) -> Duration {
    (TRANSFER_BASE_TIMEOUT
        + Duration::from_secs((bytes / TRANSFER_SLOWEST_BYTES_PER_SECOND) as u64))
    .min(TRANSFER_MAX_TIMEOUT)
}

async fn collect_header_pages<F, Fut>(after: u64, mut fetch: F) -> SyncResult<Vec<ServedHeader>>
where
    F: FnMut(u64) -> Fut,
    Fut: std::future::Future<Output = SyncResult<Vec<ServedHeader>>>,
{
    let mut collected = Vec::new();
    let mut cursor = after;
    loop {
        let page = fetch(cursor).await?;
        let count = page.len();
        if let Some(last) = page.last() {
            cursor = last.header.revision;
        }
        collected.extend(page);
        if collected.len() > MAX_HEADERS {
            return Err(SyncError::Unrecognized);
        }
        if count < HEADER_PAGE_SIZE {
            return Ok(collected);
        }
    }
}

async fn read_capped(response: reqwest::Response) -> SyncResult<Vec<u8>> {
    if let Some(declared) = response.content_length() {
        if declared > MAX_RESPONSE_BYTES as u64 {
            return Err(SyncError::Unrecognized);
        }
    }
    let mut response = response;
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| SyncError::Unrecognized)?
    {
        if body.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
            return Err(SyncError::Unrecognized);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub struct SyncClient {
    base_url: String,
    http: reqwest::Client,
    token: String,
    entitlement_enforced: bool,
    instance_key: String,
    custom_pin: Option<CustomServerPin>,
}

impl Drop for SyncClient {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}

impl SyncClient {
    pub async fn for_target(
        target: &ServiceTarget,
        token: String,
        build_version: &str,
    ) -> Result<Self, SyncFailure> {
        let mut token = zeroize::Zeroizing::new(token);
        let hosted = !target.is_custom();
        let base_url = target.base_url().to_string();
        let parsed = url::Url::parse(&base_url)
            .map_err(|_| "Sesame account service URL is invalid.".to_string())
            .map_err(SyncFailure::local)?;
        let loopback_http = parsed.scheme() == "http"
            && match parsed.host() {
                Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
                Some(url::Host::Ipv4(address)) => address.is_loopback(),
                Some(url::Host::Ipv6(address)) => address.is_loopback(),
                None => false,
            };
        if parsed.scheme() != "https" && !loopback_http {
            return Err(SyncFailure::local(
                "Sesame refuses to send vault ciphertext over an insecure URL.",
            ));
        }
        ensure_crypto_provider();
        let http = reqwest::Client::builder()
            .https_only(!loopback_http)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|_| "Sesame could not prepare its Sync connection.".to_string())
            .map_err(SyncFailure::local)?;
        let (key_text, document, custom_pin) = match target {
            ServiceTarget::Official { .. } => {
                let key = official_capability_key().map_err(SyncFailure::local)?;
                let document = fetch_signed_document(&http, &base_url, &key, None)
                    .await
                    .map_err(|failure| SyncFailure::from_capability(failure, hosted))?;
                (
                    official_capability_public_key().map_err(SyncFailure::local)?,
                    document,
                    None,
                )
            }
            ServiceTarget::Custom { address, pin } => {
                let (document, _) = verified_pinned_document(&http, address, pin, build_version)
                    .await
                    .map_err(SyncFailure::from_server)?;
                (
                    pin.capability_public_key.clone(),
                    document,
                    Some(pin.clone()),
                )
            }
        };
        if let Err(failure) =
            require_sync_enabled(&document, build_version, sesame_sync::DESKTOP_PLATFORM)
        {
            return Err(SyncFailure::from_capability(failure, hosted));
        }
        Ok(Self {
            base_url,
            http,
            token: std::mem::take(&mut *token),
            entitlement_enforced: hosted,
            instance_key: key_text,
            custom_pin,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn hosted_for_tests(base_url: &str, token: &str, instance_key: &str) -> Self {
        let mut client = Self::for_tests(base_url, token, instance_key);
        client.entitlement_enforced = true;
        client
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_tests(base_url: &str, token: &str, instance_key: &str) -> Self {
        ensure_crypto_provider();
        Self {
            base_url: base_url.to_string(),
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("client"),
            token: token.to_string(),
            entitlement_enforced: false,
            instance_key: instance_key.to_string(),
            custom_pin: None,
        }
    }

    pub fn instance_key(&self) -> &str {
        &self.instance_key
    }

    fn classify(
        &self,
        status: reqwest::StatusCode,
        retry_after: Option<&str>,
        body: &[u8],
    ) -> SyncError {
        classify(
            status.as_u16(),
            retry_after,
            body,
            self.entitlement_enforced,
        )
    }

    async fn dispatch(
        &self,
        method: reqwest::Method,
        path: &str,
        raw: Vec<u8>,
        signature: Option<String>,
        long: bool,
    ) -> SyncResult<Vec<u8>> {
        if let Some(pin) = &self.custom_pin {
            let proof = refresh_server_proof(&self.http, &self.base_url, pin)
                .await
                .map_err(|error| match error {
                    ServerFailure::Unreachable => SyncError::Unreachable,
                    ServerFailure::CertificateUntrusted => SyncError::CertificateUntrusted,
                    ServerFailure::ServerError => SyncError::ServerError,
                    ServerFailure::RateLimited { retry_after_secs } => {
                        SyncError::RateLimited { retry_after_secs }
                    }
                    failure => SyncError::ServerProof(failure),
                })?;
            if !crate::network::sync_offer::offers_sync(&proof) {
                return Err(SyncError::SyncOff { hosted: false });
            }
        }
        let changes = method != reqwest::Method::GET;
        let mut request = self
            .http
            .request(method, format!("{}{}", self.base_url, path))
            .header("Authorization", format!("Sesame {}", self.token));
        if let Some(value) = signature {
            request = request.header("Sesame-Request-Signature", value);
        }
        if long {
            let size = if raw.is_empty() {
                MAX_RESPONSE_BYTES
            } else {
                raw.len()
            };
            request = request.timeout(transfer_timeout(size));
        }
        if !raw.is_empty() {
            request = request.header("Content-Type", "application/json").body(raw);
        }
        let response =
            request
                .send()
                .await
                .map_err(
                    |error| match crate::sync::failure::transport_failure(&error) {
                        SyncError::CertificateUntrusted => SyncError::CertificateUntrusted,
                        _ if error.is_connect() || !changes => SyncError::Unreachable,
                        _ => SyncError::NoAnswer,
                    },
                )?;
        let status = response.status();
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let bytes = read_capped(response).await?;
        if status.is_success() {
            return Ok(bytes);
        }
        Err(self.classify(status, retry_after.as_deref(), &bytes))
    }

    async fn read<T: for<'de> Deserialize<'de>>(&self, path: &str, long: bool) -> SyncResult<T> {
        let bytes = self
            .dispatch(reqwest::Method::GET, path, Vec::new(), None, long)
            .await?;
        parse(&bytes)
    }

    async fn write<T: for<'de> Deserialize<'de>>(
        &self,
        identity: &DeviceIdentity,
        method: reqwest::Method,
        path: &str,
        body: Option<&(impl Serialize + ?Sized)>,
        long: bool,
    ) -> SyncResult<T> {
        let bytes = self.write_raw(identity, method, path, body, long).await?;
        parse(&bytes)
    }

    async fn write_raw(
        &self,
        identity: &DeviceIdentity,
        method: reqwest::Method,
        path: &str,
        body: Option<&(impl Serialize + ?Sized)>,
        long: bool,
    ) -> SyncResult<Vec<u8>> {
        let raw = match body {
            Some(value) => encode(value)?,
            None => Vec::new(),
        };
        let mut nonce = [0u8; REQUEST_NONCE_BYTES];
        SysRng
            .try_fill_bytes(&mut nonce)
            .map_err(|_| SyncError::Failed("Sesame could not gather randomness.".into()))?;
        let nonce = URL_SAFE_NO_PAD.encode(nonce);
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| SyncError::Failed("This computer's clock is not usable.".into()))?
            .as_secs();
        let signature = request_signature_header(
            identity,
            method.as_str(),
            path,
            &raw,
            &self.token,
            timestamp,
            &nonce,
        );
        self.dispatch(method, path, raw, Some(signature), long)
            .await
    }

    pub async fn state(&self) -> SyncResult<StateView> {
        self.read(PATH_STATE, false).await
    }

    pub async fn create_vault(
        &self,
        identity: &DeviceIdentity,
        entry: &DeviceListEntry,
    ) -> SyncResult<()> {
        self.write_raw(
            identity,
            reqwest::Method::POST,
            PATH_VAULT,
            Some(&CreateVaultBody { entry }),
            false,
        )
        .await
        .map(|_| ())
        .map_err(|error| name_the_old_server(error, &entry.subject_package_key))
    }

    pub async fn device_list(&self, after: u64) -> SyncResult<Vec<DeviceListEntry>> {
        let entries: Entries = self.read(&device_list_path(after), false).await?;
        Ok(entries.entries)
    }

    pub async fn devices(&self) -> SyncResult<DevicesView> {
        self.read(PATH_DEVICES, false).await
    }

    pub async fn begin_pairing(
        &self,
        identity: &DeviceIdentity,
        device_id: &str,
        signing_key: &str,
        package_key: &str,
        message: &[u8],
    ) -> SyncResult<()> {
        let message = URL_SAFE_NO_PAD.encode(message);
        self.write_raw(
            identity,
            reqwest::Method::POST,
            PATH_PAIRINGS,
            Some(&BeginPairingBody {
                device_id,
                signing_key,
                package_key,
                message: &message,
            }),
            false,
        )
        .await
        .map(|_| ())
        .map_err(|error| name_the_old_server(error, package_key))
    }

    pub async fn pairing_status(&self) -> SyncResult<PairingStatus> {
        self.read(PATH_PAIRING_MINE, false).await
    }

    pub async fn answer_pairing(
        &self,
        identity: &DeviceIdentity,
        device_id: &str,
        message: &[u8],
    ) -> SyncResult<()> {
        let message = URL_SAFE_NO_PAD.encode(message);
        self.write_raw(
            identity,
            reqwest::Method::POST,
            &pairing_answer_path(device_id),
            Some(&MessageBody { message: &message }),
            false,
        )
        .await
        .map(|_| ())
    }

    pub async fn confirm_pairing(
        &self,
        identity: &DeviceIdentity,
        message: &[u8],
    ) -> SyncResult<()> {
        let message = URL_SAFE_NO_PAD.encode(message);
        self.write_raw(
            identity,
            reqwest::Method::POST,
            PATH_PAIRING_CONFIRM,
            Some(&MessageBody { message: &message }),
            false,
        )
        .await
        .map(|_| ())
    }

    pub async fn cancel_pairing(
        &self,
        identity: &DeviceIdentity,
        device_id: &str,
    ) -> SyncResult<()> {
        self.write_raw(
            identity,
            reqwest::Method::DELETE,
            &pairing_cancel_path(device_id),
            NO_BODY,
            false,
        )
        .await
        .map(|_| ())
    }

    pub async fn approve(
        &self,
        identity: &DeviceIdentity,
        entry: &DeviceListEntry,
        package: &KeyPackageV3,
    ) -> SyncResult<()> {
        self.write_raw(
            identity,
            reqwest::Method::POST,
            PATH_DEVICES,
            Some(&ApproveBody { entry, package }),
            false,
        )
        .await
        .map(|_| ())
    }

    pub async fn remove(
        &self,
        identity: &DeviceIdentity,
        entry: &DeviceListEntry,
        packages: &[KeyPackageV3],
    ) -> SyncResult<()> {
        self.write_raw(
            identity,
            reqwest::Method::POST,
            PATH_DEVICES_REMOVE,
            Some(&RemoveBody { entry, packages }),
            false,
        )
        .await
        .map(|_| ())
    }

    pub async fn upgrade_device_key(
        &self,
        identity: &DeviceIdentity,
        entry: &DeviceListEntry,
    ) -> SyncResult<()> {
        self.write_raw(
            identity,
            reqwest::Method::POST,
            PATH_DEVICES_KEY,
            Some(&UpgradeKeyBody { entry }),
            false,
        )
        .await
        .map(|_| ())
        .map_err(name_the_server_without_the_route)
    }

    pub async fn rotate(
        &self,
        identity: &DeviceIdentity,
        entry: &DeviceListEntry,
        packages: &[KeyPackageV3],
    ) -> SyncResult<()> {
        self.write_raw(
            identity,
            reqwest::Method::POST,
            PATH_DEVICES_ROTATE,
            Some(&RemoveBody { entry, packages }),
            false,
        )
        .await
        .map(|_| ())
        .map_err(name_the_server_without_the_route)
    }

    pub async fn key_package(&self) -> SyncResult<KeyPackageV3> {
        let body: PackageBody = self.read(PATH_KEY_PACKAGE, false).await?;
        Ok(body.package)
    }

    pub async fn activate(
        &self,
        identity: &DeviceIdentity,
        package_digest: &str,
    ) -> SyncResult<()> {
        self.write_raw(
            identity,
            reqwest::Method::POST,
            PATH_ACTIVATE,
            Some(&ActivateBody { package_digest }),
            false,
        )
        .await
        .map(|_| ())
    }

    pub async fn upload(
        &self,
        identity: &DeviceIdentity,
        header: &Header,
        ciphertext: &[u8],
    ) -> SyncResult<Accepted> {
        let ciphertext = URL_SAFE_NO_PAD.encode(ciphertext);
        self.write(
            identity,
            reqwest::Method::POST,
            PATH_SNAPSHOTS,
            Some(&UploadBody {
                header,
                ciphertext: &ciphertext,
            }),
            true,
        )
        .await
    }

    pub async fn headers(&self, after: u64) -> SyncResult<Vec<ServedHeader>> {
        collect_header_pages(after, |cursor| async move {
            let page: Headers = self.read(&headers_path(cursor), false).await?;
            Ok(page.headers)
        })
        .await
    }

    pub async fn checkpoints(&self) -> SyncResult<Vec<ServedCheckpoint>> {
        let page: Checkpoints = self.read(PATH_CHECKPOINTS, false).await?;
        Ok(page.checkpoints)
    }

    pub async fn post_checkpoint(
        &self,
        identity: &DeviceIdentity,
        checkpoint: &Checkpoint,
    ) -> SyncResult<()> {
        self.write_raw(
            identity,
            reqwest::Method::POST,
            PATH_CHECKPOINTS,
            Some(&CheckpointBody { checkpoint }),
            false,
        )
        .await
        .map(|_| ())
    }

    pub async fn snapshot(&self) -> SyncResult<ServedSnapshot> {
        self.read(PATH_SNAPSHOT, true).await
    }

    pub async fn reset(&self, identity: &DeviceIdentity, vault_epoch: u64) -> SyncResult<()> {
        self.write_raw(
            identity,
            reqwest::Method::POST,
            PATH_RESET,
            Some(&ResetBody { vault_epoch }),
            false,
        )
        .await
        .map(|_| ())
    }
}

const NO_BODY: Option<&()> = None;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::server_address::ServerAddress;
    use crate::network::server_trust::parse_instance;
    use crate::network::test_server::{FakeSesame, Recorded, Reply, TestServer};

    fn custom(server: &TestServer, pinned: &FakeSesame) -> ServiceTarget {
        let pin = parse_instance(&serde_json::to_vec(&pinned.instance()).unwrap(), "0.3.0")
            .unwrap()
            .pin();
        ServiceTarget::Custom {
            address: ServerAddress::parse(&server.base()).unwrap(),
            pin,
        }
    }

    fn sync_enabled(fake: &FakeSesame) -> impl Fn(&Recorded) -> Reply + Send + Sync + 'static {
        let inner = fake.handler();
        let fake = fake.clone();
        move |request| {
            if request.path == "/v1/capabilities" {
                let mut payload = fake.challenged_payload(request);
                payload["features"]["sync"] = serde_json::json!(true);
                Reply::json(200, &fake.signed(&payload))
            } else {
                inner(request)
            }
        }
    }

    fn connect(target: &ServiceTarget) -> Result<SyncClient, SyncFailure> {
        crate::test_support::block_on(SyncClient::for_target(
            target,
            "fictional-device-token".to_string(),
            "0.3.0",
        ))
    }

    fn sent_the_token(server: &TestServer) -> bool {
        server.requests().iter().any(|request| {
            request.headers.get("authorization").map(String::as_str)
                == Some("Sesame fictional-device-token")
        })
    }

    fn fixture() -> serde_json::Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("contracts")
            .join("sync")
            .join("v3")
            .join("wire-fixture.json");
        serde_json::from_slice(&std::fs::read(path).expect("read")).expect("parse")
    }

    fn response<T: for<'de> Deserialize<'de>>(name: &str) -> T {
        serde_json::from_value(fixture()["responses"][name].clone())
            .unwrap_or_else(|error| panic!("response {name} does not parse: {error}"))
    }

    fn request(name: &str) -> serde_json::Value {
        fixture()["requests"][name].clone()
    }

    fn served(revision: u64) -> ServedHeader {
        let mut header: ServedHeader =
            serde_json::from_value(fixture()["responses"]["headers"]["headers"][0].clone())
                .expect("fixture header");
        header.header.revision = revision;
        header
    }

    fn pages(
        sizes: Vec<usize>,
    ) -> impl FnMut(u64) -> std::future::Ready<SyncResult<Vec<ServedHeader>>> {
        let mut sizes = sizes.into_iter();
        let mut next = 1_u64;
        move |_cursor| {
            let count = sizes.next().unwrap_or(0);
            let page = (0..count)
                .map(|offset| served(next + offset as u64))
                .collect::<Vec<_>>();
            next += count as u64;
            std::future::ready(Ok(page))
        }
    }

    #[test]
    fn a_transfer_gets_time_for_its_size_at_a_slow_uplink() {
        assert_eq!(transfer_timeout(0), TRANSFER_BASE_TIMEOUT);
        let ten_mebibytes_encoded = 14 * 1024 * 1024;
        assert!(transfer_timeout(ten_mebibytes_encoded) > Duration::from_secs(180));
        assert!(
            transfer_timeout(ten_mebibytes_encoded)
                >= Duration::from_secs((ten_mebibytes_encoded / (32 * 1024)) as u64)
        );
    }

    #[test]
    fn a_transfer_timeout_never_exceeds_its_ceiling_and_grows_with_size() {
        assert!(transfer_timeout(1024 * 1024) < transfer_timeout(8 * 1024 * 1024));
        assert_eq!(transfer_timeout(usize::MAX / 2), TRANSFER_MAX_TIMEOUT);
        assert!(transfer_timeout(MAX_RESPONSE_BYTES) <= TRANSFER_MAX_TIMEOUT);
    }

    #[test]
    fn header_paging_collects_every_page_until_a_short_one() {
        let collected = crate::test_support::block_on(collect_header_pages(
            0,
            pages(vec![HEADER_PAGE_SIZE, HEADER_PAGE_SIZE, 7]),
        ))
        .unwrap();
        assert_eq!(collected.len(), 2 * HEADER_PAGE_SIZE + 7);
        assert_eq!(
            collected.last().map(|header| header.header.revision),
            Some(1007)
        );
    }

    #[test]
    fn header_paging_passes_the_last_revision_as_the_next_cursor() {
        let mut cursors = Vec::new();
        let mut source = pages(vec![HEADER_PAGE_SIZE, 3]);
        let collected = crate::test_support::block_on(collect_header_pages(5, |cursor| {
            cursors.push(cursor);
            source(cursor)
        }))
        .unwrap();
        assert_eq!(collected.len(), HEADER_PAGE_SIZE + 3);
        assert_eq!(cursors, vec![5, HEADER_PAGE_SIZE as u64]);
    }

    #[test]
    fn header_paging_refuses_a_history_past_the_cap_instead_of_reading_part_of_it() {
        let full_pages = vec![HEADER_PAGE_SIZE; MAX_HEADERS / HEADER_PAGE_SIZE + 1];
        let outcome = crate::test_support::block_on(collect_header_pages(0, pages(full_pages)));
        assert!(matches!(outcome, Err(SyncError::Unrecognized)));
    }

    #[test]
    fn header_paging_accepts_exactly_the_cap() {
        let mut sizes = vec![HEADER_PAGE_SIZE; MAX_HEADERS / HEADER_PAGE_SIZE];
        sizes.push(0);
        let collected =
            crate::test_support::block_on(collect_header_pages(0, pages(sizes))).unwrap();
        assert_eq!(collected.len(), MAX_HEADERS);
    }

    #[test]
    fn header_paging_passes_a_failed_page_through() {
        let outcome = crate::test_support::block_on(collect_header_pages(0, |_| {
            std::future::ready(Err(SyncError::SyncOff { hosted: false }))
        }));
        assert!(matches!(outcome, Err(SyncError::SyncOff { hosted: false })));
    }

    #[test]
    fn every_service_response_parses_into_the_client_types() {
        let state: StateView = response("state");
        assert_eq!(
            (
                state.current_revision,
                state.vault_epoch,
                state.device_state.as_str()
            ),
            (5, 1, "approved")
        );
        let entries: Entries = response("deviceList");
        assert_eq!(entries.entries.len(), 1);
        let devices: DevicesView = response("devices");
        assert_eq!(devices.pairings.len(), 1);
        assert!(devices.pairings[0].confirm.is_none());
        let status: PairingStatus = response("pairingStatus");
        assert!(status.answer.is_none());
        let package: PackageBody = response("keyPackage");
        assert_eq!(package.package.vault_epoch, 1);
        let headers: Headers = response("headers");
        assert_eq!(headers.headers[0].header.revision, 5);
        assert_eq!(headers.headers[0].digest, "digest");
        assert!(headers.headers[0].accepted_at_unix().is_some());
        let snapshot: ServedSnapshot = response("snapshot");
        assert_eq!(snapshot.header.revision, 5);
        assert_eq!(snapshot.ciphertext, "ciphertext");
        let accepted: Accepted = response("upload");
        assert_eq!(accepted.revision, 5);
        let checkpoints: Checkpoints = response("checkpoints");
        assert_eq!(checkpoints.checkpoints[0].checkpoint.header_revision, 5);
        assert_eq!(
            checkpoints.checkpoints[0].checkpoint.observed_at,
            1_800_000_000
        );
    }

    #[test]
    fn every_request_body_has_exactly_the_shape_the_service_decodes() {
        let entry: DeviceListEntry =
            serde_json::from_value(request("createVault")["entry"].clone()).expect("entry");
        let package: KeyPackageV3 =
            serde_json::from_value(request("approve")["package"].clone()).expect("package");
        let header: Header =
            serde_json::from_value(request("upload")["header"].clone()).expect("header");
        let to = |value: &dyn erased::Json| value.to_value();
        assert_eq!(
            to(&CreateVaultBody { entry: &entry }),
            request("createVault")
        );
        assert_eq!(
            to(&BeginPairingBody {
                device_id: "deviceBBBBBBBBBBBB01",
                signing_key: "signingkey",
                package_key: "packagekey",
                message: "message",
            }),
            request("beginPairing")
        );
        assert_eq!(to(&MessageBody { message: "message" }), request("message"));
        assert_eq!(
            to(&ApproveBody {
                entry: &entry,
                package: &package
            }),
            request("approve")
        );
        assert_eq!(
            to(&RemoveBody {
                entry: &entry,
                packages: std::slice::from_ref(&package)
            }),
            request("remove")
        );
        assert_eq!(
            to(&ActivateBody {
                package_digest: "packagedigest"
            }),
            request("activate")
        );
        assert_eq!(
            to(&UploadBody {
                header: &header,
                ciphertext: "ciphertext"
            }),
            request("upload")
        );
        assert_eq!(to(&ResetBody { vault_epoch: 2 }), request("reset"));
        let checkpoint: Checkpoint =
            serde_json::from_value(request("checkpoint")["checkpoint"].clone())
                .expect("checkpoint");
        assert_eq!(
            to(&CheckpointBody {
                checkpoint: &checkpoint
            }),
            request("checkpoint")
        );
    }

    mod erased {
        pub trait Json {
            fn to_value(&self) -> serde_json::Value;
        }
        impl<T: serde::Serialize> Json for T {
            fn to_value(&self) -> serde_json::Value {
                serde_json::to_value(self).expect("serialize")
            }
        }
    }

    #[test]
    #[ignore = "needs a self-host server with desktop challenges and a newly paired test device"]
    fn a_real_self_host_answers_the_desktop_challenge() {
        let base = std::env::var("SESAME_SYNC_E2E_URL").unwrap();
        let address = ServerAddress::parse(&base).unwrap();
        let http = crate::network::account_service::client_for_base(&base).unwrap();
        let info = crate::test_support::block_on(crate::network::server_trust::inspect_server(
            &http, &address, None, "0.7.1",
        ))
        .unwrap();
        let pin = info.pin();
        assert!(pin.capability_public_key == std::env::var("SESAME_SYNC_E2E_KEY").unwrap());
        let target = ServiceTarget::Custom { address, pin };
        let token = std::env::var("SESAME_SYNC_E2E_TOKEN_A").unwrap();
        let client =
            crate::test_support::block_on(SyncClient::for_target(&target, token, "0.7.1")).unwrap();
        assert!(matches!(
            crate::test_support::block_on(client.state()),
            Err(SyncError::NotFound)
        ));
    }

    #[test]
    fn replayed_capabilities_cannot_authorize_sync() {
        let fake = FakeSesame::new(1);
        let mut payload = fake.capability_payload();
        payload["features"]["sync"] = serde_json::json!(true);
        let captured = fake.signed(&payload);
        let inner = fake.handler();
        let server = TestServer::start(move |request| match request.path.as_str() {
            "/v1/capabilities" => Reply::json(200, &captured),
            _ => inner(request),
        });
        if let Ok(client) = connect(&custom(&server, &fake)) {
            let _ = crate::test_support::block_on(client.devices());
        }
        assert!(!sent_the_token(&server));
    }

    #[test]
    fn renewed_proof_failures_keep_their_recovery_guidance() {
        use crate::sync::coordinator::{Halt, Outcome, Trouble};
        for (next, expected) in [
            (FakeSesame::new(2), Outcome::Halt(Halt::ServerKeyChanged)),
            (
                FakeSesame {
                    capability_expires_at: "2001-01-01T00:00:00Z".into(),
                    ..FakeSesame::new(1)
                },
                Outcome::Transient(Trouble::ServerClock),
            ),
        ] {
            let fake = FakeSesame::new(1);
            let initial = sync_enabled(&fake);
            let renewed = sync_enabled(&next);
            let seen = std::sync::atomic::AtomicBool::new(false);
            let server = TestServer::start(move |request| {
                if request.path == "/v1/capabilities"
                    && seen.swap(true, std::sync::atomic::Ordering::SeqCst)
                {
                    renewed(request)
                } else {
                    initial(request)
                }
            });
            let client = connect(&custom(&server, &fake)).unwrap();
            let error = crate::test_support::block_on(client.devices())
                .err()
                .unwrap();
            assert_eq!(SyncFailure::from(error).outcome(), expected);
            assert!(!sent_the_token(&server));
        }
    }

    #[test]
    fn replay_after_client_creation_stops_before_the_next_authorized_request() {
        let fake = FakeSesame::new(1);
        let first = std::sync::OnceLock::new();
        let inner = sync_enabled(&fake);
        let server = TestServer::start(move |request| match request.path.as_str() {
            "/v1/capabilities" => first.get_or_init(|| inner(request)).clone(),
            _ => inner(request),
        });
        let client = connect(&custom(&server, &fake)).unwrap();
        let error = crate::test_support::block_on(client.devices())
            .err()
            .unwrap();
        assert_eq!(
            SyncFailure::from(error).outcome(),
            crate::sync::coordinator::Outcome::Transient(
                crate::sync::coordinator::Trouble::ServerIdentity
            )
        );
        assert!(!sent_the_token(&server));
        assert_eq!(
            server.paths(),
            ["/v1/instance", "/v1/capabilities", "/v1/capabilities"]
        );
    }

    #[test]
    fn a_pinned_server_is_checked_before_it_gets_the_token() {
        let fake = FakeSesame::new(1);
        let server = TestServer::start(sync_enabled(&fake));
        let client = connect(&custom(&server, &fake)).unwrap();
        assert_eq!(
            server.paths(),
            vec!["/v1/instance".to_string(), "/v1/capabilities".to_string()]
        );
        assert!(!sent_the_token(&server));
        let _ = crate::test_support::block_on(client.devices());
        assert!(sent_the_token(&server));
    }

    #[test]
    fn a_server_with_a_rotated_key_is_refused_before_any_token_is_sent() {
        let pinned = FakeSesame::new(1);
        let rotated = FakeSesame::new(2);
        let server = TestServer::start(rotated.handler());
        let error = connect(&custom(&server, &pinned)).err().unwrap();
        assert_eq!(
            error.outcome(),
            crate::sync::coordinator::Outcome::Halt(
                crate::sync::coordinator::Halt::ServerKeyChanged
            )
        );
        let error = String::from(error);
        assert!(error.contains("different key"), "{error}");
        assert!(!sent_the_token(&server));
        assert_eq!(server.paths(), vec!["/v1/instance".to_string()]);
    }

    #[test]
    fn a_server_that_only_repeats_the_pinned_key_is_refused() {
        let pinned = FakeSesame::new(1);
        let instance = pinned.instance();
        let mut payload = pinned.capability_payload();
        payload["features"]["sync"] = serde_json::json!(true);
        let mut forged = FakeSesame::new(2).signed(&payload);
        forged["keyId"] = serde_json::json!(pinned.key_id);
        let server = TestServer::start(move |request| match request.path.as_str() {
            "/v1/instance" => Reply::json(200, &instance),
            _ => Reply::json(200, &forged),
        });
        assert!(connect(&custom(&server, &pinned)).is_err());
        assert!(!sent_the_token(&server));
    }

    #[test]
    fn an_unreachable_pinned_server_gets_no_token() {
        let fake = FakeSesame::new(1);
        let server = TestServer::start(fake.handler());
        let target = custom(&server, &fake);
        drop(server);
        assert!(connect(&target).is_err());
    }

    #[test]
    fn a_refused_hybrid_key_names_the_server_and_other_refusals_stay_unchanged() {
        let hybrid = URL_SAFE_NO_PAD.encode([5u8; crate::sync::xwing::PUBLIC_KEY_BYTES]);
        let classical = URL_SAFE_NO_PAD.encode([5u8; 32]);
        let truncated = URL_SAFE_NO_PAD.encode([5u8; crate::sync::xwing::PUBLIC_KEY_BYTES - 1]);
        assert!(matches!(
            name_the_old_server(SyncError::Rejected, &hybrid),
            SyncError::ServerNeedsUpdate
        ));
        for key in [classical.as_str(), truncated.as_str(), "not base64!", ""] {
            assert!(matches!(
                name_the_old_server(SyncError::Rejected, key),
                SyncError::Rejected
            ));
        }
        for other in [
            SyncError::Conflict,
            SyncError::NotApproved,
            SyncError::NotFound,
            SyncError::Failed("x".into()),
        ] {
            assert!(!matches!(
                name_the_old_server(other, &hybrid),
                SyncError::ServerNeedsUpdate
            ));
        }
        let client = SyncClient::for_tests("http://127.0.0.1:1", "fictional-device-token", "key");
        assert!(matches!(
            client.classify(
                reqwest::StatusCode::BAD_REQUEST,
                None,
                br#"{"error":{"code":"sync_invalid"}}"#
            ),
            SyncError::Rejected
        ));
        assert_eq!(
            SyncError::Rejected.to_string(),
            "Sesame Sync could not complete that request."
        );
    }

    #[test]
    fn the_wait_a_busy_server_names_reaches_the_caller() {
        let server = TestServer::start(|request: &Recorded| match request.path.as_str() {
            "/v1/sync/state" => Reply::json(
                503,
                &serde_json::json!({"error":{"code":"sync_unavailable"}}),
            )
            .with_header("Retry-After", "7"),
            "/v1/sync/devices" => Reply::json(
                503,
                &serde_json::json!({"error":{"code":"rate_limit_unavailable"}}),
            ),
            "/v1/sync/key-package" => Reply::json(
                429,
                &serde_json::json!({"error":{"code":"too_many_attempts"}}),
            )
            .with_header("Retry-After", "100000"),
            "/v1/sync/snapshot" => Reply::bytes(503, b"<html>overloaded</html>".to_vec())
                .with_header("Retry-After", "soon"),
            other => panic!("unexpected route {other}"),
        });
        let client = SyncClient::for_tests(&server.base(), "fictional-device-token", "key");
        assert!(matches!(
            crate::test_support::block_on(client.state()),
            Err(SyncError::Busy {
                retry_after_secs: 7
            })
        ));
        assert!(matches!(
            crate::test_support::block_on(client.devices()),
            Err(SyncError::Busy {
                retry_after_secs: 5
            })
        ));
        assert!(matches!(
            crate::test_support::block_on(client.key_package()),
            Err(SyncError::RateLimited {
                retry_after_secs: 300
            })
        ));
        assert!(matches!(
            crate::test_support::block_on(client.snapshot()),
            Err(SyncError::Busy {
                retry_after_secs: 5
            })
        ));
    }

    #[test]
    fn an_answer_cut_off_mid_body_is_an_answer_sesame_does_not_understand() {
        let server = TestServer::start(|_| {
            crate::network::test_server::Reply::truncated(200, b"{\"vaultId\":".to_vec())
        });
        let client = SyncClient::for_tests(&server.base(), "fictional-device-token", "key");
        assert!(matches!(
            crate::test_support::block_on(client.state()),
            Err(SyncError::Unrecognized)
        ));
    }

    #[test]
    fn a_server_that_cannot_be_reached_is_told_apart_from_one_that_refused() {
        let client = SyncClient::for_tests(
            &crate::network::test_server::closed_port_base(),
            "fictional-device-token",
            "key",
        );
        assert!(matches!(
            crate::test_support::block_on(client.state()),
            Err(SyncError::Unreachable)
        ));
    }

    #[test]
    fn a_payment_or_plan_refusal_on_any_sync_write_stays_a_typed_stop() {
        let identity = DeviceIdentity::generate().expect("identity");
        let checkpoint = crate::sync::checkpoint::Checkpoint {
            version: 1,
            vault_id: "vault-fictional".into(),
            device_id: identity.device_id.clone(),
            device_list_index: 1,
            device_list_digest: "digest-fictional".into(),
            header_revision: 1,
            header_digest: "digest-fictional".into(),
            observed_at: 1_795_300_000,
            signature: String::new(),
        };
        for (code, expected) in [
            ("sync_payment_due", SyncError::PaymentDue),
            ("sync_not_entitled", SyncError::NotEntitled),
        ] {
            let body = serde_json::json!({ "error": { "code": code } });
            let server = TestServer::start(move |_| Reply::json(402, &body));
            let client =
                SyncClient::hosted_for_tests(&server.base(), "fictional-device-token", "key");
            assert_eq!(
                crate::test_support::block_on(client.post_checkpoint(&identity, &checkpoint)),
                Err(expected.clone()),
                "{code} on a checkpoint"
            );
            assert_eq!(
                crate::test_support::block_on(client.cancel_pairing(&identity, "device-fictional")),
                Err(expected.clone()),
                "{code} on a pairing write"
            );
            for status in [
                reqwest::StatusCode::PAYMENT_REQUIRED,
                reqwest::StatusCode::FORBIDDEN,
            ] {
                let body = format!("{{\"error\":{{\"code\":\"{code}\"}}}}");
                assert_eq!(
                    client.classify(status, None, body.as_bytes()),
                    expected,
                    "{code} {status}"
                );
            }
        }
    }

    #[test]
    fn a_self_hosted_server_is_never_asked_for_an_entitlement() {
        let body = br#"{"error":{"code":"sync_not_entitled"}}"#;
        let fake = FakeSesame::new(1);
        let server = TestServer::start(sync_enabled(&fake));
        let own = connect(&custom(&server, &fake)).unwrap();
        assert!(matches!(
            own.classify(reqwest::StatusCode::PAYMENT_REQUIRED, None, body),
            SyncError::SyncOff { hosted: false }
        ));
        let mut official = SyncClient::for_tests(&server.base(), "fictional-device-token", "key");
        official.entitlement_enforced = true;
        assert!(matches!(
            official.classify(reqwest::StatusCode::PAYMENT_REQUIRED, None, body),
            SyncError::NotEntitled
        ));
    }
}
