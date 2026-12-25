fn cache_paths(cache_dir: &Path, salt: &[u8; CACHE_SALT_BYTES], host: &str) -> CachePaths {
    let mut hasher = Sha256::new();
    hasher.update(salt);
    hasher.update([0_u8]);
    hasher.update(host.as_bytes());
    let key = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    CachePaths {
        metadata: cache_dir.join(format!("{key}.json")),
        image: cache_dir.join(format!("{key}.img")),
    }
}

fn cache_salt(cache_dir: &Path) -> VaultResult<[u8; CACHE_SALT_BYTES]> {
    let path = cache_dir.join(CACHE_SALT_FILE);
    if let Some(salt) = read_cache_salt(&path) {
        return Ok(salt);
    }
    let mut salt = [0_u8; CACHE_SALT_BYTES];
    rand::rng().fill_bytes(&mut salt);
    match crate::vault::storage::atomic_replace(&path, &salt) {
        Ok(()) => {
            clear_unsalted_cache_entries(cache_dir);
            Ok(salt)
        }
        Err(_) => read_cache_salt(&path)
            .ok_or_else(|| "Sesame could not prepare the website icon cache.".to_string()),
    }
}

fn read_cache_salt(path: &Path) -> Option<[u8; CACHE_SALT_BYTES]> {
    let bytes = fs::read(path).ok()?;
    bytes.as_slice().try_into().ok()
}

fn clear_unsalted_cache_entries(cache_dir: &Path) {
    let Ok(items) = fs::read_dir(cache_dir) else {
        return;
    };
    for item in items.flatten() {
        let path = item.path();
        if matches!(
            path.extension().and_then(|value| value.to_str()),
            Some("json" | "img")
        ) {
            let _ = fs::remove_file(path);
        }
    }
}

fn normalized_host(site: &str) -> VaultResult<String> {
    let candidate = site.trim().trim_end_matches('.').to_ascii_lowercase();
    if candidate.is_empty()
        || candidate == "no website saved"
        || candidate == "localhost"
        || candidate.ends_with(".local")
        || !candidate.contains('.')
        || candidate.len() > 253
        || candidate.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .chars()
                    .all(|value| value.is_ascii_alphanumeric() || value == '-')
        })
    {
        return Err("This website cannot be used for icon fetching.".to_string());
    }
    let parsed = url::Url::parse(&format!("https://{candidate}/favicon.ico"))
        .map_err(|_| "This website cannot be used for icon fetching.".to_string())?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "This website cannot be used for icon fetching.".to_string())?
        .to_string();
    if host.parse::<IpAddr>().is_ok() {
        return Err("Website icons are only fetched for public domain names.".to_string());
    }
    Ok(host)
}

async fn resolve_public_host(host: String) -> VaultResult<ValidatedHost> {
    let lookup_host = host.clone();
    let addresses = spawn_blocking(move || {
        (lookup_host.as_str(), 443)
            .to_socket_addrs()
            .map(|items| items.collect::<Vec<_>>())
    })
    .await
    .map_err(|_| "Sesame could not check the website address.".to_string())?
    .map_err(|_| "Sesame could not find that website.".to_string())?;

    if addresses.is_empty() || addresses.iter().any(|address| !is_public_ip(address.ip())) {
        return Err("Website icons are only fetched from public addresses.".to_string());
    }
    Ok(ValidatedHost { host, addresses })
}

/// One redirect only: HTTPS, same registrable domain, re-checked through the public-address pin.
async fn fetch_icon(validated: ValidatedHost) -> VaultResult<Vec<u8>> {
    contain_panic(async move { fetch_site_icon(&validated).await }).await
}

async fn contain_panic<T: Send + 'static>(
    work: impl std::future::Future<Output = VaultResult<T>> + Send + 'static,
) -> VaultResult<T> {
    spawn(work)
        .await
        .map_err(|_| "Sesame could not read that website icon.".to_string())?
}

async fn fetch_site_icon(validated: &ValidatedHost) -> VaultResult<Vec<u8>> {
    let asked = Asked::default();
    let usual =
        async { read_icon(fetch_site_path(validated, "/favicon.ico", &asked).await?).await };
    sharpest_icon(usual, fetch_declared_icon(validated, &asked)).await
}

