#![cfg(unix)]
mod common;
use common::Repository;
use review_desk::store::Store;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
};
fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}
#[test]
fn database_sidecars_and_migration_backup_are_private_and_existing_modes_are_repaired() {
    let repo = Repository::new();
    let path = repo.0.join("reviews.db");
    let store = Store::open_with(&path, &[]).unwrap();
    let wal = repo.0.join("reviews.db-wal");
    let shm = repo.0.join("reviews.db-shm");
    for file in [&path, &wal, &shm] {
        assert_eq!(mode(file), 0o600);
        fs::set_permissions(file, fs::Permissions::from_mode(0o666)).unwrap();
    }
    let reopened = Store::open_with(&path, &[]).unwrap();
    for file in [&path, &wal, &shm] {
        assert_eq!(mode(file), 0o600);
    }
    drop(reopened);
    drop(store);
    let upgraded = Store::open_with(&path, &["CREATE TABLE audit_test (id INTEGER);"]).unwrap();
    let backup = repo.0.join("reviews.db.v1.backup");
    assert_eq!(mode(&backup), 0o600);
    assert!(upgraded.list(true).unwrap().is_empty());
}
#[test]
fn symlink_database_is_rejected_without_changing_target_permissions() {
    let repo = Repository::new();
    let target = repo.0.join("target");
    fs::write(&target, "private").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
    let path = repo.0.join("reviews.db");
    symlink(&target, &path).unwrap();
    assert!(Store::open(&path).is_err());
    assert_eq!(mode(&target), 0o644);
}
