use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use zeroize::Zeroize;

use crate::vault::service::{
    client_for_base, read_limited, read_service_connection, read_service_token, service_target,
    ServiceTarget,
};
use crate::vault::VaultResult;

const MAX_ACCOUNT_RESPONSE_BYTES: usize = 16 * 1024;
const MAX_EMAIL_LENGTH: usize = 254;
const MIN_USERNAME_LENGTH: usize = 2;
const MAX_USERNAME_LENGTH: usize = 64;

#[derive(Serialize, ts_rs::TS, Debug, Clone, PartialEq, Eq)]
#[ts(export, optional_fields)]
#[serde(rename_all = "camelCase")]
pub struct ServiceAccount {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub billing: bool,
    pub plan: SyncPlanSummary,
}

#[derive(Serialize, ts_rs::TS, Debug, Clone, PartialEq, Eq)]
#[ts(export, optional_fields)]
#[serde(rename_all = "camelCase")]
pub struct SyncPlanSummary {
    #[ts(
        type = "'included' | 'active' | 'payment_due' | 'email_unverified' | 'ended' | 'none' | 'unavailable'"
    )]
    pub state: String,
    #[ts(optional, type = "'monthly' | 'yearly'")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renews_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grace_ends_at: Option<u64>,
}

#[derive(Deserialize)]
struct AccountAnswer {
    username: Option<String>,
    email: Option<String>,
    billing: Option<serde_json::Value>,
    sync: Option<PlanAnswer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlanAnswer {
    state: String,
    interval: Option<String>,
    renews_at: Option<String>,
    ends_at: Option<String>,
    grace_ends_at: Option<String>,
}

fn plan(state: &str) -> SyncPlanSummary {
    SyncPlanSummary {
        state: state.to_string(),
        interval: None,
        renews_at: None,
        ends_at: None,
        grace_ends_at: None,
    }
}

pub(crate) fn unavailable() -> ServiceAccount {
    ServiceAccount {
        username: None,
        email: None,
        billing: false,
        plan: plan("unavailable"),
    }
}

fn shown_username(value: Option<String>) -> Option<String> {
    let value = value?;
    let bytes = value.as_bytes();
    let edge = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    let inner = |byte: u8| edge(byte) || byte == b'.' || byte == b'_' || byte == b'-';
    (bytes.len() >= MIN_USERNAME_LENGTH
        && bytes.len() <= MAX_USERNAME_LENGTH
        && bytes.iter().all(|byte| inner(*byte))
        && edge(bytes[0])
        && edge(bytes[bytes.len() - 1])
        && !value.contains(".."))
    .then_some(value)
}

fn shown_email(value: Option<String>) -> Option<String> {
    let value = value?;
    let (local, domain) = value.split_once('@')?;
    let printable = value.bytes().all(|byte| byte.is_ascii_graphic());
    (printable
        && value.len() <= MAX_EMAIL_LENGTH
        && !local.is_empty()
        && !domain.is_empty()
        && !domain.contains('@'))
    .then_some(value)
}

fn moment(value: Option<String>) -> Option<u64> {
    let parsed = time::OffsetDateTime::parse(
        value?.as_str(),
        &time::format_description::well_known::Rfc3339,
    )
    .ok()?;
    u64::try_from(parsed.unix_timestamp())
        .ok()
        .filter(|seconds| *seconds > 0)
}

fn shown_interval(value: Option<String>) -> Option<String> {
    value.filter(|interval| interval == "monthly" || interval == "yearly")
}

pub(crate) fn summarize_account(body: &[u8]) -> ServiceAccount {
    let Ok(answer) = serde_json::from_slice::<AccountAnswer>(body) else {
        return unavailable();
    };
    let Some(sync) = answer.sync else {
        return unavailable();
    };
    let summary = match sync.state.as_str() {
        "active" => SyncPlanSummary {
            interval: shown_interval(sync.interval),
            renews_at: moment(sync.renews_at),
            ends_at: moment(sync.ends_at),
            ..plan("active")
        },
        "payment_due" => SyncPlanSummary {
            interval: shown_interval(sync.interval),
            grace_ends_at: moment(sync.grace_ends_at),
            ..plan("payment_due")
        },
        "included" => SyncPlanSummary {
            ends_at: moment(sync.ends_at),
            ..plan("included")
        },
        "email_unverified" | "ended" | "none" => plan(&sync.state),
        _ => return unavailable(),
    };
    ServiceAccount {
        username: shown_username(answer.username),
        email: shown_email(answer.email),
        billing: answer.billing == Some(serde_json::Value::Bool(true)),
        plan: summary,
    }
}

pub(crate) async fn fetch_account(target: &ServiceTarget, token: &str) -> Option<ServiceAccount> {
    let ServiceTarget::Official { base_url } = target else {
        return None;
    };
    let Ok(client) = client_for_base(base_url) else {
        return Some(unavailable());
    };
    let response = client
        .get(format!("{base_url}/v1/desktop/account"))
        .header("Authorization", format!("Sesame {token}"))
        .send()
        .await;
    Some(match response {
        Ok(response) if response.status().as_u16() == 200 => {
            match read_limited(response, MAX_ACCOUNT_RESPONSE_BYTES).await {
                Some(body) => summarize_account(&body),
                None => unavailable(),
            }
        }
        _ => unavailable(),
    })
}

#[tauri::command]
pub async fn get_service_account(app: AppHandle) -> VaultResult<Option<ServiceAccount>> {
    let Ok(connection) = read_service_connection(&app) else {
        return Ok(None);
    };
    let Ok(target) = service_target(&connection) else {
        return Ok(None);
    };
    if !matches!(target, ServiceTarget::Official { .. }) {
        return Ok(None);
    }
    let Ok(mut token) = read_service_token(&connection) else {
        return Ok(Some(unavailable()));
    };
    let account = fetch_account(&target, &token).await;
    token.zeroize();
    Ok(account)
}

#[cfg(test)]
#[path = "service_account_tests.rs"]
mod tests;
