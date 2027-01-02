use std::collections::HashMap;

use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine as _,
};
use chacha20::{cipher::StreamCipher, ChaCha20};
use roxmltree::{Document, Node, NodeId};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};
use zeroize::{Zeroize, Zeroizing};

use super::{
    check_import_item_count, clean_import_field, imported_entry, is_usable_code, kdbx,
    legacy_field, normalise_folder, normalise_tags, otpauth_url, usable_unique_urls,
    usable_web_url, ImportedDocument, ParsedImport,
};
use crate::{
    types::*,
    util::{non_empty, normalise_url, random_id, unix_timestamp},
    VaultEntry, VaultResult,
};

const MAX_IMPORTED_FILES_BYTES: usize = 35 * 1024 * 1024;
const MAX_REFERENCE_STEPS: usize = 10;
const REFERENCE_START: &str = "{REF:";
const SECONDS_FROM_YEAR_ONE_TO_1970: i64 = 62_135_596_800;
const MAX_OWNER_TITLE_CHARS: usize = 140;
const TEXT_FIELD: u8 = 0;
const HIDDEN_FIELD: u8 = 1;
const PASSWORD_AND_KEY_NAMES: [&str; 2] = ["password", "privatekey"];
const CODE_NAMES: [&str; 6] = [
    "otp",
    "otpsecret",
    "totp",
    "totpsecret",
    "totpseed",
    "2fasecret",
];
const CODE_NAME_STARTS: [&str; 2] = ["timeotpsecret", "hmacotpsecret"];
const PRIVATE_KEY_MARKS: [&str; 3] = [
    "PRIVATE KEY-----",
    "PRIVATE KEY BLOCK-----",
    "PuTTY-User-Key-File-",
];

pub(super) const UNREADABLE: &str =
    "Sesame could not read that KeePassXC database. Save it again in KeePassXC and try once more.";

struct KeepassDatabase<'a> {
    document: &'a Document<'a>,
    files: HashMap<String, Zeroizing<Vec<u8>>>,
    revealed: HashMap<NodeId, Zeroizing<String>>,
}

pub(super) fn import_keepass_database(
    database: &[u8],
    password: &str,
) -> VaultResult<ParsedImport> {
    let mut opened = kdbx::open(database, password)?;
    let xml = std::str::from_utf8(&opened.content[opened.xml_start..]).map_err(|_| UNREADABLE)?;
    let document = read_document(xml)?;
    KeepassDatabase {
        revealed: reveal(&document, &mut opened.protected_values)?,
        document: &document,
        files: opened.files,
    }
    .import()
}

fn read_document(xml: &str) -> VaultResult<Document<'_>> {
    let document = Document::parse(xml).map_err(|_| UNREADABLE.to_string())?;
    if !document.root_element().has_tag_name("KeePassFile") {
        return Err(UNREADABLE.into());
    }
    Ok(document)
}

fn reveal(
    document: &Document,
    stream: &mut ChaCha20,
) -> VaultResult<HashMap<NodeId, Zeroizing<String>>> {
    document
        .descendants()
        .filter(|node| is_true(node.attribute("Protected")))
        .map(|node| {
            let hidden = node.text().unwrap_or_default();
            let mut value = Zeroizing::new(STANDARD.decode(hidden).map_err(|_| UNREADABLE)?);
            stream
                .try_apply_keystream(&mut value)
                .map_err(|_| UNREADABLE)?;
            let value = std::str::from_utf8(&value).map_err(|_| UNREADABLE)?;
            Ok((node.id(), Zeroizing::new(value.to_string())))
        })
        .collect()
}

struct Field {
    key: String,
    value: Zeroizing<String>,
    hidden: bool,
}

struct Fields(Vec<Field>);

