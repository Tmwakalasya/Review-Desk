//! Deadcheck EvidenceProvider adapter: invokes the external Go binary in
//! read-only JSON mode, strips its aggregate score/grade, and normalizes
//! dependency findings and scan coverage into `EvidenceEnvelope`.
use super::inputs::{Files, Input, family, split};
use crate::Result;
use crate::config::find_deadcheck_binary;
use crate::evidence::{
    CoverageEntry, CoverageStatus, EvidenceEnvelope, EvidenceProvider, ExecutionContext,
    ExecutionInfo, ExecutionStatus, Finding, FindingCategory, ManifestDetector, NetworkScope,
    ProviderCapabilities, ProviderKind, SCHEMA_ENVELOPE_VERSION, Severity, Verification,
};
use crate::snapshot::FileChange;
use crate::store::now;
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use std::{fs, path::PathBuf};

pub struct DeadcheckProvider;

impl EvidenceProvider for DeadcheckProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            id: "deadcheck",
            display_name: "Dependency Intelligence (Deadcheck)",
            kind: ProviderKind::Dependency,
            network_scope: NetworkScope::PackageMetadata,
            supported_ecosystems: &["npm", "go", "pypi"],
        }
    }

    fn is_applicable(&self, ctx: &ExecutionContext<'_>) -> bool {
        ManifestDetector::has_manifests(ctx.changed_files)
    }

    fn run(&self, ctx: &ExecutionContext<'_>) -> Result<EvidenceEnvelope> {
        let start = Instant::now();
        let mut report = empty(ctx.snapshot_digest, now()?);
        let mut scopes = BTreeSet::new();
        for path in ctx.inputs.candidate.keys() {
            let (prefix, name) = split(path);
            scopes.insert((prefix, family(name).first().copied().unwrap_or(name)));
        }
        let binary = ctx
            .network_decision
            .allowed
            .then(|| find_deadcheck_binary(ctx.repo_root))
            .flatten();
        for (prefix, name) in scopes {
            let scope = format!("{prefix}{name}");
            let inputs = &ctx.inputs.candidate;
            let failure = if family(name).is_empty() {
                (
                    ExecutionStatus::Partial,
                    CoverageStatus::Unsupported,
                    "Unsupported dependency format".to_string(),
                )
            } else if unavailable(inputs, prefix, name) {
                (
                    ExecutionStatus::Partial,
                    CoverageStatus::Failed,
                    "The captured file is unreadable, conflicted or too large.".into(),
                )
            } else if inputs.get(&scope) == Some(&Input::Absent) {
                if ctx
                    .inputs
                    .base
                    .get(&scope)
                    .is_some_and(|f| matches!(f, Input::Text(_)))
                    && family(name)
                        .iter()
                        .all(|file| inputs.get(&format!("{prefix}{file}")) == Some(&Input::Absent))
                {
                    report.coverage.push(coverage(
                        scope,
                        CoverageStatus::Complete,
                        Some("Manifest removed. No remaining direct dependencies.".into()),
                    ));
                    continue;
                }
                (
                    ExecutionStatus::Partial,
                    CoverageStatus::Failed,
                    "Missing companion manifest".into(),
                )
            } else if !ctx.network_decision.allowed {
                (
                    ExecutionStatus::SkippedOfflinePolicy,
                    CoverageStatus::Skipped,
                    ctx.network_decision.reason.clone(),
                )
            } else if let Some(bin) = &binary {
                report.execution.network_used = true;
                match scan(bin, ctx, inputs, prefix, name, start) {
                    Ok(mut current) => {
                        if ctx
                            .repo_config
                            .review_policy
                            .block_new_critical_vulnerabilities
                            && current.findings.iter().any(super::policy::critical)
                        {
                            compare_base(bin, ctx, prefix, name, start, &mut current);
                        }
                        report.provider_version = current.provider_version;
                        report.coverage.extend(current.coverage);
                        report.findings.extend(current.findings);
                        report.execution.warnings.extend(current.execution.warnings);
                        if current.execution.partial
                            && report.execution.status == ExecutionStatus::Completed
                        {
                            report.execution.status = ExecutionStatus::Partial;
                        }
                        continue;
                    }
                    Err(err) => {
                        let status = if err.to_string() == "Deadcheck timed out" {
                            ExecutionStatus::TimedOut
                        } else {
                            ExecutionStatus::Failed
                        };
                        (status, CoverageStatus::Failed, err.to_string())
                    }
                }
            } else {
                (
                    ExecutionStatus::Unavailable,
                    CoverageStatus::Failed,
                    "Deadcheck not found. Install a trusted build or set REVIEW_DESK_DEADCHECK_BIN.".into(),
                )
            };
            if matches!(
                report.execution.status,
                ExecutionStatus::Completed | ExecutionStatus::Partial
            ) {
                report.execution.status = failure.0;
            }
            report
                .execution
                .warnings
                .push(format!("{scope}: {}", failure.2));
            report
                .coverage
                .push(coverage(scope, failure.1, Some(failure.2)));
        }
        report.execution.partial = report.execution.status != ExecutionStatus::Completed;
        report.execution.completed_at = Some(now()?);
        report.execution.duration_ms = Some(start.elapsed().as_millis() as i64);
        report.findings.sort_by_key(|f| f.severity);
        Ok(report)
    }
}

