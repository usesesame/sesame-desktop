use crate::host::HostCore;
use sesame_app::network::{
    connection, desktop_sync,
    service_account::{ServiceAccount, SyncPlanSummary},
    site_pages::sesame_page_url,
};
use sesame_app::vault::ServiceConnectionStatus;
use sesame_native_ui::backend::{
    AccountHealth, AccountView, Failure, OwnServer, PlanAction, PlanLine, ServerCheck, Stamp,
};
use std::sync::Arc;

const VERSION: &str = env!("CARGO_PKG_VERSION");
pub(crate) const SITE: Option<&str> = option_env!("VITE_SESAME_SITE_ORIGIN");
const REVOKE_AT_SERVER: &str = "This desktop is disconnected, but Sesame couldn't tell the server, so it may still list this device. Revoke it in the server console.";
const REVOKE_AT_ACCOUNT: &str = "This desktop is disconnected, but Sesame couldn't tell the server, so it may still list this device. Revoke it in your Sesame account.";

pub(crate) fn disconnected(own_server: bool, revoked: bool) -> Option<&'static str> {
    (!revoked).then_some(if own_server {
        REVOKE_AT_SERVER
    } else {
        REVOKE_AT_ACCOUNT
    })
}

pub(crate) fn day(seconds: u64) -> String {
    crate::services::local_time(seconds).map_or_else(
        || "an unknown date".into(),
        |at| format!("{} {} {}", at.day(), at.month(), at.year()),
    )
}

fn named(plan: &SyncPlanSummary) -> String {
    match plan.interval.as_deref() {
        Some(interval) => format!("Sesame Sync, {interval}"),
        None => "Sesame Sync".into(),
    }
}

fn plan_line(plan: &SyncPlanSummary, billing: bool, now: u64, site: Option<&str>) -> PlanLine {
    let action = |label: &'static str, page: &str| {
        let offered = billing || page != "billing";
        sesame_page_url(page, site)
            .filter(|_| offered)
            .map(|link| PlanAction {
                label,
                url: link.into(),
            })
    };
    let line = |title: String, detail: String, action| PlanLine {
        title,
        detail,
        action,
        payment_due: false,
    };
    match plan.state.as_str() {
        "active" => {
            let detail = match (plan.ends_at, plan.renews_at) {
                (Some(ends), _) => {
                    format!("Ends on {}. The vault on this computer stays.", day(ends))
                }
                (None, Some(renews)) => format!("Renews on {}.", day(renews)),
                (None, None) => String::new(),
            };
            line(named(plan), detail, action("Manage plan", "billing"))
        }
        "payment_due" => {
            let detail = match plan.grace_ends_at.filter(|ends| *ends > now) {
                Some(ends) => format!(
                    "The last payment did not go through. Sync stops sending changes on {} unless the payment is updated. The vault on this computer is not affected.",
                    day(ends)
                ),
                None => "The last payment did not go through, so Sync no longer sends changes. Update the payment to start again. The vault on this computer is not affected.".into(),
            };
            PlanLine {
                payment_due: true,
                ..line(named(plan), detail, action("Update payment", "billing"))
            }
        }
        "included" => line(
            "Sesame Sync".into(),
            plan.ends_at.map_or_else(
                || "Included with this account.".into(),
                |ends| format!("Included with this account until {}.", day(ends)),
            ),
            None,
        ),
        "email_unverified" => line(
            "Email not verified".into(),
            "Verify the email address of this account to use Sesame Sync.".into(),
            action("Open account", "account"),
        ),
        "ended" => line(
            "Sync plan ended".into(),
            String::new(),
            action("See Sync plans", "billing"),
        ),
        "none" => line(
            "No Sync plan".into(),
            String::new(),
            action("See Sync plans", "billing"),
        ),
        _ => line(
            "Plan details are not available right now".into(),
            String::new(),
            None,
        ),
    }
}

fn standing(state: &str, own_server: bool) -> (AccountHealth, &'static str, &'static str) {
    use AccountHealth::*;
    match (state, own_server) {
        ("connected", _) => (Good, "Connected", ""),
        ("suspended", _) => (
            Trouble,
            "Suspended",
            "This account is suspended. The local vault still works, and the link will resume when access is restored.",
        ),
        ("expired", _) => (
            Ended,
            "Expired",
            "This desktop link expired. Use a new one-time code to reconnect.",
        ),
        ("revoked", _) => (
            Ended,
            "Removed",
            "This desktop was removed from the account or server. Use a new one-time code to reconnect.",
        ),
        ("rateLimited", _) => (
            Waiting,
            "Try later",
            "Status checks are temporarily limited. Wait a moment, then try again.",
        ),
        ("serviceUnavailable", true) => (
            Waiting,
            "Unavailable",
            "The server is temporarily unavailable. Try again later.",
        ),
        ("serviceUnavailable", false) => (
            Waiting,
            "Unavailable",
            "The account service is temporarily unavailable. Your local vault is unaffected.",
        ),
        ("offline", true) => (Waiting, "Offline", "Sesame could not reach the server."),
        ("offline", false) => (
            Waiting,
            "Offline",
            "Sesame could not reach the account service. Check your connection and retry.",
        ),
        ("serverKeyChanged", _) => (
            Trouble,
            "Check server",
            "Sesame could not verify this server with the saved key. Confirm the new key before you pair again.",
        ),
        ("serverClockDiffers", _) => (
            Trouble,
            "Check clocks",
            "This computer's clock and the server's clock differ. Fix the time on both and retry.",
        ),
        ("serverIncompatible", _) => (
            Trouble,
            "Update needed",
            "This server and Sesame version cannot work together. Update the older one.",
        ),
        (_, true) => (
            Trouble,
            "Check link",
            "The server answered unexpectedly. Retry, or disconnect and pair again.",
        ),
        (_, false) => (
            Trouble,
            "Check link",
            "The account service rejected this connection. Retry, then reconnect if it continues.",
        ),
    }
}

