//! A file dragged in by its contents rather than by its path: what a
//! browser drags a picture out of a page as (Chrome, on Wayland:
//! `application/octet-stream;name="sun.png"`, the picture's bytes, with
//! no `text/uri-list`).
//!
//! A window that takes drops part by part reads it itself (Tracker saves
//! it in the folder it's dropped on: `View::dropped`). An element that
//! takes files (`InteractiveElement::on_drop`) is handed it as a file, as
//! it's handed files dragged from a folder: the platform takes it, reads
//! it when it's dropped, and the window saves it under its name in a
//! folder of its own ([`folder`]), off the looper, then hands that file to
//! what takes files under the pointer. Nothing is saved where nothing
//! there takes files. Until 2026-12-10 an element was never offered one:
//! a picture dragged from Chrome onto Mail's composer, Telegram's chat, a
//! to-do, Viewer, StyledEdit, a Deskbar row or Armada's terminal did
//! nothing at all (found as Armada's message bar was made to take drops).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How long a dropped file is kept: what was attached from one (a draft's
/// picture) is read when it is sent, so for as long as a draft is likely
/// to wait. Those older are removed as the next one is saved.
pub const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The file name in a dragged file's type (`application/octet-stream;
/// name="sun.png"`, what Chrome and Electron drag a picture out of a
/// page as), made safe to save under (no folders, not hidden).
pub fn named_file(mime: &str) -> Option<String> {
    let rest = mime.strip_prefix("application/octet-stream;")?.trim_start();
    let name = rest.strip_prefix("name=")?.trim_matches('"');
    let name: String = name.rsplit('/').next()?.chars().filter(|c| !c.is_control()).collect();
    let name = name.trim_start_matches('.').trim().to_owned();
    (!name.is_empty()).then_some(name)
}

/// The type of `types` that is a file by its contents, if one is.
pub fn contents_type(types: &[String]) -> Option<&String> {
    types.iter().find(|t| named_file(t).is_some())
}

/// Where what's dropped by its contents is saved:
/// `$XDG_CACHE_HOME/olo/dropped` (`~/.cache/olo/dropped`).
pub fn folder() -> Option<PathBuf> {
    let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    let cache = cache.or_else(|| std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_absolute()).map(|home| home.join(".cache")))?;
    Some(cache.join("olo").join("dropped"))
}

/// `data` saved as `name` in a new folder of its own in [`folder`] (two
/// drops of one name never meet), only this account able to read it; those
/// saved more than [`KEPT`] ago removed first. On a worker: a picture can
/// be large.
pub(crate) fn save(name: &str, data: &[u8]) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt as _;
    static MADE: AtomicU64 = AtomicU64::new(0);
    let Some(folder) = folder() else { return Err(std::io::Error::other("no home folder to save it in")) };
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder)?;
    remove_old(&folder);
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let own = folder.join(format!("{since}-{}-{}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed)));
    std::fs::DirBuilder::new().mode(0o700).create(&own)?;
    let path = own.join(name);
    std::fs::write(&path, data)?;
    Ok(path)
}

/// The folders in `folder` saved more than [`KEPT`] ago, removed (a link
/// or a file there left alone).
fn remove_old(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let Ok(meta) = entry.path().symlink_metadata() else { continue };
        let old = meta.modified().ok().and_then(|at| at.elapsed().ok()).is_some_and(|age| age > KEPT);
        if meta.is_dir() && old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}
