//! Atomic per-message file export (LXMF 1.2.0 `write_to_directory`
//! semantics, issue #648).

use lxmf_core::{LxmfError, Payload, WireMessage};
use std::fs;
use std::path::Path;

fn message(content: &[u8]) -> WireMessage {
    let payload =
        Payload::new(1_774_000_123.5, Some(content.to_vec()), Some(b"title".to_vec()), None, None);
    let mut message = WireMessage::new([0x11; 16], [0x22; 16], payload);
    message.signature = Some([0x33; 64]);
    message
}

fn directory_entries(directory: &Path) -> Vec<String> {
    let mut names = fs::read_dir(directory)
        .expect("read export directory")
        .map(|entry| entry.expect("directory entry").file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    names.sort();
    names
}

#[test]
fn pack_to_file_round_trips_and_leaves_no_temporary_file() {
    let directory = tempfile::tempdir().expect("tempdir");
    let target = directory.path().join("message.lxm");
    let message = message(b"wire content");

    message.pack_to_file(&target).expect("pack to file");

    assert_eq!(fs::read(&target).expect("read target"), message.pack().expect("pack"));
    assert_eq!(directory_entries(directory.path()), vec!["message.lxm".to_string()]);
}

#[test]
fn pack_storage_to_file_round_trips_and_leaves_no_temporary_file() {
    let directory = tempfile::tempdir().expect("tempdir");
    let target = directory.path().join("stored");
    let message = message(b"storage content");

    message.pack_storage_to_file(&target).expect("pack storage to file");

    let restored = WireMessage::unpack_storage_from_file(&target).expect("unpack storage");
    assert_eq!(restored.pack().expect("pack restored"), message.pack().expect("pack"));
    assert_eq!(directory_entries(directory.path()), vec!["stored".to_string()]);
}

#[test]
fn pack_to_file_replaces_existing_target_completely() {
    let directory = tempfile::tempdir().expect("tempdir");
    let target = directory.path().join("message.lxm");
    fs::write(&target, vec![0xEE; 4096]).expect("write longer previous content");
    let message = message(b"short");

    message.pack_to_file(&target).expect("replace existing target");

    assert_eq!(fs::read(&target).expect("read target"), message.pack().expect("pack"));
    assert_eq!(directory_entries(directory.path()), vec!["message.lxm".to_string()]);
}

#[test]
fn pack_to_file_into_missing_directory_returns_error_without_files() {
    let directory = tempfile::tempdir().expect("tempdir");
    let target = directory.path().join("missing").join("message.lxm");

    let error = message(b"content").pack_to_file(&target).expect_err("missing directory");

    assert!(matches!(error, LxmfError::Io(_)), "{error:?}");
    assert!(directory_entries(directory.path()).is_empty());
}

#[test]
fn failed_replacement_removes_temporary_file_and_keeps_target() {
    // Renaming a file over an existing directory fails after the temporary
    // file was written, which exercises the cleanup path.
    let directory = tempfile::tempdir().expect("tempdir");
    let target = directory.path().join("message.lxm");
    fs::create_dir(&target).expect("occupy target with a directory");
    fs::write(target.join("keep"), b"untouched").expect("directory content");

    let error = message(b"content").pack_storage_to_file(&target).expect_err("rename must fail");

    assert!(matches!(&error, LxmfError::Io(detail) if detail.contains("message.lxm")), "{error:?}");
    assert_eq!(directory_entries(directory.path()), vec!["message.lxm".to_string()]);
    assert!(target.is_dir());
    assert_eq!(fs::read(target.join("keep")).expect("kept"), b"untouched");
}

#[test]
fn pack_to_file_rejects_path_without_file_name() {
    let directory = tempfile::tempdir().expect("tempdir");
    let target = directory.path().join("..");

    let error = message(b"content").pack_to_file(&target).expect_err("no file name");

    assert!(matches!(error, LxmfError::Io(_)), "{error:?}");
    assert!(directory_entries(directory.path()).is_empty());
}
