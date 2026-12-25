use latticeui::secret::Secret;
use sesame_app::application::{
    record_writes::{check_note_length, check_tag_lengths, record_title, save_record_in_state},
    records::record_view_in_state,
    reveal::reveal_item_field_in_state,
};
use sesame_app::vault::{SecureNote, SecureNoteInput, TaggedItem, VaultSnapshot};
use sesame_lattice::host::HostCore;
use sesame_lattice::services::{refused, told};
use sesame_native_ui::backend::{Failure, NoteCatalog, NoteDetails, NoteSummary, SecureNotes};
use std::sync::Arc;

pub struct NativeNotes(pub Arc<HostCore>);

impl NativeNotes {
    fn snapshot(&self) -> Result<VaultSnapshot, Failure> {
        let session = self.0.state.session.lock().map_err(|_| Failure::Storage)?;
        session
            .as_ref()
            .filter(|s| s.setup_complete)
            .map(|s| s.snapshot())
            .ok_or(Failure::Denied)
    }

    fn current(&self, id: &str, revision: u64) -> Result<(String, Vec<String>), Failure> {
        let current = self.snapshot()?;
        if current.revision != revision {
            return Err(Failure::Conflict);
        }
        current
            .items
            .into_iter()
            .find(|item| item.id == id && item.kind == "secure_note")
            .map(|item| (item.title, item.tags))
            .ok_or(Failure::Conflict)
    }

    fn confirmed<T>(
        &self,
        id: &str,
        revision: u64,
        proof: Secret,
        live: &dyn Fn() -> bool,
        operation: impl FnOnce(&HostCore, (String, Vec<String>)) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        self.0.write_session(live, |core| {
            let saved = self.current(id, revision)?;
            core.accept_proof(Some(proof))?;
            if live() {
                operation(core, saved)
            } else {
                Err(Failure::Conflict)
            }
        })
    }

    fn save(
        core: &HostCore,
        id: &str,
        title: String,
        tags: Vec<String>,
        body: Option<Secret>,
    ) -> Result<(), Failure> {
        fn preserve(note: &mut SecureNote, existing: &SecureNote) {
            note.locked = existing.locked;
            note.legacy_fields.clone_from(&existing.legacy_fields);
        }
        fn preserve_text(note: &mut SecureNote, existing: &SecureNote) {
            preserve(note, existing);
            if !existing.locked {
                note.content.clone_from(&existing.content);
            }
        }
        let input = SecureNoteInput {
            id: Some(id.into()),
            title,
            content: body
                .as_ref()
                .map(|text| text.expose().trim().to_owned())
                .unwrap_or_default(),
            locked: false,
            tags,
            kept_secrets: if body.is_some() {
                Vec::new()
            } else {
                vec!["content".into()]
            },
        };
        save_record_in_state::<SecureNoteInput, SecureNote>(
            input,
            &core.state,
            &core.presence,
            "Unlock your vault to save a note.",
            |input| {
                Ok(SecureNote {
                    id: input.id.ok_or("Choose a saved note.")?,
                    title: input.title,
                    content: input.content,
                    locked: input.locked,
                    tags: input.tags,
                    legacy_fields: Vec::new(),
                    folder_id: None,
                    favourite: false,
                    last_used_at: None,
                    created_at: 0,
                    updated_at: sesame_core::unix_timestamp(),
                    revision: 1,
                })
            },
            Some(if body.is_some() {
                preserve
            } else {
                preserve_text
            }),
        )
        .map(|_| ())
        .map_err(refused)
    }
}

impl SecureNotes for NativeNotes {
    fn catalog(&self) -> Result<NoteCatalog, Failure> {
        let guard = self.0.state.session.lock().map_err(|_| Failure::Storage)?;
        let session = guard
            .as_ref()
            .filter(|s| s.setup_complete)
            .ok_or(Failure::Denied)?;
        let snapshot = session.snapshot();
        let mut notes = Vec::new();
        for item in snapshot.items {
            let payload = if item.kind == "secure_note" {
                let record = session.open_item(&item.id).map_err(|_| Failure::Storage)?;
                let TaggedItem::SecureNote(note) = &*record else {
                    return Err(Failure::Conflict);
                };
                sesame_native_ui::backend::ItemPayload::SecureNote {
                    locked: note.locked,
                    body: String::new(),
                }
            } else {
                let record = session.open_item(&item.id).map_err(|_| Failure::Storage)?;
                if record.kind() != item.kind {
                    return Err(Failure::Conflict);
                }
                sesame_lattice::items::item_details(&record).map_err(|_| Failure::Conflict)?
            };
            notes.push(NoteSummary {
                payload,
                id: item.id,
                title: item.title,
                folder: item.folder_id,
                tags: item.tags,
                favourite: item.favourite,
            });
        }
        Ok(NoteCatalog {
            revision: snapshot.revision,
            notes,
            unsupported: Vec::new(),
        })
    }

    fn read(
        &self,
        id: &str,
        revision: u64,
        proof: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<Secret, Failure> {
        self.confirmed(id, revision, proof, live, |core, _| {
            let mut view = record_view_in_state(&core.state, id, "note", |item| match item {
                TaggedItem::SecureNote(note) => Some(note),
                _ => None,
            })
            .map_err(|_| Failure::Conflict)?;
            if view.secret_fields.iter().any(|field| field == "content") {
                let mut value = reveal_item_field_in_state(
                    &core.state,
                    &core.presence,
                    id,
                    "secure_note",
                    "content",
                )
                .map_err(refused)?;
                Ok(Secret::from(std::mem::take(&mut *value)))
            } else {
                Ok(Secret::from(std::mem::take(&mut view.record.content)))
            }
        })
    }

    fn replace(
        &self,
        id: &str,
        revision: u64,
        body: Secret,
        proof: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        check_note_length(body.expose(), 20_000).map_err(|_| Failure::Conflict)?;
        self.confirmed(id, revision, proof, live, |core, (title, tags)| {
            Self::save(core, id, title, tags, Some(body))
        })
    }

    fn rename(
        &self,
        id: &str,
        revision: u64,
        details: NoteDetails,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        self.0.write_session(live, |core| {
            let (_, saved_tags) = self.current(id, revision)?;
            let tags = details.tags.unwrap_or(saved_tags);
            check_tag_lengths(&tags).map_err(told)?;
            let title = record_title(
                &details.title,
                "Enter a note title.",
                "That note title is too long.",
            )
            .map_err(|_| Failure::Conflict)?;
            if title.chars().any(char::is_control) || !live() {
                return Err(Failure::Conflict);
            }
            Self::save(core, id, title.into(), tags, None)
        })
    }
}
