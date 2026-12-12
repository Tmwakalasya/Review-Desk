use super::*;
use crate::config::{RepoConfig, resolve_deadcheck_network};
use crate::evidence::{self, inputs::Inputs, policy};
use crate::evidence::{
    CoverageEntry, CoverageStatus, EvidenceEnvelope, EvidenceRunRecord, ExecutionStatus, Finding,
    FindingCategory, ManifestDetector, ProviderKind, RoundEvidence, Severity, Verification,
};

impl Store {
    /// One path for automatic submission, manual CLI runs and the app.
    /// Reserve the generation before spawning. Never wait for a process under a DB lock.
    pub fn run_evidence(
        &mut self,
        id: i64,
        number: i64,
        allow: bool,
    ) -> Result<Vec<EvidenceEnvelope>> {
        let review = self.review(id)?;
        let round = self.round_stored(id, Some(number))?;
        let files: Vec<_> = round.files.into_iter().map(|f| f.file).collect();
        if !ManifestDetector::has_manifests(&files) {
            return Ok(vec![]);
        }
        let info = &round.info;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let inputs = verified_inputs(&tx, info, &files)?
            .ok_or("Legacy round has no captured dependency inputs. Submit a new round.")?;
        let config = restrictions(&tx, &review)?;
        let decision = resolve_deadcheck_network(&config, allow);
        let generation: i64 = tx.query_row(
            "UPDATE evidence_snapshots SET generation=generation+1 WHERE round_id=?1 RETURNING generation",
            [info.id], |r| r.get(0),
        )?;
        touch(&tx, id, now()?)?;
        tx.commit()?;
        let digest = info
            .snapshot_digest
            .as_deref()
            .ok_or("Missing snapshot digest")?;
        let ctx = evidence::ExecutionContext {
            repo_root: Path::new(&review.repo_root),
            round_id: info.id,
            round_number: number,
            snapshot_digest: digest,
            changed_files: &files,
            repo_config: &config,
            network_decision: &decision,
            inputs: &inputs,
            timeout: Duration::from_secs(25),
        };
        let envelopes = evidence::run_for_round(&ctx)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE evidence_snapshots SET finished=?2 WHERE round_id=?1 AND generation=?2 AND finished<?2",
            params![info.id,generation],
        )?;
        if changed != 1 {
            return Err("A newer scan superseded this attempt.".into());
        }
        let stored = load_files(&tx, info.id)?
            .into_iter()
            .map(|f| f.file)
            .collect::<Vec<_>>();
        verified_inputs(&tx, info, &stored)?.ok_or("Evidence inputs lost during scan")?;
        for env in &envelopes {
            if env.snapshot_digest != digest {
                return Err("Evidence snapshot mismatch".into());
            }
            Self::save_evidence(&tx, info.id, env)?;
        }
        touch(&tx, id, now()?)?;
        tx.commit()?;
        Ok(envelopes)
    }

    fn save_evidence(tx: &Connection, round_id: i64, envelope: &EvidenceEnvelope) -> Result<()> {
        tx.execute(
            "INSERT INTO evidence_runs (
                round_id, provider_id, provider_ver, kind, snapshot_digest, status,
                network_used, duration_ms, warnings_json, raw_json, started_at, completed_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                round_id,
                envelope.provider_id,
                envelope.provider_version,
                envelope.kind.as_str(),
                envelope.snapshot_digest,
                envelope.execution.status.as_str(),
                envelope.execution.network_used,
                envelope.execution.duration_ms,
                serde_json::to_string(&envelope.execution.warnings)?,
                envelope.raw_json,
                envelope.execution.started_at,
                envelope.execution.completed_at,
            ],
        )?;
        let run_id = tx.last_insert_rowid();
        {
            let mut cov_stmt = tx.prepare(
                "INSERT INTO evidence_coverage (
                    run_id, scope, ecosystem, check_type, status, checked_count, unverified_count, reason
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for entry in &envelope.coverage {
                cov_stmt.execute(params![
                    run_id,
                    entry.scope,
                    entry.ecosystem,
                    entry.check_type,
                    entry.status.as_str(),
                    entry.checked_count,
                    entry.unverified_count,
                    entry.reason,
                ])?;
            }
        }
        {
            let mut find_stmt = tx.prepare(
                "INSERT INTO evidence_findings (
                    run_id, round_id, fingerprint, category, severity, verification,
                    title, description, file_path, line, package_name, ecosystem,
                    affected_version, suggested_version, advisory_id, dependency_path, metadata_json
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            )?;
            for finding in &envelope.findings {
                find_stmt.execute(params![
                    run_id,
                    round_id,
                    finding.fingerprint,
                    finding.category.as_str(),
                    finding.severity.as_str(),
                    finding.verification.as_str(),
                    finding.title,
                    finding.description,
                    finding.file_path,
                    finding.line,
                    finding.package_name,
                    finding.ecosystem,
                    finding.affected_version,
                    finding.suggested_version,
                    finding.advisory_id,
                    serde_json::to_string(&finding.dependency_path)?,
                    finding.metadata_json,
                ])?;
            }
        }
        Ok(())
    }

    pub fn round_evidence(
        &self,
        review_id: i64,
        number: Option<i64>,
        allow: bool,
    ) -> Result<RoundEvidence> {
        let tx = self.conn.unchecked_transaction()?;
        let review = load_review(&tx, review_id)?;
        let info = match number {
            None => review.latest()?,
            Some(n) => review
                .rounds
                .iter()
                .find(|r| r.number == n)
                .ok_or_else(|| format!("Review #{review_id} has no round {n}"))?,
        };
        evidence_view(&tx, &review, info, allow)
    }
}

