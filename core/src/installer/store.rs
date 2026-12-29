//! CodeHUD's copies of Claude Code's settings file, in its own config folder: the bytes before
//! and after each change it makes, so a change can be undone exactly; and the write itself,
//! through a temporary file renamed over the original.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use crate::{
    Error, Result,
    config::{utc_now_stamp, with_suffix},
};

/// How many changes keep their copies; older ones are removed after each change.
pub(super) const KEEP: usize = 5;

const BEFORE: &str = ".before.json";
const BEFORE_ABSENT: &str = ".before-absent";
const AFTER: &str = ".after.json";
const REMOVED: &str = ".removed.json";
const SUFFIXES: [&str; 4] = [BEFORE, BEFORE_ABSENT, AFTER, REMOVED];
const STAMP_LEN: usize = "YYYYMMDD-HHMMSS".len();

/// One saved change: the file before it (`None` when there was no file) and after it (`None`
/// when the change took the file away).
#[derive(Debug)]
pub(super) struct Saved {
    pub(super) before: Option<Vec<u8>>,
    pub(super) after: Option<Vec<u8>>,
}

/// The folder holding the copies.
#[derive(Debug)]
pub(super) struct Store {
    dir: PathBuf,
}

impl Store {
    pub(super) fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
        }
    }

    /// Saves both sides of a change before it is made, and reads the copy of `before` back to
    /// check it. Returns the change's stamp.
    ///
    /// # Errors
    /// Returns [`Error::Io`] when a copy cannot be written, and [`Error::BackupMismatch`] when
    /// the copy reads back differently.
    pub(super) fn save(&self, before: Option<&[u8]>, after: Option<&[u8]>) -> Result<String> {
        fs::create_dir_all(&self.dir)?;
        let stamp = self.free_stamp();
        match before {
            Some(bytes) => {
                let path = self.path(&stamp, BEFORE);
                fs::write(&path, bytes)?;
                if fs::read(&path)? != bytes {
                    return Err(Error::BackupMismatch { path });
                }
            }
            None => fs::write(self.path(&stamp, BEFORE_ABSENT), b"")?,
        }
        if let Some(bytes) = after {
            fs::write(self.path(&stamp, AFTER), bytes)?;
        }
        Ok(stamp)
    }

    /// Moves `file` into the store under `stamp` instead of deleting it.
    ///
    /// # Errors
    /// Returns [`Error::Io`] when it can be neither moved nor copied and removed.
    pub(super) fn take(&self, stamp: &str, file: &Path) -> Result<()> {
        let target = self.path(stamp, REMOVED);
        if fs::rename(file, &target).is_err() {
            fs::copy(file, &target)?;
            fs::remove_file(file)?;
        }
        Ok(())
    }

    /// Every complete saved change, newest first.
    ///
    /// # Errors
    /// Returns [`io::Error`] when the folder or a copy cannot be read.
    pub(super) fn saved(&self) -> io::Result<Vec<Saved>> {
        let mut saved = Vec::new();
        for stamp in self.stamps()? {
            let before = match fs::read(self.path(&stamp, BEFORE)) {
                Ok(bytes) => Some(bytes),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    if !self.path(&stamp, BEFORE_ABSENT).exists() {
                        continue;
                    }
                    None
                }
                Err(error) => return Err(error),
            };
            let after = match fs::read(self.path(&stamp, AFTER)) {
                Ok(bytes) => Some(bytes),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            };
            saved.push(Saved { before, after });
        }
        Ok(saved)
    }

    /// Removes the copies of all but the newest [`KEEP`] changes.
    ///
    /// # Errors
    /// Returns [`io::Error`] when the folder cannot be read or a copy cannot be removed.
    pub(super) fn prune(&self) -> io::Result<()> {
        for stamp in self.stamps()?.into_iter().skip(KEEP) {
            for suffix in SUFFIXES {
                match fs::remove_file(self.path(&stamp, suffix)) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// The stamps of the changes in the folder, newest first.
    fn stamps(&self) -> io::Result<Vec<String>> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut stamps: Vec<String> = Vec::new();
        for entry in entries {
            let name = entry?.file_name();
            let Some(stamp) = name.to_str().and_then(stamp_of) else {
                continue;
            };
            if !stamps.iter().any(|known| known == stamp) {
                stamps.push(stamp.to_owned());
            }
        }
        stamps.sort_by(|left, right| order(right).cmp(&order(left)));
        Ok(stamps)
    }

    fn free_stamp(&self) -> String {
        let base = utc_now_stamp();
        let mut stamp = base.clone();
        let mut attempt = 1;
        while SUFFIXES
            .iter()
            .any(|suffix| self.path(&stamp, suffix).exists())
        {
            attempt += 1;
            stamp = format!("{base}-{attempt}");
        }
        stamp
    }

    fn path(&self, stamp: &str, suffix: &str) -> PathBuf {
        self.dir.join(format!("{stamp}{suffix}"))
    }
}

/// The stamp a copy's file name starts with, when it is one of the store's names.
fn stamp_of(name: &str) -> Option<&str> {
    let stamp = SUFFIXES
        .iter()
        .find_map(|suffix| name.strip_suffix(suffix))?;
    let (base, attempt) = stamp.split_at_checked(STAMP_LEN)?;
    let base_ok = base.bytes().enumerate().all(|(index, byte)| {
        if index == 8 {
            byte == b'-'
        } else {
            byte.is_ascii_digit()
        }
    });
    let attempt_ok = attempt.is_empty()
        || attempt
            .strip_prefix('-')
            .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()));
    (base_ok && attempt_ok).then_some(stamp)
}