async fn sharpest_icon(
    usual: impl std::future::Future<Output = VaultResult<Vec<u8>>>,
    declared: impl std::future::Future<Output = VaultResult<Vec<u8>>>,
) -> VaultResult<Vec<u8>> {
    match usual.await {
        Ok(icon) if icon_side(&icon) >= SHARP_ICON_SIDE => Ok(icon),
        Ok(icon) => match declared.await {
            Ok(other) => Ok(larger_icon(icon, other)),
            Err(_) => Ok(icon),
        },
        Err(_) => declared.await,
    }
}

fn icon_side(png: &[u8]) -> u32 {
    png_dimensions(png).map_or(0, |(width, height)| width.max(height))
}

fn larger_icon(first: Vec<u8>, second: Vec<u8>) -> Vec<u8> {
    if icon_side(&second) > icon_side(&first) {
        second
    } else {
        first
    }
}

async fn fetch_site_path(
    validated: &ValidatedHost,
    path: &str,
    asked: &Asked,
) -> VaultResult<reqwest::Response> {
    let address = asked.note(format!("https://{}{path}", validated.host));
    let mut response = request_url(validated, &address).await?;
    if response.status().is_redirection() {
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| "That website did not provide an icon.".to_string())?;
        let target = redirect_target(&validated.host, location)?;
        let hop = resolve_public_host(target).await?;
        let address = asked.note(format!("https://{}{path}", hop.host));
        response = request_url(&hop, &address).await?;
    }
    if !response.status().is_success() {
        return Err("That website did not provide an icon.".to_string());
    }
    Ok(response)
}

async fn fetch_declared_icon(validated: &ValidatedHost, asked: &Asked) -> VaultResult<Vec<u8>> {
    let page = fetch_site_path(validated, "/", asked).await?;
    let page_url = page.url().clone();
    let html = read_limited(page, MAX_PAGE_BYTES).await?;
    let html = String::from_utf8_lossy(&html);
    let candidates = asked.leave_out(declared_icon_urls(&html, &page_url, &validated.host));
    sharpest_candidate(candidates, fetch_candidate).await
}

impl Asked {
    fn note(&self, address: String) -> String {
        if let Ok(mut asked) = self.0.lock() {
            asked.push(address.clone());
        }
        address
    }

    fn leave_out(&self, mut candidates: Vec<url::Url>) -> Vec<url::Url> {
        if let Ok(asked) = self.0.lock() {
            candidates.retain(|candidate| !asked.iter().any(|known| known == candidate.as_str()));
        }
        candidates
    }
}

async fn fetch_candidate(candidate: url::Url) -> VaultResult<Vec<u8>> {
    let refused = || "That website did not provide an icon.".to_string();
    let host = candidate.host_str().map(str::to_string);
    let target = resolve_public_host(host.ok_or_else(refused)?).await?;
    let response = request_url(&target, candidate.as_str()).await?;
    if !response.status().is_success() {
        return Err(refused());
    }
    read_icon(response).await
}

async fn sharpest_candidate<F: std::future::Future<Output = VaultResult<Vec<u8>>>>(
    candidates: Vec<url::Url>,
    fetch: impl Fn(url::Url) -> F,
) -> VaultResult<Vec<u8>> {
    let mut best: Option<Vec<u8>> = None;
    for candidate in candidates.into_iter().take(MAX_ICON_CANDIDATES) {
        let Ok(icon) = fetch(candidate).await else {
            continue;
        };
        let icon = match best.take() {
            Some(kept) => larger_icon(kept, icon),
            None => icon,
        };
        if icon_side(&icon) >= SHARP_ICON_SIDE {
            return Ok(icon);
        }
        best = Some(icon);
    }
    best.ok_or_else(|| "That website did not provide an icon.".to_string())
}

async fn read_icon(mut response: reqwest::Response) -> VaultResult<Vec<u8>> {
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    accepted_icon_media_type(content_type.as_deref())?;
    if response
        .content_length()
        .is_some_and(|length| length > MAX_ICON_BYTES as u64)
    {
        return Err("That website icon is too large.".to_string());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Sesame could not read that website icon.".to_string())?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_ICON_BYTES {
            return Err("That website icon is too large.".to_string());
        }
        bytes.extend_from_slice(&chunk);
    }
    accepted_icon_body(content_type.as_deref(), &bytes)?;
    reencode_icon(&bytes)
}

