use serde::{Deserialize, Serialize};

pub const ELEVATION_MINUTES: [u32; 5] = [5, 15, 60, 240, 1440];

/// The per-run identity to give the root authority through the admin SSH session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElevationRun {
    pub pid: u32,
    pub start: u64,
    pub run: u64,
    pub generation: u64,
    pub minutes: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElevationView {
    pub until_epoch_secs: i64,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElevationHolder {
    pub tree_id: String,
    pub handle: String,
}