fn empty(digest: &str, started_at: i64) -> EvidenceEnvelope {
    EvidenceEnvelope {
        schema_version: SCHEMA_ENVELOPE_VERSION.into(),
        provider_id: "deadcheck".into(),
        provider_version: None,
        kind: ProviderKind::Dependency,
        snapshot_digest: digest.into(),
        execution: ExecutionInfo {
            status: ExecutionStatus::Completed,
            partial: false,
            network_used: false,
            duration_ms: None,
            started_at,
            completed_at: None,
            warnings: vec![],
        },
        coverage: vec![],
        findings: vec![],
        raw_json: None,
    }
}

fn coverage(scope: String, status: CoverageStatus, reason: Option<String>) -> CoverageEntry {
    CoverageEntry {
        ecosystem: ManifestDetector::classify(&scope).map(|(e, _)| e.to_owned()),
        scope,
        check_type: "direct_dependencies".into(),
        status,
        checked_count: 0,
        unverified_count: i64::from(status != CoverageStatus::Complete),
        reason,
    }
}

fn unavailable(files: &Files, prefix: &str, name: &str) -> bool {
    family(name).iter().any(|key| {
        matches!(
            files.get(&format!("{prefix}{key}")),
            None | Some(Input::Unavailable)
        )
    })
}

// The only filesystem names written here are compile-time constants from family().
struct Stage(PathBuf);
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Stage {
    fn new() -> Result<Self> {
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut private = builder;
            private.mode(0o700);
            private
        };
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        for attempt in 0..32 {
            let path = std::env::temp_dir().canonicalize()?.join(format!(
                "review-desk-scan-{}-{nonce}-{attempt}",
                std::process::id()
            ));
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err.into()),
            }
        }
        Err("Cannot create private scan directory".into())
    }
}