impl Fields {
    fn take(&mut self, key: &str) -> String {
        let Some(index) = self.0.iter().position(|field| field.key == key) else {
            return String::new();
        };
        std::mem::take(&mut *self.0.remove(index).value)
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|field| field.key == key)
            .map(|field| field.value.as_str())
    }

    fn keep(&mut self, key: &str, value: String, hidden: bool) {
        self.0.push(Field {
            key: key.to_string(),
            value: Zeroizing::new(value),
            hidden,
        });
    }
}

fn child<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    node.children().find(|child| child.has_tag_name(name))
}

fn child_text<'a>(node: Node<'a, '_>, name: &str) -> &'a str {
    child(node, name)
        .and_then(|child| child.text())
        .unwrap_or_default()
}

fn is_true(value: Option<&str>) -> bool {
    value.is_some_and(|value| value.eq_ignore_ascii_case("true"))
}

fn keepass_seconds(value: &str) -> Option<i64> {
    if let Ok(time) = OffsetDateTime::parse(value, &Rfc3339) {
        return Some(time.unix_timestamp());
    }
    let bytes: [u8; 8] = STANDARD.decode(value).ok()?.try_into().ok()?;
    i64::from_le_bytes(bytes).checked_sub(SECONDS_FROM_YEAR_ONE_TO_1970)
}

fn keepass_id(value: &str) -> Option<String> {
    let bytes = STANDARD.decode(value.trim()).ok()?;
    Some(bytes.iter().map(|byte| format!("{byte:02X}")).collect())
}

fn reference(value: &str) -> Option<(&'static str, String)> {
    let (start, rest) = value
        .strip_suffix('}')?
        .split_at_checked(REFERENCE_START.len())?;
    if !start.eq_ignore_ascii_case(REFERENCE_START) {
        return None;
    }
    let (name, id) = rest.split_once(':')?;
    let key = match name.to_ascii_uppercase().as_str() {
        "T@I" => "Title",
        "U@I" => "UserName",
        "P@I" => "Password",
        "A@I" => "URL",
        "N@I" => "Notes",
        _ => return None,
    };
    Some((key, id.to_ascii_uppercase()))
}

fn holds_reference(value: &str) -> bool {
    value
        .as_bytes()
        .windows(REFERENCE_START.len())
        .any(|part| part.eq_ignore_ascii_case(REFERENCE_START.as_bytes()))
}

fn plain_name(key: &str) -> String {
    let name: String = key
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    name.trim_end_matches(char::is_numeric).to_string()
}

fn names_code(name: &str) -> bool {
    CODE_NAMES.contains(&name) || CODE_NAME_STARTS.iter().any(|start| name.starts_with(start))
}

fn holds_private_key(value: &str) -> bool {
    PRIVATE_KEY_MARKS.iter().any(|mark| value.contains(mark))
}

fn folder_of(entry: Node) -> VaultResult<String> {
    let mut groups: Vec<&str> = entry
        .ancestors()
        .filter(|node| node.has_tag_name("Group"))
        .map(|group| child_text(group, "Name").trim())
        .collect();
    groups.pop();
    groups.reverse();
    normalise_folder(&groups.join("/"))
}

