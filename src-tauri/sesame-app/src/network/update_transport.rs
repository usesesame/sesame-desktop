#[derive(Clone, Copy)]
pub(crate) struct TransferLimits {
    pub connect: Duration,
    pub read: Duration,
    pub manifest_total: Duration,
    pub download_total: Duration,
}

pub(crate) const TRANSFER_LIMITS: TransferLimits = TransferLimits {
    connect: Duration::from_secs(15),
    read: Duration::from_secs(30),
    manifest_total: Duration::from_secs(30),
    download_total: Duration::from_secs(30 * 60),
};

const MAX_REDIRECTS: usize = 5;
const RELEASE_HOST: &str = "github.com";
const RELEASE_ASSET_HOSTS: [&str; 2] = [
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];

include!("update_config.rs");

pub(crate) fn redirect_allowed(origin: &url::Url, target: &url::Url) -> bool {
    let credential_free = target.username().is_empty() && target.password().is_none();
    let same_origin = target.scheme() == origin.scheme()
        && target.host_str() == origin.host_str()
        && target.port_or_known_default() == origin.port_or_known_default();
    let release_asset = origin.host_str() == Some(RELEASE_HOST)
        && target
            .host_str()
            .is_some_and(|host| RELEASE_ASSET_HOSTS.contains(&host));
    credential_free && target.scheme() == "https" && (same_origin || release_asset)
}

fn redirect_policy() -> redirect::Policy {
    redirect::Policy::custom(|attempt| {
        let origin_allows = attempt
            .previous()
            .first()
            .is_some_and(|origin| redirect_allowed(origin, attempt.url()));
        if attempt.previous().len() > MAX_REDIRECTS {
            attempt.error("too many redirects")
        } else if origin_allows {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

pub(crate) fn bounded_client(builder: ClientBuilder, limits: TransferLimits) -> ClientBuilder {
    builder
        .connect_timeout(limits.connect)
        .read_timeout(limits.read)
        .redirect(redirect_policy())
}