fn scan(
    bin: &Path,
    ctx: &ExecutionContext<'_>,
    inputs: &Files,
    prefix: &str,
    name: &str,
    start: Instant,
) -> Result<EvidenceEnvelope> {
    let stage = Stage::new()?;
    let mut files = Vec::new();
    for &key in family(name) {
        let path = format!("{prefix}{key}");
        match inputs.get(&path) {
            Some(Input::Text(text)) => {
                let target = stage.0.join(key);
                fs::write(&target, text)?;
                #[cfg(unix)]
                {
                    let mut permissions = target.metadata()?.permissions();
                    permissions.set_readonly(true);
                    fs::set_permissions(target, permissions)?;
                }
                files.push(FileChange {
                    path: key.into(),
                    previous_path: None,
                    change: crate::snapshot::Change::Modified,
                    patch: None,
                    notice: None,
                    before: None,
                    after: Some(text.clone()),
                });
            }
            Some(Input::Absent) => {}
            _ => return Err("Missing scan input".into()),
        }
    }
    let deadline = start + ctx.timeout;
    let version = process(
        bin,
        &stage.0,
        &["-version"],
        deadline.min(Instant::now() + Duration::from_secs(2)),
    )?;
    let version = version.trim();
    if version.is_empty() || version.len() > 120 {
        return Err("Invalid Deadcheck version".into());
    }
    let raw = process(
        bin,
        &stage.0,
        &[
            "-path",
            stage.0.to_str().ok_or("Invalid staging directory")?,
            "-json",
            "-min-severity",
            "info",
            "-timeout",
            "20s",
        ],
        deadline,
    )?;
    for file in &files {
        let path = stage.0.join(&file.path);
        if !fs::symlink_metadata(&path)?.is_file()
            || fs::read_to_string(&path)?.as_str() != file.after.as_deref().unwrap_or_default()
        {
            return Err("Scan input changed during execution".into());
        }
    }
    if fs::read_dir(&stage.0)?.count() != files.len() {
        return Err("Unexpected files appeared during scan".into());
    }
    let mut report = parse_deadcheck_json(
        &raw,
        &stage.0,
        ctx.snapshot_digest,
        &files,
        Some(version.into()),
        now()?,
    )?;
    for entry in &mut report.coverage {
        entry.scope.insert_str(0, prefix);
    }
    for f in &mut report.findings {
        if let Some(path) = &mut f.file_path {
            path.insert_str(0, prefix);
        }
        if let Some(first) = f.dependency_path.first_mut() {
            first.insert_str(0, prefix);
        }
    }
    Ok(report)
}

fn compare_base(
    bin: &Path,
    ctx: &ExecutionContext<'_>,
    prefix: &str,
    name: &str,
    start: Instant,
    current: &mut EvidenceEnvelope,
) {
    let base = &ctx.inputs.base;
    let baseline = match base.get(&format!("{prefix}{name}")) {
        Some(Input::Absent) => Some(empty(ctx.snapshot_digest, 0)),
        Some(Input::Text(_)) => match scan(bin, ctx, base, prefix, name, start) {
            Ok(report)
                if !report.execution.partial
                    && report.provider_version == current.provider_version =>
            {
                Some(report)
            }
            _ => None,
        },
        _ => None,
    };
    if baseline.is_none() {
        current
            .execution
            .warnings
            .push("Could not verify baseline vulnerability coverage".into());
    }
    for f in current
        .findings
        .iter_mut()
        .filter(|f| f.category == FindingCategory::Vulnerability)
    {
        let status = match &baseline {
            None => "unknown",
            Some(old)
                if old.findings.iter().any(|prior| {
                    prior.package_name == f.package_name
                        && prior.advisory_id == f.advisory_id
                        && prior.verification == Verification::Confirmed
                }) =>
            {
                "existing"
            }
            Some(_) => "new",
        };
        let mut meta: serde_json::Value =
            serde_json::from_str(&f.metadata_json).expect("adapter metadata");
        meta["baseline"] = json!(status);
        f.metadata_json = meta.to_string();
    }
}

// No inherited registry endpoint overrides, tokens, repository cwd or shell.
fn process(binary: &Path, root: &Path, args: &[&str], deadline: Instant) -> Result<String> {
    if Instant::now() >= deadline {
        return Err("Deadcheck timed out".into());
    }
    let mut cmd = Command::new(binary);
    cmd.current_dir(root).env_clear();
    #[cfg(unix)]
    cmd.env("PATH", "/usr/bin:/bin");
    #[cfg(windows)]
    if let Some(system) = std::env::var_os("SystemRoot") {
        cmd.env("SystemRoot", system);
    }
    let mut child = cmd
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdout = child.stdout.take().ok_or("Missing Deadcheck output")?;
    const MAX: u64 = 16 * 1024 * 1024;
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let result = stdout.take(MAX + 1).read_to_end(&mut buf).map(|_| buf);
        let _ = tx.send(result);
    });
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            other => {
                let _ = child.kill();
                let _ = child.wait();
                other?;
                return Err("Deadcheck timed out".into());
            }
        }
    };
    if !status.success() {
        return Err(format!("Deadcheck failed ({status})").into());
    }
    let bytes = rx
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| "Deadcheck timed out")??;
    if bytes.len() as u64 > MAX {
        return Err("Deadcheck output exceeds 16 MiB".into());
    }
    Ok(String::from_utf8(bytes)?)
}

