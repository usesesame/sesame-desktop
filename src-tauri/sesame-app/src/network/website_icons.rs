use super::ensure_crypto_provider;
use crate::vault::VaultResult;
use rand::Rng;
use reqwest::{redirect::Policy, Client};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Cursor,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::task::{spawn, spawn_blocking};

include!("icon_types.rs");
include!("icon_io.rs");

#[cfg(test)]
#[path = "website_icons_tests.rs"]
mod tests;

#[derive(Default)]
pub struct WebsiteIconCacheStatus {
    pub entry_count: usize,
    pub icon_count: usize,
    pub size_bytes: u64,
}

use std::sync::Mutex;

#[derive(Default)]
pub struct IconCache {
    generation: Mutex<u64>,
}

impl IconCache {
    pub fn invalidate(&self) -> VaultResult<u64> {
        let mut current = self
            .generation
            .lock()
            .map_err(|_| "Icon cache unavailable.")?;
        *current = current.wrapping_add(1);
        Ok(*current)
    }

    pub fn status(&self, path: &Path) -> VaultResult<WebsiteIconCacheStatus> {
        let _guard = self
            .generation
            .lock()
            .map_err(|_| "Icon cache unavailable.")?;
        check_directory(path)?;
        cleanup_stale_temporary_files(path);
        Ok(cache_status_at(path))
    }

    pub fn clear(&self, path: &Path) -> VaultResult<()> {
        let mut current = self
            .generation
            .lock()
            .map_err(|_| "Icon cache unavailable.")?;
        *current = current.wrapping_add(1);
        check_directory(path)?;
        if path.try_exists().map_err(|_| "Icon cache unavailable.")? {
            fs::remove_dir_all(path)
                .map_err(|_| "Sesame could not clear the website icon cache.")?;
        }
        Ok(())
    }

    pub async fn load(
        &self,
        dir: &Path,
        generation: u64,
        site: &str,
        live: impl Fn() -> bool,
    ) -> VaultResult<Option<Vec<u8>>> {
        let host = normalized_host(site)?;
        let gate = || {
            let current = self
                .generation
                .lock()
                .map_err(|_| "Icon cache unavailable.")?;
            if *current != generation || !live() {
                return Err("Website icon request cancelled.".to_owned());
            }
            check_directory(dir)?;
            Ok(current)
        };
        let (paths, mut metadata, cached, now) = {
            let _guard = gate()?;
            fs::create_dir_all(dir)
                .map_err(|_| "Sesame could not create the website icon cache.")?;
            let paths = cache_paths(dir, &cache_salt(dir)?, &host);
            let metadata = read_metadata(&paths.metadata);
            let cached = read_cached_png(&paths.image);
            (paths, metadata, cached, unix_time())
        };
        if (cached.is_some() && cache_is_fresh(&metadata, now)) || failure_is_recent(&metadata, now)
        {
            return cached.as_deref().map(pixels).transpose();
        }
        let fetched = match resolve_public_host(host).await {
            Ok(validated) => {
                drop(gate()?);
                fetch_icon(validated).await
            }
            Err(error) => Err(error),
        };
        let _guard = gate()?;
        let pixels = match fetched {
            Ok(bytes) => {
                write_atomic(&paths.image, &bytes)?;
                metadata.fetched_at = Some(now);
                metadata.failed_at = None;
                metadata.media_type = Some(PNG_MEDIA_TYPE.to_string());
                Some(pixels(&bytes)?)
            }
            Err(_) => {
                metadata.failed_at = Some(now);
                cached.as_deref().map(pixels).transpose()?
            }
        };
        write_metadata(&paths.metadata, &metadata)?;
        prune_cache(dir, &paths.metadata, &paths.image);
        Ok(pixels)
    }
}

fn check_directory(path: &Path) -> VaultResult<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() && !meta.is_symlink() => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if meta.file_attributes() & 0x400 != 0 {
                    return Err("Icon cache unavailable.".into());
                }
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err("Icon cache unavailable.".into()),
    }
}

fn pixels(bytes: &[u8]) -> VaultResult<Vec<u8>> {
    let DecodedIcon {
        width,
        height,
        rgba,
    } = decode_png(bytes)?;
    let mut result = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let i = (((2 * y + 1) * height / 32) * width + ((2 * x + 1) * width / 32)) as usize * 4;
            result.extend_from_slice(rgba.get(i..i + 4).ok_or_else(icon_format_error)?);
        }
    }
    Ok(result)
}