fn restrictions(conn: &Connection, review: &Review) -> Result<RepoConfig> {
    let mut config = RepoConfig::load(Path::new(&review.repo_root))?;
    let mut stmt = conn.prepare(
        "SELECT restrictions_json FROM evidence_snapshots s
         JOIN rounds r ON s.round_id=r.id WHERE r.review_id=?1",
    )?;
    for row in stmt.query_map([review.id], |r| r.get::<_, String>(0))? {
        config.restrict(&serde_json::from_str(&row?)?);
    }
    Ok(config)
}

fn verified_inputs(
    conn: &Connection,
    info: &RoundInfo,
    files: &[FileChange],
) -> Result<Option<Inputs>> {
    let row: Option<(String, String, String, String)> = conn
        .query_row(
            "SELECT s.inputs_json,s.restrictions_json,s.inputs_digest,v.repo_root
             FROM evidence_snapshots s JOIN rounds r ON r.id=s.round_id
             JOIN reviews v ON v.id=r.review_id WHERE s.round_id=?1",
            [info.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((json, rules, binding, root)) = row else {
        return Ok(None);
    };
    let inputs: Inputs = serde_json::from_str(&json)?;
    let digest = Snapshot {
        root,
        base: info.base.clone(),
        head: info.head.clone(),
        branch: info.branch.clone(),
        files: files.to_vec(),
    }
    .digest()?;
    if info.snapshot_digest.as_ref() != Some(&digest)
        || binding != snapshot::dependency_digest(&digest, json.as_bytes())
        || serde_json::from_str::<RepoConfig>(&rules)? != inputs.config
    {
        return Err("Stored snapshot failed verification. Submit a new round.".into());
    }
    Ok(Some(inputs))
}

pub(super) fn evidence_view(
    conn: &Connection,
    review: &Review,
    info: &RoundInfo,
    allow: bool,
) -> Result<RoundEvidence> {
    let files = load_files(conn, info.id)?
        .into_iter()
        .map(|f| f.file)
        .collect::<Vec<_>>();
    let has_manifests = ManifestDetector::has_manifests(&files);
    let mut problem = None;
    let applies = has_manifests || conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM evidence_snapshots s JOIN rounds r ON s.round_id=r.id WHERE r.review_id=?1)",
        [review.id], |row| row.get::<_,bool>(0))?;
    let config = if applies {
        restrictions(conn, review)
    } else {
        Ok(RepoConfig::default())
    }
    .unwrap_or_else(|err| {
        problem = Some(err.to_string());
        let mut denied = RepoConfig::default();
        denied.deadcheck.allow_network = Some(false);
        denied
    });
    let verified = match verified_inputs(conn, info, &files) {
        Ok(data) => data.is_some(),
        Err(e) => {
            problem = Some(e.to_string());
            false
        }
    };
    let pending = conn
        .query_row(
            "SELECT generation!=finished FROM evidence_snapshots WHERE round_id=?1",
            [info.id],
            |r| r.get::<_, bool>(0),
        )
        .optional()?
        .unwrap_or(false);
    let runs = load_evidence_runs(
        conn,
        info.id,
        if verified {
            info.snapshot_digest.as_deref()
        } else {
            None
        },
        true,
    )?;
    if config.review_policy.enabled() && review.rounds.first().is_some_and(|r| r.base != info.base)
    {
        problem =
            Some("The review base changed. Start a new review for a fresh comparison.".into());
    }
    let network_decision = resolve_deadcheck_network(&config, allow);
    let approval = policy::Approval::evaluate(
        config.review_policy,
        has_manifests,
        verified,
        pending,
        &runs,
        problem,
    );
    Ok(RoundEvidence {
        round_id: info.id,
        round_number: info.number,
        snapshot_digest: info.snapshot_digest.clone(),
        has_manifests,
        network_decision,
        runs,
        approval,
        snapshot_verified: verified,
        pending,
    })
}

