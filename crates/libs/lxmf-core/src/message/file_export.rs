//! Atomic per-message file export.
//!
//! Python LXMF 1.2.0 `LXMessage.write_to_directory` writes a unique temporary
//! file next to the target, flushes it, fsyncs it best-effort, replaces the
//! target with `os.replace` and removes the temporary file on failure. This
//! module gives `WireMessage::pack_to_file` and `pack_storage_to_file` the same
//! guarantee: the target holds either its previous content or the complete new
//! content, never a partial write, and no temporary file is left behind.
//!
//! Python also serializes writes of one message object with a per-instance
//! lock. Every Rust writer instead creates its own temporary file with
//! `create_new`, so concurrent writers never share a temporary file and the
//! atomic rename leaves exactly one writer's complete content in place.

use rand_core::{OsRng, RngCore};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const TEMP_NAME_ATTEMPTS: usize = 8;
const TEMP_RANDOM_BYTES: usize = 8;

/// Writes `bytes` to `path` through a unique temporary file in the same
/// directory and an atomic rename over the target.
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

/// `<name>.tmp.<pid>.<random hex>`, matching the Python naming scheme.
fn temp_file_name(file_name: &std::ffi::OsStr) -> OsString {
    let mut random = [0u8; TEMP_RANDOM_BYTES];
    OsRng.fill_bytes(&mut random);
    let mut name = file_name.to_os_string();
    name.push(format!(".tmp.{}.{}", std::process::id(), hex::encode(random)));
    name
}

fn write_and_sync(mut file: File, bytes: &[u8], temp_path: &Path) -> io::Result<()> {
    file.write_all(bytes)?;
    file.flush()?;
    // Python treats fsync as best-effort: some filesystems reject it, and
    // the rename still provides the no-partial-file guarantee.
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
