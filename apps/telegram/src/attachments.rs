//! Paste chooses representations from one offer. The worker checks files
//! and decodes pictures before the composer sees them.
use std::{
    io::{self, Cursor, Write},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    sync::Arc,
};

use image::ImageFormat;
use olo_kit::{
    clipboard::{ReadError, TEXT_TYPES, Transfer},
    held_clipboard::FILES,
};

use crate::conv::Staged;

const LIST_LIMIT: usize = 1024 * 1024;
const IMAGE_LIMIT: usize = 16 * 1024 * 1024;
const PICTURES: [(&str, ImageFormat, &str); 4] =
    [("image/png", ImageFormat::Png, ".png"), ("image/jpeg", ImageFormat::Jpeg, ".jpg"), ("image/webp", ImageFormat::WebP, ".webp"), ("image/gif", ImageFormat::Gif, ".gif")];

pub enum Paste {
    Files(Vec<Staged>),
    Text(String),
}

pub fn choose(types: &[String]) -> Vec<(&'static str, usize)> {
    let offered = |name: &&str| types.iter().any(|t| t == *name);
    let mut wanted = Vec::new();
    if let Some(list) = FILES.into_iter().rev().find(offered) {
        wanted.push((list, LIST_LIMIT));
    }
    // A browser may offer a remote URI and a link as text. Read both
    // now so a later Copy cannot supply the fallback.
    if let Some(text) = TEXT_TYPES.into_iter().find(offered) {
        wanted.push((text, LIST_LIMIT));
    }
    if wanted.is_empty()
        && let Some((mime, _, _)) = PICTURES.into_iter().find(|(mime, _, _)| offered(mime))
    {
        wanted.push((mime, IMAGE_LIMIT));
    }
    wanted
}

#[derive(Debug)]
pub enum PasteError {
    TooLarge,
    Dimensions,
    Unreadable,
    Save(io::Error),
    Unavailable,
}

impl PasteError {
    pub fn message(self) -> String {
        match self {
            Self::TooLarge => olo_kit::tr!("This picture is too large to paste. The limit is 16 MB. Use Attach Files instead.").to_owned(),
            Self::Dimensions => olo_kit::tr!("This picture is too large. The limits are 8,192 pixels per side and 16,777,216 pixels in total.").to_owned(),
            Self::Unreadable => olo_kit::tr!("Telegram can’t read this picture.").to_owned(),
            Self::Save(e) => olo_kit::tr!("The picture couldn’t be saved to attach it ({}).", e),
            Self::Unavailable => olo_kit::tr!("The copy is no longer available. Copy the picture again.").to_owned(),
        }
    }
}

pub fn prepare(data: Vec<(&str, Transfer)>, private_dir: impl FnOnce() -> io::Result<PathBuf>) -> Result<Paste, PasteError> {
    for (mime, bytes) in data {
        if let Some((_, format, suffix)) = PICTURES.iter().find(|p| p.0 == mime) {
            let bytes = match bytes {
                Err(ReadError::TooLarge) => return Err(PasteError::TooLarge),
                Err(ReadError::Unavailable) => return Err(PasteError::Unavailable),
                Ok(bytes) => bytes,
            };
            let file = picture(&bytes, *format, suffix, private_dir)?;
            return Ok(Paste::Files(vec![file]));
        }
        let Ok(bytes) = bytes else { continue };
        if FILES.contains(&mime) {
            let Ok(list) = std::str::from_utf8(&bytes) else { continue };
            let paths = list.lines().filter_map(local_file).collect();
            let staged = files(paths);
            if !staged.is_empty() {
                return Ok(Paste::Files(staged));
            }
        } else if TEXT_TYPES.contains(&mime)
            && let Ok(text) = String::from_utf8(bytes)
        {
            return Ok(Paste::Text(text.replace("\r\n", "\n")));
        }
    }
    Ok(Paste::Files(Vec::new()))
}

fn local_file(line: &str) -> Option<PathBuf> {
    let uri = line.strip_prefix("file://")?;
    let (host, path) = uri.split_once('/')?;
    if !(host.is_empty() || host.eq_ignore_ascii_case("localhost")) || path.contains(['?', '#']) {
        return None;
    }
    let mut bytes = vec![b'/'];
    let mut chars = path.bytes();
    while let Some(b) = chars.next() {
        let b = if b == b'%' {
            let mut digit = || (chars.next()? as char).to_digit(16);
            (digit()? * 16 + digit()?) as u8
        } else {
            b
        };
        if b == 0 {
            return None;
        }
        bytes.push(b);
    }
    Some(std::ffi::OsString::from_vec(bytes).into())
}

pub fn files(paths: Vec<PathBuf>) -> Vec<Staged> {
    paths
        .into_iter()
        .filter_map(|path| {
            let meta = std::fs::metadata(&path).ok()?;
            meta.is_file().then(|| Staged::new(path, meta.len(), None))
        })
        .collect()
}

/// Transfer ownership with the paths so clearing the draft cannot delete
/// a picture while Telegram is uploading it.
pub fn outgoing(staged: Vec<Staged>, mut message: olo_tg::Outgoing) -> olo_tg::Outgoing {
    message.files.reserve(staged.len());
    for file in staged {
        message.files.push(file.path);
        message.pasted.extend(file.owner);
    }
    message
}

