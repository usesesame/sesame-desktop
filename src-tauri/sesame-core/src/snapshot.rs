use std::collections::HashMap;
use std::ops::Deref;
use totp_rs::{Algorithm as TotpAlgorithm, Builder as TotpBuilder, Secret, Totp};
use zeroize::Zeroize;

use crate::{
    card_expiry::{card_expiry, CardExpiry},
    password_analysis::analyse_password,
    two_factor::{site_offers_two_factor, MAX_TWO_FACTOR_LOGINS},
    types::*,
    util::{domain_from_url, initials_for, unix_timestamp},
    VaultEntry, VaultPayload,
};

pub fn snapshot_for(payload: &VaultPayload) -> VaultSnapshot {
    let security = security_summary(payload);
    let duplicate_keys = duplicate_key_counts(payload);
    let password_counts = password_counts(payload);
    let mut entries = Vec::new();
    let mut items = Vec::new();
    let mut active_items = payload.item_views();
    for item in &active_items {
        if let TaggedItem::Login(entry) = &item {
            let reused = !entry.password.is_empty()
                && password_counts.get(&entry.password).copied().unwrap_or(0) > 1;
            let password = analyse_password(entry, reused);
            let issue_kinds = issue_kinds_for(entry, &duplicate_keys, &password_counts);
            entries.push(VaultEntrySummary {
                id: entry.id.clone(),
                title: entry.title.clone(),
                site: domain_from_url(&entry.url),
                initials: initials_for(&entry.title),
                folder_id: entry.folder_id.clone(),
                folder: folder_name_for(payload, entry),
                favourite: entry.favourite,
                last_used_at: entry.last_used_at,
                password_score: password.score,
                password_issues: password.issues,
                security_level: if issue_kinds.is_empty() {
                    "good"
                } else {
                    "needs-work"
                },
                issue_kinds,
                tags: entry.tags.clone(),
                updated_at: entry.updated_at,
            });
            continue;
        }
        items.push(item_summary_for(payload, item));
    }
    active_items.zeroize();
    drop(password_counts);
    entries.sort_by_key(|entry| entry.title.to_lowercase());
    items.sort_by_key(|item| item.title.to_lowercase());
    let mut trash = crate::trash::trash_summaries(payload);
    trash.sort_by_key(|entry| std::cmp::Reverse(entry.deleted_at));
    let history = crate::history::history_summaries(payload);
    VaultSnapshot {
        vault_name: payload.vault_name.clone(),
        vault_id: payload.vault_id.clone(),
        revision: payload.revision,
        folders: payload.folders.clone(),
        entries,
        items,
        trash,
        history,
        security,
    }
}

fn item_summary_for(payload: &VaultPayload, item: &TaggedItem) -> VaultItemSummary {
    let preview = item.preview();
    let metadata = item.metadata();
    VaultItemSummary {
        id: item.id().to_string(),
        kind: item.kind(),
        initials: initials_for(&preview.title),
        title: preview.title,
        subtitle: preview.detail.unwrap_or_default(),
        folder: folder_name(payload, metadata.item_folder_id()),
        folder_id: metadata.item_folder_id().map(str::to_string),
        favourite: metadata.item_favourite(),
        last_used_at: metadata.item_last_used_at(),
        updated_at: metadata.item_updated_at(),
        tags: metadata.item_tags().to_vec(),
    }
}

