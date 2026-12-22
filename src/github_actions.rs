//! Offline importer for GitHub Actions workflow run metadata (RD-N08).
//!
//! Keeps Review Desk free of a network client: callers fetch a workflow run JSON
//! payload externally (for example via `gh api repos/OWNER/REPO/actions/runs/ID`)
//! and pass it here. Every imported run must match the round's exact 40-char
//! commit SHA (`head`) and exact `snapshot_digest` before it is recorded.
//!
//! Stored runs use `provenance = 'github_actions'` with `verified = false`
//! because local JSON files are not cryptographically attested against GitHub's
//! servers. Once a newer round is submitted, existing runs automatically report
//! `stale = true` through `store::load_evidence`.
use crate::Result;
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedRun {
    pub run_id: String,
    pub check_name: String,
    pub head_sha: String,
    pub result: String,
    pub started_at: i64,
    pub finished_at: i64,
}

#[derive(Deserialize)]
struct WorkflowRunPayload {
    id: RunId,
    name: String,
    head_sha: String,
    status: String,
    #[serde(default)]
    conclusion: Option<String>,
    #[serde(default)]
    run_started_at: Option<String>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    updated_at: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RunId {
    Number(u64),
    Text(String),
}

impl RunId {
    fn into_string(self) -> String {
        match self {
            RunId::Number(id) => id.to_string(),
            RunId::Text(id) => id,
        }
    }
}

/// Parse and normalize a full 40-character hexadecimal Git commit SHA.
pub fn normalize_sha(raw: &str, label: &str) -> Result<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.len() != 40 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("{label} must be a full 40-character hex commit SHA.").into());
    }
    Ok(trimmed)
}

/// Map a GitHub Actions `status` and optional `conclusion` to a check result.
/// Incomplete runs never resolve to `"success"`, even if a conclusion is set.
pub fn classify_result(status: &str, conclusion: Option<&str>) -> Result<String> {
    let status = status.trim().to_ascii_lowercase();
    if status.is_empty() {
        return Err("GitHub Actions run status must not be empty.".into());
    }
    if status != "completed" {
        return Ok(status);
    }
    let Some(conclusion) = conclusion
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty())
    else {
        return Err("Completed GitHub Actions run is missing a conclusion.".into());
    };
    Ok(conclusion)
}

/// Returns true when a recorded check result represents a failing or non-passing outcome.
pub fn is_failure_result(result: &str) -> bool {
    matches!(
        result.trim().to_ascii_lowercase().as_str(),
        "failed"
            | "failure"
            | "error"
            | "cancelled"
            | "canceled"
            | "timed_out"
            | "action_required"
            | "startup_failure"
            | "stale"
    )
}

/// Parse a GitHub Actions workflow run JSON payload into a normalized import record.
pub fn parse_workflow_run(json: &str) -> Result<ImportedRun> {
    let payload: WorkflowRunPayload = serde_json::from_str(json)
        .map_err(|error| format!("Invalid GitHub Actions workflow run JSON: {error}"))?;
    let run_id = payload.id.into_string().trim().to_owned();
    if run_id.is_empty() {
        return Err("GitHub Actions run id must not be empty.".into());
    }
    let check_name = payload.name.trim().to_owned();
    if check_name.is_empty() {
        return Err("GitHub Actions run name must not be empty.".into());
    }
    let head_sha = normalize_sha(&payload.head_sha, "GitHub Actions head_sha")?;
    let result = classify_result(&payload.status, payload.conclusion.as_deref())?;
    let started_raw = payload
        .run_started_at
        .as_deref()
        .or(payload.created_at.as_deref())
        .ok_or("GitHub Actions run is missing run_started_at/created_at.")?;
    let started_at = parse_rfc3339_utc(started_raw)?;
    let finished_at = match payload.updated_at.as_deref() {
        Some(updated) => parse_rfc3339_utc(updated)?.max(started_at),
        None => started_at,
    };
    Ok(ImportedRun {
        run_id,
        check_name,
        head_sha,
        result,
        started_at,
        finished_at,
    })
}