fn picture(bytes: &[u8], format: ImageFormat, suffix: &str, private_dir: impl FnOnce() -> io::Result<PathBuf>) -> Result<Staged, PasteError> {
    if bytes.len() > IMAGE_LIMIT {
        return Err(PasteError::TooLarge);
    }
    if image::guess_format(bytes).ok() != Some(format) {
        return Err(PasteError::Unreadable);
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    let (w, h) = image::ImageReader::with_format(Cursor::new(bytes), format).into_dimensions().map_err(|_| PasteError::Unreadable)?;
    if w > 8192 || h > 8192 || u64::from(w) * u64::from(h) > 16_777_216 {
        return Err(PasteError::Dimensions);
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(|_| PasteError::Unreadable)?;
    let root = private_dir().map_err(PasteError::Save)?;
    let mut file = tempfile::Builder::new().prefix("Picture-").rand_bytes(16).suffix(suffix).tempfile_in(root).map_err(PasteError::Save)?;
    file.write_all(bytes).map_err(PasteError::Save)?;
    let owner = file.into_temp_path();
    Ok(Staged::new(owner.to_path_buf(), bytes.len() as u64, Some(Arc::new(owner))))
}

/// Only Telegram's own pasted pictures transfer cleanup responsibility
/// across a reload. An attached local file always belongs to its sender.
#[derive(serde::Serialize, serde::Deserialize)]
pub enum SavedFile {
    Local(Vec<u8>, u64),
    Picture(String, u64),
}

impl SavedFile {
    pub fn save(file: &Staged) -> Self {
        if file.pasted() {
            Self::Picture(file.path.file_name().unwrap_or_default().to_string_lossy().into_owned(), file.size)
        } else {
            Self::Local(file.path.as_os_str().as_bytes().to_vec(), file.size)
        }
    }

    pub fn restore(self, root: &Path) -> Option<Staged> {
        match self {
            Self::Local(path, size) => Some(Staged::new(std::ffi::OsString::from_vec(path).into(), size, None)),
            Self::Picture(name, size) => {
                let (key, ext) = name.strip_prefix("Picture-")?.split_once('.')?;
                if key.len() != 16 || !key.bytes().all(|c| c.is_ascii_alphanumeric()) || !PICTURES.iter().any(|p| p.2.strip_prefix('.') == Some(ext)) {
                    return None;
                }
                let path = root.join(name);
                let owner = tempfile::TempPath::try_from_path(path.clone()).ok()?;
                Some(Staged::new(path, size, Some(Arc::new(owner))))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn copied_files_must_be_local_and_regular_or_the_link_pastes_as_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("one two");
        std::fs::write(&path, b"three").unwrap();
        let escaped = path.to_str().unwrap().replace(' ', "%20");
        let remote = format!("file://another{escaped}\r\nrex://host{escaped}\r\nfile://{}\r\n", dir.path().display());
        let paste = |s: String| prepare(vec![("text/uri-list", Ok(s.into_bytes())), ("text/plain", Ok(b"original".to_vec()))], || unreachable!()).unwrap();
        assert!(matches!(paste(remote.clone()), Paste::Text(t) if t == "original"));
        let Paste::Files(files) = paste(format!("{remote}file://localhost{escaped}")) else { panic!("no local file") };
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, path);
        assert_eq!(files[0].size, 5);
        assert!(!files[0].pasted());
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut data = Cursor::new(Vec::new());
        image::DynamicImage::new_luma8(width, height).write_to(&mut data, ImageFormat::Png).unwrap();
        data.into_inner()
    }

    #[test]
    fn an_oversized_offer_reports_the_paste_limit() {
        let result = prepare(vec![("image/png", Err(ReadError::TooLarge))], || unreachable!());
        assert!(matches!(result, Err(PasteError::TooLarge)));
    }

    #[test]
    fn a_lost_offer_asks_for_another_copy() {
        let result = prepare(vec![("image/png", Err(ReadError::Unavailable))], || unreachable!());
        assert!(matches!(result, Err(PasteError::Unavailable)));
    }

    #[test]
    fn a_small_file_can_exceed_the_picture_dimensions() {
        for (w, h) in [(8193, 1), (1, 8193), (4097, 4096)] {
            let result = prepare(vec![("image/png", Ok(png(w, h)))], || unreachable!());
            assert!(matches!(result, Err(PasteError::Dimensions)));
        }
    }

    #[test]
    fn a_mislabeled_or_truncated_picture_cannot_be_read() {
        let mut bytes = png(2, 3);
        let wrong = prepare(vec![("image/jpeg", Ok(bytes.clone()))], || unreachable!());
        assert!(matches!(wrong, Err(PasteError::Unreadable)));
        bytes.truncate(33);
        let short = prepare(vec![("image/png", Ok(bytes))], || unreachable!());
        assert!(matches!(short, Err(PasteError::Unreadable)));
    }

    #[test]
    fn a_failed_save_keeps_the_system_error() {
        let dir = tempfile::tempdir().unwrap();
        let result = prepare(vec![("image/png", Ok(png(2, 3)))], || Ok(dir.path().join("missing")));
        assert!(matches!(result, Err(PasteError::Save(e)) if e.kind() == io::ErrorKind::NotFound));
    }

    #[test]
    fn a_pasted_picture_lives_until_send_finishes() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = png(2, 3);
        let paste = prepare(vec![("image/png", Ok(bytes.clone()))], || Ok(dir.path().to_owned())).unwrap();
        let Paste::Files(mut files) = paste else { panic!("no picture") };
        let file = files.pop().unwrap();
        let path = file.path.clone();
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        let saved = SavedFile::save(&file);
        Arc::try_unwrap(file.owner.unwrap()).unwrap().keep().unwrap();
        let restored = saved.restore(dir.path()).unwrap();
        let pending = outgoing(vec![restored], Default::default());
        assert_eq!(std::fs::read(&pending.files[0]).unwrap(), bytes);
        drop(pending);
        assert!(!path.exists());
    }
}
