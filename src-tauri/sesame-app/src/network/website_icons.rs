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

#[cfg(test)]
#[path = "icon_io_tests.rs"]
mod icon_io_tests;

pub struct SiteIcon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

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
    ) -> VaultResult<Option<SiteIcon>> {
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
        let fresh = |png: &Vec<u8>| cache_is_fresh(&metadata, png, now);
        if cached.as_ref().is_some_and(fresh) || failure_is_recent(&metadata, now) {
            return cached.as_deref().map(shown_icon).transpose();
        }
        let fetched = match resolve_public_host(host).await {
            Ok(validated) => {
                drop(gate()?);
                fetch_icon(validated).await
            }
            Err(error) => Err(error),
        };
        let _guard = gate()?;
        let icon = match fetched {
            Ok(bytes) => {
                save_icon(&paths, &bytes, now)?;
                Some(shown_icon(&bytes)?)
            }
            Err(_) => {
                metadata.failed_at = Some(now);
                write_metadata(&paths.metadata, &metadata)?;
                cached.as_deref().map(shown_icon).transpose()?
            }
        };
        prune_cache(dir, &paths.metadata, &paths.image);
        Ok(icon)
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

fn shown_icon(png: &[u8]) -> VaultResult<SiteIcon> {
    let icon = decode_png(png)?;
    let longest = icon.width.max(icon.height);
    if longest <= MAX_SHOWN_SIDE {
        return Ok(SiteIcon {
            width: icon.width,
            height: icon.height,
            rgba: icon.rgba,
        });
    }
    let fitted = |side: u32| (side * MAX_SHOWN_SIDE / longest).max(1);
    let (width, height) = (fitted(icon.width), fitted(icon.height));
    let columns = shares(icon.width, width);
    let rows = shares(icon.height, height);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for row in &rows {
        for column in &columns {
            let mut colour = [0.0_f32; 3];
            let mut alpha = 0.0_f32;
            for (y, tall) in row {
                for (x, wide) in column {
                    let start = (y * icon.width as usize + x) * 4;
                    let pixel = icon.rgba.get(start..start + 4);
                    let pixel = pixel.ok_or_else(icon_format_error)?;
                    let share = tall * wide * f32::from(pixel[3]);
                    for (total, value) in colour.iter_mut().zip(pixel) {
                        *total += f32::from(*value) * share;
                    }
                    alpha += share;
                }
            }
            rgba.extend(colour.map(|total| (total / alpha.max(f32::EPSILON)).round() as u8));
            rgba.push(alpha.round() as u8);
        }
    }
    Ok(SiteIcon {
        width,
        height,
        rgba,
    })
}

fn shares(from: u32, to: u32) -> Vec<Vec<(usize, f32)>> {
    let step = from as f32 / to as f32;
    (0..to)
        .map(|n| {
            let (near, far) = (n as f32 * step, (n + 1) as f32 * step);
            (near as u32..(far.ceil() as u32).min(from))
                .map(|at| {
                    let covered = far.min(at as f32 + 1.0) - near.max(at as f32);
                    (at as usize, (covered / step).max(0.0))
                })
                .collect()
        })
        .collect()
}
