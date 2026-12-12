//! Evidence Provider SDK: uniform contract for running external analyzers
//! (Deadcheck, SAST, secrets, test runners) against a captured review snapshot.
pub mod deadcheck;
pub(crate) mod inputs;
pub mod policy;

use crate::Result;
use crate::config::{NetworkDecision, RepoConfig};
use crate::snapshot::FileChange;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

pub const SCHEMA_ENVELOPE_VERSION: &str = "evidence.v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Dependency,
    Sast,
    Secrets,
    Tests,
}

impl ProviderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderKind::Dependency => "dependency",
            ProviderKind::Sast => "sast",
            ProviderKind::Secrets => "secrets",
            ProviderKind::Tests => "tests",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "dependency" => ProviderKind::Dependency,
            "sast" => ProviderKind::Sast,
            "secrets" => ProviderKind::Secrets,
            "tests" => ProviderKind::Tests,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkScope {
    OfflineOnly,
    /// Sends package names/versions to public registries/OSV; never sends source code.
    PackageMetadata,
    Unrestricted,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProviderCapabilities {
    pub id: &'static str,
    pub display_name: &'static str,
    pub kind: ProviderKind,
    pub network_scope: NetworkScope,
    pub supported_ecosystems: &'static [&'static str],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionStatus {
    Completed,
    Partial,
    Failed,
    TimedOut,
    Unavailable,
    SkippedOfflinePolicy,
}

impl ExecutionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ExecutionStatus::Completed => "completed",
            ExecutionStatus::Partial => "partial",
            ExecutionStatus::Failed => "failed",
            ExecutionStatus::TimedOut => "timed_out",
            ExecutionStatus::Unavailable => "unavailable",
            ExecutionStatus::SkippedOfflinePolicy => "skipped_offline_policy",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "completed" => ExecutionStatus::Completed,
            "partial" => ExecutionStatus::Partial,
            "failed" => ExecutionStatus::Failed,
            "timed_out" => ExecutionStatus::TimedOut,
            "unavailable" => ExecutionStatus::Unavailable,
            "skipped_offline_policy" => ExecutionStatus::SkippedOfflinePolicy,
            _ => return None,
        })
    }

    pub fn is_incomplete(self) -> bool {
        self != ExecutionStatus::Completed
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverageStatus {
    Complete,
    Partial,
    Unsupported,
    Failed,
    Skipped,
}

impl CoverageStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            CoverageStatus::Complete => "complete",
            CoverageStatus::Partial => "partial",
            CoverageStatus::Unsupported => "unsupported",
            CoverageStatus::Failed => "failed",
            CoverageStatus::Skipped => "skipped",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "complete" => CoverageStatus::Complete,
            "partial" => CoverageStatus::Partial,
            "unsupported" => CoverageStatus::Unsupported,
            "failed" => CoverageStatus::Failed,
            "skipped" => CoverageStatus::Skipped,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingCategory {
    Vulnerability,
    Deprecation,
    Maintenance,
    License,
    Sast,
    Secret,
    TestFailure,
}

impl FindingCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            FindingCategory::Vulnerability => "vulnerability",
            FindingCategory::Deprecation => "deprecation",
            FindingCategory::Maintenance => "maintenance",
            FindingCategory::License => "license",
            FindingCategory::Sast => "sast",
            FindingCategory::Secret => "secret",
            FindingCategory::TestFailure => "test_failure",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "vulnerability" => FindingCategory::Vulnerability,
            "deprecation" => FindingCategory::Deprecation,
            "maintenance" => FindingCategory::Maintenance,
            "license" => FindingCategory::License,
            "sast" => FindingCategory::Sast,
            "secret" => FindingCategory::Secret,
            "test_failure" => FindingCategory::TestFailure,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Critical,
    Warning,
    Info,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Critical => "critical",
            Severity::Warning => "warning",
            Severity::Info => "info",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "critical" => Severity::Critical,
            "warning" => Severity::Warning,
            "info" => Severity::Info,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verification {
    Confirmed,
    Unverified,
    Heuristic,
}

impl Verification {
    pub fn as_str(self) -> &'static str {
        match self {
            Verification::Confirmed => "confirmed",
            Verification::Unverified => "unverified",
            Verification::Heuristic => "heuristic",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "confirmed" => Verification::Confirmed,
            "unverified" => Verification::Unverified,
            "heuristic" => Verification::Heuristic,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoverageEntry {
    pub scope: String,
    pub ecosystem: Option<String>,
    pub check_type: String,
    pub status: CoverageStatus,
    pub checked_count: i64,
    pub unverified_count: i64,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    pub fingerprint: String,
    pub category: FindingCategory,
    pub severity: Severity,
    pub verification: Verification,
    pub title: String,
    pub description: Option<String>,
    pub file_path: Option<String>,
    pub line: Option<i64>,
    pub package_name: Option<String>,
    pub ecosystem: Option<String>,
    pub affected_version: Option<String>,
    pub suggested_version: Option<String>,
    pub advisory_id: Option<String>,
    pub dependency_path: Vec<String>,
    pub metadata_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionInfo {
    pub status: ExecutionStatus,
    pub partial: bool,
    pub network_used: bool,
    pub duration_ms: Option<i64>,
    pub started_at: i64,
    pub completed_at: Option<i64>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceEnvelope {
    pub schema_version: String,
    pub provider_id: String,
    pub provider_version: Option<String>,
    pub kind: ProviderKind,
    pub snapshot_digest: String,
    pub execution: ExecutionInfo,
    pub coverage: Vec<CoverageEntry>,
    pub findings: Vec<Finding>,
    pub raw_json: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EvidenceRunRecord {
    pub id: i64,
    pub provider_id: String,
    pub provider_version: Option<String>,
    pub kind: ProviderKind,
    pub snapshot_digest: String,
    pub digest_matches: bool,
    pub status: ExecutionStatus,
    pub network_used: bool,
    pub duration_ms: Option<i64>,
    pub warnings: Vec<String>,
    pub started_at: i64,
    pub completed_at: Option<i64>,
    pub coverage: Vec<CoverageEntry>,
    pub findings: Vec<Finding>,
}

/// Stored local checks for exports. This deliberately excludes unchanged
/// companion files and avoids recomputing policy against today's checkout.
#[derive(Debug, Serialize)]
pub struct ProviderHistory {
    pub round_number: i64,
    pub inputs_digest: String,
    pub runs: Vec<EvidenceRunRecord>,
    pub receipt: Option<ApprovalReceipt>,
}

#[derive(Debug, Serialize)]
pub struct ApprovalReceipt {
    pub run_id: i64,
    pub snapshot_digest: String,
    pub rules: crate::config::ApprovalRules,
    pub approved_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoundEvidence {
    pub round_id: i64,
    pub round_number: i64,
    pub snapshot_digest: Option<String>,
    pub has_manifests: bool,
    pub network_decision: NetworkDecision,
    pub runs: Vec<EvidenceRunRecord>,
    pub approval: policy::Approval,
    pub snapshot_verified: bool,
    pub pending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestFile {
    pub path: String,
    pub ecosystem: &'static str,
    pub is_lockfile: bool,
}

pub struct ManifestDetector;

impl ManifestDetector {
    pub fn classify(path: &str) -> Option<(&'static str, bool)> {
        let name = Path::new(path).file_name()?.to_str()?;
        Some(match name {
            "package.json" => ("npm", false),
            "package-lock.json" | "npm-shrinkwrap.json" | "yarn.lock" | "pnpm-lock.yaml" => {
                ("npm", true)
            }
            "Cargo.toml" => ("cargo", false),
            "Cargo.lock" => ("cargo", true),
            "go.mod" => ("go", false),
            "go.sum" => ("go", true),
            "requirements.txt" | "pyproject.toml" | "Pipfile" => ("pypi", false),
            "poetry.lock" | "uv.lock" | "Pipfile.lock" => ("pypi", true),
            "Gemfile" => ("rubygems", false),
            "Gemfile.lock" => ("rubygems", true),
            _ => return None,
        })
    }

    pub fn detect(files: &[FileChange]) -> Vec<ManifestFile> {
        files
            .iter()
            .filter_map(|file| {
                let (ecosystem, is_lockfile) = Self::classify(&file.path)?;
                Some(ManifestFile {
                    path: file.path.clone(),
                    ecosystem,
                    is_lockfile,
                })
            })
            .collect()
    }

    pub fn has_manifests(files: &[FileChange]) -> bool {
        files.iter().any(|file| {
            Self::classify(&file.path).is_some()
                || file
                    .previous_path
                    .as_deref()
                    .and_then(Self::classify)
                    .is_some()
        })
    }
}

pub struct ExecutionContext<'a> {
    pub(crate) inputs: &'a inputs::Inputs,
    pub repo_root: &'a Path,
    pub round_id: i64,
    pub round_number: i64,
    pub snapshot_digest: &'a str,
    pub changed_files: &'a [FileChange],
    pub repo_config: &'a RepoConfig,
    pub network_decision: &'a NetworkDecision,
    pub timeout: Duration,
}

pub trait EvidenceProvider: Send + Sync {
    fn capabilities(&self) -> ProviderCapabilities;
    fn is_applicable(&self, ctx: &ExecutionContext<'_>) -> bool;
    fn run(&self, ctx: &ExecutionContext<'_>) -> Result<EvidenceEnvelope>;
}

pub(crate) fn run_for_round(ctx: &ExecutionContext<'_>) -> Result<Vec<EvidenceEnvelope>> {
    let providers: Vec<Box<dyn EvidenceProvider>> = vec![Box::new(deadcheck::DeadcheckProvider)];
    providers
        .into_iter()
        .filter(|p| p.is_applicable(ctx))
        .map(|p| p.run(ctx))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::ManifestDetector;
    use crate::snapshot::{Change, FileChange};

    fn file(path: &str) -> FileChange {
        FileChange {
            path: path.to_owned(),
            previous_path: None,
            change: Change::Modified,
            patch: None,
            notice: None,
            before: None,
            after: None,
        }
    }

    #[test]
    fn detects_supported_manifests_and_lockfiles() {
        let detected = ManifestDetector::detect(&[
            file("src/main.rs"),
            file("web/package.json"),
            file("web/package-lock.json"),
            file("Cargo.toml"),
            file("go.mod"),
            file("services/api/requirements.txt"),
        ]);
        assert_eq!(detected.len(), 5);
        assert!(!detected[0].is_lockfile);
        assert_eq!(detected[0].ecosystem, "npm");
        assert!(detected[1].is_lockfile);
        assert_eq!(detected[2].ecosystem, "cargo");
        assert_eq!(detected[3].ecosystem, "go");
        assert_eq!(detected[4].ecosystem, "pypi");
    }
}
