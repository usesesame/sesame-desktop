//! Explicit one-password and vault-wide Have I Been Pwned range requests.
//! Only the first five hex characters of a SHA-1 hash ever leave the process.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::ensure_crypto_provider;
use reqwest::{redirect::Policy, Client};
use serde::Serialize;
use zeroize::Zeroize;

use crate::application::breach_scan::{
    password_range, BreachVerdict, LoginBreachCheck, LoginRange, ScanOutcome,
};
use crate::vault::VaultResult;

const HIBP_RANGE_URL: &str = "https://api.pwnedpasswords.com/range/";
const HIBP_TIMEOUT_SECS: u64 = 10;
const HIBP_CONNECT_TIMEOUT_SECS: u64 = 4;
const HIBP_MAX_BODY_BYTES: usize = 512 * 1024;

#[derive(Serialize, ts_rs::TS)]
#[ts(export, optional_fields)]
#[serde(rename_all = "camelCase")]
pub struct BreachCheckResult {
    pub breached: bool,
    pub count: u32,
}

pub trait RangeFetcher {
    fn fetch(&self, prefix: &str) -> impl Future<Output = Result<String, String>> + Send;
}

pub struct HibpRangeFetcher {
    client: Client,
}

impl HibpRangeFetcher {
    pub fn new() -> VaultResult<Self> {
        Ok(Self {
            client: range_client()?,
        })
    }
}

