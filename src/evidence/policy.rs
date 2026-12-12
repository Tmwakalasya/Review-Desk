//! A missing proof is never a passing check. The CLI and SwiftUI both use
//! this projection, and the store recomputes it under the verdict write lock.
use super::{
    CoverageStatus, EvidenceRunRecord, ExecutionStatus, FindingCategory, Severity, Verification,
};
use crate::config::ApprovalRules;
use serde::Serialize;

// Deadcheck also calls CVSS 7–8.9 critical. Use the same predicate when
// requesting comparison evidence and when enforcing the project rule.
pub(super) fn critical(f: &super::Finding) -> bool {
    if f.category != FindingCategory::Vulnerability {
        return false;
    }
    let meta = serde_json::from_str::<serde_json::Value>(&f.metadata_json).unwrap_or_default();
    meta["cvss"]
        .as_f64()
        .map_or(f.severity == Severity::Critical, |score| score >= 9.0)
}

#[derive(Debug, Clone, Serialize)]
pub struct Approval {
    pub enforced: bool,
    pub blocked: bool,
    pub message: String,
    pub rules: ApprovalRules,
    pub run_id: Option<i64>,
}

impl Approval {
    pub(crate) fn evaluate(
        rules: ApprovalRules,
        relevant: bool,
        verified: bool,
        pending: bool,
        runs: &[EvidenceRunRecord],
        problem: Option<String>,
    ) -> Self {
        let mut gate = Self {
            enforced: rules.enabled() && relevant,
            blocked: false,
            message: "Advisory only".into(),
            rules,
            run_id: None,
        };
        if let Some(reason) = problem {
            return gate.block(reason);
        }
        if !gate.enforced {
            return gate;
        }
        if !verified {
            return gate.block("Unverified snapshot. Submit a new round.");
        }
        if pending {
            return gate.block("Scan pending. Wait for it to finish or retry.");
        }
        let Some(run) = runs.iter().find(|r| r.provider_id == "deadcheck") else {
            return gate.block("Required dependency evidence is missing. Run checks.");
        };
        if !run.digest_matches {
            return gate.block("Evidence does not match this snapshot.");
        }
        gate.run_id = Some(run.id);
        if gate.rules.block_new_critical_vulnerabilities {
            for f in run.findings.iter().filter(|f| critical(f)) {
                let meta =
                    serde_json::from_str::<serde_json::Value>(&f.metadata_json).unwrap_or_default();
                if f.verification != Verification::Confirmed
                    || !matches!(meta["baseline"].as_str(), Some("existing" | "new"))
                {
                    return gate.block(format!(
                        "Cannot verify whether {} is new. Rerun checks.",
                        f.title
                    ));
                }
                if meta["baseline"] == "new" {
                    return gate.block(format!("New critical vulnerability: {}", f.title));
                }
            }
        }
        // Both rules require sufficient evidence. Unsupported formats cannot
        // fulfill an explicitly required scan. The indirect graph is out of scope.
        let direct: Vec<_> = run
            .coverage
            .iter()
            .filter(|c| c.check_type == "direct_dependencies")
            .collect();
        if run.status != ExecutionStatus::Completed
            || direct.is_empty()
            || direct
                .iter()
                .any(|c| c.status != CoverageStatus::Complete || c.unverified_count != 0)
        {
            return gate.block("Direct dependency checks are incomplete. Review Evidence.");
        }
        gate.message = "Required dependency checks passed".into();
        gate
    }

    fn block(mut self, reason: impl Into<String>) -> Self {
        self.enforced = true;
        self.blocked = true;
        self.message = reason.into();
        self
    }
}
