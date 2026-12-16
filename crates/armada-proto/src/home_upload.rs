//! File Manager uploads, on FILES after the operator's HomePut is accepted.
//!
//! The app sends Entry frames and EndManifest. The host returns one Conflict
//! per conflicting root and EndConflicts. The app sends one Choice. The host
//! sends Take for each admitted root and Ready. For each file in an admitted
//! root, in manifest order, the app sends its raw bytes then Digest. The host
//! answers Prepared after validating and staging the batch. Only TAKEN permits
//! publication. The host sends Committed once it has published all roots.
//! Refused can end the stream at any stage.

use serde::{Deserialize, Serialize};

pub const MAX_ENTRIES: usize = 100_000;
pub const MAX_DEPTH: usize = 128;
pub const MAX_NAME: usize = crate::folders::MAX_NAME;
pub const MAX_PATH: usize = crate::folders::MAX_PATH;
pub const MAX_PATH_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_BYTES: u64 = 16 * 1024 * 1024 * 1024 * 1024;
/// A 4,096-byte path as JSON numbers, plus the fields around it.
pub const MAX_FRAME: usize = 20 * 1024;
/// Room an upload leaves free on the destination file system.
pub const ROOM_KEPT: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    Folder,
    File { size: u64, executable: u32 },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Each selected root starts a new group. IDs are consecutive from zero.
    pub root: usize,
    /// The root's name and any descendant components joined with /. Raw Unix bytes.
    /// The directory for an entry must precede it in the manifest.
    pub path: Vec<u8>,
    #[serde(flatten)]
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    Replace,
    KeepBoth,
    Skip,
    Stop,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "upload", rename_all = "snake_case")]
pub enum Ask {
    Entry(Entry),
    EndManifest,
    Choice { choice: Choice },
    Digest { sha256: String },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "upload", rename_all = "snake_case")]
pub enum Reply {
    Conflict { root: usize, replaceable: bool },
    EndConflicts,
    Take { root: usize, name: Vec<u8> },
    Ready,
    Prepared,
    Committed,
    Refused { code: String, error: String },
}

/// Give the same refusal on the desktop, before sending the manifest, and
/// on the host, before receiving any file data.
#[derive(Default)]
pub struct Bounds {
    entries: usize,
    path_bytes: usize,
    pub bytes: u64,
}

impl Bounds {
    pub fn add(&mut self, entry: &Entry) -> Result<(), &'static str> {
        self.entries += 1;
        if self.entries > MAX_ENTRIES {
            return Err("This upload has more than 100,000 items. Upload the folder in smaller groups.");
        }
        if entry.path.len() > MAX_PATH {
            return Err("An upload path exceeds 4,096 bytes. Shorten its folder or file names.");
        }
        self.path_bytes += entry.path.len();
        if self.path_bytes > MAX_PATH_BYTES {
            return Err("This upload has more than 32 MiB of path names. Upload the folder in smaller groups.");
        }
        let mut depth = 0;
        for name in entry.path.split(|&b| b == b'/') {
            depth += 1;
            if name.len() > MAX_NAME {
                return Err("An upload name exceeds 255 bytes. Shorten the name and try again.");
            }
            if name.is_empty() || name == b"." || name == b".." || name.contains(&0) {
                return Err("An upload path contains an invalid name. Choose the files again.");
            }
        }
        if depth > MAX_DEPTH {
            return Err("An upload contains more than 128 folder levels. Upload a folder farther down the tree.");
        }
        if let Kind::File { size, executable } = entry.kind {
            if executable & !0o111 != 0 {
                return Err("An upload specifies invalid file permissions. Choose the files again.");
            }
            self.bytes = self.bytes.saturating_add(size);
            if self.bytes > MAX_BYTES {
                return Err("This upload exceeds 16 TiB. Upload the files in smaller groups.");
            }
        }
        Ok(())
    }
}