fn view(
    status: ServiceConnectionStatus,
    account: Option<ServiceAccount>,
    now: u64,
    site: Option<&str>,
) -> AccountView {
    let own_server = status.server_address.is_some();
    let (health, label, detail) = standing(&status.state, own_server);
    AccountView {
        health,
        label,
        detail: detail.into(),
        device: status.device_name.unwrap_or_default(),
        sync_off: status.connected && health == AccountHealth::Good && !status.sync_available,
        name: account
            .as_ref()
            .and_then(|account| account.username.clone().or_else(|| account.email.clone())),
        plan: account.map(|account| plan_line(&account.plan, account.billing, now, site)),
    }
}

impl HostCore {
    pub(crate) fn check_account(
        self: &Arc<Self>,
        stamp: Stamp,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        if self.current()?.0.epoch != stamp.epoch || !live() {
            return Err(Failure::Conflict);
        }
        let core = self.clone();
        std::thread::Builder::new()
            .name("account-status".into())
            .spawn(move || {
                let directory = core.paths().data_dir();
                let answer = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|_| "Sesame could not check this account. Try again.".to_owned())
                    .and_then(|runtime| {
                        runtime.block_on(desktop_sync::account_status(directory, VERSION))
                    });
                let shown = match answer {
                    Ok(None) => return,
                    Ok(Some(found)) => view(
                        found.connection,
                        found.account,
                        sesame_app::diagnostics::log::unix_now(),
                        SITE,
                    ),
                    Err(detail) => AccountView {
                        health: AccountHealth::Trouble,
                        label: "Check link",
                        detail,
                        ..Default::default()
                    },
                };
                let ended = shown.health == AccountHealth::Ended;
                core.bridge.send(sesame_native_ui::approval::Event::Account(
                    stamp.epoch,
                    Box::new(shown),
                ));
                if ended {
                    core.bridge.send(sesame_native_ui::approval::Event::Refresh);
                }
            })
            .map(|_| ())
            .map_err(|_| Failure::Storage)
    }

    pub(crate) fn inspect_own_server(
        &self,
        input: &str,
        live: &dyn Fn() -> bool,
    ) -> Result<ServerCheck, Failure> {
        let found = crate::syncing::while_live(live, async {
            connection::inspect_custom(VERSION, input)
                .await
                .map_err(|reason| Failure::Said(reason.into()))
        })?;
        Ok(ServerCheck {
            server: OwnServer {
                address: found.address,
                name: found.name,
                fingerprint: found.fingerprint,
            },
            fingerprint_in_link: found.fingerprint_in_link,
            plain_http: found.plain_http,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: Option<&str> = Some("https://site.example.test");
    const NOW: u64 = 1_795_300_000;

    fn plan(state: &str) -> SyncPlanSummary {
        SyncPlanSummary {
            state: state.into(),
            interval: Some("yearly".into()),
            renews_at: None,
            ends_at: None,
            grace_ends_at: None,
        }
    }

    #[test]
    fn a_late_payment_says_whether_sync_still_sends_changes() {
        let mut due = plan("payment_due");
        due.grace_ends_at = Some(NOW + 86_400);
        let line = plan_line(&due, true, NOW, SITE);
        assert!(line.payment_due && line.detail.contains("Sync stops sending changes on"));
        assert_eq!(
            line.action.unwrap().url,
            "https://site.example.test/account/billing"
        );
        due.grace_ends_at = Some(NOW - 1);
        let line = plan_line(&due, true, NOW, SITE);
        assert!(line.detail.contains("Sync no longer sends changes"));
        assert!(plan_line(&due, true, NOW, None).action.is_none());
    }

    #[test]
    fn each_plan_state_has_its_own_line() {
        let mut active = plan("active");
        active.renews_at = Some(NOW);
        assert!(
            plan_line(&active, true, NOW, SITE)
                .detail
                .starts_with("Renews on")
        );
        active.ends_at = Some(NOW);
        let line = plan_line(&active, true, NOW, SITE);
        assert!(line.title == "Sesame Sync, yearly" && line.detail.starts_with("Ends on"));
        assert_eq!(
            plan_line(&plan("email_unverified"), true, NOW, SITE)
                .action
                .unwrap()
                .url,
            "https://site.example.test/account"
        );
        for (state, title) in [
            ("included", "Sesame Sync"),
            ("ended", "Sync plan ended"),
            ("none", "No Sync plan"),
            ("unavailable", "Plan details are not available right now"),
        ] {
            assert_eq!(plan_line(&plan(state), true, NOW, SITE).title, title);
        }
    }

    #[test]
    fn no_billing_link_shows_while_the_server_says_billing_is_off() {
        for state in ["active", "payment_due", "ended", "none"] {
            let on = plan_line(&plan(state), true, NOW, SITE);
            let off = plan_line(&plan(state), false, NOW, SITE);
            assert!(on.action.is_some() && off.action.is_none(), "{state}");
            assert_eq!((on.title, on.detail), (off.title, off.detail));
        }
        let unverified = plan_line(&plan("email_unverified"), false, NOW, SITE);
        assert_eq!(unverified.action.unwrap().label, "Open account");
    }

    #[test]
    fn a_state_this_version_does_not_know_never_reads_as_connected() {
        for own_server in [false, true] {
            for state in ["", "surprise", "needsAttention"] {
                assert_eq!(standing(state, own_server).0, AccountHealth::Trouble);
            }
        }
        assert_eq!(standing("connected", true).0, AccountHealth::Good);
        assert_eq!(standing("revoked", false).0, AccountHealth::Ended);
    }
}
