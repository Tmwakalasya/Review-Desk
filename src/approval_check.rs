//! Local, fail-closed exact-SHA approval verifier (RD-N09).
//!
//! Designed for CI gates and release checklists without adding a network client:
//! verifies that the latest round of a review is explicitly approved, is not
//! closed, and matches an exact full 40-character commit SHA. Optionally checks
//! that the working tree matches the approved `snapshot_digest` and that
//! non-stale `github_actions` evidence is green.
use crate::Result;
use crate::github_actions::{is_failure_result, normalize_sha};
use crate::snapshot;
use crate::store::{EvidenceProvenance, Round, Status, Store, Verdict};
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Approved,
    NotApproved,
    Closed,
    StaleRound,
    MissingHead,
    ShaMismatch,
    DigestMismatch,
    CiNotGreen,
}

impl CheckStatus {
    /// Deterministic CLI exit status: `0` approved, `3` not approved / closed,
    /// `2` mismatch / stale / missing evidence.
    pub fn exit_code(self) -> u8 {
        match self {
            CheckStatus::Approved => 0,
            CheckStatus::NotApproved | CheckStatus::Closed => 3,
            CheckStatus::StaleRound
            | CheckStatus::MissingHead
            | CheckStatus::ShaMismatch
            | CheckStatus::DigestMismatch
            | CheckStatus::CiNotGreen => 2,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckResult {
    pub review_id: i64,
    pub round: i64,
    pub expected_sha: String,
    pub approved_sha: Option<String>,
    pub snapshot_digest: Option<String>,
    pub passed: bool,
    pub status: CheckStatus,
    pub detail: String,
}

pub struct CheckOptions<'a> {
    pub review_id: i64,
    pub expected_sha: &'a str,
    pub round: Option<i64>,
    pub repo: Option<&'a Path>,
    pub require_green_ci: bool,
}

pub fn verify(store: &Store, options: &CheckOptions<'_>) -> Result<CheckResult> {
    let expected_sha = normalize_sha(options.expected_sha, "--sha")?;
    let review = store.review(options.review_id)?;
    let latest = review.latest()?;
    let target_round = options.round.unwrap_or(latest.number);
    let round = store.round_stored(options.review_id, Some(target_round))?;
    let approved_sha = round.info.head.clone();
    let snapshot_digest = round.info.snapshot_digest.clone();

    let fail = |status: CheckStatus, detail: String| CheckResult {
        review_id: options.review_id,
        round: round.info.number,
        expected_sha: expected_sha.clone(),
        approved_sha: approved_sha.clone(),
        snapshot_digest: snapshot_digest.clone(),
        passed: false,
        status,
        detail,
    };

    if review.status == Status::Closed {
        return Ok(fail(
            CheckStatus::Closed,
            format!("Review #{} is closed.", options.review_id),
        ));
    }

    if round.info.number != latest.number {
        return Ok(fail(
            CheckStatus::StaleRound,
            format!(
                "Round {} is superseded by latest round {}; a new round invalidates prior approval.",
                round.info.number, latest.number
            ),
        ));
    }

    if round.info.verdict != Some(Verdict::Approved) {
        return Ok(fail(
            CheckStatus::NotApproved,
            format!(
                "Round {} of review #{} is not approved.",
                round.info.number, options.review_id
            ),
        ));
    }

    let Some(head_raw) = round.info.head.as_deref() else {
        return Ok(fail(
            CheckStatus::MissingHead,
            format!(
                "Round {} of review #{} has no recorded commit SHA.",
                round.info.number, options.review_id
            ),
        ));
    };
    let Ok(round_sha) = normalize_sha(head_raw, "Round head commit SHA") else {
        return Ok(fail(
            CheckStatus::MissingHead,
            format!(
                "Round {} of review #{} has an invalid commit SHA.",
                round.info.number, options.review_id
            ),
        ));
    };
    if round_sha != expected_sha {
        return Ok(fail(
            CheckStatus::ShaMismatch,
            format!(
                "Approved commit ({round_sha}) does not match expected commit ({expected_sha})."
            ),
        ));
    }

    if let Some(repo) = options.repo {
        let Some(expected_digest) = round.info.snapshot_digest.as_deref() else {
            return Ok(fail(
                CheckStatus::DigestMismatch,
                format!(
                    "Round {} of review #{} has no recorded snapshot digest.",
                    round.info.number, options.review_id
                ),
            ));
        };
        let current_digest = snapshot::capture(repo, &round.info.base)?.digest()?;
        if current_digest != expected_digest {
            return Ok(fail(
                CheckStatus::DigestMismatch,
                format!(
                    "Current repository snapshot ({current_digest}) differs from approved snapshot ({expected_digest})."
                ),
            ));
        }
    }

    if options.require_green_ci
        && let Some(detail) = ci_failure_detail(&round)
    {
        return Ok(fail(CheckStatus::CiNotGreen, detail));
    }

    Ok(CheckResult {
        review_id: options.review_id,
        round: round.info.number,
        expected_sha,
        approved_sha,
        snapshot_digest,
        passed: true,
        status: CheckStatus::Approved,
        detail: format!(
            "Review #{} round {} is approved for exact commit.",
            options.review_id, round.info.number
        ),
    })
}

fn ci_failure_detail(round: &Round) -> Option<String> {
    let current_gha: Vec<_> = round
        .evidence
        .iter()
        .filter(|item| item.provenance == EvidenceProvenance::GithubActions && !item.stale)
        .collect();
    if current_gha.is_empty() {
        return Some(format!(
            "No non-stale github_actions check evidence is attached to round {}.",
            round.info.number
        ));
    }
    if let Some(failed) = current_gha
        .iter()
        .find(|item| is_failure_result(&item.result))
    {
        return Some(format!(
            "GitHub Actions check '{}' reported '{}'.",
            failed.check_name, failed.result
        ));
    }
    if let Some(pending) = current_gha
        .iter()
        .find(|item| !item.result.trim().eq_ignore_ascii_case("success"))
    {
        return Some(format!(
            "GitHub Actions check '{}' is not passing (status: '{}').",
            pending.check_name, pending.result
        ));
    }
    None
}
