use crate::host::HostCore;
use latticeui::platform::shell::{OpenFileRequest, SaveFileRequest, open_file, save_file};
use latticeui::secret::Secret;
use sesame_app::application::{
    document_attachments::attachment_for_save, record_writes, release_record,
};
use sesame_core::release_record::{EntryKind, Outcome, ReleaseDraft};
use sesame_native_ui::backend::{Failure, FileChange, Stamp};
use std::io::Read;
use std::path::PathBuf;
use zeroize::Zeroizing;

#[cfg(test)]
thread_local! {
    pub(crate) static CHOSEN: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn choose_file(
    title: &'static str,
    suggested: Option<String>,
    live: &dyn Fn() -> bool,
) -> Result<PathBuf, Failure> {
    #[cfg(test)]
    if let Some(path) = CHOSEN.take() {
        return Ok(path);
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("file-dialog".into())
        .spawn(move || {
            let choice = match suggested {
                None => open_file(&OpenFileRequest {
                    title: title.into(),
                    filters: Vec::new(),
                }),
                Some(name) => save_file(&SaveFileRequest {
                    title: title.into(),
                    suggested_name: Some(name),
                    filters: Vec::new(),
                }),
            };
            let _ = tx.send(choice.map_err(|_| Failure::InvalidFile));
        })
        .map_err(|_| Failure::Storage)?;
    while live() {
        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(choice) => return choice?.ok_or(Failure::Cancelled),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Err(Failure::Storage),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    Err(Failure::Conflict)
}

impl HostCore {
    pub(crate) fn document_file(
        &self,
        stamp: Stamp,
        id: &str,
        action: FileChange,
        proof: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        if id.is_empty() || id.trim() != id || !live() || self.current()?.0 != stamp {
            return Err(Failure::Conflict);
        }
        let suggested = {
            let guard = self.state.session.lock().map_err(|_| Failure::Storage)?;
            let doc = guard
                .as_ref()
                .ok_or(Failure::Denied)?
                .open_item(id)
                .map_err(|_| Failure::Conflict)?;
            let sesame_core::TaggedItem::Document(doc) = &*doc else {
                return Err(Failure::Conflict);
            };
            match &action {
                FileChange::Attach
                    if doc.attachments.len() < record_writes::MAX_ATTACHMENTS_PER_DOCUMENT =>
                {
                    None
                }
                FileChange::Attach => return Err(Failure::InvalidFile),
                FileChange::Remove(key) | FileChange::Save(key) => {
                    let file = doc
                        .attachments
                        .iter()
                        .find(|f| f.id == *key && !key.is_empty() && key.trim() == key)
                        .ok_or(Failure::Conflict)?;
                    Some(
                        file.filename
                            .rsplit(['/', '\\'])
                            .next()
                            .unwrap_or("attachment")
                            .to_owned(),
                    )
                }
            }
        };
        let path = if matches!(action, FileChange::Remove(_)) {
            None
        } else {
            let path = choose_file(
                if suggested.is_some() {
                    "Save attachment"
                } else {
                    "Attach a file"
                },
                suggested,
                live,
            )?;
            let parent = path
                .parent()
                .ok_or(Failure::InvalidFile)?
                .canonicalize()
                .map_err(|_| Failure::InvalidFile)?;
            let profile = self
                .paths()
                .data_dir()
                .canonicalize()
                .map_err(|_| Failure::Storage)?;
            if !path.is_absolute() || parent.starts_with(profile) {
                return Err(Failure::InvalidFile);
            }
            Some(parent.join(path.file_name().ok_or(Failure::InvalidFile)?))
        };
        self.write_session(live, |core| {
            core.confirm_change(stamp, proof, live, || {
                match action {
                    FileChange::Attach => {
                        let path = path.ok_or(Failure::Cancelled)?;
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .ok_or(Failure::InvalidFile)?;
                        if !path.symlink_metadata().is_ok_and(|m| {
                            m.is_file() && m.len() <= record_writes::MAX_ATTACHMENT_BYTES as u64
                        }) {
                            return Err(Failure::InvalidFile);
                        }
                        let file = std::fs::File::open(&path).map_err(|_| Failure::InvalidFile)?;
                        let mut bytes = Zeroizing::new(Vec::new());
                        file.take(record_writes::MAX_ATTACHMENT_BYTES as u64 + 1)
                            .read_to_end(&mut bytes)
                            .map_err(|_| Failure::InvalidFile)?;
                        if !live() {
                            return Err(Failure::Conflict);
                        }
                        record_writes::attach_document_bytes_in_state(
                            &core.state,
                            id,
                            name,
                            &bytes,
                        )
                        .map_err(|_| Failure::InvalidFile)?;
                    }
                    FileChange::Save(key) => {
                        let path = path.ok_or(Failure::Cancelled)?;
                        let saved = {
                            let guard = core.state.session.lock().map_err(|_| Failure::Storage)?;
                            let payload = guard
                                .as_ref()
                                .ok_or(Failure::Denied)?
                                .open_payload()
                                .map_err(|_| Failure::Storage)?;
                            attachment_for_save(Some(&payload), id, &key)
                                .map_err(|_| Failure::Conflict)?
                        };
                        if !live() || core.current()?.0 != stamp {
                            return Err(Failure::Conflict);
                        }
                        sesame_core::storage::write_export_file(&path, &saved.bytes)
                            .map_err(|_| Failure::Storage)?;
                        release_record::record(
                            &core.state,
                            ReleaseDraft::new(EntryKind::AttachmentSaved, Outcome::Released)
                                .item(id, "document"),
                        );
                    }
                    FileChange::Remove(key) => {
                        record_writes::remove_document_attachment_in_state(
                            &core.state,
                            &core.presence,
                            id,
                            &key,
                        )
                        .map_err(|_| Failure::Storage)?;
                    }
                }
                Ok(())
            })
        })
    }
}