pub fn security_summary(payload: &VaultPayload) -> SecuritySummary {
    let duplicate_keys = duplicate_key_counts(payload);
    let passwords = password_counts(payload);
    let mut good = 0;
    let mut duplicate_candidates = 0;
    let mut weak_or_reused_count = 0;
    let mut weak_passwords = 0;
    let mut common_passwords = 0;
    let mut reused_passwords = 0;
    let mut compromised_patterns = 0;
    let mut old_passwords = 0;
    let mut missing_urls = 0;
    let mut no_totp = 0;
    let mut missing_recovery = 0;
    let mut expired_cards = 0;
    let mut expiring_cards = 0;
    let mut two_factor_sites = 0;
    let mut two_factor_logins = Vec::new();

    let today = time::OffsetDateTime::now_utc().date();
    for card in &payload.cards {
        match card_expiry(&card.expiry_month, &card.expiry_year, today) {
            CardExpiry::Expired => expired_cards += 1,
            CardExpiry::Expiring => expiring_cards += 1,
            CardExpiry::Current | CardExpiry::Unreadable => {}
        }
    }

    for entry in &payload.entries {
        let duplicate = duplicate_keys
            .get(&duplicate_key(entry))
            .copied()
            .unwrap_or(0)
            > 1;
        let reused =
            !entry.password.is_empty() && passwords.get(&entry.password).copied().unwrap_or(0) > 1;
        let password = analyse_password(entry, reused);
        let password_needs_work = !password.issues.is_empty();
        let url_missing = entry.url.is_empty();
        let totp_missing = entry.totp.as_deref().unwrap_or_default().is_empty();
        let recovery_missing = !entry.recovery_not_applicable
            && entry.backup_codes.is_empty()
            && entry
                .recovery_email
                .as_deref()
                .unwrap_or_default()
                .is_empty()
            && entry
                .recovery_phone
                .as_deref()
                .unwrap_or_default()
                .is_empty();
        if !duplicate && !password_needs_work && !url_missing && !totp_missing && !recovery_missing
        {
            good += 1;
        }
        if duplicate {
            duplicate_candidates += 1;
        }
        if password_needs_work {
            weak_or_reused_count += 1;
        }
        weak_passwords += usize::from(password.has("weak-password"));
        common_passwords += usize::from(password.has("common-password"));
        reused_passwords += usize::from(password.has("reused-password"));
        compromised_patterns += usize::from(password.has("compromised-pattern"));
        old_passwords += usize::from(password.has("old-password"));
        if url_missing {
            missing_urls += 1;
        }
        if totp_missing {
            no_totp += 1;
        }
        if recovery_missing {
            missing_recovery += 1;
        }
        let matched_site = std::iter::once(&entry.url)
            .chain(entry.urls.iter())
            .map(|url| domain_from_url(url))
            .find(|site| site_offers_two_factor(site));
        if let Some(site) = matched_site {
            two_factor_sites += 1;
            if two_factor_logins.len() < MAX_TWO_FACTOR_LOGINS {
                two_factor_logins.push(TwoFactorSiteLogin {
                    id: entry.id.clone(),
                    title: entry.title.clone(),
                    site,
                });
            }
        }
    }

    drop(passwords);
    SecuritySummary {
        good,
        needs_attention: duplicate_candidates
            + weak_or_reused_count
            + missing_urls
            + no_totp
            + missing_recovery
            + expired_cards
            + expiring_cards
            + two_factor_sites,
        duplicate_candidates,
        weak_or_reused: weak_or_reused_count,
        weak_passwords,
        common_passwords,
        reused_passwords,
        compromised_patterns,
        old_passwords,
        missing_urls,
        no_totp,
        missing_recovery,
        expired_cards,
        expiring_cards,
        two_factor_sites,
        two_factor_logins,
    }
}

pub fn login_card_for(folders: &[Folder], entry: &VaultEntry) -> LoginCard {
    let (totp_code, totp_remaining) = entry
        .totp
        .as_deref()
        .and_then(current_totp)
        .map(|(code, remaining, _)| (code, remaining))
        .map_or((None, None), |(code, remaining)| {
            (Some(code), Some(remaining))
        });
    let (custom_fields, secret_fields) =
        crate::secret_fields::redacted_custom_fields(&entry.custom_fields);
    let mut addresses = vec![entry.url.clone()];
    addresses.extend(entry.urls.iter().filter(|url| *url != &entry.url).cloned());
    let active =
        |value: &str| crate::util::saved_web_url(value).map(|_| crate::util::normalise_url(value));
    let url = active(&entry.url).unwrap_or_default();
    let mut urls = vec![url.clone()];
    urls.extend(addresses.iter().skip(1).filter_map(|value| active(value)));
    LoginCard {
        id: entry.id.clone(),
        title: entry.title.clone(),
        site: domain_from_url(&entry.url),
        initials: initials_for(&entry.title),
        editor_addresses: (addresses != urls).then_some(addresses),
        url,
        urls,
        tags: entry.tags.clone(),
        username: entry.username.clone(),
        email: entry.email.clone(),
        has_password: !entry.password.is_empty(),
        folder_id: entry.folder_id.clone(),
        folder: folder_name_from(folders, entry.folder_id.as_deref(), &entry.folder),
        favourite: entry.favourite,
        last_used_at: entry.last_used_at,
        has_totp: entry.totp.as_deref().is_some_and(|seed| !seed.is_empty()),
        totp_code,
        totp_remaining,
        backup_code_count: entry.backup_codes.len(),
        recovery_email: entry.recovery_email.clone(),
        recovery_phone: entry.recovery_phone.clone(),
        recovery_not_applicable: entry.recovery_not_applicable,
        notes: entry.notes.clone(),
        match_rule: entry.match_rule,
        custom_fields,
        secret_fields,
        passkeys: entry
            .passkeys
            .iter()
            .map(|passkey| PasskeySummary {
                rp_id: passkey.rp_id.clone(),
                username: passkey.username.clone(),
                created_at: passkey.created_at,
            })
            .collect(),
    }
}