impl KeepassDatabase<'_> {
    fn text(&self, value: Node) -> Zeroizing<String> {
        match self.revealed.get(&value.id()) {
            Some(revealed) => revealed.clone(),
            None => Zeroizing::new(value.text().unwrap_or_default().to_string()),
        }
    }

    fn field(&self, node: Node) -> Option<Field> {
        let value = child(node, "Value")?;
        Some(Field {
            key: child_text(node, "Key").to_string(),
            value: self.text(value),
            hidden: is_true(value.attribute("Protected"))
                || is_true(value.attribute("ProtectInMemory")),
        })
    }

    fn fields(&self, entry: Node) -> Fields {
        Fields(
            entry
                .children()
                .filter(|node| node.has_tag_name("String"))
                .filter_map(|node| self.field(node))
                .collect(),
        )
    }

    fn referenced(&self, value: &str, entries: &HashMap<String, Node>) -> Option<Field> {
        let (key, id) = reference(value)?;
        entries
            .get(&id)?
            .children()
            .filter(|node| node.has_tag_name("String"))
            .find(|node| child_text(*node, "Key") == key)
            .and_then(|node| self.field(node))
    }

    fn follow_references(&self, fields: &mut Fields, entries: &HashMap<String, Node>) -> usize {
        for field in &mut fields.0 {
            for _ in 0..MAX_REFERENCE_STEPS {
                let Some(target) = self.referenced(&field.value, entries) else {
                    break;
                };
                let shows_hidden = target.hidden && field.key != "Password";
                if field.key != target.key || shows_hidden {
                    break;
                }
                field.value = target.value;
            }
        }
        fields
            .0
            .iter()
            .filter(|field| holds_reference(&field.value))
            .count()
    }

    fn import(&self) -> VaultResult<ParsedImport> {
        let nodes: Vec<Node> = self
            .document
            .descendants()
            .filter(|node| {
                node.has_tag_name("Entry")
                    && node
                        .parent()
                        .is_some_and(|parent| parent.has_tag_name("Group"))
            })
            .collect();
        check_import_item_count(nodes.len())?;
        let by_id: HashMap<String, Node> = nodes
            .iter()
            .filter_map(|node| Some((keepass_id(child_text(*node, "UUID"))?, *node)))
            .collect();
        let mut parsed = ParsedImport {
            from_keepass: true,
            ..ParsedImport::default()
        };
        let mut file_bytes = 0;
        for node in nodes {
            let mut fields = self.fields(node);
            parsed.references_not_followed += self.follow_references(&mut fields, &by_id);
            let empty = fields.0.iter().all(|field| field.value.trim().is_empty());
            if empty && child(node, "Binary").is_none() {
                parsed.accounting.omit(ImportItemReason::MissingCredentials);
                continue;
            }
            let entry = self.login(node, fields, &mut parsed)?;
            self.attach_files(node, &entry, &mut parsed, &mut file_bytes)?;
            parsed.entries.push(entry);
        }
        Ok(parsed)
    }

    fn login(
        &self,
        node: Node,
        mut fields: Fields,
        parsed: &mut ParsedImport,
    ) -> VaultResult<VaultEntry> {
        let times = child(node, "Times");
        let time = |name: &str| times.and_then(|times| keepass_seconds(child_text(times, name)));
        let past = |name: &str| {
            time(name)
                .and_then(|seconds| u64::try_from(seconds).ok())
                .filter(|seconds| (1..=unix_timestamp()).contains(seconds))
        };
        let totp = take_totp(&mut fields);
        let passkey = take_passkey(&mut fields);
        let is_usable = |field: &Field| usable_web_url(&normalise_url(&field.value));
        let has_readable_main_address = fields
            .0
            .iter()
            .any(|field| field.key == "URL" && !field.hidden && is_usable(field));
        let mut addresses = Vec::new();
        let (mut address_fields, others): (Vec<Field>, Vec<Field>) = std::mem::take(&mut fields.0)
            .into_iter()
            .partition(|field| match field.key.as_str() {
                "URL" => !field.hidden || !has_readable_main_address,
                key => key.starts_with("KP2A_URL") && !field.hidden,
            });
        fields.0 = others;
        address_fields.sort_by_key(|field| field.key != "URL");
        for mut field in address_fields {
            if is_usable(&field) {
                addresses.push(std::mem::take(&mut *field.value));
            } else {
                fields.0.push(field);
            }
        }
        if times.is_some_and(|times| is_true(Some(child_text(times, "Expires")))) {
            if let Some(date) =
                time("ExpiryTime").and_then(|time| OffsetDateTime::from_unix_timestamp(time).ok())
            {
                fields.keep("Expires", date.date().to_string(), false);
            }
        }
        let fidelity = &mut parsed.fidelity.logins;
        let mut entry = imported_entry(
            fields.take("Title"),
            addresses.first().cloned().unwrap_or_default(),
            fields.take("UserName"),
            fields.take("Password"),
            totp,
            Vec::new(),
            None,
            None,
            non_empty(fields.take("Notes")),
            fidelity,
        )?;
        if addresses.len() > 1 {
            entry.urls = usable_unique_urls(addresses.into_iter())?;
        }
        entry.folder = folder_of(node)?;
        entry.tags = normalise_tags(vec![child_text(node, "Tags").to_string()])?;
        if let Some(created) = past("CreationTime") {
            entry.created_at = created;
        }
        if let Some(modified) = past("LastModificationTime") {
            entry.password_updated_at = modified;
        }
        match passkey {
            Some(Some(mut passkey)) => {
                passkey.created_at = entry.created_at;
                entry.passkeys.push(passkey);
            }
            Some(None) => parsed.passkeys_not_imported += 1,
            None => {}
        }
        let mut keeps_code = false;
        for mut field in std::mem::take(&mut fields.0) {
            if field.value.trim().is_empty() {
                continue;
            }
            let kind = if field.hidden {
                HIDDEN_FIELD
            } else {
                TEXT_FIELD
            };
            let kept = if field.value.len() > super::MAX_IMPORT_FIELD_BYTES {
                None
            } else {
                legacy_field(&field.key, std::mem::take(&mut *field.value), Some(kind))?
            };
            match kept {
                Some(mut field) => {
                    let name = plain_name(&field.label);
                    let code = names_code(&name);
                    field.secret |= code
                        || PASSWORD_AND_KEY_NAMES.contains(&name.as_str())
                        || holds_private_key(&field.value);
                    keeps_code |= code;
                    fidelity.record(FieldDisposition::Legacy);
                    entry
                        .custom_fields
                        .extend(crate::custom_fields::from_legacy(&[field]));
                }
                None => parsed.parts_not_imported += 1,
            }
        }
        parsed.codes_kept_hidden += usize::from(keeps_code && entry.totp.is_none());
        Ok(entry)
    }

    fn attach_files(
        &self,
        node: Node,
        entry: &VaultEntry,
        parsed: &mut ParsedImport,
        file_bytes: &mut usize,
    ) -> VaultResult<()> {
        let owner: String = entry.title.chars().take(MAX_OWNER_TITLE_CHARS).collect();
        let mut attached = 0;
        for file in node.children().filter(|node| node.has_tag_name("Binary")) {
            let data = child(file, "Value")
                .and_then(|value| value.attribute("Ref"))
                .and_then(|reference| self.files.get(reference));
            let Some(data) = data.filter(|data| !data.is_empty()) else {
                parsed.parts_not_imported += 1;
                continue;
            };
            if data.len() > MAX_ATTACHMENT_BYTES {
                parsed.parts_not_imported += 1;
                continue;
            }
            *file_bytes += data.len();
            if *file_bytes > MAX_IMPORTED_FILES_BYTES {
                return Err(
                    "The files in that database don't fit in a Sesame vault. Remove some in KeePassXC and try again."
                        .into(),
                );
            }
            let name = clean_import_field("file name", child_text(file, "Key").to_string())?;
            if attached % MAX_ATTACHMENTS_PER_DOCUMENT == 0 {
                check_import_item_count(parsed.documents.len() + 1)?;
                let mut document = DocumentMetadata::default();
                document.id = random_id();
                document.title = match attached / MAX_ATTACHMENTS_PER_DOCUMENT {
                    0 => format!("{owner} files"),
                    earlier => format!("{owner} files {}", earlier + 1),
                };
                document.created_at = entry.created_at;
                document.updated_at = entry.updated_at;
                document.revision = 1;
                parsed.documents.push(ImportedDocument {
                    folder: entry.folder.clone(),
                    document,
                });
            }
            attached += 1;
            if let Some(imported) = parsed.documents.last_mut() {
                imported.document.attachments.push(Attachment {
                    id: random_id(),
                    filename: non_empty(name.trim().chars().take(200).collect())
                        .unwrap_or_else(|| "file".to_string()),
                    content_type: "application/octet-stream".to_string(),
                    size: data.len() as u64,
                    data: data.to_vec(),
                });
            }
        }
        Ok(())
    }
}

