use super::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Clone, PartialEq, Eq)]
pub struct Folder {
    pub id: String,
    pub name: String,
}

impl Folder {
    fn readable_name(name: &str) -> bool {
        !name.is_empty()
            && name.trim() == name
            && !name.chars().any(char::is_control)
            && crate::vault_text(name) == name
    }

    fn reserved(name: &str) -> bool {
        matches!(
            name.to_lowercase().as_str(),
            "no folder" | "all items" | "favourites"
        )
    }

    pub fn valid_name(name: &str) -> bool {
        Self::readable_name(name) && !Self::reserved(name)
    }

    pub fn from_stored(id: String, mut name: String) -> Self {
        if Self::reserved(&name) || name.to_lowercase().starts_with("folder · ") {
            name.insert_str(0, "Folder · ");
        }
        Self { id, name }
    }
}

impl std::fmt::Debug for Folder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Folder")
    }
}

pub struct Record {
    pub id: String,
    pub row: Row<String>,
}

#[derive(Default)]
pub struct Snapshot {
    pub folders: Vec<Folder>,
    pub records: Vec<Record>,
}

pub struct NoteSummary {
    pub payload: ItemPayload,
    pub id: String,
    pub title: String,
    pub favourite: bool,
    pub folder: Option<String>,
    pub tags: Vec<String>,
}

impl NoteSummary {
    fn into_row(self, revision: u64) -> (Record, Option<(Vec<String>, ItemPayload)>) {
        let row = Row {
            fields: Fields {
                name: self.title,
                folder: self.folder,
                ..Fields::default()
            },
            revision,
            favourite: self.favourite,
            has_password: false,
        };
        (Record { id: self.id, row }, Some((self.tags, self.payload)))
    }
}

