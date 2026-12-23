pub(crate) use sesame_app::network::trusted_time::{linked_time_source, LinkedTimeSource};

use crate::application::recovery_replacement::TrustedTime;
use crate::vault::VaultResult;

pub(crate) async fn trusted_time(linked: Option<LinkedTimeSource>) -> VaultResult<TrustedTime> {
    sesame_app::network::trusted_time::trusted_time(linked, crate::app_identity::APP_VERSION).await
}
