//! Export publication uses a private sibling file and an atomic, no-overwrite
//! hard link. Filesystems without hard links fail safely. Data is synced before
//! publication; Unix also syncs the parent directory. A directory-sync failure
//! can be reported after the complete destination has become visible. Crashes
//! may leave a private staging file. Windows inherits directory ACLs.
//! JSON exports are inspection artifacts, not restorable backups.
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

struct Staging(PathBuf);
impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub fn publish(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let (staging, mut file) = loop {
        let candidate = parent.join(format!(
            ".review-desk-export-{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&candidate) {
            Ok(file) => break (Staging(candidate), file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    write(&mut file)?;
    file.sync_all()?;
    drop(file);
    fs::hard_link(&staging.0, path)?;
    fs::remove_file(&staging.0)?;
    #[cfg(unix)]
    File::open(parent)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn publication_is_complete_private_and_no_overwrite_with_failure_cleanup() {
        let dir = std::env::temp_dir().join(format!("rd-export-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let dest = dir.join("review.json");
        let error = publish(&dest, |file| {
            file.write_all(b"partial")?;
            assert!(!dest.exists());
            Err(io::Error::other("injected write failure"))
        });
        assert!(error.is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        publish(&dest, |file| {
            file.write_all(b"complete")?;
            assert!(!dest.exists());
            Ok(())
        })
        .unwrap();
        assert!(publish(&dest, |file| file.write_all(b"replacement")).is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"complete");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&dest).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
