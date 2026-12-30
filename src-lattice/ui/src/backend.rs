use latticeui::secret::Secret;

mod items;
pub use items::*;
mod records;
mod services;
pub use services::*;
pub mod types;
pub(crate) use records::{BulkRequest, Indexed, Loaded, Source};
pub use records::{
    Folder, NoteCatalog, NoteDetails, NoteSummary, Record, RecordVault, SecureNotes, Snapshot,
};
pub use types::*;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum WebsiteMatch {
    #[default]
    Exact,
    Site,
    Never,
}

#[derive(Clone, Default, PartialEq)]
pub struct LoginField {
    pub label: String,
    pub value: Secret,
    pub hidden: bool,
    pub kept_from: Option<usize>,
}

impl LoginField {
    pub fn saved_value(&self) -> Option<usize> {
        self.kept_from
            .filter(|_| self.value.expose().trim().is_empty())
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct LoginPasskey {
    pub site: String,
    pub username: String,
    pub created: String,
}

#[derive(Clone, Default, PartialEq)]
pub struct LoginOptions {
    pub record_id: String,
    pub typed_addresses: Vec<String>,
    pub issue_kinds: Vec<&'static str>,
    pub password_score: u8,
    pub email: String,
    pub websites: String,
    pub recovery_email: String,
    pub recovery_phone: String,
    pub matching: WebsiteMatch,
    pub custom: Vec<LoginField>,
    pub passkeys: Vec<LoginPasskey>,
    pub has_totp: bool,
    pub backup_code_count: usize,
    pub recovery_not_applicable: bool,
}

#[derive(Clone, PartialEq)]
pub struct Fields<F = &'static str> {
    pub name: String,
    pub website: String,
    pub options: Option<Box<LoginOptions>>,
    pub username: String,
    pub folder: Option<F>,
    pub tags: String,
    pub notes: String,
}

impl<F> Default for Fields<F> {
    fn default() -> Self {
        Self {
            name: String::new(),
            website: String::new(),
            options: None,
            username: String::new(),
            folder: None,
            tags: String::new(),
            notes: String::new(),
        }
    }
}

impl<F> Fields<F> {
    fn map_folder<T>(self, folder: Option<T>) -> Fields<T> {
        Fields {
            name: self.name,
            website: self.website,
            options: self.options,
            username: self.username,
            folder,
            tags: self.tags,
            notes: self.notes,
        }
    }
    pub fn tags(&self) -> Vec<String> {
        let mut tags = Vec::new();
        for tag in self
            .tags
            .split([',', ';', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !tags.iter().any(|t| t == tag) {
                tags.push(tag.to_owned());
            }
        }
        tags
    }
    pub(super) fn normalized(&self) -> Self
    where
        F: Clone,
    {
        Self {
            name: self.name.trim().into(),
            website: self.website.trim().into(),
            options: self.options.clone(),
            username: self.username.trim().into(),
            notes: self.notes.trim().into(),
            tags: self.tags().join(", "),
            folder: self.folder.clone(),
        }
    }
}

#[derive(Clone)]
pub enum Password {
    Create(Secret),
    Unchanged,
    Replace(Secret),
}

#[derive(Clone, Default)]
pub struct LoginChanges {
    pub totp: Option<Secret>,
    pub backup_codes: Secret,
    pub remove_backup_codes: bool,
    pub custom: Option<Vec<LoginField>>,
}

impl LoginChanges {
    pub fn requires_proof(&self) -> bool {
        self.custom.as_ref().is_some_and(|fields| {
            fields.iter().any(|field| {
                field.hidden && !field.value.is_empty() && field.saved_value().is_none()
            })
        }) || self.totp.is_some()
            || !self.backup_codes.is_empty()
            || self.remove_backup_codes
    }
}

#[derive(Clone)]
pub struct Draft<K = usize, F = &'static str> {
    pub target: Option<(K, u64)>,
    pub fields: Fields<F>,
    pub password: Password,
    pub changes: LoginChanges,
}

#[derive(Clone, PartialEq)]
pub struct Row<F = &'static str> {
    pub has_password: bool,
    pub fields: Fields<F>,
    pub revision: u64,
    pub favourite: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    Said(std::sync::Arc<str>),
    RefreshRequired,
    Cancelled,
    InvalidFile,
    Busy,
    InvalidSite,
    InvalidTotp,
    InvalidCodes,
    Denied,
    Conflict,
    Storage,
    Unsupported,
}

pub trait Vault: Send + 'static {
    fn save(
        &mut self,
        draft: Draft,
        proof: Option<Secret>,
        live: &dyn Fn() -> bool,
    ) -> Result<Row, Failure>;
    fn reopen(&mut self) -> Result<Vec<Row>, Failure>;
    fn search(&mut self, query: &str) -> Result<Vec<usize>, Failure>;
    fn lock(&mut self);
}

#[derive(Clone, PartialEq)]
pub(crate) enum Destination {
    Named(&'static str),
    Stored(std::sync::Arc<Folder>),
}

impl Destination {
    pub(crate) fn label(&self) -> &str {
        match self {
            Self::Named(label) => label,
            Self::Stored(folder) => &folder.name,
        }
    }

    pub(crate) fn named(&self) -> Option<&'static str> {
        match self {
            Self::Named(label) => Some(label),
            Self::Stored(_) => None,
        }
    }
}

impl<F> Row<F> {
    fn map_folder<T>(self, folder: Option<T>) -> Row<T> {
        Row {
            fields: self.fields.map_folder(folder),
            has_password: self.has_password,
            favourite: self.favourite,
            revision: self.revision,
        }
    }
}

pub enum SetupRequest {
    SaveKit(Secret, Secret),
    RestoreNew(Secret),
    Create(Secret),
    ReplaceKit,
    Confirm(Secret),
}

pub enum PinChange {
    Set { password: Secret, pin: Secret },
    Remove { password: Secret, kit: Secret },
}

#[derive(Clone, Copy)]
pub enum PinOutcome {
    Enabled,
    Removed {
        key_changed: bool,
        backups_remaining: Option<usize>,
    },
}

pub enum Admission {
    Complete,
    NeedsKit,
}

pub trait SignIn: Send + 'static {
    fn open(&mut self, password: Secret, live: &dyn Fn() -> bool) -> Result<Admission, Failure>;
    fn create(&mut self, password: Secret, live: &dyn Fn() -> bool) -> Result<Secret, Failure>;
    fn save_kit(
        &mut self,
        _kit: Secret,
        _password: Secret,
        _live: &dyn Fn() -> bool,
    ) -> Result<(), Failure> {
        Err(Failure::Unsupported)
    }
    fn restore_new(&mut self, _secret: Secret, _live: &dyn Fn() -> bool) -> Result<(), Failure> {
        Err(Failure::Unsupported)
    }
    fn replace_pending_kit(&mut self, live: &dyn Fn() -> bool) -> Result<Secret, Failure>;
    fn confirm(&mut self, kit: Secret, live: &dyn Fn() -> bool) -> Result<(), Failure>;
    fn pin_enabled(&self) -> Result<bool, Failure>;
    fn pin_ready(&self) -> bool {
        self.pin_enabled().unwrap_or(false)
    }
    fn change_pin(
        &mut self,
        change: PinChange,
        live: &dyn Fn() -> bool,
    ) -> Result<PinOutcome, Failure>;
}