fn accepted_icon_media_type(content_type: Option<&str>) -> VaultResult<()> {
    let Some(value) = content_type else {
        return Ok(());
    };
    let media_type = value
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if ALLOWED_ICON_MEDIA_TYPES.contains(&media_type.as_str()) {
        Ok(())
    } else {
        Err("That website returned an unsupported icon format.".to_string())
    }
}

fn accepted_icon_body(content_type: Option<&str>, bytes: &[u8]) -> VaultResult<&'static str> {
    accepted_icon_media_type(content_type)?;
    if bytes.len() > MAX_ICON_BYTES {
        return Err("That website icon is too large.".to_string());
    }
    detect_image_type(bytes)
        .ok_or_else(|| "That website returned an unsupported icon format.".to_string())
}

async fn read_limited(mut response: reqwest::Response, limit: usize) -> VaultResult<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Sesame could not read that website.".to_string())?
    {
        let room = limit.saturating_sub(bytes.len());
        bytes.extend_from_slice(&chunk[..chunk.len().min(room)]);
        if bytes.len() >= limit {
            break;
        }
    }
    Ok(bytes)
}

async fn request_url(validated: &ValidatedHost, url: &str) -> VaultResult<reqwest::Response> {
    icon_client(&validated.host, &validated.addresses)?
        .get(url)
        .send()
        .await
        .map_err(|_| "Sesame could not fetch that website icon.".to_string())
}

fn declared_icon_urls(html: &str, page_url: &url::Url, site_host: &str) -> Vec<url::Url> {
    let head = match find_ascii_case_insensitive(html, "</head") {
        Some(end) => &html[..end],
        None => html,
    };
    let mut ranked: Vec<((bool, u8, u32), url::Url)> = Vec::new();
    let mut cursor = 0;
    let mut seen = 0;
    while let Some(offset) = find_ascii_case_insensitive(&head[cursor..], "<link") {
        let start = cursor + offset;
        let Some(length) = head[start..].find('>') else {
            break;
        };
        let tag = &head[start + 5..start + length];
        cursor = start + length + 1;
        seen += 1;
        if seen > MAX_LINK_TAGS {
            break;
        }
        let attributes = tag_attributes(tag);
        let rel = attribute(&attributes, "rel")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let Some(rank) = rel
            .split_ascii_whitespace()
            .filter_map(|token| match token {
                "icon" => Some(0u8),
                "apple-touch-icon" | "apple-touch-icon-precomposed" => Some(1u8),
                _ => None,
            })
            .min()
        else {
            continue;
        };
        let media_type = attribute(&attributes, "type")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let Some(href) = attribute(&attributes, "href") else {
            continue;
        };
        let href = href.trim().replace("&amp;", "&");
        if href.is_empty() || media_type.contains("svg") {
            continue;
        }
        let Ok(candidate) = page_url.join(&href) else {
            continue;
        };
        if candidate.path().to_ascii_lowercase().ends_with(".svg")
            || !allowed_icon_url(&candidate, site_host)
        {
            continue;
        }
        let sizes: Vec<u32> = attribute(&attributes, "sizes")
            .unwrap_or_default()
            .split_ascii_whitespace()
            .filter_map(|size| size.split(['x', 'X']).next()?.parse().ok())
            .collect();
        let accepted = sizes.iter().filter(|size| **size <= MAX_ICON_DIMENSION);
        let size = accepted.max().copied();
        if size.is_none() && !sizes.is_empty() {
            continue;
        }
        let blurry = size.is_some_and(|size| size < SHARP_ICON_SIDE);
        let distance = size.map_or(u32::MAX, |size| size.abs_diff(MAX_SHOWN_SIDE));
        if !ranked.iter().any(|(_, existing)| existing == &candidate) {
            ranked.push(((blurry, rank, distance), candidate));
        }
    }
    ranked.sort_by_key(|(order, _)| *order);
    ranked.into_iter().map(|(_, candidate)| candidate).collect()
}