#[derive(Deserialize)]
struct DeadcheckOutput {
    manifests: Vec<DeadcheckManifest>,
    dependencies: Vec<DeadcheckDepEntry>,
    warnings: Option<Vec<Warning>>,
    partial: bool,
    dependency_count: usize,
    checked_dependency_count: usize,
    error: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Warning {
    kind: String,
    message: String,
}

#[derive(Deserialize)]
struct DeadcheckManifest {
    path: String,
}

#[derive(Deserialize)]
struct DeadcheckDepEntry {
    dependency: DeadcheckDependency,
    #[serde(deserialize_with = "nullable_findings")]
    findings: Vec<DeadcheckFinding>,
    complete: bool,
    checks: Vec<Check>,
}
// Go serializes a nil findings slice as null. A missing field is a broken contract.
fn nullable_findings<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Vec<DeadcheckFinding>, D::Error> {
    Ok(Option::<Vec<DeadcheckFinding>>::deserialize(deserializer)?.unwrap_or_default())
}
#[derive(Deserialize)]
struct Check {
    name: String,
    status: String,
}

#[derive(Deserialize)]
struct DeadcheckDependency {
    name: String,
    ecosystem: String,
    source: String,
    constraint: String,
    resolved_version: String,
    version_source: Option<String>,
    direct: bool,
    dev: bool,
}
#[derive(Deserialize)]
struct DeadcheckFinding {
    kind: String,
    severity: String,
    title: String,
    #[serde(default)]
    detail: String,
    #[serde(default)]
    suggestion: String,
    #[serde(default)]
    cvss: Option<f64>,
    #[serde(default)]
    fixed_version: Option<String>,
    #[serde(default)]
    references: Option<Vec<String>>,
}

fn relative<'a>(root: &Path, raw: &'a str) -> Result<&'a str> {
    let path = Path::new(raw);
    let relative = if path.has_root() {
        path.strip_prefix(root)
            .map_err(|_| "Deadcheck reported a file outside the snapshot")?
    } else {
        path
    };
    relative
        .to_str()
        .ok_or_else(|| "Invalid report path".into())
}

// Reconcile npm subjects with the manifest, independently of the scanner's totals.
fn npm_versions(files: &[FileChange]) -> Result<BTreeMap<String, (String, String)>> {
    let read = |name: &str| {
        files
            .iter()
            .find(|f| f.path == name)
            .and_then(|f| f.after.as_deref())
    };
    let manifest: serde_json::Value =
        serde_json::from_str(read("package.json").ok_or("Missing package.json")?)?;
    if !manifest.is_object() {
        return Err("Invalid package.json".into());
    }
    let lockfile = read("npm-shrinkwrap.json").or_else(|| read("package-lock.json"));
    let lock: Option<serde_json::Value> = lockfile.map(serde_json::from_str).transpose()?;
    let mut expected = BTreeMap::new();
    for section in ["dependencies", "devDependencies"] {
        if let Some(entries) = manifest.get(section) {
            for (key, value) in entries
                .as_object()
                .ok_or("Invalid dependency declarations")?
            {
                let constraint = value
                    .as_str()
                    .ok_or("Invalid dependency constraint")?
                    .to_owned();
                let version = match &lock {
                    Some(lock) => {
                        let entry = match lock["lockfileVersion"].as_u64() {
                            Some(1) => &lock["dependencies"][key],
                            Some(2 | 3) => &lock["packages"][format!("node_modules/{key}")],
                            _ => return Err("Unsupported npm lockfile".into()),
                        };
                        if entry["link"] == true {
                            ""
                        } else {
                            entry["version"].as_str().unwrap_or_default()
                        }
                    }
                    None => "",
                };
                if expected
                    .insert(key.clone(), (constraint, version.to_owned()))
                    .is_some()
                {
                    return Err("Ambiguous direct dependency".into());
                }
            }
        }
    }
    Ok(expected)
}

