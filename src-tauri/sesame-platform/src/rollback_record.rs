use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sesame_app::sync::state::{read_tagged, write_tagged};
use sesame_core::VaultResult;

const FILE_NAME: &str = "vault-high-water.json";
const TAG_LABEL: &[u8] = b"sesame-vault-high-water-tag-v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HighWater {
    pub vault_id: String,
    pub revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RollbackNotice {
    pub recorded_revision: u64,
    pub found_revision: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Unchanged,
    Raise(HighWater),
    Below(RollbackNotice),
}

pub fn judge(record: Option<&HighWater>, vault_id: &str, revision: u64) -> Verdict {
    let raised = || {
        Verdict::Raise(HighWater {
            vault_id: vault_id.to_string(),
            revision,
        })
    };
    match record {
        Some(recorded) if recorded.vault_id == vault_id => {
            if revision < recorded.revision {
                Verdict::Below(RollbackNotice {
                    recorded_revision: recorded.revision,
                    found_revision: revision,
                })
            } else if revision == recorded.revision {
                Verdict::Unchanged
            } else {
                raised()
            }
        }
        _ => raised(),
    }
}

pub fn record_path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE_NAME)
}

pub fn read_record(data_dir: &Path) -> Option<HighWater> {
    let body = read_tagged(&record_path(data_dir), TAG_LABEL)?;
    serde_json::from_slice(&body).ok()
}

pub fn write_record(data_dir: &Path, record: &HighWater) -> VaultResult<()> {
    let body = serde_json::to_vec(record)
        .map_err(|_| "Sesame could not record the vault revision.".to_string())?;
    write_tagged(&record_path(data_dir), TAG_LABEL, &body)
}

pub fn observe(data_dir: &Path, vault_id: &str, revision: u64) -> Option<RollbackNotice> {
    match judge(read_record(data_dir).as_ref(), vault_id, revision) {
        Verdict::Unchanged => None,
        Verdict::Raise(record) => {
            let _ = write_record(data_dir, &record);
            None
        }
        Verdict::Below(notice) => Some(notice),
    }
}

pub fn reset(data_dir: &Path, vault_id: &str, revision: u64) -> VaultResult<()> {
    write_record(
        data_dir,
        &HighWater {
            vault_id: vault_id.to_string(),
            revision,
        },
    )
}

#[cfg(test)]
#[path = "rollback_record_tests.rs"]
mod tests;