fn load_evidence_runs(
    conn: &Connection,
    round_id: i64,
    round_digest: Option<&str>,
    latest_only: bool,
) -> Result<Vec<EvidenceRunRecord>> {
    let mut stmt = conn.prepare(
        "SELECT er.id, er.provider_id, er.provider_ver, er.kind, er.snapshot_digest, er.status,
                er.network_used, er.duration_ms, er.warnings_json, er.started_at, er.completed_at
         FROM evidence_runs er
         WHERE er.round_id = ?1
           AND (?2 = 0 OR er.id = (
               SELECT MAX(er2.id) FROM evidence_runs er2
               WHERE er2.round_id = er.round_id AND er2.provider_id = er.provider_id
           ))
         ORDER BY er.id",
    )?;
    let rows = stmt
        .query_map(params![round_id, latest_only], |row| {
            Ok((
                (
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                ),
                (
                    row.get::<_, bool>(6)?,
                    row.get::<_, Option<i64>>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, i64>(9)?,
                    row.get::<_, Option<i64>>(10)?,
                ),
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut runs = Vec::new();
    for (
        (run_id, provider_id, provider_version, kind_str, snapshot_digest, status_str),
        (network_used, duration_ms, warnings_json, started_at, completed_at),
    ) in rows
    {
        let kind = ProviderKind::parse(&kind_str)
            .ok_or_else(|| format!("Unknown provider kind {kind_str:?} in database"))?;
        let status = ExecutionStatus::parse(&status_str)
            .ok_or_else(|| format!("Unknown execution status {status_str:?} in database"))?;
        let warnings: Vec<String> = serde_json::from_str(&warnings_json)?;
        let coverage = load_coverage(conn, run_id)?;
        let findings = load_findings(conn, run_id)?;
        let digest_matches = round_digest.is_some_and(|expected| expected == snapshot_digest);
        runs.push(EvidenceRunRecord {
            id: run_id,
            provider_id,
            provider_version,
            kind,
            snapshot_digest,
            digest_matches,
            status,
            network_used,
            duration_ms,
            warnings,
            started_at,
            completed_at,
            coverage,
            findings,
        });
    }
    Ok(runs)
}

fn load_coverage(conn: &Connection, run_id: i64) -> Result<Vec<CoverageEntry>> {
    let mut stmt = conn.prepare(
        "SELECT scope, ecosystem, check_type, status, checked_count, unverified_count, reason
         FROM evidence_coverage WHERE run_id = ?1 ORDER BY id",
    )?;
    let rows = stmt
        .query_map([run_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, Option<String>>(6)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut entries = Vec::new();
    for (scope, ecosystem, check_type, status_str, checked_count, unverified_count, reason) in rows
    {
        let status = CoverageStatus::parse(&status_str)
            .ok_or_else(|| format!("Unknown coverage status {status_str:?} in database"))?;
        entries.push(CoverageEntry {
            scope,
            ecosystem,
            check_type,
            status,
            checked_count,
            unverified_count,
            reason,
        });
    }
    Ok(entries)
}

fn load_findings(conn: &Connection, run_id: i64) -> Result<Vec<Finding>> {
    let mut stmt = conn.prepare(
        "SELECT fingerprint, category, severity, verification, title, description,
                file_path, line, package_name, ecosystem, affected_version,
                suggested_version, advisory_id, dependency_path, metadata_json
         FROM evidence_findings WHERE run_id = ?1 ORDER BY id",
    )?;
    let rows = stmt
        .query_map([run_id], |row| {
            Ok((
                (
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<i64>>(7)?,
                ),
                (
                    row.get::<_, Option<String>>(8)?,
                    row.get::<_, Option<String>>(9)?,
                    row.get::<_, Option<String>>(10)?,
                    row.get::<_, Option<String>>(11)?,
                    row.get::<_, Option<String>>(12)?,
                    row.get::<_, String>(13)?,
                    row.get::<_, String>(14)?,
                ),
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut findings = Vec::new();
    for (
        (fingerprint, cat_str, sev_str, ver_str, title, description, file_path, line),
        (
            package_name,
            ecosystem,
            affected_version,
            suggested_version,
            advisory_id,
            dep_path_json,
            metadata_json,
        ),
    ) in rows
    {
        let category = FindingCategory::parse(&cat_str)
            .ok_or_else(|| format!("Unknown finding category {cat_str:?} in database"))?;
        let severity = Severity::parse(&sev_str)
            .ok_or_else(|| format!("Unknown finding severity {sev_str:?} in database"))?;
        let verification = Verification::parse(&ver_str)
            .ok_or_else(|| format!("Unknown finding verification {ver_str:?} in database"))?;
        let dependency_path: Vec<String> = serde_json::from_str(&dep_path_json)?;
        findings.push(Finding {
            fingerprint,
            category,
            severity,
            verification,
            title,
            description,
            file_path,
            line,
            package_name,
            ecosystem,
            affected_version,
            suggested_version,
            advisory_id,
            dependency_path,
            metadata_json,
        });
    }
    Ok(findings)
}

pub(super) fn capture(conn: &Connection, snapshot: &Snapshot) -> Result<Option<Inputs>> {
    if !has_table(conn, "evidence_snapshots")? || !ManifestDetector::has_manifests(&snapshot.files)
    {
        return Ok(None);
    }
    Inputs::capture(Path::new(&snapshot.root), &snapshot.base, &snapshot.files).map(Some)
}

pub(super) fn bind(
    conn: &Connection,
    review_id: i64,
    number: i64,
    inputs: Option<Inputs>,
) -> Result<()> {
    if let Some(inputs) = inputs {
        let (round_id, digest): (i64, String) = conn.query_row(
            "SELECT id,snapshot_digest FROM rounds WHERE review_id=?1 AND number=?2",
            params![review_id, number],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let json = serde_json::to_string(&inputs)?;
        conn.execute("INSERT INTO evidence_snapshots(round_id,inputs_digest,inputs_json,restrictions_json) VALUES(?1,?2,?3,?4)",
            params![round_id,snapshot::dependency_digest(&digest,json.as_bytes()),json,serde_json::to_string(&inputs.config)?])?;
    }
    Ok(())
}
pub(super) fn summary(conn: &Connection, round_id: i64) -> Result<(i64, i64, bool)> {
    let mut stmt = conn.prepare(
        "SELECT er.id, er.status
         FROM evidence_runs er
         WHERE er.round_id = ?1
           AND er.id = (
               SELECT MAX(er2.id) FROM evidence_runs er2
               WHERE er2.round_id = er.round_id AND er2.provider_id = er.provider_id
           )",
    )?;
    let latest_runs = stmt
        .query_map([round_id], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<(i64, String)>>>()?;
    if latest_runs.is_empty() {
        return Ok((0, 0, false));
    }
    let mut critical = 0;
    let mut warning = 0;
    let mut incomplete = false;
    for (run_id, status_str) in latest_runs {
        if ExecutionStatus::parse(&status_str).is_some_and(ExecutionStatus::is_incomplete) {
            incomplete = true;
        }
        let mut find_stmt = conn.prepare(
            "SELECT severity, COUNT(*) FROM evidence_findings WHERE run_id = ?1 GROUP BY severity",
        )?;
        let counts = find_stmt
            .query_map([run_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<(String, i64)>>>()?;
        for (sev, count) in counts {
            match sev.as_str() {
                "critical" => critical += count,
                "warning" => warning += count,
                _ => {}
            }
        }
    }
    Ok((critical, warning, incomplete))
}

/// The review's original digest may omit large lockfile contents. Compare
/// the captured companion set again before taking the verdict write lock.
pub(super) fn check_live_inputs(conn: &Connection, round_id: i64, live: &Snapshot) -> Result<()> {
    if !ManifestDetector::has_manifests(&live.files) || !has_table(conn, "evidence_snapshots")? {
        return Ok(());
    }
    let Some(json) = conn
        .query_row(
            "SELECT inputs_json FROM evidence_snapshots WHERE round_id=?1",
            [round_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    else {
        return Ok(());
    };
    let stored: Inputs = serde_json::from_str(&json)?;
    let current = Inputs::capture(Path::new(&live.root), &live.base, &live.files)?;
    if stored.candidate != current.candidate || stored.base != current.base {
        return Err("Approval blocked: dependency inputs changed. Submit a new round.".into());
    }
    Ok(())
}

pub(super) fn history(
    conn: &Connection,
    rounds: &[Round],
) -> Result<Vec<evidence::ProviderHistory>> {
    let mut entries = Vec::new();
    if !has_table(conn, "evidence_snapshots")? {
        return Ok(entries);
    }
    for round in rounds {
        let id = round.info.id;
        let Some(inputs_digest) = conn
            .query_row(
                "SELECT inputs_digest FROM evidence_snapshots WHERE round_id=?1",
                [id],
                |row| row.get(0),
            )
            .optional()?
        else {
            continue;
        };
        let files = round
            .files
            .iter()
            .map(|f| f.file.clone())
            .collect::<Vec<_>>();
        verified_inputs(conn, &round.info, &files)?;
        let receipt=conn.query_row(
            "SELECT run_id,snapshot_digest,rules_json,approved_at FROM approval_receipts WHERE round_id=?1",
            [id],|r|Ok((r.get(0)?,r.get(1)?,r.get::<_,String>(2)?,r.get(3)?))
        ).optional()?.map(|(run_id,snapshot_digest,json,approved_at)| -> Result<_> {
            Ok(evidence::ApprovalReceipt{run_id,snapshot_digest,rules:serde_json::from_str(&json)?,approved_at})
        }).transpose()?;
        entries.push(evidence::ProviderHistory {
            round_number: round.info.number,
            inputs_digest,
            runs: load_evidence_runs(conn, id, round.info.snapshot_digest.as_deref(), false)?,
            receipt,
        });
    }
    Ok(entries)
}