pub fn parse_deadcheck_json(
    raw: &str,
    repo_root: &Path,
    snapshot_digest: &str,
    changed_files: &[FileChange],
    provider_version: Option<String>,
    started_at: i64,
) -> Result<EvidenceEnvelope> {
    let parsed: DeadcheckOutput = serde_json::from_str(raw)
        .map_err(|_| "Incompatible Deadcheck JSON. Use a build with per-dependency checks.")?;
    if parsed.error.is_some()
        || parsed.manifests.len() != 1
        || parsed.dependencies.len() != parsed.dependency_count
        || parsed.dependencies.iter().filter(|e| e.complete).count()
            != parsed.checked_dependency_count
    {
        return Err("Invalid Deadcheck report totals or scope".into());
    }
    let scope = relative(repo_root, &parsed.manifests[0].path)?;
    if !changed_files.iter().any(|f| f.path == scope)
        || family(scope).first().copied() != Some(scope)
    {
        return Err("Deadcheck did not scan the expected manifest".into());
    }
    let mut report = empty(snapshot_digest, started_at);
    report.provider_version = provider_version;
    report.execution.network_used = true;
    report.execution.warnings = parsed
        .warnings
        .unwrap_or_default()
        .into_iter()
        .map(|w| {
            format!(
                "{}: {}",
                w.kind,
                w.message
                    .replace(&repo_root.to_string_lossy().to_string(), ".")
            )
        })
        .collect();
    let mut expected = if scope == "package.json" {
        npm_versions(changed_files)?
    } else {
        BTreeMap::new()
    };
    let mut checked = 0;
    let mut findings = vec![];
    let mut seen = BTreeSet::new();
    for entry in &parsed.dependencies {
        let dep = &entry.dependency;
        if !dep.direct
            || dep.name.is_empty()
            || !seen.insert(&dep.name)
            || relative(repo_root, &dep.source)? != scope
            || ManifestDetector::classify(scope).map(|v| v.0) != Some(dep.ecosystem.as_str())
        {
            return Err("Unexpected dependency or source in Deadcheck report".into());
        }
        let version = &dep.resolved_version;
        let source = dep
            .version_source
            .as_deref()
            .map(|s| relative(repo_root, s))
            .transpose()?;
        let resolved = match dep.ecosystem.as_str() {
            "npm" => {
                let (constraint, locked) =
                    expected.remove(&dep.name).ok_or("Unexpected npm package")?;
                let lock = ["npm-shrinkwrap.json", "package-lock.json"]
                    .into_iter()
                    .find(|name| changed_files.iter().any(|f| f.path == *name));
                constraint == dep.constraint
                    && !version.is_empty()
                    && !locked.is_empty()
                    && &locked == version
                    && source == lock
            }
            "pypi" => {
                !version.is_empty()
                    && dep
                        .constraint
                        .strip_prefix("==")
                        .is_some_and(|pin| pin.trim() == version)
            }
            "go" => !version.is_empty(),
            _ => false,
        };
        let complete = |kind: &str| {
            entry
                .checks
                .iter()
                .any(|c| c.name == kind && c.status == "complete")
        };
        let healthy = entry.complete
            && entry.checks.len() == 3
            && ["vulnerability", "deprecation", "staleness"]
                .into_iter()
                .all(complete);
        if healthy && resolved {
            checked += 1;
        } else {
            report.execution.warnings.push(format!(
                "{}: incomplete checks or unverified version. npm requires a matching lockfile.",
                dep.name
            ));
        }
        if entry.findings.is_empty() {
            continue;
        }
        let rel_file = scope.to_owned();
        let line = find_package_line(changed_files, scope, &dep.name);
        let path_hop = if version.is_empty() {
            dep.name.clone()
        } else {
            format!("{}@{version}", dep.name)
        };

        for item in &entry.findings {
            if !matches!(
                item.kind.as_str(),
                "cve"
                    | "advisory"
                    | "vulnerability"
                    | "stale"
                    | "deprecated"
                    | "maintenance"
                    | "license"
                    | "archived"
            ) || !matches!(
                item.severity.as_str(),
                "info" | "warning" | "critical" | "high" | "medium" | "low"
            ) || item.title.trim().is_empty()
                || item.cvss.is_some_and(|v| !(0.0..=10.0).contains(&v))
            {
                return Err("Invalid Deadcheck finding".into());
            }
            let category = map_category(&item.kind);
            let severity = if item.cvss.is_some_and(|score| score >= 9.0) {
                Severity::Critical
            } else {
                map_severity(&item.severity)
            };
            let advisory_id =
                (category == FindingCategory::Vulnerability).then(|| item.title.clone());
            let fingerprint = format!(
                "{}:{}:{}:{}:{}",
                category.as_str(),
                item.title,
                dep.ecosystem,
                dep.name,
                version
            );
            let description = match (item.detail.trim(), item.suggestion.trim()) {
                ("", "") => None,
                (d, "") => Some(d.to_owned()),
                ("", s) => Some(s.to_owned()),
                (d, s) => Some(format!("{d} ({s})")),
            };
            let title = if category == FindingCategory::Vulnerability {
                format!("{} in {}@{version}", item.title, dep.name)
            } else {
                format!("{}: {}@{version}", item.title, dep.name)
            };
            findings.push(Finding {
                fingerprint,
                category,
                severity,
                verification: match category {
                    FindingCategory::Maintenance => Verification::Heuristic,
                    FindingCategory::Vulnerability if !resolved || !complete("vulnerability") => {
                        Verification::Unverified
                    }
                    FindingCategory::Deprecation if !complete("deprecation") => {
                        Verification::Unverified
                    }
                    _ => Verification::Confirmed,
                },
                title,
                description,
                file_path: Some(rel_file.clone()),
                line,
                package_name: Some(dep.name.clone()),
                ecosystem: Some(dep.ecosystem.clone()),
                affected_version: (!version.is_empty()).then(|| version.to_owned()),
                suggested_version: item.fixed_version.clone(),
                advisory_id,
                dependency_path: vec![rel_file.clone(), path_hop.clone()],
                metadata_json: json!({
                    "direct": dep.direct,
                    "dev": dep.dev,
                    "constraint": dep.constraint,
                    "cvss": item.cvss,
                    "version_source":source,
                    "references": item.references.clone().unwrap_or_default(),
                })
                .to_string(),
            });
        }
    }
    let unverified = parsed.dependencies.len() + expected.len() - checked;
    let partial = parsed.partial || unverified > 0 || !report.execution.warnings.is_empty();
    let mut direct = coverage(
        scope.into(),
        if partial {
            CoverageStatus::Partial
        } else {
            CoverageStatus::Complete
        },
        partial.then(|| {
            "Unverified versions, missing dependencies or incomplete provider checks".into()
        }),
    );
    direct.checked_count = checked as i64;
    direct.unverified_count = unverified as i64;
    report.coverage.push(direct);
    for file in ManifestDetector::detect(changed_files)
        .into_iter()
        .filter(|f| f.is_lockfile)
    {
        let mut entry = coverage(
            file.path,
            CoverageStatus::Unsupported,
            Some("Indirect packages are not vulnerability-scanned".into()),
        );
        entry.check_type = "transitive_graph".into();
        report.coverage.push(entry);
    }
    findings.sort_by_key(|f| f.severity);
    report.findings = findings;
    report.execution.partial = partial;
    report.execution.status = if partial {
        ExecutionStatus::Partial
    } else {
        ExecutionStatus::Completed
    };
    Ok(report)
}

