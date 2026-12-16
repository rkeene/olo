//! Chrome launchers shared by Preferences and olo-chrome.

use std::{os::unix::fs::PermissionsExt as _, path::PathBuf};

pub const SYSTEM: &str = "/opt/google/chrome/google-chrome";

pub fn root() -> PathBuf {
    crate::data_dir().join("chrome")
}

pub fn runnable(path: PathBuf) -> Option<PathBuf> {
    std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).then_some(path)
}
