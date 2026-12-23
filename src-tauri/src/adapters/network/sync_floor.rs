include!("../../../sesame-app/src/network/floor_refresh.rs");

pub(crate) async fn require_sync_allowed(data_dir: &Path) -> Result<(), FloorRefusal> {
    refresh(data_dir).await;
    let can_fetch = configured_endpoint().is_ok() && candidate_trust().is_ok();
    check_allowed(env!("CARGO_PKG_VERSION"), &floor_path(data_dir), can_fetch)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attempt(at: Instant, reached: bool) -> Option<Attempt> {
        Some(Attempt { at, reached })
    }

    #[test]
    fn the_first_check_is_always_due() {
        assert!(due(None, Instant::now()));
    }

    #[test]
    fn a_confirmed_floor_is_checked_again_after_an_hour_and_not_before() {
        let start = Instant::now();
        assert!(!due(
            attempt(start, true),
            start + Duration::from_secs(59 * 60)
        ));
        assert!(due(attempt(start, true), start + REFRESH_INTERVAL));
    }

    #[test]
    fn a_failed_fetch_is_retried_in_minutes_and_not_blocked_for_an_hour() {
        let start = Instant::now();
        assert!(!due(attempt(start, false), start + Duration::from_secs(60)));
        assert!(due(attempt(start, false), start + RETRY_INTERVAL));
        assert!(RETRY_INTERVAL < REFRESH_INTERVAL);
    }
}