fn find_package_line(changed_files: &[FileChange], rel_file: &str, pkg: &str) -> Option<i64> {
    let file = changed_files.iter().find(|f| f.path == rel_file)?;
    let text = file.after.as_deref()?;
    let quoted = format!("\"{pkg}\"");
    for (idx, line) in text.lines().enumerate() {
        if line.contains(&quoted) || line.contains(pkg) {
            return Some((idx + 1) as i64);
        }
    }
    None
}

fn map_category(kind: &str) -> FindingCategory {
    match kind {
        "cve" | "advisory" | "vulnerability" => FindingCategory::Vulnerability,
        "deprecated" => FindingCategory::Deprecation,
        "stale" | "archived" | "maintenance" => FindingCategory::Maintenance,
        "license" => FindingCategory::License,
        _ => FindingCategory::Maintenance,
    }
}

fn map_severity(severity: &str) -> Severity {
    match severity {
        "critical" | "high" => Severity::Critical,
        "warning" | "medium" => Severity::Warning,
        _ => Severity::Info,
    }
}

#[cfg(test)]
mod tests {
    use super::parse_deadcheck_json;
    use crate::evidence::{CoverageStatus, ExecutionStatus, FindingCategory, Severity};
    use crate::snapshot::{Change, FileChange};
    use std::path::Path;

