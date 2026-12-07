//! Disposable Git repositories for integration tests.
#![allow(dead_code)]
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Repository(pub PathBuf);

impl Repository {
    pub fn new() -> Self {
        Self::new_named("")
    }

    pub fn new_named(name: &str) -> Self {
        // Tests run in parallel threads of one process, and the macOS clock only
        // has microsecond resolution, so a counter keeps every directory unique.
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "review-desk-test-{}-{nonce}-{}-{name}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let repo = Self(path);
        repo.git(&["init", "--quiet", "--initial-branch=main"]);
        fs::create_dir(repo.0.join(".review-desk-hooks")).unwrap();
        repo
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new("git");
        command.arg("-C").arg(&self.0).args([
            "-c",
            "user.name=Review Desk Test",
            "-c",
            "user.email=tests@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=.review-desk-hooks",
        ]);
        command
    }

    pub fn git(&self, args: &[&str]) -> Output {
        let output = self.command().args(args).output().unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    }

    pub fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        fs::write(self.0.join(name), content).unwrap();
    }

    pub fn helper_marker(&self) -> PathBuf {
        self.0.join(".git/helper-was-run")
    }

    pub fn commit(&self) {
        self.git(&["add", "."]);
        self.git(&["commit", "--quiet", "-m", "test fixture"]);
    }
}

impl Drop for Repository {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!(
                "Could not remove disposable test repository {}: {error}",
                self.0.display()
            );
        }
    }
}

#[cfg(unix)]
pub fn configure_unsafe_helpers(repo: &Repository) {
    let command = unix_helper_command();
    repo.git(&["config", "diff.unsafe.textconv", command]);
    repo.git(&["config", "diff.external", command]);
    repo.git(&["config", "core.fsmonitor", command]);
}

#[cfg(unix)]
fn unix_helper_command() -> &'static str {
    "sh -c 'touch .git/helper-was-run'"
}

#[cfg(windows)]
pub fn configure_unsafe_helpers(repo: &Repository) {
    let helper = repo.0.join(".git/unsafe-helper.cmd");
    fs::write(
        &helper,
        "@echo off\r\necho helper-was-run>%~dp0helper-was-run\r\n",
    )
    .unwrap();
    let helper = helper.to_str().unwrap();
    repo.git(&["config", "diff.unsafe.textconv", helper]);
    repo.git(&["config", "diff.external", helper]);
    repo.git(&["config", "core.fsmonitor", helper]);
}

#[cfg(unix)]
pub fn invoke_unsafe_helper(repo: &Repository) {
    let status = Command::new("sh")
        .args(["-c", unix_helper_command()])
        .current_dir(&repo.0)
        .status()
        .unwrap();
    assert!(status.success(), "the configured Unix helper did not run");
}

#[cfg(windows)]
pub fn invoke_unsafe_helper(repo: &Repository) {
    let helper = repo.0.join(".git/unsafe-helper.cmd");
    let status = Command::new("cmd")
        .args(["/C", helper.to_str().unwrap()])
        .current_dir(&repo.0)
        .status()
        .unwrap();
    assert!(
        status.success(),
        "the configured Windows helper did not run"
    );
}