fn allowed_icon_url(candidate: &url::Url, site_host: &str) -> bool {
    if candidate.scheme() != "https"
        || candidate.port().is_some_and(|port| port != 443)
        || !candidate.username().is_empty()
        || candidate.password().is_some()
    {
        return false;
    }
    let Some(host) = candidate.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
    if host.parse::<IpAddr>().is_ok() || host.starts_with('[') {
        return false;
    }
    let site = site_host.to_ascii_lowercase();
    let base = site.strip_prefix("www.").unwrap_or(&site);
    host == base || host.ends_with(&format!(".{base}"))
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    let needle = needle.as_bytes();
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle))
}

fn tag_attributes(tag: &str) -> Vec<(String, String)> {
    let bytes = tag.as_bytes();
    let mut attributes = Vec::new();
    let mut index = 0;
    while index < bytes.len() && attributes.len() < 32 {
        while index < bytes.len() && (bytes[index].is_ascii_whitespace() || bytes[index] == b'/') {
            index += 1;
        }
        let name_start = index;
        while index < bytes.len()
            && !bytes[index].is_ascii_whitespace()
            && bytes[index] != b'='
            && bytes[index] != b'/'
        {
            index += 1;
        }
        if name_start == index {
            index += 1;
            continue;
        }
        let name = tag[name_start..index].to_ascii_lowercase();
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        let mut value = String::new();
        if index < bytes.len() && bytes[index] == b'=' {
            index += 1;
            while index < bytes.len() && bytes[index].is_ascii_whitespace() {
                index += 1;
            }
            if index < bytes.len() && (bytes[index] == b'"' || bytes[index] == b'\'') {
                let quote = bytes[index];
                index += 1;
                let value_start = index;
                while index < bytes.len() && bytes[index] != quote {
                    index += 1;
                }
                value = tag[value_start..index].to_string();
                index += 1;
            } else {
                let value_start = index;
                while index < bytes.len() && !bytes[index].is_ascii_whitespace() {
                    index += 1;
                }
                value = tag[value_start..index].to_string();
            }
        }
        attributes.push((name, value));
    }
    attributes
}

fn attribute(attributes: &[(String, String)], name: &str) -> Option<String> {
    attributes
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.clone())
}

/// Only the bare/www equivalence is followed; anything else would let a site pick an arbitrary URL.
fn redirect_target(original: &str, location: &str) -> VaultResult<String> {
    let refused = || "That website did not provide an icon.".to_string();
    let base =
        url::Url::parse(&format!("https://{original}/favicon.ico")).map_err(|_| refused())?;
    let target = base.join(location).map_err(|_| refused())?;

    if target.scheme() != "https" || target.port().is_some_and(|port| port != 443) {
        return Err(refused());
    }
    let host = target.host_str().ok_or_else(refused)?.to_ascii_lowercase();
    let original = original.to_ascii_lowercase();
    let same_site =
        host == original || host == format!("www.{original}") || original == format!("www.{host}");
    if !same_site {
        return Err(refused());
    }
    Ok(host)
}

fn icon_client(host: &str, pinned: &[SocketAddr]) -> VaultResult<Client> {
    ensure_crypto_provider();
    Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(4))
        .timeout(Duration::from_secs(8))
        .user_agent("Sesame website icon cache/1")
        .resolve_to_addrs(host, pinned)
        .no_proxy()
        .build()
        .map_err(|_| "Sesame could not prepare the website icon request.".to_string())
}

fn detect_image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&ICO_SIGNATURE) {
        Some("image/x-icon")
    } else if bytes.starts_with(&PNG_SIGNATURE) {
        Some("image/png")
    } else {
        None
    }
}

struct DecodedIcon {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

struct IcoCandidate {
    width: u32,
    height: u32,
    offset: usize,
    size: usize,
}

fn icon_format_error() -> String {
    "That website returned an unsupported icon format.".to_string()
}

fn icon_size_error() -> String {
    "That website icon is too large.".to_string()
}

fn read_be_u32(bytes: &[u8]) -> Option<u32> {
    bytes
        .first_chunk::<4>()
        .map(|value| u32::from_be_bytes(*value))
}

fn read_le_u16(bytes: &[u8]) -> Option<u16> {
    bytes
        .first_chunk::<2>()
        .map(|value| u16::from_le_bytes(*value))
}

fn read_le_u32(bytes: &[u8]) -> Option<u32> {
    bytes
        .first_chunk::<4>()
        .map(|value| u32::from_le_bytes(*value))
}

fn read_le_i32(bytes: &[u8]) -> Option<i32> {
    bytes
        .first_chunk::<4>()
        .map(|value| i32::from_le_bytes(*value))
}

fn contain_decoder_panic<T>(work: impl FnOnce() -> VaultResult<T>) -> VaultResult<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err(icon_format_error()))
}

