//! Atomic replacement for files the lxmd inbound sink writes.
//!
//! Mirrors Python LXMF 1.2.0 `LXMessage.write_to_directory`: a unique
//! temporary file next to the target is written, flushed and fsynced
//! best-effort, then renamed over the target; on any error the temporary file
//! is removed and the target keeps its previous content. `lxmf-cli` may only
//! depend on `lxmf-sdk`, so this small helper lives here rather than reusing
//! the `lxmf-wire` file-export module.
//!
//! Python serializes writes of one message object with a lock. Each writer
//! here creates its own temporary file with `create_new`, so concurrent
//! writers never share one and the rename leaves one complete file.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const TEMP_NAME_ATTEMPTS: usize = 8;

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(crate) fn write_file_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let (file, temp_path) = create_unique_temp_file(path)?;
    let result =
        write_and_sync(file, bytes, &temp_path).and_then(|()| fs::rename(&temp_path, path));
    if result.is_err() {
        remove_temp_file(&temp_path);
    }
    result
}

fn create_unique_temp_file(target: &Path) -> io::Result<(File, PathBuf)> {
    let file_name = target.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("message file path {} has no file name", target.display()),
        )
    })?;
    let directory = match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let mut last_collision = None;
    for _ in 0..TEMP_NAME_ATTEMPTS {
        let temp_path = directory.join(temp_file_name(file_name));
        match OpenOptions::new().write(true).create_new(true).open(&temp_path) {
            Ok(file) => return Ok((file, temp_path)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                last_collision = Some(error);
            }
            Err(error) => return Err(error),
        }
    }
    Err(last_collision.unwrap_or_else(|| {
        io::Error::new(io::ErrorKind::AlreadyExists, "no unique temporary file name")
    }))
}

/// `<name>.tmp.<pid>.<nanos><sequence>`; `create_new` rejects any collision.
fn temp_file_name(file_name: &OsStr) -> OsString {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |value| value.as_nanos());
    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let mut name = file_name.to_os_string();
    name.push(format!(".tmp.{}.{nanos:x}{sequence:04x}", std::process::id()));
    name
}

fn write_and_sync(mut file: File, bytes: &[u8], temp_path: &Path) -> io::Result<()> {
    file.write_all(bytes)?;
    file.flush()?;
    // Best-effort like Python: the rename still prevents partial targets.
    if let Err(error) = file.sync_all() {
        log::warn!("best-effort fsync of message file {} failed: {error}", temp_path.display());
    }
    Ok(())
}

fn remove_temp_file(temp_path: &Path) {
    match fs::remove_file(temp_path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            log::error!("failed to remove temporary message file {}: {error}", temp_path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::write_file_atomically;
    use std::fs;
    use std::path::Path;

    fn entries(directory: &Path) -> Vec<String> {
        let mut names = fs::read_dir(directory)
            .expect("read directory")
            .map(|entry| entry.expect("entry").file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        names.sort();
        names
    }

    #[test]
    fn replaces_existing_file_without_leaving_temporary_files() {
        let directory = tempfile::tempdir().expect("tempdir");
        let target = directory.path().join("message");
        fs::write(&target, vec![0xEE; 2048]).expect("previous content");

        write_file_atomically(&target, b"new content").expect("atomic write");

        assert_eq!(fs::read(&target).expect("read"), b"new content");
        assert_eq!(entries(directory.path()), vec!["message".to_string()]);
    }

    #[test]
    fn failed_rename_removes_temporary_file_and_reports_error() {
        let directory = tempfile::tempdir().expect("tempdir");
        let target = directory.path().join("message");
        fs::create_dir(&target).expect("occupy target with a directory");

        write_file_atomically(&target, b"content").expect_err("rename over directory fails");

        assert_eq!(entries(directory.path()), vec!["message".to_string()]);
        assert!(target.is_dir());
    }

    #[test]
    fn missing_directory_reports_error_without_files() {
        let directory = tempfile::tempdir().expect("tempdir");
        let target = directory.path().join("missing").join("message");

        write_file_atomically(&target, b"content").expect_err("missing directory");

        assert!(entries(directory.path()).is_empty());
    }
}