pub fn merge_comparison_for(group: &[&VaultEntry]) -> MergeComparison {
    let field = |name: &str, label: &str, secret: bool, read: &dyn Fn(&VaultEntry) -> String| {
        let values: Vec<String> = group.iter().map(|entry| read(entry)).collect();
        let differs = values.iter().any(|value| Some(value) != values.first());
        let options = group
            .iter()
            .zip(values)
            .map(|(entry, mut value)| {
                let present = !value.is_empty();
                let value = if secret {
                    value.zeroize();
                    None
                } else {
                    Some(value)
                };
                MergeFieldOption {
                    entry_id: entry.id.clone(),
                    present,
                    value,
                }
            })
            .collect();
        MergeField {
            field: name.to_string(),
            label: label.to_string(),
            secret,
            differs,
            options,
        }
    };

    MergeComparison {
        entries: group
            .iter()
            .map(|entry| MergeCandidate {
                id: entry.id.clone(),
                title: entry.title.clone(),
                site: domain_from_url(&entry.url),
                username: entry.username.clone(),
                updated_at: entry.updated_at,
                revision: entry.revision,
            })
            .collect(),
        fields: vec![
            field("title", "Name", false, &|entry| entry.title.clone()),
            field("url", "Website", false, &|entry| entry.url.clone()),
            field("username", "Username", false, &|entry| {
                entry.username.clone()
            }),
            field("email", "Email", false, &|entry| entry.email.clone()),
            field("password", "Password", true, &|entry| {
                entry.password.clone()
            }),
            field("totp", "2FA secret", true, &|entry| {
                entry.totp.clone().unwrap_or_default()
            }),
            field("notes", "Notes", true, &|entry| {
                entry.notes.clone().unwrap_or_default()
            }),
            field("recoveryEmail", "Recovery email", false, &|entry| {
                entry.recovery_email.clone().unwrap_or_default()
            }),
            field("recoveryPhone", "Recovery phone", false, &|entry| {
                entry.recovery_phone.clone().unwrap_or_default()
            }),
            field("backupCodes", "Backup codes", true, &|entry| {
                entry.backup_codes.join("\n")
            }),
            field("matchRule", "Browser filling", false, &|entry| {
                match_rule_label(entry.match_rule).to_string()
            }),
            custom_fields_comparison(group),
        ],
    }
}

fn match_rule_label(rule: MatchRule) -> &'static str {
    match rule {
        MatchRule::Exact => "This address only",
        MatchRule::Site => "Whole site",
        MatchRule::Never => "Never fill",
    }
}