fn reencode_icon(bytes: &[u8]) -> VaultResult<Vec<u8>> {
    if bytes.len() > MAX_ICON_BYTES {
        return Err(icon_size_error());
    }
    if bytes.starts_with(&PNG_SIGNATURE) {
        encode_icon_png(decode_png(bytes)?)
    } else if bytes.starts_with(&ICO_SIGNATURE) {
        encode_icon_png(decode_ico(bytes)?)
    } else {
        Err(icon_format_error())
    }
}

fn png_dimensions(bytes: &[u8]) -> VaultResult<(u32, u32)> {
    if bytes.len() < 24 || !bytes.starts_with(&PNG_SIGNATURE) || &bytes[12..16] != b"IHDR" {
        return Err(icon_format_error());
    }
    if read_be_u32(&bytes[8..]).ok_or_else(icon_format_error)? != 13 {
        return Err(icon_format_error());
    }
    let width = read_be_u32(&bytes[16..]).ok_or_else(icon_format_error)?;
    let height = read_be_u32(&bytes[20..]).ok_or_else(icon_format_error)?;
    if width == 0 || height == 0 {
        return Err(icon_format_error());
    }
    if width > MAX_ICON_DIMENSION || height > MAX_ICON_DIMENSION {
        return Err(icon_size_error());
    }
    Ok((width, height))
}

fn decode_png(bytes: &[u8]) -> VaultResult<DecodedIcon> {
    contain_decoder_panic(|| decode_png_pixels(bytes))
}

fn decode_png_pixels(bytes: &[u8]) -> VaultResult<DecodedIcon> {
    let (width, height) = png_dimensions(bytes)?;
    let mut decoder = png::Decoder::new_with_limits(
        Cursor::new(bytes),
        png::Limits {
            bytes: PNG_DECODE_MEMORY_BYTES,
        },
    );
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|_| icon_format_error())?;
    let mut buffer = vec![0; reader.output_buffer_size().ok_or_else(icon_size_error)?];
    let frame = reader
        .next_frame(&mut buffer)
        .map_err(|_| icon_format_error())?;
    if frame.width != width || frame.height != height || frame.bit_depth != png::BitDepth::Eight {
        return Err(icon_format_error());
    }
    buffer.truncate(frame.buffer_size());
    Ok(DecodedIcon {
        width,
        height,
        rgba: rgba_pixels(&buffer, frame.color_type)?,
    })
}

fn rgba_pixels(pixels: &[u8], color_type: png::ColorType) -> VaultResult<Vec<u8>> {
    let mut rgba = Vec::new();
    match color_type {
        png::ColorType::Grayscale => {
            for value in pixels {
                rgba.extend_from_slice(&[*value, *value, *value, 0xff]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            if !pixels.len().is_multiple_of(2) {
                return Err(icon_format_error());
            }
            for pixel in pixels.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[pixel[0], pixel[0], pixel[0], pixel[1]]);
            }
        }
        png::ColorType::Rgb => {
            if !pixels.len().is_multiple_of(3) {
                return Err(icon_format_error());
            }
            for pixel in pixels.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 0xff]);
            }
        }
        png::ColorType::Rgba => rgba.extend_from_slice(pixels),
        png::ColorType::Indexed => return Err(icon_format_error()),
    }
    Ok(rgba)
}

fn encode_icon_png(icon: DecodedIcon) -> VaultResult<Vec<u8>> {
    if icon.width == 0
        || icon.height == 0
        || icon.width > MAX_ICON_DIMENSION
        || icon.height > MAX_ICON_DIMENSION
    {
        return Err(icon_size_error());
    }
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, icon.width, icon.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|_| icon_format_error())?;
        writer
            .write_image_data(&icon.rgba)
            .map_err(|_| icon_format_error())?;
        writer.finish().map_err(|_| icon_format_error())?;
    }
    Ok(bytes)
}