    #[test]
    fn normalizes_deadcheck_output_and_strips_scores() {
        let root = Path::new("/repo");
        let files = vec![
            FileChange {
                path: "package.json".into(),
                previous_path: None,
                change: Change::Modified,
                patch: None,
                notice: None,
                before: None,
                after: Some("{\n  \"dependencies\": {\n    \"lodash\": \"4.17.20\"\n  }\n}".into()),
            },
            FileChange {
                path: "package-lock.json".into(),
                previous_path: None,
                change: Change::Modified,
                patch: None,
                notice: None,
                before: None,
                after: Some(r#"{"lockfileVersion":3,"packages":{"node_modules/lodash":{"version":"4.17.20"}}}"#.into()),
            },
        ];
        let raw = r#"{
            "path": "/repo",
            "manifests": [{"filename": "package.json", "path": "/repo/package.json"}],
            "dependencies": [{
                "dependency": {
                    "name": "lodash",
                    "ecosystem": "npm",
                    "source": "/repo/package.json",
                    "constraint": "4.17.20",
                    "resolved_version": "4.17.20",
            "version_source":"/repo/package-lock.json",
                    "direct": true,
                    "dev": false
                },
                "complete": true,
        "checks":[{"name":"vulnerability","status":"complete"},{"name":"deprecation","status":"complete"},{"name":"staleness","status":"complete"}],
        "findings": [
                    {
                        "kind": "cve",
                        "severity": "critical",
                        "title": "CVE-2021-23337",
                        "detail": "Command Injection in lodash",
                        "suggestion": "upgrade to 4.17.21",
                        "cvss": 7.2,
                        "fixed_version": "4.17.21"
                    },
                    {
                        "kind": "deprecated",
                        "severity": "warning",
                        "title": "DEPRECATED",
                        "detail": "old package"
                    }
                ]
            }],
            "dependency_count":1,"checked_dependency_count":1,
        "warnings": null,
            "score": 62,
            "grade": "needs_attention",
            "partial": false,
            "duration_ms": 302
        }"#;

        let env =
            parse_deadcheck_json(raw, root, "sha256:abc", &files, Some("v0.1.0".into()), 1000)
                .unwrap();

        assert_eq!(env.execution.status, ExecutionStatus::Completed);
        assert_eq!(env.coverage.len(), 2);
        assert_eq!(env.coverage[0].status, CoverageStatus::Complete);
        assert_eq!(env.coverage[0].checked_count, 1);
        assert_eq!(env.coverage[1].scope, "package-lock.json");
        assert_eq!(env.coverage[1].status, CoverageStatus::Unsupported);

        assert_eq!(env.findings.len(), 2);
        assert_eq!(env.findings[0].severity, Severity::Critical);
        assert_eq!(env.findings[0].category, FindingCategory::Vulnerability);
        assert_eq!(env.findings[0].line, Some(3));
        assert_eq!(
            env.findings[0].suggested_version.as_deref(),
            Some("4.17.21")
        );
        assert_eq!(env.findings[1].category, FindingCategory::Deprecation);
    }
}