fn custom_fields_comparison(group: &[&VaultEntry]) -> MergeField {
    let contents: Vec<zeroize::Zeroizing<String>> = group
        .iter()
        .map(|entry| {
            let mut content = zeroize::Zeroizing::new(String::new());
            for field in &entry.custom_fields {
                for part in [&field.label, &field.kind, &field.value] {
                    content.push_str(&part.len().to_string());
                    content.push(':');
                    content.push_str(part);
                }
            }
            content
        })
        .collect();
    let differs = contents
        .iter()
        .any(|content| Some(content) != contents.first());
    let options = group
        .iter()
        .map(|entry| {
            let labels = entry
                .custom_fields
                .iter()
                .map(|field| field.label.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            MergeFieldOption {
                entry_id: entry.id.clone(),
                present: !entry.custom_fields.is_empty(),
                value: Some(labels),
            }
        })
        .collect();
    MergeField {
        field: "customFields".to_string(),
        label: "Custom fields".to_string(),
        secret: false,
        differs,
        options,
    }
}

pub fn login_summary_for(entry: &VaultEntry) -> LoginSummary {
    LoginSummary {
        id: entry.id.clone(),
        title: entry.title.clone(),
        site: domain_from_url(&entry.url),
        username: entry.username.clone(),
        initials: initials_for(&entry.title),
        duplicate_key: duplicate_key(entry),
    }
}

pub fn duplicate_groups_from_summaries(summaries: Vec<LoginSummary>) -> Vec<DuplicateGroup> {
    let mut by_key = HashMap::new();
    for summary in summaries {
        if summary.duplicate_key != ":" {
            by_key
                .entry(summary.duplicate_key.clone())
                .or_insert_with(Vec::new)
                .push(summary);
        }
    }
    let mut groups = by_key
        .into_iter()
        .filter_map(|(id, entries)| {
            if entries.len() < 2 {
                return None;
            }
            let site = entries[0].site.clone();
            let label = if site.is_empty() {
                entries[0].title.clone()
            } else {
                site.clone()
            };
            Some(DuplicateGroup {
                id,
                label,
                site,
                entries: entries
                    .into_iter()
                    .map(|entry| CleanupEntry {
                        id: entry.id,
                        title: entry.title,
                        site: entry.site,
                        username: entry.username,
                        initials: entry.initials,
                        reason: "Same website and username",
                    })
                    .collect(),
            })
        })
        .collect::<Vec<_>>();
    groups.sort_by(|left, right| left.id.cmp(&right.id));
    groups
}

/// Returns the code, the seconds left in the window, and the window length.
pub fn current_totp(value: &str) -> Option<(String, u64, u64)> {
    totp_at(value, unix_timestamp())
}

pub fn totp_at(value: &str, now: u64) -> Option<(String, u64, u64)> {
    let totp = totp_from_value(value)?;
    let code = totp.generate(now).to_string();
    let step = totp.step();
    let remaining = step - (now % step);
    Some((code, remaining, step))
}

// Real sites issue 80-bit secrets; the RFC's 128-bit floor would reject ordinary 2FA.
const MIN_TOTP_SECRET_BYTES: usize = 10;

pub fn totp_from_value(value: &str) -> Option<Totp> {
    let value = value.trim();
    if value.starts_with("otpauth://") {
        // `from_url_unchecked` skips the stricter length floor, holding otpauth URLs to the same minimum as pasted secrets.
        let totp = Totp::from_url_unchecked(value).ok()?;
        if totp.secret().as_bytes().len() < MIN_TOTP_SECRET_BYTES
            || totp.step() == 0
            || totp.digits() >= 10
        {
            return None;
        }
        return Some(totp);
    }
    let secret = value.replace([' ', '-'], "").to_ascii_uppercase();
    let secret = Secret::try_from_base32(secret).ok()?;
    if secret.as_bytes().len() < MIN_TOTP_SECRET_BYTES {
        return None;
    }
    Some(
        TotpBuilder::new()
            .with_algorithm(TotpAlgorithm::SHA1)
            .with_digits(6)
            .with_skew(1)
            .with_step_duration(30)
            .with_secret(secret)
            .build_noncompliant(),
    )
}

pub fn duplicate_key_counts(payload: &VaultPayload) -> HashMap<String, usize> {
    let mut keys = HashMap::new();
    for entry in &payload.entries {
        if !is_duplicate_key_eligible(entry) {
            continue;
        }
        *keys.entry(duplicate_key(entry)).or_insert(0) += 1;
    }
    keys
}

pub fn is_duplicate_key_eligible(entry: &VaultEntry) -> bool {
    if entry.url.is_empty() {
        !entry.username.trim().is_empty()
    } else {
        crate::util::saved_web_url(&entry.url).is_some()
    }
}

pub fn entries_by_duplicate_key(entries: &[VaultEntry]) -> HashMap<String, Vec<&VaultEntry>> {
    let mut by_key = HashMap::new();
    for entry in entries {
        if !is_duplicate_key_eligible(entry) {
            continue;
        }
        by_key
            .entry(duplicate_key(entry))
            .or_insert_with(Vec::new)
            .push(entry);
    }
    by_key
}

pub fn existing_import_relation(
    imported: &VaultEntry,
    existing_by_key: &HashMap<String, Vec<&VaultEntry>>,
    folders: &[Folder],
) -> ExistingImportRelation {
    if !is_duplicate_key_eligible(imported) {
        return ExistingImportRelation::None;
    }
    let Some(existing) = existing_by_key.get(&duplicate_key(imported)) else {
        return ExistingImportRelation::None;
    };
    if existing.iter().any(|entry| {
        entry_contents_match(entry, imported)
            && is_filed_under(
                folders,
                entry.folder_id.as_deref(),
                &entry.folder,
                &imported.folder,
            )
    }) {
        ExistingImportRelation::ExactDuplicate
    } else {
        ExistingImportRelation::AccountConflict
    }
}

pub fn should_skip_exact_duplicate(
    imported: &VaultEntry,
    existing_by_key: &HashMap<String, Vec<&VaultEntry>>,
    folders: &[Folder],
) -> bool {
    existing_import_relation(imported, existing_by_key, folders)
        == ExistingImportRelation::ExactDuplicate
}

pub fn is_filed_under(
    folders: &[Folder],
    folder_id: Option<&str>,
    fallback: &str,
    imported_folder: &str,
) -> bool {
    imported_folder.is_empty()
        || folder_name_from(folders, folder_id, fallback).eq_ignore_ascii_case(imported_folder)
}

pub fn entry_contents_match(left: &VaultEntry, right: &VaultEntry) -> bool {
    left.title == right.title
        && left.url == right.url
        && left.username == right.username
        && left.password == right.password
        && left.totp == right.totp
        && left.backup_codes == right.backup_codes
        && left.recovery_email == right.recovery_email
        && left.recovery_phone == right.recovery_phone
        && left.recovery_not_applicable == right.recovery_not_applicable
        && left.notes == right.notes
        && left.urls == right.urls
        && left.email == right.email
        && right.tags.iter().all(|tag| left.tags.contains(tag))
        && right
            .passkeys
            .iter()
            .all(|passkey| left.has_passkey(passkey))
        && left.custom_fields.len() == right.custom_fields.len()
        && left
            .custom_fields
            .iter()
            .zip(&right.custom_fields)
            .all(|(a, b)| a.label == b.label && a.value == b.value && a.kind == b.kind)
        && left.legacy_fields.len() == right.legacy_fields.len()
        && left
            .legacy_fields
            .iter()
            .zip(&right.legacy_fields)
            .all(|(a, b)| a.label == b.label && a.value == b.value && a.secret == b.secret)
}

pub struct PasswordCounts(HashMap<String, usize>);

impl Deref for PasswordCounts {
    type Target = HashMap<String, usize>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for PasswordCounts {
    fn drop(&mut self) {
        for (mut password, _) in self.0.drain() {
            password.zeroize();
        }
    }
}

pub fn password_counts(payload: &VaultPayload) -> PasswordCounts {
    let mut passwords: HashMap<String, usize> = HashMap::new();
    for entry in &payload.entries {
        if !entry.password.is_empty() {
            if let Some(count) = passwords.get_mut(entry.password.as_str()) {
                *count += 1;
            } else {
                passwords.insert(entry.password.clone(), 1);
            }
        }
    }
    PasswordCounts(passwords)
}

pub fn issue_kinds_for(
    entry: &VaultEntry,
    duplicate_keys: &HashMap<String, usize>,
    passwords: &HashMap<String, usize>,
) -> Vec<&'static str> {
    let mut issues = Vec::new();
    if duplicate_keys
        .get(&duplicate_key(entry))
        .copied()
        .unwrap_or(0)
        > 1
    {
        issues.push("duplicate");
    }
    let reused =
        !entry.password.is_empty() && passwords.get(&entry.password).copied().unwrap_or(0) > 1;
    issues.extend(
        analyse_password(entry, reused)
            .issues
            .into_iter()
            .map(|issue| issue.kind),
    );
    // A code-only entry holds a 2FA secret and no password. A missing website or
    // missing recovery detail describes a login, so neither is a finding here.
    let code_only =
        entry.password.is_empty() && !entry.totp.as_deref().unwrap_or_default().is_empty();
    if entry.url.is_empty() && !code_only {
        issues.push("url");
    }
    if entry.totp.as_deref().unwrap_or_default().is_empty() {
        issues.push("totp");
    }
    if !code_only
        && !entry.recovery_not_applicable
        && entry.backup_codes.is_empty()
        && entry
            .recovery_email
            .as_deref()
            .unwrap_or_default()
            .is_empty()
        && entry
            .recovery_phone
            .as_deref()
            .unwrap_or_default()
            .is_empty()
    {
        issues.push("recovery");
    }
    issues
}

pub fn folder_name(payload: &VaultPayload, folder_id: Option<&str>) -> String {
    folder_name_from(&payload.folders, folder_id, "")
}

fn folder_name_from(folders: &[Folder], folder_id: Option<&str>, fallback: &str) -> String {
    let name = folder_id
        .and_then(|folder_id| folders.iter().find(|folder| folder.id == folder_id))
        .map(|folder| folder.name.clone())
        .unwrap_or_default();
    if name.is_empty() {
        return fallback.to_string();
    }
    name
}

pub fn folder_name_for(payload: &VaultPayload, entry: &VaultEntry) -> String {
    folder_name_from(&payload.folders, entry.folder_id.as_deref(), &entry.folder)
}

pub fn duplicate_key(entry: &VaultEntry) -> String {
    if !is_duplicate_key_eligible(entry) {
        return ":".into();
    }
    format!(
        "{}:{}",
        crate::util::saved_web_url(&entry.url)
            .map(|url| url.origin().ascii_serialization())
            .unwrap_or_default(),
        entry.username.trim().to_lowercase()
    )
}