fn take_totp(fields: &mut Fields) -> Option<String> {
    let (key, link) = if let Some(value) = fields.get("otp") {
        ("otp", readable_totp(value)?)
    } else {
        let settings = fields.get("TOTP Settings").unwrap_or("30;6");
        let (period, digits) = settings.split_once(';')?;
        let seed = fields.get("TOTP Seed")?;
        let link = otpauth_url(
            "",
            "",
            seed,
            digits.parse().ok()?,
            period.parse().ok()?,
            "SHA1",
        );
        ("TOTP Seed", link)
    };
    if !is_usable_code(&link) {
        return None;
    }
    fields.take(key).zeroize();
    fields.take("TOTP Settings").zeroize();
    Some(link)
}

fn readable_totp(value: &str) -> Option<String> {
    if value.starts_with("otpauth://") {
        return Some(value.to_string());
    }
    let pairs: HashMap<_, _> = url::form_urlencoded::parse(value.as_bytes()).collect();
    let number = |name: &str, default: u64| {
        pairs
            .get(name)
            .map_or(Some(default), |value| value.parse().ok())
    };
    let algorithm = pairs.get("otpHashMode").map_or("", |value| value.as_ref());
    Some(otpauth_url(
        "",
        "",
        pairs.get("key")?,
        u32::try_from(number("size", 6)?).ok()?,
        number("step", 30)?,
        super::normalised_algorithm(algorithm)?,
    ))
}