fn ico_image_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.starts_with(&PNG_SIGNATURE) {
        return png_dimensions(data).ok();
    }
    if data.len() < 12 || read_le_u32(data)? != BMP_HEADER_BYTES as u32 {
        return None;
    }
    let width = read_le_i32(&data[4..])?;
    let height = read_le_i32(&data[8..])?;
    if width <= 0 || height <= 0 || height % 2 != 0 {
        return None;
    }
    Some((u32::try_from(width).ok()?, u32::try_from(height / 2).ok()?))
}

fn largest_ico_entry(bytes: &[u8]) -> VaultResult<IcoCandidate> {
    if bytes.len() < ICO_DIRECTORY_BYTES || !bytes.starts_with(&ICO_SIGNATURE) {
        return Err(icon_format_error());
    }
    let count = read_le_u16(&bytes[4..]).ok_or_else(icon_format_error)? as usize;
    let directory_end = ICO_DIRECTORY_BYTES
        + count
            .checked_mul(ICO_ENTRY_BYTES)
            .ok_or_else(icon_format_error)?;
    if count == 0 || directory_end > bytes.len() {
        return Err(icon_format_error());
    }
    let mut best: Option<IcoCandidate> = None;
    for index in 0..count {
        let start = ICO_DIRECTORY_BYTES + index * ICO_ENTRY_BYTES;
        let entry = &bytes[start..start + ICO_ENTRY_BYTES];
        if entry[3] != 0 {
            continue;
        }
        let size = read_le_u32(&entry[8..]).ok_or_else(icon_format_error)? as usize;
        let offset = read_le_u32(&entry[12..]).ok_or_else(icon_format_error)? as usize;
        let Some(end) = offset.checked_add(size) else {
            continue;
        };
        if size == 0 || end > bytes.len() {
            continue;
        }
        let Some((width, height)) = ico_image_size(&bytes[offset..end]) else {
            continue;
        };
        if width > MAX_ICON_DIMENSION || height > MAX_ICON_DIMENSION {
            continue;
        }
        let area = u64::from(width) * u64::from(height);
        let replaces = best
            .as_ref()
            .is_none_or(|current| area > u64::from(current.width) * u64::from(current.height));
        if replaces {
            best = Some(IcoCandidate {
                width,
                height,
                offset,
                size,
            });
        }
    }
    best.ok_or_else(icon_format_error)
}

fn decode_ico(bytes: &[u8]) -> VaultResult<DecodedIcon> {
    let entry = largest_ico_entry(bytes)?;
    let data = bytes
        .get(entry.offset..entry.offset + entry.size)
        .ok_or_else(icon_format_error)?;
    if data.starts_with(&PNG_SIGNATURE) {
        decode_png(data)
    } else {
        decode_ico_bmp(entry.width, entry.height, data)
    }
}

fn bmp_palette_covers_pixels(width: u32, height: u32, data: &[u8]) -> Option<bool> {
    let bits = usize::from(read_le_u16(data.get(14..)?)?);
    if !matches!(bits, 1 | 4 | 8) {
        return Some(true);
    }
    let capacity = 1_usize << bits;
    let colors = read_le_u32(data.get(32..)?)? as usize;
    if colors == 0 || colors >= capacity {
        return Some(true);
    }
    let pixels = data.get(BMP_HEADER_BYTES + colors * 4..)?;
    let width = width as usize;
    let row_bytes = (width * bits).div_ceil(8);
    for row in 0..height as usize {
        let start = row * row_bytes.next_multiple_of(4);
        let line = pixels.get(start..start + row_bytes)?;
        for column in 0..width {
            let bit = column * bits;
            let shift = 8 - bits - bit % 8;
            if usize::from(line[bit / 8] >> shift) % capacity >= colors {
                return Some(false);
            }
        }
    }
    Some(true)
}

fn decode_ico_bmp(width: u32, height: u32, data: &[u8]) -> VaultResult<DecodedIcon> {
    contain_decoder_panic(|| decode_ico_bmp_pixels(width, height, data))
}