pub struct NoteCatalog {
    pub revision: u64,
    pub notes: Vec<NoteSummary>,
    pub unsupported: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct NoteDetails {
    pub title: String,
    pub tags: Option<Vec<String>>,
}

impl From<&str> for NoteDetails {
    fn from(title: &str) -> Self {
        title.to_owned().into()
    }
}

impl From<String> for NoteDetails {
    fn from(title: String) -> Self {
        Self { title, tags: None }
    }
}

pub trait SecureNotes: Send + 'static {
    fn catalog(&self) -> Result<NoteCatalog, Failure>;
    fn read(
        &self,
        _id: &str,
        _revision: u64,
        _proof: Secret,
        _live: &dyn Fn() -> bool,
    ) -> Result<Secret, Failure> {
        Err(Failure::Unsupported)
    }
    fn replace(
        &self,
        _id: &str,
        _revision: u64,
        _body: Secret,
        _proof: Secret,
        _live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        Err(Failure::Unsupported)
    }
    fn rename(
        &self,
        id: &str,
        revision: u64,
        details: NoteDetails,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure>;
}

pub trait RecordVault: Send + 'static {
    fn services(&self) -> Result<Option<Services>, Failure> {
        Ok(None)
    }
    fn codes(
        &mut self,
        _stamp: Stamp,
        _live: &dyn Fn() -> bool,
    ) -> Result<Vec<CurrentCode>, Failure> {
        Err(Failure::Unsupported)
    }
    fn create_alias(
        &mut self,
        _stamp: Stamp,
        _site: Option<String>,
        _live: &dyn Fn() -> bool,
    ) -> Result<String, Failure> {
        Err(Failure::Unsupported)
    }
    fn activity(
        &mut self,
        _stamp: Stamp,
        _query: ActivityQuery,
        _live: &dyn Fn() -> bool,
    ) -> Result<ActivityPage, Failure> {
        Err(Failure::Unsupported)
    }
    fn inspect_server(
        &mut self,
        _input: String,
        _live: &dyn Fn() -> bool,
    ) -> Result<ServerCheck, Failure> {
        Err(Failure::Unsupported)
    }
    fn prepare_report(
        &mut self,
        _stamp: Stamp,
        _live: &dyn Fn() -> bool,
    ) -> Result<Report, Failure> {
        Err(Failure::Unsupported)
    }
    fn save_report(
        &mut self,
        _stamp: Stamp,
        _id: String,
        _live: &dyn Fn() -> bool,
    ) -> Result<String, Failure> {
        Err(Failure::Unsupported)
    }
    fn send_report(
        &mut self,
        _stamp: Stamp,
        _id: String,
        _live: &dyn Fn() -> bool,
    ) -> Result<ReportReceipt, Failure> {
        Err(Failure::Unsupported)
    }
    fn compare(
        &mut self,
        _stamp: Stamp,
        _ids: Vec<String>,
        _live: &dyn Fn() -> bool,
    ) -> Result<sesame_core::MergeComparison, Failure> {
        Err(Failure::Unsupported)
    }
    fn import_file(
        &mut self,
        _stamp: Stamp,
        _source: usize,
        _password: Secret,
        _live: &dyn Fn() -> bool,
    ) -> Result<Arc<ImportPlan>, Failure> {
        Err(Failure::Unsupported)
    }
    fn preview(
        &mut self,
        _stamp: Stamp,
        _version: Version,
        _live: &dyn Fn() -> bool,
    ) -> Result<Preview, Failure> {
        Err(Failure::Unsupported)
    }
    fn change(
        &mut self,
        _stamp: Stamp,
        _change: Change,
        _live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        Err(Failure::Unsupported)
    }
    fn report(&mut self) -> Option<String> {
        None
    }
    fn capabilities(&self) -> VaultCapabilities {
        VaultCapabilities::default()
    }
    fn save(
        &mut self,
        draft: Draft<String, String>,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Record, Failure>;
    fn refresh(&mut self) -> Result<Snapshot, Failure>;
    fn unlock(&mut self, _password: Secret, _live: &dyn Fn() -> bool) -> Result<Snapshot, Failure> {
        Err(Failure::Unsupported)
    }
    fn unlock_pin(&mut self, _pin: Secret, _live: &dyn Fn() -> bool) -> Result<Snapshot, Failure> {
        Err(Failure::Unsupported)
    }
    fn unlock_recovery(
        &mut self,
        _kit: Secret,
        _live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        Err(Failure::Unsupported)
    }
    fn supports_windows_hello(&self) -> bool {
        false
    }
    fn unlock_windows_hello(&mut self, _live: &dyn Fn() -> bool) -> Result<Snapshot, Failure> {
        Err(Failure::Unsupported)
    }
    fn reopen(&mut self) -> Result<Snapshot, Failure> {
        Err(Failure::Unsupported)
    }
    fn search(&mut self, query: &str) -> Result<Vec<String>, Failure>;
    fn manage_folder(
        &mut self,
        _op: FolderOp,
        _live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        Err(Failure::Unsupported)
    }
    fn set_favourite(
        &mut self,
        _id: &str,
        _favourite: bool,
        _live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        Err(Failure::Unsupported)
    }
    fn bulk_mutate(
        &mut self,
        _op: BulkMutation,
        _live: &dyn Fn() -> bool,
    ) -> Result<Snapshot, Failure> {
        Err(Failure::Unsupported)
    }
    fn release_secret(
        &mut self,
        _id: &str,
        _revision: u64,
        _field: SecretField,
        _kind: ReleaseKind,
        _proof: Option<Secret>,
        _live: &dyn Fn() -> bool,
    ) -> Result<Secret, Failure> {
        Err(Failure::Unsupported)
    }
    fn delete_local_vault(
        &mut self,
        _proof: Secret,
        _live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        Err(Failure::Unsupported)
    }
    fn session_revoker(&self) -> Option<Box<dyn Fn() + Send>> {
        None
    }
    fn lock(&mut self);
}

#[derive(Clone)]
pub(crate) enum BulkRequest {
    SetFavourite {
        keys: Vec<usize>,
        favourite: bool,
    },
    MoveFolder {
        keys: Vec<usize>,
        folder: Option<Destination>,
    },
    AddTag {
        keys: Vec<usize>,
        tag: String,
    },
    Delete {
        keys: Vec<usize>,
    },
}

#[derive(Clone, Default)]
pub(crate) struct Loaded {
    pub services: Option<Services>,
    pub folders: Option<Vec<Arc<Folder>>>,
    pub rows: Vec<Option<Row<Destination>>>,
    pub notes: HashMap<usize, (Vec<String>, ItemPayload)>,
}

impl Loaded {
    fn attach(&mut self, vault: &impl RecordVault, index: &Index) -> Result<(), Failure> {
        self.services = vault.services()?;
        if let Some(data) = self.services.as_mut() {
            data.desktop.row_keys = index
                .keys
                .iter()
                .map(|(id, (key, _))| (id.clone(), *key))
                .collect();
        }
        if let Some(services) = &self.services
            && self
                .rows
                .iter()
                .flatten()
                .any(|row| row.revision != services.stamp.revision)
        {
            return Err(Failure::Conflict);
        }
        Ok(())
    }

