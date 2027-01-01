use crate::host::HostCore;
use sesame_app::application::{logins, release_record, reveal};
use sesame_core::release_record::{EntryKind, Outcome, ReleaseDraft};
use sesame_core::{TaggedItem, VaultResult, VaultSnapshot};
use sesame_native_ui::backend::{CardEnds, Failure, ImportedField, ItemExtra, UseKind};
use std::{collections::HashMap, sync::Arc};

impl HostCore {
    pub(crate) fn item_extras(
        &self,
        snapshot: &VaultSnapshot,
    ) -> Result<HashMap<String, ItemExtra>, Failure> {
        let guard = self.state.session.lock().map_err(|_| Failure::Storage)?;
        let session = guard.as_ref().ok_or(Failure::Denied)?;
        let today = time::OffsetDateTime::now_utc().date();
        let seconds = |time: u64| u32::try_from(time).unwrap_or(u32::MAX);
        snapshot
            .entries
            .iter()
            .map(|row| (&row.id, row.last_used_at, row.updated_at))
            .chain(
                snapshot
                    .items
                    .iter()
                    .map(|row| (&row.id, row.last_used_at, row.updated_at)),
            )
            .map(|(id, used, changed)| {
                let item = session.open_item(id).map_err(|_| Failure::Conflict)?;
                let imported = match &*item {
                    TaggedItem::Login(entry) => entry.legacy_fields.as_slice(),
                    TaggedItem::Identity(entry) => &entry.legacy_fields,
                    TaggedItem::SecureNote(entry) => &entry.legacy_fields,
                    TaggedItem::Card(entry) => &entry.legacy_fields,
                    _ => &[],
                }
                .iter()
                .map(|field| ImportedField {
                    label: field.label.clone(),
                    value: if field.secret {
                        String::new()
                    } else {
                        field.value.clone()
                    },
                    secret: field.secret,
                })
                .collect();
                let card = match &*item {
                    TaggedItem::Card(card) => {
                        match sesame_core::card_expiry(&card.expiry_month, &card.expiry_year, today)
                        {
                            sesame_core::CardExpiry::Expired => Some(CardEnds::Expired),
                            sesame_core::CardExpiry::Expiring => Some(CardEnds::Soon),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                Ok((
                    id.clone(),
                    ItemExtra {
                        card,
                        used: used.map_or(0, seconds),
                        changed: seconds(changed),
                        imported,
                    },
                ))
            })
            .collect()
    }

    pub(crate) fn record_use(&self, id: &str, kind: UseKind) -> Result<(), Failure> {
        let draft = match kind {
            UseKind::Field => None,
            UseKind::Code => Some(
                ReleaseDraft::new(EntryKind::Copy, Outcome::Released)
                    .item(id, "login")
                    .field("totp"),
            ),
            UseKind::Website => {
                let guard = self.state.session.lock().map_err(|_| Failure::Storage)?;
                let session = guard.as_ref().ok_or(Failure::Denied)?;
                let item = session.open_item(id).map_err(|_| Failure::Conflict)?;
                let TaggedItem::Login(entry) = &*item else {
                    return Err(Failure::Conflict);
                };
                let host = sesame_core::normalise_url(&entry.url);
                let host = host
                    .split_once("://")
                    .map_or(host.as_str(), |(_, rest)| rest)
                    .split(['/', '?', '#'])
                    .next()
                    .unwrap_or_default();
                Some(
                    ReleaseDraft::new(EntryKind::WebsiteOpened, Outcome::Noted)
                        .item(id, "login")
                        .host(host),
                )
            }
        };
        if let Some(draft) = draft {
            release_record::record(&self.state, draft);
        }
        self.activity_changed();
        logins::record_item_use_in_state(&self.state, id)
            .map(|_| ())
            .map_err(|_| Failure::Storage)
    }

    pub(crate) fn reveal_imported_field(
        &self,
        id: &str,
        index: usize,
        entry: EntryKind,
    ) -> VaultResult<zeroize::Zeroizing<String>> {
        let kind = {
            let guard = self
                .state
                .session
                .lock()
                .map_err(|_| "Vault unavailable.")?;
            let session = guard.as_ref().ok_or("Unlock your vault first.")?;
            session.open_item(id)?.kind()
        };
        self.release_field(entry, id, kind, &format!("legacy:{index}"))
    }

    pub(crate) fn release_field(
        &self,
        entry: EntryKind,
        id: &str,
        kind: &str,
        field: &str,
    ) -> VaultResult<zeroize::Zeroizing<String>> {
        let (state, presence) = (&self.state, &self.presence);
        if entry != EntryKind::Copy {
            return reveal::reveal_item_field_in_state(state, presence, id, kind, field);
        }
        let value = reveal::item_field_in_state(state, presence, id, kind, field)?;
        let copy = reveal::released_field(state, entry, id, kind, field);
        let mut waiting = self
            .unrecorded_copy
            .lock()
            .map_err(|_| "Vault unavailable.")?;
        *waiting = Some(copy);
        Ok(value)
    }

    pub(crate) fn record_finished_copy(self: Arc<Self>) {
        let waiting = self.unrecorded_copy.lock().ok();
        let Some(copy) = waiting.and_then(|mut copy| copy.take()) else {
            return;
        };
        let _ = std::thread::Builder::new()
            .name("copy-record".into())
            .spawn(move || {
                release_record::record(&self.state, copy);
                self.activity_changed();
            });
    }
}