impl RangeFetcher for HibpRangeFetcher {
    fn fetch(&self, prefix: &str) -> impl Future<Output = Result<String, String>> + Send {
        let prefix = prefix.to_string();
        let client = self.client.clone();
        async move { fetch_range(&client, &prefix).await }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RangeClientPolicy {
    https_only: bool,
    follow_redirects: bool,
    connect_timeout_secs: u64,
    timeout_secs: u64,
    max_body_bytes: usize,
}

fn range_client_policy() -> RangeClientPolicy {
    RangeClientPolicy {
        https_only: true,
        follow_redirects: false,
        connect_timeout_secs: HIBP_CONNECT_TIMEOUT_SECS,
        timeout_secs: HIBP_TIMEOUT_SECS,
        max_body_bytes: HIBP_MAX_BODY_BYTES,
    }
}

pub fn range_client() -> VaultResult<Client> {
    ensure_crypto_provider();
    let policy = range_client_policy();
    Client::builder()
        .https_only(policy.https_only)
        .redirect(if policy.follow_redirects {
            Policy::limited(1)
        } else {
            Policy::none()
        })
        .connect_timeout(Duration::from_secs(policy.connect_timeout_secs))
        .timeout(Duration::from_secs(policy.timeout_secs))
        .build()
        .map_err(|_| "Sesame could not prepare the breach check request.".to_string())
}

fn body_exceeds_limit(current: usize, chunk: usize, limit: usize) -> bool {
    current.saturating_add(chunk) > limit
}

pub async fn fetch_range(client: &Client, prefix: &str) -> VaultResult<String> {
    let mut response = client
        .get(format!("{HIBP_RANGE_URL}{prefix}"))
        .header("Add-Padding", "true")
        .send()
        .await
        .map_err(|_| "Sesame could not reach the breach-check service. Try again.".to_string())?;
    if !response.status().is_success() {
        return Err("Sesame could not reach the breach-check service. Try again.".to_string());
    }
    let limit = range_client_policy().max_body_bytes;
    let expected = response
        .content_length()
        .map_or(0, |length| usize::try_from(length).unwrap_or(limit));
    let mut bytes = Vec::with_capacity(expected.min(limit));
    while let Some(chunk) = response.chunk().await.map_err(|_| unreadable_range())? {
        append_range_chunk(&mut bytes, &chunk, limit)?;
    }
    finish_range_body(bytes)
}

fn unreadable_range() -> String {
    "Sesame could not read the breach-check response.".to_string()
}

fn append_range_chunk(bytes: &mut Vec<u8>, chunk: &[u8], limit: usize) -> VaultResult<()> {
    if body_exceeds_limit(bytes.len(), chunk.len(), limit) {
        return Err(unreadable_range());
    }
    bytes.extend_from_slice(chunk);
    Ok(())
}

fn finish_range_body(bytes: Vec<u8>) -> VaultResult<String> {
    String::from_utf8(bytes).map_err(|_| unreadable_range())
}

/// `None` means the suffix did not appear in the range at all. A suffix that
/// did appear counts as a match even if the service sent an unreadable count.
pub fn count_for_suffix(body: &str, suffix: &str) -> Option<u32> {
    for line in body.lines() {
        if let Some((candidate, count)) = line.split_once(':') {
            if candidate.eq_ignore_ascii_case(suffix) {
                return Some(count.trim().parse::<u32>().unwrap_or(1));
            }
        }
    }
    None
}

/// One range per distinct prefix, in prefix order; a prefix shared by several
/// logins is fetched once. Only a failing whole scan reports unknown; a failed
/// range leaves every login behind it unknown, never safe.
pub async fn scan_logins<F: RangeFetcher>(
    logins: Vec<LoginRange>,
    fetcher: &F,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(usize, usize),
) -> ScanOutcome {
    let total = logins.len();
    let mut by_prefix: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, login) in logins.iter().enumerate() {
        by_prefix
            .entry(login.prefix.as_str())
            .or_default()
            .push(index);
    }

    let mut checks: Vec<Option<LoginBreachCheck>> = (0..total).map(|_| None).collect();
    let mut checked = 0;
    for (prefix, indexes) in &by_prefix {
        if cancel.load(Ordering::Acquire) {
            return ScanOutcome {
                cancelled: true,
                checks: Vec::new(),
            };
        }
        let verdicts = match fetcher.fetch(prefix).await {
            Ok(body) => indexes
                .iter()
                .map(|index| {
                    let count = count_for_suffix(&body, &logins[*index].suffix).unwrap_or(0);
                    (
                        *index,
                        if count > 0 {
                            BreachVerdict::Breached
                        } else {
                            BreachVerdict::Safe
                        },
                        count,
                    )
                })
                .collect::<Vec<_>>(),
            Err(_) => indexes
                .iter()
                .map(|index| (*index, BreachVerdict::Unknown, 0))
                .collect::<Vec<_>>(),
        };
        for (index, verdict, count) in verdicts {
            checks[index] = Some(LoginBreachCheck {
                id: logins[index].id.clone(),
                verdict,
                count,
            });
        }
        checked += indexes.len();
        on_progress(checked, total);
    }

    ScanOutcome {
        cancelled: false,
        checks: checks.into_iter().flatten().collect(),
    }
}

pub async fn check_password_breach(password: String) -> VaultResult<BreachCheckResult> {
    let mut password = password;
    let range = password_range(&password);
    password.zeroize();

    let client = range_client()?;
    let body = fetch_range(&client, &range.prefix).await?;
    let count = count_for_suffix(&body, &range.suffix).unwrap_or(0);
    Ok(BreachCheckResult {
        breached: count > 0,
        count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::breach_scan::SHA1_PREFIX_CHARS;
    use sha1::{Digest, Sha1};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct FakeFetcher {
        seen: Mutex<Vec<String>>,
        bodies: Mutex<HashMap<String, String>>,
        failing: Vec<String>,
        cancel_after: Option<usize>,
        cancel: Option<Arc<AtomicBool>>,
    }

    impl FakeFetcher {
        fn with_body(mut self, prefix: &str, body: &str) -> Self {
            self.bodies
                .get_mut()
                .expect("bodies lock")
                .insert(prefix.to_string(), body.to_string());
            self
        }

        fn failing(mut self, prefix: &str) -> Self {
            self.failing.push(prefix.to_string());
            self
        }

        fn cancelling_after(mut self, call: usize, cancel: Arc<AtomicBool>) -> Self {
            self.cancel_after = Some(call);
            self.cancel = Some(cancel);
            self
        }
    }

    impl RangeFetcher for FakeFetcher {
        fn fetch(&self, prefix: &str) -> impl Future<Output = Result<String, String>> + Send {
            let call = {
                let mut seen = self.seen.lock().expect("seen lock");
                seen.push(prefix.to_string());
                seen.len() - 1
            };
            if self.cancel_after == Some(call) {
                if let Some(cancel) = &self.cancel {
                    cancel.store(true, Ordering::Release);
                }
            }
            if self.failing.iter().any(|failed| failed.as_str() == prefix) {
                return std::future::ready(Err("fake transport failed".to_string()));
            }
            let body = self
                .bodies
                .lock()
                .expect("bodies lock")
                .get(prefix)
                .cloned()
                .unwrap_or_default();
            std::future::ready(Ok(body))
        }
    }

    fn login(id: &str, password: &str) -> LoginRange {
        let range = password_range(password);
        LoginRange {
            id: id.to_string(),
            prefix: range.prefix,
            suffix: range.suffix,
        }
    }

    fn password_hash(password: &str) -> String {
        let mut hasher = Sha1::new();
        hasher.update(password.as_bytes());
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect()
    }

    #[test]
    fn only_the_five_character_prefix_reaches_the_fetcher() {
        let passwords = ["fictional-one", "fictional-two"];
        let fetcher = FakeFetcher::default();
        let cancel = AtomicBool::new(false);
        let logins = passwords
            .iter()
            .enumerate()
            .map(|(index, password)| login(&format!("login-{index}"), password))
            .collect::<Vec<_>>();
        let outcome =
            crate::test_support::block_on(scan_logins(logins, &fetcher, &cancel, |_, _| {}));

        let seen = fetcher.seen.lock().expect("seen lock").clone();
        assert_eq!(seen.len(), 2);
        for prefix in &seen {
            assert_eq!(prefix.len(), SHA1_PREFIX_CHARS);
            assert!(prefix.chars().all(|value| value.is_ascii_hexdigit()));
        }
        let serialized = serde_json::to_string(&outcome.checks).expect("serialized checks");
        for password in passwords {
            assert!(!serialized.contains(password));
            assert!(!serialized.contains(&password_hash(password)));
        }
    }

    #[test]
    fn a_cancelled_scan_stops_before_the_next_request() {
        let cancel = Arc::new(AtomicBool::new(false));
        let fetcher = FakeFetcher::default().cancelling_after(0, cancel.clone());
        let logins = vec![
            login("login-a", "fictional-one"),
            login("login-b", "fictional-two"),
        ];
        let outcome =
            crate::test_support::block_on(scan_logins(logins, &fetcher, &cancel, |_, _| {}));

        assert!(outcome.cancelled);
        assert!(outcome.checks.is_empty());
        assert_eq!(fetcher.seen.lock().expect("seen lock").len(), 1);
    }

    #[test]
    fn a_failed_range_is_unknown_and_never_safe() {
        let failing = password_range("fictional-one");
        let healthy = password_range("fictional-two");
        let fetcher = FakeFetcher::default().failing(&failing.prefix);
        let cancel = AtomicBool::new(false);
        let logins = vec![
            LoginRange {
                id: "login-a".to_string(),
                prefix: failing.prefix,
                suffix: failing.suffix,
            },
            LoginRange {
                id: "login-b".to_string(),
                prefix: healthy.prefix,
                suffix: healthy.suffix,
            },
        ];
        let outcome =
            crate::test_support::block_on(scan_logins(logins, &fetcher, &cancel, |_, _| {}));

        let failed = outcome
            .checks
            .iter()
            .find(|check| check.id == "login-a")
            .expect("first check");
        assert_eq!(failed.verdict, BreachVerdict::Unknown);
        let other = outcome
            .checks
            .iter()
            .find(|check| check.id == "login-b")
            .expect("second check");
        assert_eq!(other.verdict, BreachVerdict::Safe);
    }

    #[test]
    fn a_matching_suffix_is_reported_as_breached_with_its_count() {
        let range = password_range("fictional-one");
        let body = format!(
            "00000000000000000000000000000000000A:3\r\n{}:17\r\n",
            *range.suffix
        );
        let fetcher = FakeFetcher::default().with_body(&range.prefix, &body);
        let cancel = AtomicBool::new(false);
        let outcome = crate::test_support::block_on(scan_logins(
            vec![LoginRange {
                id: "login-a".to_string(),
                prefix: range.prefix,
                suffix: range.suffix,
            }],
            &fetcher,
            &cancel,
            |_, _| {},
        ));

        assert_eq!(outcome.checks.len(), 1);
        assert_eq!(outcome.checks[0].verdict, BreachVerdict::Breached);
        assert_eq!(outcome.checks[0].count, 17);
    }

    #[test]
    fn a_present_suffix_with_an_unreadable_count_is_still_a_match() {
        let range = password_range("fictional-one");
        let body = format!("{}:oops\r\n", *range.suffix);
        assert_eq!(count_for_suffix(&body, &range.suffix), Some(1));
        assert_eq!(
            count_for_suffix(&body, "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
            None
        );
    }

    #[test]
    fn shared_prefixes_use_one_request() {
        let fetcher = FakeFetcher::default();
        let cancel = AtomicBool::new(false);
        let range = password_range("fictional-one");
        let first = LoginRange {
            id: "login-a".to_string(),
            prefix: range.prefix.clone(),
            suffix: range.suffix.clone(),
        };
        let twin = LoginRange {
            id: "login-b".to_string(),
            prefix: range.prefix,
            suffix: range.suffix,
        };
        let outcome = crate::test_support::block_on(scan_logins(
            vec![first, twin],
            &fetcher,
            &cancel,
            |_, _| {},
        ));

        assert_eq!(fetcher.seen.lock().expect("seen lock").len(), 1);
        assert_eq!(outcome.checks.len(), 2);
    }

    #[test]
    fn the_range_client_uses_the_hardened_settings() {
        let policy = range_client_policy();
        assert!(policy.https_only);
        assert!(!policy.follow_redirects);
        assert_eq!(policy.max_body_bytes, 512 * 1024);
        assert!(policy.timeout_secs > 0);
        assert!(policy.connect_timeout_secs > 0);
        assert!(policy.connect_timeout_secs <= policy.timeout_secs);
    }

    #[test]
    fn the_range_client_refuses_a_plain_http_endpoint() {
        let client = range_client().expect("range client");
        let error =
            crate::test_support::block_on(client.get("http://127.0.0.1:1/range/ABCDE").send())
                .expect_err("plain http refused");
        assert!(error.is_builder());
    }

    const NETWORK_CHUNK: usize = 16 * 1024;

    fn generated_range(lines: usize, count: &str, last: Option<(&str, u32)>) -> String {
        let mut body = String::new();
        for index in 0..lines {
            let fictional =
                (index as u128 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15_F39C_C060_5CED_C835);
            body.push_str(&format!("{fictional:035X}:{count}\r\n"));
        }
        if let Some((suffix, hits)) = last {
            body.push_str(&format!("{suffix}:{hits}\r\n"));
        }
        body
    }

    fn read_in_chunks(body: &[u8]) -> (Result<String, String>, usize) {
        let mut bytes = Vec::new();
        let mut largest = 0;
        for chunk in body.chunks(NETWORK_CHUNK) {
            let appended = append_range_chunk(&mut bytes, chunk, HIBP_MAX_BODY_BYTES);
            largest = largest.max(bytes.len());
            if let Err(error) = appended {
                return (Err(error), largest);
            }
        }
        (finish_range_body(bytes), largest)
    }

    #[test]
    fn a_padded_range_the_size_the_service_sends_is_read() {
        let range = password_range("fictional-one");
        let body = generated_range(2_700, "0", Some((&range.suffix, 42)));
        assert!(body.len() > 100_000);
        let (read, _) = read_in_chunks(body.as_bytes());
        let read = read.expect("a full padded range is read");
        assert_eq!(count_for_suffix(&read, &range.suffix), Some(42));
    }

    #[test]
    fn a_range_with_room_to_grow_is_read() {
        let body = generated_range(4_000, "12345678", None);
        assert!(body.len() > 180_000);
        let (read, _) = read_in_chunks(body.as_bytes());
        assert_eq!(read.expect("a larger range is read").len(), body.len());
    }

    #[test]
    fn a_body_past_the_limit_is_refused_before_it_is_stored() {
        let body = vec![b'A'; HIBP_MAX_BODY_BYTES + 1];
        let (read, largest) = read_in_chunks(&body);
        assert!(read.is_err());
        assert!(largest <= HIBP_MAX_BODY_BYTES);
    }

    #[test]
    fn a_suffix_present_only_as_padding_is_safe() {
        let range = password_range("fictional-one");
        let body = format!("{}:0\r\n", *range.suffix);
        let fetcher = FakeFetcher::default().with_body(&range.prefix, &body);
        let cancel = AtomicBool::new(false);
        let outcome = crate::test_support::block_on(scan_logins(
            vec![LoginRange {
                id: "login-a".to_string(),
                prefix: range.prefix,
                suffix: range.suffix,
            }],
            &fetcher,
            &cancel,
            |_, _| {},
        ));
        assert_eq!(outcome.checks[0].verdict, BreachVerdict::Safe);
        assert_eq!(outcome.checks[0].count, 0);
    }

    #[test]
    fn an_oversized_range_body_is_refused() {
        assert!(!body_exceeds_limit(
            0,
            HIBP_MAX_BODY_BYTES,
            HIBP_MAX_BODY_BYTES
        ));
        assert!(body_exceeds_limit(
            0,
            HIBP_MAX_BODY_BYTES + 1,
            HIBP_MAX_BODY_BYTES
        ));
        assert!(body_exceeds_limit(
            HIBP_MAX_BODY_BYTES - 1,
            2,
            HIBP_MAX_BODY_BYTES
        ));
        assert!(!body_exceeds_limit(
            HIBP_MAX_BODY_BYTES - 1,
            1,
            HIBP_MAX_BODY_BYTES
        ));
    }
}
