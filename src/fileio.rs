//! Exact-byte file reading and atomic, conflict-checked saving.
//!
//! The editor works on UTF-8 text. A leading UTF-8 BOM is stripped on read and
//! restored on save, and saves never go through a symbolic link. Every save is
//! written to a temporary file in the destination folder and renamed into place.

use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const BOM: &[u8] = b"\xEF\xBB\xBF";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Eol {
    CrLf,
    Cr,
    Lf,
}

#[derive(Debug, Default)]
pub struct ReadResult {
    /// Text without the BOM.
    pub text: String,
    pub utf8_bom: bool,
    /// SHA-256 of the raw bytes on disk, BOM included.
    pub sha256: Vec<u8>,
}

#[derive(Debug)]
pub enum SaveError {
    /// The file on disk is not what the editor last saw.
    Conflict(String),
    Other(String),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::Conflict(m) | SaveError::Other(m) => f.write_str(m),
        }
    }
}

#[derive(Debug)]
pub struct SaveResult {
    pub canonical_path: PathBuf,
    pub sha256: Vec<u8>,
}

pub fn sha256(bytes: &[u8]) -> Vec<u8> {
    Sha256::digest(bytes).to_vec()
}

/// Decodes bytes as editable text: valid UTF-8 without NUL bytes.
pub fn decode_text(bytes: Vec<u8>) -> Option<String> {
    if bytes.contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

pub fn detect_eol(text: &str) -> Eol {
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count() - crlf;
    let cr = text.matches('\r').count() - crlf;
    if crlf > lf && crlf >= cr {
        Eol::CrLf
    } else if cr > lf {
        Eol::Cr
    } else {
        Eol::Lf
    }
}

pub fn canonical_or_absolute(path: &Path) -> PathBuf {
    if let Ok(canonical) = fs::canonicalize(path) {
        return canonical;
    }
    if path.is_absolute() {
        return path.to_path_buf();
    }
    std::env::current_dir().map(|dir| dir.join(path)).unwrap_or_else(|_| path.to_path_buf())
}

pub fn read(path: &Path) -> Result<ReadResult, String> {
    let meta = fs::metadata(path).map_err(|_| "File does not exist or is not a regular file.".to_string())?;
    if !meta.is_file() {
        return Err("File does not exist or is not a regular file.".into());
    }
    let canonical_path = fs::canonicalize(path).map_err(|e| e.to_string())?;
    let raw = fs::read(&canonical_path).map_err(|e| e.to_string())?;
    let digest = sha256(&raw);
    let utf8_bom = raw.starts_with(BOM);
    let body = if utf8_bom { raw[3..].to_vec() } else { raw };
    let text = decode_text(body)
        .ok_or_else(|| "This file is binary or is not valid UTF-8. It was not opened for editing.".to_string())?;
    Ok(ReadResult { text, utf8_bom, sha256: digest })
}

/// Saves `text` to `path`.
///
/// * `expected_sha256`: when set, the file on disk must still have this hash.
/// * `expect_absent`: when true, the save fails if a file now exists at `path`.
pub fn save(
    path: &Path,
    text: &str,
    utf8_bom: bool,
    expected_sha256: Option<&[u8]>,
    expect_absent: bool,
) -> Result<SaveResult, SaveError> {
    if text.as_bytes().contains(&0) {
        return Err(SaveError::Other("The document contains a NUL byte.".into()));
    }
    if let Ok(link) = fs::symlink_metadata(path) {
        if link.file_type().is_symlink() {
            return Err(SaveError::Other(
                "Saving through a symbolic link is not supported. Open its target or choose another path.".into(),
            ));
        }
        if link.permissions().readonly() {
            return Err(SaveError::Other("The destination file is read-only.".into()));
        }
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    if !parent.is_dir() {
        return Err(SaveError::Other("The destination directory does not exist.".into()));
    }
    let exists = path.exists();
    if expect_absent && exists {
        return Err(SaveError::Conflict("A file now exists at this path.".into()));
    }
    let check_unchanged = |when: &str| -> Result<(), SaveError> {
        if let Some(expected) = expected_sha256 {
            match fs::read(path) {
                Ok(current) if sha256(&current) == expected => Ok(()),
                Ok(_) => Err(SaveError::Conflict(format!("The file changed outside PromptPad{when}."))),
                Err(_) => Err(SaveError::Conflict("The file has been removed outside PromptPad.".into())),
            }
        } else {
            Ok(())
        }
    };
    check_unchanged("")?;

    let mut raw = Vec::with_capacity(text.len() + 3);
    if utf8_bom {
        raw.extend_from_slice(BOM);
    }
    raw.extend_from_slice(text.as_bytes());

    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let temp = parent.join(format!(".{file_name}.promptpad-{}.tmp", uuid::Uuid::new_v4().simple()));
    let write_temp = || -> std::io::Result<()> {
        let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        if let Ok(existing) = fs::metadata(path) {
            let _ = fs::set_permissions(&temp, existing.permissions());
        }
        file.write_all(&raw)?;
        file.sync_all()
    };
    if let Err(e) = write_temp() {
        let _ = fs::remove_file(&temp);
        return Err(SaveError::Other(e.to_string()));
    }
    // Recheck immediately before the atomic replacement. This narrows the
    // conflict race, although a concurrent writer can still win afterwards.
    if let Err(e) = check_unchanged(" while saving") {
        let _ = fs::remove_file(&temp);
        return Err(e);
    }
    if expect_absent && path.exists() {
        let _ = fs::remove_file(&temp);
        return Err(SaveError::Conflict("A file now exists at this path.".into()));
    }
    if let Err(e) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(SaveError::Other(e.to_string()));
    }
    Ok(SaveResult { canonical_path: canonical_or_absolute(path), sha256: sha256(&raw) })
}

/// Writes app-owned data (recovery files, snippets) atomically with owner-only permissions.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let temp = parent.join(format!(".{}.tmp", uuid::Uuid::new_v4().simple()));
    let result = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("promptpad-test-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn preserves_bom_and_bytes() {
        let dir = temp_dir();
        let path = dir.join("a.md");
        fs::write(&path, b"\xEF\xBB\xBF# Title\r\nBody \xC3\xA9\r\n").unwrap();
        let read = read(&path).unwrap();
        assert!(read.utf8_bom);
        assert_eq!(read.text, "# Title\r\nBody é\r\n");
        assert_eq!(detect_eol(&read.text), Eol::CrLf);
        let saved = save(&path, &read.text, true, Some(&read.sha256), false).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"\xEF\xBB\xBF# Title\r\nBody \xC3\xA9\r\n");
        assert_eq!(saved.sha256, read.sha256);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_binary_and_invalid_utf8() {
        let dir = temp_dir();
        let path = dir.join("b.bin");
        fs::write(&path, b"abc\0def").unwrap();
        assert!(read(&path).is_err());
        fs::write(&path, b"\xC3\x28").unwrap();
        assert!(read(&path).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn detects_external_change() {
        let dir = temp_dir();
        let path = dir.join("c.md");
        fs::write(&path, "one").unwrap();
        let read = read(&path).unwrap();
        fs::write(&path, "two").unwrap();
        match save(&path, "three", false, Some(&read.sha256), false) {
            Err(SaveError::Conflict(_)) => {}
            other => panic!("expected conflict, got {other:?}"),
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), "two");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_to_overwrite_new_file_when_absent_expected() {
        let dir = temp_dir();
        let path = dir.join("d.md");
        fs::write(&path, "exists").unwrap();
        assert!(matches!(save(&path, "x", false, None, true), Err(SaveError::Conflict(_))));
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlink() {
        let dir = temp_dir();
        let target = dir.join("t.md");
        fs::write(&target, "t").unwrap();
        let link = dir.join("l.md");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(save(&link, "x", false, None, false).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
