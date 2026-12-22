use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub revision: u64,
    pub epoch: u64,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Version {
    History(String),
    Trash(String),
}

#[derive(Clone)]
pub struct SavedVersion {
    pub version: Version,
    pub title: String,
    pub changed: String,
    pub when: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Provider {
    #[default]
    SimpleLogin,
    Addy,
}

#[derive(Clone)]
pub struct Services {
    pub stamp: Stamp,
    pub history: Vec<SavedVersion>,
    pub trash: Vec<SavedVersion>,
    pub excluded: Vec<String>,
    pub provider: Option<Provider>,
    pub terminals: Vec<String>,
}

#[derive(Clone)]
pub struct Preview {
    pub title: String,
    pub detail: String,
}

pub enum Change {
    CreateItem {
        kind: super::RecordKind,
        title: String,
        fields: super::ItemDraft,
        proof: Secret,
    },
    CreateNote {
        title: String,
        body: Secret,
        proof: Secret,
    },
    Restore(Version),
    Exclude(String),
    Allow(String),
    SaveAlias(Provider, Secret),
    RemoveAlias,
    ForgetTerminals,
    Backup,
}

#[derive(Clone)]
pub struct CurrentCode {
    pub title: String,
    pub site: String,
    pub value: Secret,
    pub period: u64,
    pub expires_at: u64,
}