/// Minimal strict RFC 3339 UTC timestamp parser (`YYYY-MM-DDTHH:MM:SS(.frac)?Z`).
/// Rejects local/offset ambiguity or malformed dates without adding dependencies.
pub fn parse_rfc3339_utc(raw: &str) -> Result<i64> {
    let text = raw.trim();
    let Some(body) = text.strip_suffix('Z') else {
        return Err(format!("Expected UTC timestamp ending in Z, got {text:?}.").into());
    };
    let (date, time) = body
        .split_once('T')
        .ok_or_else(|| format!("Invalid RFC 3339 timestamp {text:?}."))?;
    let mut date_parts = date.split('-');
    let year: i64 = date_parts
        .next()
        .and_then(|v| (v.len() == 4).then(|| v.parse().ok()).flatten())
        .ok_or_else(|| format!("Invalid year in timestamp {text:?}."))?;
    let month: u32 = date_parts
        .next()
        .and_then(|v| (v.len() == 2).then(|| v.parse().ok()).flatten())
        .ok_or_else(|| format!("Invalid month in timestamp {text:?}."))?;
    let day: u32 = date_parts
        .next()
        .and_then(|v| (v.len() == 2).then(|| v.parse().ok()).flatten())
        .ok_or_else(|| format!("Invalid day in timestamp {text:?}."))?;
    if date_parts.next().is_some() || !(1..=12).contains(&month) {
        return Err(format!("Invalid date in timestamp {text:?}.").into());
    }
    let max_day = days_in_month(year, month);
    if !(1..=max_day).contains(&day) {
        return Err(format!("Invalid day in timestamp {text:?}.").into());
    }
    let time = time.split_once('.').map_or(time, |(base, frac)| {
        if frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
            ""
        } else {
            base
        }
    });
    let mut time_parts = time.split(':');
    let hour: u32 = time_parts
        .next()
        .and_then(|v| (v.len() == 2).then(|| v.parse().ok()).flatten())
        .ok_or_else(|| format!("Invalid hour in timestamp {text:?}."))?;
    let minute: u32 = time_parts
        .next()
        .and_then(|v| (v.len() == 2).then(|| v.parse().ok()).flatten())
        .ok_or_else(|| format!("Invalid minute in timestamp {text:?}."))?;
    let second: u32 = time_parts
        .next()
        .and_then(|v| (v.len() == 2).then(|| v.parse().ok()).flatten())
        .ok_or_else(|| format!("Invalid second in timestamp {text:?}."))?;
    if time_parts.next().is_some() || hour > 23 || minute > 59 || second > 59 {
        return Err(format!("Invalid time in timestamp {text:?}.").into());
    }
    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + i64::from(hour) * 3_600 + i64::from(minute) * 60 + i64::from(second);
    if secs < 0 {
        return Err(format!("Timestamp before Unix epoch is not supported: {text:?}.").into());
    }
    Ok(secs)
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Howard Hinnant's civil-from-days inverse (UTC days since 1970-01-01).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let m = i64::from(month);
    let d = i64::from(day);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn parses_completed_passing_run() {
        let raw = format!(
            r#"{{
                "id": 123456789,
                "name": "CI",
                "head_sha": "{SHA}",
                "status": "completed",
                "conclusion": "success",
                "run_started_at": "2026-12-21T20:00:00Z",
                "updated_at": "2026-12-21T20:05:30Z"
            }}"#
        );
        let run = parse_workflow_run(&raw).unwrap();
        assert_eq!(run.run_id, "123456789");
        assert_eq!(run.check_name, "CI");
        assert_eq!(run.head_sha, SHA);
        assert_eq!(run.result, "success");
        assert_eq!(run.finished_at - run.started_at, 330);
    }

    #[test]
    fn incomplete_run_never_reports_success() {
        assert_eq!(
            classify_result("in_progress", Some("success")).unwrap(),
            "in_progress"
        );
        assert_eq!(classify_result("queued", None).unwrap(), "queued");
        assert!(classify_result("completed", None).is_err());
    }

    #[test]
    fn rejects_invalid_sha_and_timestamps() {
        assert!(normalize_sha("deadbeef", "head").is_err());
        assert!(normalize_sha(&format!("{SHA}0"), "head").is_err());
        assert!(parse_rfc3339_utc("2026-12-21T20:00:00+02:00").is_err());
        assert!(parse_rfc3339_utc("2026-02-29T00:00:00Z").is_err());
        assert_eq!(parse_rfc3339_utc("1970-01-01T00:00:00Z").unwrap(), 0);
        assert_eq!(
            parse_rfc3339_utc("2024-02-29T01:02:03.500Z").unwrap(),
            1_709_168_523
        );
    }

    #[test]
    fn failure_results_are_classified_strictly() {
        for failure in [
            "failure",
            "failed",
            "error",
            "cancelled",
            "canceled",
            "timed_out",
            "action_required",
            "startup_failure",
            "stale",
        ] {
            assert!(is_failure_result(failure), "{failure} should be failure");
        }
        assert!(!is_failure_result("success"));
        assert!(!is_failure_result("neutral"));
    }
}
