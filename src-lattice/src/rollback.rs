use serde::{Deserialize, Serialize};
use sesame_app::sync::state::{read_tagged, write_tagged};
use sesame_core::VaultResult;
use std::path::{Path, PathBuf};
include!("../../src-tauri/src/rollback_record.rs");
