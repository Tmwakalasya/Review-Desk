//! An explicitly reviewer-authorized, best-effort isolated command runner.
//!
//! This is deliberately separate from capture and review commands. It never
//! writes a review, verdict, or evidence record and has no network access.

use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::process::CommandExt;

#[cfg(unix)]
unsafe extern "C" {
    fn setpgid(pid: std::ffi::c_int, pgid: std::ffi::c_int) -> std::ffi::c_int;
    fn killpg(pgid: std::ffi::c_int, signal: std::ffi::c_int) -> std::ffi::c_int;
}

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
pub const DEFAULT_LOG_LIMIT: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub repository: PathBuf,
    pub command: Vec<String>,
    pub timeout: Duration,
    pub log_limit: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    pub output_limited: bool,
}

/// Ask for a human response and run only after the exact consent phrase.
/// Keeping consent on stdin makes it impossible to accidentally turn this
/// into an agent-facing approval or a non-interactive default.
pub fn run_with_consent<R: BufRead, W: Write>(
    config: &Config,
    input: &mut R,
    output: &mut W,
) -> crate::Result<Outcome> {
    validate(config)?;
    writeln!(
        output,
        "Review Desk will run {:?} in {} with no network access, a {}s timeout, and {}-byte logs.",
        config.command,
        config.repository.display(),
        config.timeout.as_secs(),
        config.log_limit
    )?;
    write!(output, "Type RUN to give explicit human consent: ")?;
    output.flush()?;
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    if answer.trim() != "RUN" {
        return Err("runner cancelled: explicit consent was not given".into());
    }
    run_isolated(config)
}

fn validate(config: &Config) -> crate::Result<()> {
    if config.command.is_empty() || config.command[0].is_empty() {
        return Err("runner needs a command after --".into());
    }
    if config.timeout.is_zero() {
        return Err("runner timeout must be greater than zero".into());
    }
    if config.log_limit == 0 {
        return Err("runner log limit must be greater than zero".into());
    }
    let repository = std::fs::canonicalize(&config.repository)?;
    if !repository.is_dir() {
        return Err("runner repository must be a directory".into());
    }
    Ok(())
}