/// Orders stamps by time, then by the attempt number added when two fall in one second.
fn order(stamp: &str) -> (&str, u32) {
    let (base, attempt) = stamp.split_at(STAMP_LEN.min(stamp.len()));
    let attempt = attempt
        .strip_prefix('-')
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(1);
    (base, attempt)
}

/// Writes `bytes` to `path` through a temporary file in the same folder, renamed over the
/// original so Claude Code never reads half a file. A symbolic link is followed, so a settings
/// file kept elsewhere stays linked, and the original's permissions carry over.
///
/// # Errors
/// Returns [`io::Error`] when any step fails; the temporary file is removed then.
pub(super) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let target = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => fs::canonicalize(path)?,
        _ => path.to_path_buf(),
    };
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir)?;
    }
    let temporary = with_suffix(&target, ".codehud.tmp");
    let written = write_then_rename(&target, &temporary, bytes);
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

fn write_then_rename(target: &Path, temporary: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    if let Ok(metadata) = fs::metadata(target) {
        fs::set_permissions(temporary, metadata.permissions())?;
    }
    fs::rename(temporary, target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn test_stamp_of_reads_only_store_names() {
        assert_eq!(
            stamp_of("20261229-101500.before.json"),
            Some("20261229-101500")
        );
        assert_eq!(
            stamp_of("20261229-101500-12.after.json"),
            Some("20261229-101500-12")
        );
        assert_eq!(stamp_of("20261229-101500.before.json.tmp"), None);
        assert_eq!(stamp_of("notes.before.json"), None);
        assert_eq!(stamp_of("20261229-101500-.after.json"), None);
    }

    #[test]
    fn test_save_then_saved_lists_newest_first_and_prune_keeps_five() {
        let dir = TempDir::new();
        let store = Store::new(dir.path());
        for name in [
            "20261229-100000",
            "20261229-100000-2",
            "20261229-100000-10",
            "20261229-090000",
            "20261229-110000",
            "20261228-235959",
        ] {
            fs::write(dir.path().join(format!("{name}{BEFORE}")), name).expect("writes");
        }

        let stamps = store.stamps().expect("lists");
        store.prune().expect("prunes");

        assert_eq!(
            stamps,
            [
                "20261229-110000",
                "20261229-100000-10",
                "20261229-100000-2",
                "20261229-100000",
                "20261229-090000",
                "20261228-235959"
            ]
        );
        assert!(!dir.path().join(format!("20261228-235959{BEFORE}")).exists());
        assert_eq!(store.saved().expect("reads").len(), KEEP);
    }

    #[test]
    fn test_save_keeps_both_sides_and_an_absent_file() {
        let dir = TempDir::new();
        let store = Store::new(&dir.path().join("copies"));

        store
            .save(Some(b"{}\n"), Some(b"{\"a\":1}\n"))
            .expect("saves");
        let saved = store.saved().expect("reads");
        let second = store.save(None, Some(b"{}\n")).expect("saves");

        assert_eq!(saved[0].before.as_deref(), Some(&b"{}\n"[..]));
        assert_eq!(saved[0].after.as_deref(), Some(&b"{\"a\":1}\n"[..]));
        assert!(second.ends_with("-2") || second.len() == STAMP_LEN);
        assert!(
            store
                .saved()
                .expect("reads")
                .iter()
                .any(|saved| saved.before.is_none())
        );
    }

    #[test]
    fn test_write_atomic_replaces_and_leaves_no_temporary_file() {
        let dir = TempDir::new();
        let path = dir.path().join("settings.json");
        fs::write(&path, "{}\n").expect("writes");

        write_atomic(&path, b"{\"a\": 1}\n").expect("writes atomically");

        assert_eq!(fs::read_to_string(&path).expect("reads"), "{\"a\": 1}\n");
        assert!(!dir.path().join("settings.json.codehud.tmp").exists());
    }

    #[cfg(unix)]
    #[test]
    fn test_write_atomic_keeps_permissions_and_follows_a_link() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let dir = TempDir::new();
        let real = dir.path().join("dotfiles-settings.json");
        let link = dir.path().join("settings.json");
        fs::write(&real, "{}\n").expect("writes");
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).expect("sets mode");
        symlink(&real, &link).expect("links");

        write_atomic(&link, b"{\"a\": 1}\n").expect("writes atomically");

        assert!(
            fs::symlink_metadata(&link)
                .expect("reads")
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(&real).expect("reads"), "{\"a\": 1}\n");
        let mode = fs::metadata(&real).expect("reads").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