    pub(crate) fn legacy(rows: Vec<Row>) -> Self {
        Self {
            services: None,
            folders: None,
            notes: HashMap::new(),
            rows: rows.into_iter().map(|row| Some(legacy_row(row))).collect(),
        }
    }
}

fn legacy_row(row: Row) -> Row<Destination> {
    let folder = row.fields.folder.map(Destination::Named);
    row.map_folder(folder)
}

pub(crate) trait Source: Send + 'static {
    fn codes(
        &mut self,
        _stamp: Stamp,
        _live: &dyn Fn() -> bool,
    ) -> Result<Vec<CurrentCode>, Failure> {
        Err(Failure::Unsupported)
    }
    fn create_alias(
        &mut self,
        _stamp: Stamp,
        _site: Option<String>,
        _live: &dyn Fn() -> bool,
    ) -> Result<String, Failure> {
        Err(Failure::Unsupported)
    }
    fn activity(
        &mut self,
        _stamp: Stamp,
        _query: ActivityQuery,
        _live: &dyn Fn() -> bool,
    ) -> Result<ActivityPage, Failure> {
        Err(Failure::Unsupported)
    }
    fn inspect_server(
        &mut self,
        _input: String,
        _live: &dyn Fn() -> bool,
    ) -> Result<ServerCheck, Failure> {
        Err(Failure::Unsupported)
    }
    fn prepare_report(
        &mut self,
        _stamp: Stamp,
        _live: &dyn Fn() -> bool,
    ) -> Result<Report, Failure> {
        Err(Failure::Unsupported)
    }
    fn save_report(
        &mut self,
        _stamp: Stamp,
        _id: String,
        _live: &dyn Fn() -> bool,
    ) -> Result<String, Failure> {
        Err(Failure::Unsupported)
    }
    fn send_report(
        &mut self,
        _stamp: Stamp,
        _id: String,
        _live: &dyn Fn() -> bool,
    ) -> Result<ReportReceipt, Failure> {
        Err(Failure::Unsupported)
    }
    fn compare(
        &mut self,
        _stamp: Stamp,
        _ids: Vec<String>,
        _live: &dyn Fn() -> bool,
    ) -> Result<sesame_core::MergeComparison, Failure> {
        Err(Failure::Unsupported)
    }
    fn import_file(
        &mut self,
        _stamp: Stamp,
        _source: usize,
        _password: Secret,
        _live: &dyn Fn() -> bool,
    ) -> Result<Arc<ImportPlan>, Failure> {
        Err(Failure::Unsupported)
    }
    fn preview(
        &mut self,
        _stamp: Stamp,
        _version: Version,
        _live: &dyn Fn() -> bool,
    ) -> Result<Preview, Failure> {
        Err(Failure::Unsupported)
    }
    fn change(
        &mut self,
        _stamp: Stamp,
        _change: Change,
        _live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        Err(Failure::Unsupported)
    }
    fn report(&mut self) -> Option<String> {
        None
    }
    fn refresh_after_save(&self) -> bool {
        false
    }
    fn capabilities(&self) -> VaultCapabilities {
        VaultCapabilities::default()
    }
    fn save(
        &mut self,
        draft: Draft<usize, Destination>,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Row<Destination>, Failure>;
    fn refresh(&mut self) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn unlock(&mut self, _password: Secret, _live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn unlock_pin(&mut self, _pin: Secret, _live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn unlock_recovery(
        &mut self,
        _kit: Secret,
        _live: &dyn Fn() -> bool,
    ) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn unlock_windows_hello(&mut self, _live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn reopen(&mut self) -> Result<Loaded, Failure>;
    fn search(&mut self, query: &str) -> Result<Vec<usize>, Failure>;
    fn replace_note(
        &mut self,
        _key: usize,
        _revision: u64,
        _body: Secret,
        _proof: Secret,
        _live: &dyn Fn() -> bool,
    ) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn rename_note(
        &mut self,
        _key: usize,
        _revision: u64,
        _details: NoteDetails,
        _live: &dyn Fn() -> bool,
    ) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn manage_folder(
        &mut self,
        _op: FolderOp,
        _live: &dyn Fn() -> bool,
    ) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn set_favourite(
        &mut self,
        _key: usize,
        _favourite: bool,
        _live: &dyn Fn() -> bool,
    ) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn bulk_mutate(
        &mut self,
        _op: BulkRequest,
        _live: &dyn Fn() -> bool,
    ) -> Result<Loaded, Failure> {
        Err(Failure::Unsupported)
    }
    fn release_secret(
        &mut self,
        _key: usize,
        _field: SecretField,
        _kind: ReleaseKind,
        _proof: Option<Secret>,
        _live: &dyn Fn() -> bool,
    ) -> Result<Secret, Failure> {
        Err(Failure::Unsupported)
    }
    fn delete_local_vault(
        &mut self,
        _proof: Secret,
        _live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        Err(Failure::Unsupported)
    }
    fn session_revoker(&self) -> Option<Box<dyn Fn() + Send>> {
        None
    }
    fn lock(&mut self);
}

impl<V: Vault> Source for V {
    fn save(
        &mut self,
        draft: Draft<usize, Destination>,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Row<Destination>, Failure> {
        let folder = match &draft.fields.folder {
            None => None,
            Some(Destination::Named(name)) => Some(*name),
            _ => return Err(Failure::Conflict),
        };
        let request = Draft {
            target: draft.target,
            fields: draft.fields.map_folder(folder),
            password: draft.password,
            changes: draft.changes,
        };
        Vault::save(self, request, proof, live).map(legacy_row)
    }
    fn reopen(&mut self) -> Result<Loaded, Failure> {
        Vault::reopen(self).map(Loaded::legacy)
    }
    fn search(&mut self, query: &str) -> Result<Vec<usize>, Failure> {
        let keys = Vault::search(self, query)?;
        let mut seen = HashSet::new();
        if keys.iter().any(|key| !seen.insert(*key)) {
            return Err(Failure::Conflict);
        }
        Ok(keys)
    }
    fn lock(&mut self) {
        Vault::lock(self)
    }
}

#[derive(Default)]
struct Index {
    notes: HashMap<usize, (Vec<String>, ItemPayload)>,
    unsupported: HashSet<String>,
    slots: Vec<Option<Arc<str>>>,
    keys: HashMap<Arc<str>, (usize, Row<String>)>,
    folders: HashMap<String, Arc<Folder>>,
}

impl Index {
    fn resolve(&self, row: &Row<String>) -> Result<Row<Destination>, Failure> {
        let folder = row
            .fields
            .folder
            .as_ref()
            .map(|id| {
                self.folders
                    .get(id)
                    .cloned()
                    .map(Destination::Stored)
                    .ok_or(Failure::Conflict)
            })
            .transpose()?;
        Ok(row.clone().map_folder(folder))
    }

    fn snapshot(
        &self,
        snapshot: Snapshot,
        notes: Option<&dyn SecureNotes>,
    ) -> Result<(Self, Loaded), Failure> {
        let mut next = Self {
            slots: vec![None; self.slots.len()],
            keys: HashMap::with_capacity(snapshot.records.len()),
            ..Self::default()
        };
        let note_rows = if let Some(notes) = notes {
            let catalog = notes.catalog()?;
            for id in catalog.unsupported {
                if id.trim().is_empty() || !next.unsupported.insert(id) {
                    return Err(Failure::Conflict);
                }
            }
            if snapshot
                .records
                .iter()
                .any(|r| r.row.revision != catalog.revision)
            {
                return Err(Failure::Conflict);
            }
            Some(
                catalog
                    .notes
                    .into_iter()
                    .map(move |note| note.into_row(catalog.revision)),
            )
        } else {
            None
        };
        let mut labels = HashSet::new();
        let mut folders = Vec::new();
        for folder in snapshot.folders {
            let name = &folder.name;
            if folder.id.trim().is_empty()
                || !Folder::valid_name(name)
                || !labels.insert(name.to_lowercase())
            {
                return Err(Failure::Conflict);
            }
            let folder = Arc::new(folder);
            if next
                .folders
                .insert(folder.id.clone(), folder.clone())
                .is_some()
            {
                return Err(Failure::Conflict);
            }
            folders.push(folder);
        }
        let mut rows = vec![None; self.slots.len()];
        let logins = snapshot.records.into_iter().map(|record| (record, None));
        for (Record { id, row }, tags) in logins.chain(note_rows.into_iter().flatten()) {
            if id.trim().is_empty()
                || next.unsupported.contains(&id)
                || next.keys.contains_key(id.as_str())
            {
                return Err(Failure::Conflict);
            }
            let key = if let Some((key, prior)) = self.keys.get(id.as_str()) {
                if self.notes.get(key).map(|(_, data)| data.kind())
                    != tags.as_ref().map(|(_, data)| data.kind())
                    || row.revision == prior.revision && self.notes.get(key) != tags.as_ref()
                    || row.revision < prior.revision
                    || row.revision == prior.revision && row != *prior
                {
                    return Err(Failure::Conflict);
                }
                *key
            } else {
                rows.push(None);
                next.slots.push(None);
                rows.len() - 1
            };
            let id: Arc<str> = id.into();
            if let Some(tags) = tags {
                next.notes.insert(key, tags);
            }
            rows[key] = Some(next.resolve(&row)?);
            next.keys.insert(id.clone(), (key, row));
            next.slots[key] = Some(id);
        }
        let notes = next.notes.clone();
        Ok((
            next,
            Loaded {
                services: None,
                notes,
                folders: Some(folders),
                rows,
            },
        ))
    }
}

pub(crate) struct Indexed<V> {
    vault: V,
    notes: Option<Box<dyn SecureNotes>>,
    index: Index,
}

impl<V: RecordVault> Indexed<V> {
    fn install(&mut self, records: Result<Snapshot, Failure>) -> Result<Loaded, Failure> {
        let (next, mut loaded) = records
            .and_then(|snapshot| Index::default().snapshot(snapshot, self.notes.as_deref()))
            .inspect_err(|_| self.lock())?;
        loaded
            .attach(&self.vault, &next)
            .inspect_err(|_| self.lock())?;
        self.index = next;
        Ok(loaded)
    }

    pub(crate) fn locked(mut vault: V, notes: Option<Box<dyn SecureNotes>>) -> Self {
        vault.lock();
        Self {
            vault,
            notes,
            index: Index::default(),
        }
    }

    pub(crate) fn new(snapshot: Snapshot, mut vault: V) -> Result<(Self, Loaded), Failure> {
        let (index, mut loaded) = Index::default()
            .snapshot(snapshot, None)
            .inspect_err(|_| vault.lock())?;
        loaded
            .attach(&vault, &index)
            .inspect_err(|_| vault.lock())?;
        Ok((
            Self {
                vault,
                index,
                notes: None,
            },
            loaded,
        ))
    }

    fn note_target(
        &self,
        key: usize,
        revision: u64,
        live: &dyn Fn() -> bool,
    ) -> Result<(&dyn SecureNotes, &str), Failure> {
        let id = self
            .index
            .slots
            .get(key)
            .and_then(Option::as_ref)
            .ok_or(Failure::Conflict)?;
        if !matches!(
            self.index.notes.get(&key),
            Some((_, ItemPayload::SecureNote { .. }))
        ) || self.index.keys[id].1.revision != revision
            || !live()
        {
            return Err(Failure::Conflict);
        }
        Ok((self.notes.as_deref().ok_or(Failure::Unsupported)?, id))
    }

    fn update(&mut self, snapshot: Snapshot) -> Result<Loaded, Failure> {
        let (next, mut loaded) = self.index.snapshot(snapshot, self.notes.as_deref())?;
        loaded.attach(&self.vault, &next)?;
        self.index = next;
        Ok(loaded)
    }
}

impl<V: RecordVault> Source for Indexed<V> {
    fn codes(
        &mut self,
        stamp: Stamp,
        live: &dyn Fn() -> bool,
    ) -> Result<Vec<CurrentCode>, Failure> {
        self.vault.codes(stamp, live)
    }
    fn create_alias(
        &mut self,
        stamp: Stamp,
        site: Option<String>,
        live: &dyn Fn() -> bool,
    ) -> Result<String, Failure> {
        self.vault.create_alias(stamp, site, live)
    }
    fn activity(
        &mut self,
        stamp: Stamp,
        query: ActivityQuery,
        live: &dyn Fn() -> bool,
    ) -> Result<ActivityPage, Failure> {
        self.vault.activity(stamp, query, live)
    }
    fn inspect_server(
        &mut self,
        input: String,
        live: &dyn Fn() -> bool,
    ) -> Result<ServerCheck, Failure> {
        self.vault.inspect_server(input, live)
    }
    fn prepare_report(&mut self, stamp: Stamp, live: &dyn Fn() -> bool) -> Result<Report, Failure> {
        self.vault.prepare_report(stamp, live)
    }
    fn save_report(
        &mut self,
        stamp: Stamp,
        id: String,
        live: &dyn Fn() -> bool,
    ) -> Result<String, Failure> {
        self.vault.save_report(stamp, id, live)
    }
    fn send_report(
        &mut self,
        stamp: Stamp,
        id: String,
        live: &dyn Fn() -> bool,
    ) -> Result<ReportReceipt, Failure> {
        self.vault.send_report(stamp, id, live)
    }
    fn compare(
        &mut self,
        stamp: Stamp,
        ids: Vec<String>,
        live: &dyn Fn() -> bool,
    ) -> Result<sesame_core::MergeComparison, Failure> {
        self.vault.compare(stamp, ids, live)
    }
    fn import_file(
        &mut self,
        stamp: Stamp,
        source: usize,
        password: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<Arc<ImportPlan>, Failure> {
        self.vault.import_file(stamp, source, password, live)
    }
    fn preview(
        &mut self,
        stamp: Stamp,
        version: Version,
        live: &dyn Fn() -> bool,
    ) -> Result<Preview, Failure> {
        self.vault.preview(stamp, version, live)
    }
    fn change(
        &mut self,
        stamp: Stamp,
        change: Change,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        self.vault.change(stamp, change, live)
    }
    fn report(&mut self) -> Option<String> {
        self.vault.report()
    }
    fn refresh_after_save(&self) -> bool {
        self.notes.is_some() || self.vault.capabilities().extended_records
    }
    fn capabilities(&self) -> VaultCapabilities {
        self.vault.capabilities()
    }

    fn refresh(&mut self) -> Result<Loaded, Failure> {
        let snapshot = self.vault.refresh()?;
        self.update(snapshot)
    }

    fn rename_note(
        &mut self,
        key: usize,
        revision: u64,
        details: NoteDetails,
        live: &dyn Fn() -> bool,
    ) -> Result<Loaded, Failure> {
        let (notes, id) = self.note_target(key, revision, live)?;
        notes.rename(id, revision, details, live)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        self.refresh()
    }

    fn replace_note(
        &mut self,
        key: usize,
        revision: u64,
        body: Secret,
        proof: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<Loaded, Failure> {
        let (notes, id) = self.note_target(key, revision, live)?;
        notes.replace(id, revision, body, proof, live)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        self.refresh().map_err(|error| match error {
            Failure::Denied => Failure::Storage,
            other => other,
        })
    }

    fn save(
        &mut self,
        draft: Draft<usize, Destination>,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Row<Destination>, Failure> {
        let target = if let Some((key, expected)) = draft.target {
            let id = self
                .index
                .slots
                .get(key)
                .and_then(Option::as_ref)
                .ok_or(Failure::Conflict)?;
            if self.index.notes.contains_key(&key) || self.index.keys[id].1.revision != expected {
                return Err(Failure::Conflict);
            }
            Some((id.to_string(), expected))
        } else {
            None
        };
        let folder = match &draft.fields.folder {
            None => None,
            Some(Destination::Stored(f)) if self.index.folders.get(&f.id) == Some(f) => {
                Some(f.id.clone())
            }
            _ => return Err(Failure::Conflict),
        };
        let request = Draft {
            target,
            fields: draft.fields.map_folder(folder.clone()),
            password: draft.password,
            changes: draft.changes,
        };
        if !live() {
            return Err(Failure::Conflict);
        }
        let Record { id, row } = self.vault.save(request, proof, live)?;
        if !live() || id.trim().is_empty() || row.fields.folder != folder {
            return Err(Failure::Conflict);
        }
        let resolved = self.index.resolve(&row)?;
        match (draft.target, self.index.keys.get_mut(id.as_str())) {
            (Some((key, revision)), Some((actual, prior)))
                if key == *actual && row.revision > revision =>
            {
                *prior = row;
            }
            (None, None) => {
                let id: Arc<str> = id.into();
                self.index
                    .keys
                    .insert(id.clone(), (self.index.slots.len(), row));
                self.index.slots.push(Some(id));
            }
            _ => return Err(Failure::Conflict),
        }
        Ok(resolved)
    }

    fn unlock(&mut self, password: Secret, live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        let records = self.vault.unlock(password, live);
        self.install(records)
    }

    fn unlock_pin(&mut self, pin: Secret, live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        let records = self.vault.unlock_pin(pin, live);
        self.install(records)
    }

    fn unlock_recovery(&mut self, kit: Secret, live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        let records = self.vault.unlock_recovery(kit, live);
        self.install(records)
    }

    fn unlock_windows_hello(&mut self, live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        let records = self.vault.unlock_windows_hello(live);
        self.install(records)
    }

    fn reopen(&mut self) -> Result<Loaded, Failure> {
        let records = self.vault.reopen();
        self.install(records)
    }

    fn manage_folder(&mut self, op: FolderOp, live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        let snapshot = self.vault.manage_folder(op, live)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        self.update(snapshot)
    }

    fn set_favourite(
        &mut self,
        key: usize,
        favourite: bool,
        live: &dyn Fn() -> bool,
    ) -> Result<Loaded, Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        let id = self
            .index
            .slots
            .get(key)
            .and_then(Option::as_ref)
            .ok_or(Failure::Conflict)?
            .to_string();
        let snapshot = self.vault.set_favourite(&id, favourite, live)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        self.update(snapshot)
    }

    fn bulk_mutate(&mut self, op: BulkRequest, live: &dyn Fn() -> bool) -> Result<Loaded, Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        let resolve_ids = |keys: &[usize]| -> Result<Vec<String>, Failure> {
            keys.iter()
                .map(|&k| {
                    self.index
                        .slots
                        .get(k)
                        .and_then(Option::as_ref)
                        .map(|id| id.to_string())
                        .ok_or(Failure::Conflict)
                })
                .collect()
        };
        let mapped = match op {
            BulkRequest::SetFavourite { keys, favourite } => BulkMutation::SetFavourite {
                ids: resolve_ids(&keys)?,
                favourite,
            },
            BulkRequest::MoveFolder { keys, folder } => {
                let folder_id = match folder {
                    None => None,
                    Some(Destination::Stored(f)) if self.index.folders.get(&f.id) == Some(&f) => {
                        Some(f.id.clone())
                    }
                    _ => return Err(Failure::Conflict),
                };
                BulkMutation::MoveFolder {
                    ids: resolve_ids(&keys)?,
                    folder_id,
                }
            }
            BulkRequest::AddTag { keys, tag } => BulkMutation::AddTag {
                ids: resolve_ids(&keys)?,
                tag,
            },
            BulkRequest::Delete { ref keys }
                if !self.vault.capabilities().extended_records
                    && keys.iter().any(|key| self.index.notes.contains_key(key)) =>
            {
                return Err(Failure::Unsupported);
            }
            BulkRequest::Delete { keys } => BulkMutation::Delete {
                ids: resolve_ids(&keys)?,
            },
        };
        let snapshot = self.vault.bulk_mutate(mapped, live)?;
        if !live() {
            return Err(Failure::Conflict);
        }
        self.update(snapshot)
    }

    fn release_secret(
        &mut self,
        key: usize,
        field: SecretField,
        kind: ReleaseKind,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Secret, Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        let id = self
            .index
            .slots
            .get(key)
            .and_then(Option::as_ref)
            .ok_or(Failure::Conflict)?
            .to_string();
        let secret = if let Some((_, ItemPayload::Stored { fields, .. })) =
            self.index.notes.get(&key)
        {
            let hidden = match field {
                SecretField::CustomField(index) => {
                    fields.get(index).is_some_and(|f| f.slot.is_some())
                }
                SecretField::Imported(_) => true,
                _ => false,
            };
            if kind == ReleaseKind::AutoType || !hidden {
                return Err(Failure::Denied);
            }
            self.vault.release_secret(
                &id,
                self.index.keys[id.as_str()].1.revision,
                field,
                kind,
                proof,
                live,
            )?
        } else if self.index.notes.contains_key(&key) && !matches!(field, SecretField::Imported(_))
        {
            if field != SecretField::SecureNoteBody || kind != ReleaseKind::Reveal {
                return Err(Failure::Denied);
            }
            self.notes.as_deref().ok_or(Failure::Unsupported)?.read(
                &id,
                self.index.keys[id.as_str()].1.revision,
                proof.unwrap_or_default(),
                live,
            )?
        } else {
            self.vault.release_secret(
                &id,
                self.index.keys[id.as_str()].1.revision,
                field,
                kind,
                proof,
                live,
            )?
        };
        if !live() {
            return Err(Failure::Conflict);
        }
        Ok(secret)
    }

    fn delete_local_vault(
        &mut self,
        proof: Secret,
        live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        if !live() {
            return Err(Failure::Conflict);
        }
        self.vault.delete_local_vault(proof, live)
    }

    fn search(&mut self, query: &str) -> Result<Vec<usize>, Failure> {
        let mut seen = HashSet::new();
        self.vault
            .search(query)?
            .into_iter()
            .filter(|id| !self.index.unsupported.contains(id))
            .map(|id| {
                self.index
                    .keys
                    .get(id.as_str())
                    .map(|(key, _)| *key)
                    .filter(|key| seen.insert(*key))
                    .ok_or(Failure::Conflict)
            })
            .collect()
    }

    fn session_revoker(&self) -> Option<Box<dyn Fn() + Send>> {
        self.vault.session_revoker()
    }

    fn lock(&mut self) {
        self.index = Index::default();
        self.vault.lock();
    }
}