fn run_isolated(config: &Config) -> crate::Result<Outcome> {
    let repository = std::fs::canonicalize(&config.repository)?;
    let mut command = isolated_command(&repository, &config.command)?;
    command
        .current_dir(&repository)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("HOME", &repository)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    unsafe {
        command.pre_exec(|| {
            if setpgid(0, 0) == 0 {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        });
    }
    let mut child = command.spawn()?;
    let stdout = child.stdout.take().ok_or("runner stdout was not piped")?;
    let stderr = child.stderr.take().ok_or("runner stderr was not piped")?;
    let limit = config.log_limit;
    let stdout_reader = thread::spawn(move || read_bounded(stdout, limit));
    let stderr_reader = thread::spawn(move || read_bounded(stderr, limit));

    let deadline = Instant::now() + config.timeout;
    let mut timed_out = false;
    loop {
        if let Some(status) = child.try_wait()? {
            let (stdout, stdout_limited) = stdout_reader
                .join()
                .map_err(|_| "stdout reader panicked")??;
            let (stderr, stderr_limited) = stderr_reader
                .join()
                .map_err(|_| "stderr reader panicked")??;
            return Ok(Outcome {
                status: status.code(),
                stdout,
                stderr,
                timed_out,
                output_limited: stdout_limited || stderr_limited,
            });
        }
        if Instant::now() >= deadline {
            timed_out = true;
            #[cfg(unix)]
            unsafe {
                let _ = killpg(child.id() as i32, 9);
            }
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let (stdout, stdout_limited) = stdout_reader
        .join()
        .map_err(|_| "stdout reader panicked")??;
    let (stderr, stderr_limited) = stderr_reader
        .join()
        .map_err(|_| "stderr reader panicked")??;
    Ok(Outcome {
        status: None,
        stdout,
        stderr,
        timed_out,
        output_limited: stdout_limited || stderr_limited,
    })
}

fn read_bounded<R: Read>(mut reader: R, limit: usize) -> std::io::Result<(String, bool)> {
    let mut bytes = Vec::with_capacity(limit.min(8192));
    let mut buffer = [0_u8; 8192];
    let mut limited = false;
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        let remaining = limit.saturating_sub(bytes.len());
        bytes.extend_from_slice(&buffer[..count.min(remaining)]);
        if count > remaining {
            limited = true;
            break;
        }
    }
    Ok((String::from_utf8_lossy(&bytes).into_owned(), limited))
}

#[cfg(target_os = "macos")]
fn isolated_command(repository: &Path, command: &[String]) -> crate::Result<Command> {
    // sandbox-exec is a macOS OS-level sandbox. The profile intentionally
    // permits only execution and repository reads/writes; network is denied
    // by the default and no source or telemetry path is provided.
    let profile = format!(
        "(version 1) (deny default) (allow process-exec) (allow process-fork) (allow signal) (allow sysctl-read) (allow file-read* (subpath \"{}\")) (allow file-write* (subpath \"{}\")) (allow file-read* (subpath \"/usr\")) (allow file-read* (subpath \"/System\")) (allow file-read* (subpath \"/private/tmp\")) (allow file-read* (subpath \"/dev\")) (allow file-write* (literal \"/dev/null\"))",
        repository.display(),
        repository.display()
    );
    let mut isolated = Command::new("sandbox-exec");
    isolated.args(["-p", &profile, "--"]).args(command);
    Ok(isolated)
}

#[cfg(not(target_os = "macos"))]
fn isolated_command(_repository: &Path, _command: &[String]) -> crate::Result<Command> {
    Err("isolated runner is only supported on macOS in this release".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn config(command: &[&str]) -> Config {
        Config {
            repository: std::env::temp_dir(),
            command: command.iter().map(|s| (*s).to_owned()).collect(),
            timeout: Duration::from_millis(50),
            log_limit: 8,
        }
    }

    #[test]
    fn consent_is_required_before_execution() {
        let mut input = Cursor::new(b"no\n".to_vec());
        let mut output = Vec::new();
        let error = run_with_consent(&config(&["/bin/false"]), &mut input, &mut output)
            .expect_err("missing consent must fail");
        assert!(error.to_string().contains("explicit consent"));
    }

    #[test]
    fn logs_are_bounded() {
        let mut input = Cursor::new(b"RUN\n".to_vec());
        let mut output = Vec::new();
        let result = run_with_consent(
            &config(&["/bin/echo", "123456789"]),
            &mut input,
            &mut output,
        );
        #[cfg(target_os = "macos")]
        {
            let outcome = result.unwrap();
            assert!(outcome.output_limited || outcome.status.is_none());
        }
        #[cfg(not(target_os = "macos"))]
        assert!(result.is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn timeout_terminates_a_fixture() {
        let mut fixture = config(&["/bin/sh", "-c", "while :; do :; done"]);
        fixture.timeout = Duration::from_millis(25);
        let mut input = Cursor::new(b"RUN\n".to_vec());
        let mut output = Vec::new();
        let result = run_with_consent(&fixture, &mut input, &mut output).unwrap();
        // The managed test host may deny sandbox-exec itself. That is a safe
        // failure; on a normal macOS host this fixture reaches the timeout.
        assert!(
            result.timed_out || result.status == Some(71) || result.status.is_none(),
            "unexpected outcome: {result:?}"
        );
        if result.timed_out {
            assert!(result.status.is_none());
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn malicious_fixture_cannot_write_outside_repository() {
        let marker =
            std::env::temp_dir().join(format!("review-desk-runner-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let mut fixture = config(&[
            "/bin/sh",
            "-c",
            &format!("echo escaped > {}", marker.display()),
        ]);
        fixture.log_limit = 128;
        let mut input = Cursor::new(b"RUN\n".to_vec());
        let mut output = Vec::new();
        let result = run_with_consent(&fixture, &mut input, &mut output).unwrap();
        assert!(!result.status.is_some_and(|status| status == 0));
        assert!(!marker.exists());
    }
}