fn take_passkey(fields: &mut Fields) -> Option<Option<Passkey>> {
    fields.get("KPEX_PASSKEY_PRIVATE_KEY_PEM")?;
    let pem = Zeroizing::new(fields.take("KPEX_PASSKEY_PRIVATE_KEY_PEM"));
    let mut first_of = |names: [&str; 2]| {
        let [preferred, other] = names.map(|name| fields.take(name));
        non_empty(preferred).unwrap_or(other)
    };
    let credential_id = first_of([
        "KPEX_PASSKEY_GENERATED_USER_ID",
        "KPEX_PASSKEY_CREDENTIAL_ID",
    ]);
    let username = first_of(["KPXC_PASSKEY_USERNAME", "KPEX_PASSKEY_USERNAME"]);
    let user_handle = fields.take("KPEX_PASSKEY_USER_HANDLE");
    let rp_id = fields.take("KPEX_PASSKEY_RELYING_PARTY");
    Some(passkey(&pem, credential_id, username, user_handle, rp_id))
}

fn passkey(
    pem: &str,
    credential_id: String,
    username: String,
    user_handle: String,
    rp_id: String,
) -> Option<Passkey> {
    let encoded: Zeroizing<String> = Zeroizing::new(
        pem.trim()
            .strip_prefix("-----BEGIN PRIVATE KEY-----")?
            .strip_suffix("-----END PRIVATE KEY-----")?
            .split_whitespace()
            .collect(),
    );
    let key = Zeroizing::new(STANDARD.decode(encoded.as_bytes()).ok()?);
    let id = |value: &str| {
        let value = value.trim().trim_end_matches('=');
        URL_SAFE_NO_PAD
            .decode(value)
            .is_ok_and(|bytes| !bytes.is_empty())
            .then(|| value.to_string())
    };
    let mut passkey = Passkey::default();
    passkey.credential_id = id(&credential_id)?;
    passkey.user_handle = id(&user_handle)?;
    passkey.rp_id = non_empty(rp_id.trim().to_ascii_lowercase())?;
    passkey.username = clean_import_field("passkey username", username).ok()?;
    passkey.private_key = URL_SAFE_NO_PAD.encode(&*key);
    Some(passkey)
}

#[cfg(test)]
#[path = "keepass_tests.rs"]
mod tests;