fn decode_ico_bmp_pixels(width: u32, height: u32, data: &[u8]) -> VaultResult<DecodedIcon> {
    if bmp_palette_covers_pixels(width, height, data) != Some(true) {
        return Err(icon_format_error());
    }
    let mut bytes = Vec::with_capacity(ICO_DIRECTORY_BYTES + ICO_ENTRY_BYTES + data.len());
    bytes.extend_from_slice(&ICO_SIGNATURE);
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.push(if width == MAX_ICON_DIMENSION {
        0
    } else {
        width as u8
    });
    bytes.push(if height == MAX_ICON_DIMENSION {
        0
    } else {
        height as u8
    });
    bytes.extend_from_slice(&[0, 0]);
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&32_u16.to_le_bytes());
    bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&((ICO_DIRECTORY_BYTES + ICO_ENTRY_BYTES) as u32).to_le_bytes());
    bytes.extend_from_slice(data);
    let directory = ico::IconDir::read(Cursor::new(bytes)).map_err(|_| icon_format_error())?;
    let image = directory
        .entries()
        .first()
        .ok_or_else(icon_format_error)?
        .decode()
        .map_err(|_| icon_format_error())?;
    Ok(DecodedIcon {
        width: image.width(),
        height: image.height(),
        rgba: image.rgba_data().to_vec(),
    })
}

fn read_metadata(path: &Path) -> CacheMetadata {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_metadata(path: &Path, metadata: &CacheMetadata) -> VaultResult<()> {
    let bytes = serde_json::to_vec(metadata)
        .map_err(|_| "Sesame could not update the website icon cache.".to_string())?;
    write_atomic(path, &bytes)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> VaultResult<()> {
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, bytes)
        .map_err(|_| "Sesame could not update the website icon cache.".to_string())?;
    if path.exists() {
        fs::remove_file(path)
            .map_err(|_| "Sesame could not update the website icon cache.".to_string())?;
    }
    fs::rename(temporary, path)
        .map_err(|_| "Sesame could not update the website icon cache.".to_string())
}

fn read_cached_png(path: &Path) -> Option<Vec<u8>> {
    if fs::metadata(path).ok()?.len() > MAX_CACHED_ICON_BYTES as u64 {
        let _ = fs::remove_file(path);
        return None;
    }
    let bytes = fs::read(path).ok()?;
    if bytes.len() > MAX_CACHED_ICON_BYTES {
        let _ = fs::remove_file(path);
        return None;
    }
    let Ok(icon) = decode_png(&bytes) else {
        let _ = fs::remove_file(path);
        return None;
    };
    let Ok(png) = encode_icon_png(icon) else {
        let _ = fs::remove_file(path);
        return None;
    };
    if png != bytes && write_atomic(path, &png).is_err() {
        let _ = fs::remove_file(path);
    }
    Some(png)
}

fn save_icon(paths: &CachePaths, png: &[u8], now: u64) -> VaultResult<()> {
    let metadata = CacheMetadata {
        fetched_at: Some(now),
        failed_at: None,
        media_type: Some(PNG_MEDIA_TYPE.to_string()),
        looked_for_larger: true,
    };
    write_atomic(&paths.image, png)?;
    write_metadata(&paths.metadata, &metadata)
}

fn cache_is_fresh(metadata: &CacheMetadata, png: &[u8], now: u64) -> bool {
    (metadata.looked_for_larger || icon_side(png) >= SHARP_ICON_SIDE)
        && metadata
            .fetched_at
            .is_some_and(|fetched| now.saturating_sub(fetched) < SUCCESS_TTL_SECS)
}

fn failure_is_recent(metadata: &CacheMetadata, now: u64) -> bool {
    metadata
        .failed_at
        .is_some_and(|failed| now.saturating_sub(failed) < FAILURE_RETRY_SECS)
}

fn unix_time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn prune_cache(cache_dir: &Path, current_metadata: &Path, current_image: &Path) {
    prune_cache_to_limits(
        cache_dir,
        current_metadata,
        current_image,
        MAX_CACHE_ENTRIES,
        MAX_CACHE_BYTES,
    );
}

fn prune_cache_to_limits(
    cache_dir: &Path,
    current_metadata: &Path,
    current_image: &Path,
    max_entries: usize,
    max_bytes: u64,
) {
    cleanup_stale_temporary_files(cache_dir);
    let Ok(items) = fs::read_dir(cache_dir) else {
        return;
    };
    let mut entries = items
        .flatten()
        .filter_map(|item| {
            let metadata_path = item.path();
            if metadata_path.extension().and_then(|value| value.to_str()) != Some("json") {
                return None;
            }
            let metadata = item.metadata().ok()?;
            let modified = metadata
                .modified()
                .ok()
                .and_then(|value| value.duration_since(UNIX_EPOCH).ok())
                .map(|value| value.as_secs())
                .unwrap_or_default();
            let image = metadata_path.with_extension("img");
            let image_size = fs::metadata(&image)
                .map(|value| value.len())
                .unwrap_or_default();
            Some((metadata_path, image, image_size, modified))
        })
        .collect::<Vec<_>>();
    entries.sort_by_key(|item| item.3);
    let mut total = entries.iter().map(|item| item.2).sum::<u64>();
    let mut count = entries.len();
    for (metadata, image, size, _) in entries {
        if count <= max_entries && total <= max_bytes {
            break;
        }
        if image == current_image || metadata == current_metadata {
            continue;
        }
        let _ = fs::remove_file(&image);
        let _ = fs::remove_file(metadata);
        total = total.saturating_sub(size);
        count = count.saturating_sub(1);
    }
}

fn cache_status_at(cache_dir: &Path) -> WebsiteIconCacheStatus {
    let Ok(items) = fs::read_dir(cache_dir) else {
        return WebsiteIconCacheStatus::default();
    };
    let mut status = WebsiteIconCacheStatus::default();
    for item in items.flatten() {
        let path = item.path();
        let extension = path.extension().and_then(|value| value.to_str());
        let size = item.metadata().map(|value| value.len()).unwrap_or_default();
        if extension == Some("json") {
            status.entry_count += 1;
            status.size_bytes = status.size_bytes.saturating_add(size);
        } else if extension == Some("img") {
            status.icon_count += 1;
            status.size_bytes = status.size_bytes.saturating_add(size);
        }
    }
    status
}

fn cleanup_stale_temporary_files(cache_dir: &Path) {
    const STALE_TEMP_SECS: u64 = 60 * 60;
    let Ok(items) = fs::read_dir(cache_dir) else {
        return;
    };
    let now = SystemTime::now();
    for item in items.flatten() {
        let path = item.path();
        if path.extension().and_then(|value| value.to_str()) != Some("tmp") {
            continue;
        }
        let stale = item
            .metadata()
            .ok()
            .and_then(|value| value.modified().ok())
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age.as_secs() >= STALE_TEMP_SECS);
        if stale {
            let _ = fs::remove_file(path);
        }
    }
}

fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_ipv4(ip),
        IpAddr::V6(ip) => is_public_ipv6(ip),
    }
}

fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        || a == 0
        || (a == 192 && b == 0 && c == 0)
        || (a == 100 && (64..=127).contains(&b))
        || (a == 198 && (18..=19).contains(&b))
        || a >= 240)
}

fn ipv4_from_segments(high: u16, low: u16) -> Ipv4Addr {
    Ipv4Addr::from((u32::from(high) << 16) | u32::from(low))
}

fn is_public_ipv6(ip: Ipv6Addr) -> bool {
    let segments = ip.segments();
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return is_public_ipv4(mapped);
    }
    if segments[0] == 0x0064 && segments[1] == 0xff9b {
        if segments[2] == 0 && segments[3..6].iter().all(|segment| *segment == 0) {
            return is_public_ipv4(ipv4_from_segments(segments[6], segments[7]));
        }
        if segments[2] == 0x0001 && segments[5..8].iter().all(|segment| *segment == 0) {
            return is_public_ipv4(ipv4_from_segments(segments[3], segments[4]));
        }
        return false;
    }
    if segments[0] == 0x2002 {
        return is_public_ipv4(ipv4_from_segments(segments[1], segments[2]));
    }
    if segments[0] == 0x2001 && segments[1] == 0 {
        return false;
    }
    if segments[..6].iter().all(|segment| *segment == 0) {
        return is_public_ipv4(ipv4_from_segments(segments[6], segments[7]));
    }
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (segments[0] & 0xfe00) == 0xfc00
        || (segments[0] & 0xffc0) == 0xfe80
        || (segments[0] & 0xffc0) == 0xfec0
        || (segments[0] == 0x0100 && segments[1..4].iter().all(|segment| *segment == 0))
        || (segments[0] == 0x2001 && segments[1] == 0x0db8))
}
