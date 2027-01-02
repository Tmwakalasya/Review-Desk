//! Reviews, rounds, files and comments in one SQLite file. The CLI, agents and
//! the Mac app all read and write the same database.
use crate::Result;
use crate::snapshot::{self, Change, FileChange, Snapshot};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_COMMENT: usize = 20_000;

/// The version this build reads and writes: the original schema plus every
/// migration.
pub const SCHEMA_VERSION: i64 = 1 + MIGRATIONS.len() as i64;

/// Schema changes, oldest first: `MIGRATIONS[0]` takes a database from version
/// 1 to 2, `MIGRATIONS[1]` from 2 to 3, and so on. New databases get `SCHEMA`
/// and then every migration, so new and upgraded databases are built by the
/// same statements.
///
/// To change the schema, append a migration. Never edit `SCHEMA` or a
/// migration that has shipped: people's databases were built from them.
/// Each migration runs inside the upgrade transaction with foreign keys on, so
/// prefer `ALTER TABLE … ADD COLUMN` and new tables to rebuilding a table.
#[doc(hidden)]
pub const MIGRATIONS: &[&str] = &[
    // 2 (0.6): the agent session that submitted each round, from
    // `REVIEW_DESK_SESSION`, so a Claude Code Stop hook can hold that session
    // until its review is decided.
    "ALTER TABLE rounds ADD COLUMN session TEXT;",
    // 3 (0.6): the exact snapshot identity that the reviewer saw.
    "ALTER TABLE rounds ADD COLUMN snapshot_digest TEXT;",
    // 4: checks attached to a captured round. Evidence is never trusted by
    // an agent-facing path; verified is reserved for future local/importer
    // integrations.
    "CREATE TABLE evidence (
        id INTEGER PRIMARY KEY,
        round_id INTEGER NOT NULL REFERENCES rounds(id) ON DELETE CASCADE,
        digest TEXT NOT NULL,
        provider TEXT NOT NULL,
        check_name TEXT NOT NULL,
        result TEXT NOT NULL,
        started_at INTEGER NOT NULL,
        finished_at INTEGER NOT NULL,
        provenance TEXT NOT NULL CHECK (provenance IN ('agent_reported', 'local_runner', 'github_actions')),
        run_id TEXT,
        verified INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX evidence_by_round ON evidence(round_id);",
    // 5: opt-in, metadata-only local metrics.
    "CREATE TABLE metrics_settings (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
        updated_at INTEGER NOT NULL
    );
    INSERT INTO metrics_settings (id, enabled, updated_at) VALUES (1, 0, 0);
    CREATE TABLE metrics_events (
        id INTEGER PRIMARY KEY,
        event TEXT NOT NULL CHECK (event IN (
            'activation', 'review_started', 'round_submitted',
            'review_approved', 'review_changes_requested', 'review_closed',
            'command_failed'
        )),
        occurred_at INTEGER NOT NULL,
        app_version TEXT NOT NULL,
        platform TEXT NOT NULL
    );
    CREATE INDEX metrics_events_by_time ON metrics_events(occurred_at);",
    // 6: multi-line range comments (optional inclusive end line on the same side).
    "ALTER TABLE comments ADD COLUMN end_line INTEGER;",
];

/// Version 1, exactly as released in 0.2. Frozen; see `MIGRATIONS`.
const SCHEMA: &str = "
CREATE TABLE reviews (
    id         INTEGER PRIMARY KEY,
    title      TEXT    NOT NULL,
    request    TEXT,
    look_for   TEXT    NOT NULL DEFAULT '[]',
    repo_root  TEXT    NOT NULL,
    agent      TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    closed_at  INTEGER
);
CREATE TABLE rounds (
    id           INTEGER PRIMARY KEY,
    review_id    INTEGER NOT NULL REFERENCES reviews(id) ON DELETE CASCADE,
    number       INTEGER NOT NULL,
    summary      TEXT,
    base         TEXT    NOT NULL,
    head         TEXT,
    branch       TEXT,
    verdict      TEXT CHECK (verdict IN ('changes_requested', 'approved')),
    verdict_at   INTEGER,
    submitted_at INTEGER NOT NULL,
    UNIQUE (review_id, number)
);
CREATE TABLE round_files (
    id            INTEGER PRIMARY KEY,
    round_id      INTEGER NOT NULL REFERENCES rounds(id) ON DELETE CASCADE,
    position      INTEGER NOT NULL,
    path          TEXT    NOT NULL,
    previous_path TEXT,
    change        TEXT    NOT NULL,
    patch         TEXT,
    notice        TEXT,
    before        TEXT,
    after         TEXT,
    viewed        INTEGER NOT NULL DEFAULT 0,
    UNIQUE (round_id, path)
);
CREATE TABLE comments (
    id         INTEGER PRIMARY KEY,
    round_id   INTEGER NOT NULL REFERENCES rounds(id) ON DELETE CASCADE,
    path       TEXT,
    line       INTEGER,
    side       TEXT CHECK (side IN ('new', 'old')),
    body       TEXT    NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX comments_by_round ON comments(round_id);
";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    NeedsReview,
    ChangesRequested,
    Approved,
    Closed,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::NeedsReview => "needs review",
            Status::ChangesRequested => "changes requested",
            Status::Approved => "approved",
            Status::Closed => "closed",
        }
    }

    fn derive(closed_at: Option<i64>, latest: Option<Verdict>) -> Self {
        match (closed_at, latest) {
            (Some(_), _) => Status::Closed,
            (None, None) => Status::NeedsReview,
            (None, Some(Verdict::ChangesRequested)) => Status::ChangesRequested,
            (None, Some(Verdict::Approved)) => Status::Approved,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    ChangesRequested,
    Approved,
}

impl Verdict {
    fn as_str(self) -> &'static str {
        match self {
            Verdict::ChangesRequested => "changes_requested",
            Verdict::Approved => "approved",
        }
    }

    fn parse(text: Option<String>) -> Result<Option<Self>> {
        Ok(match text.as_deref() {
            None => None,
            Some("changes_requested") => Some(Verdict::ChangesRequested),
            Some("approved") => Some(Verdict::Approved),
            Some(other) => return Err(format!("Unknown verdict {other:?} in database").into()),
        })
    }
}

/// Which version of a file a line number refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// The working tree version (added and unchanged lines).
    New,
    /// The base version (removed lines).
    Old,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceProvenance {
    AgentReported,
    LocalRunner,
    GithubActions,
}

impl EvidenceProvenance {
    fn parse(text: String) -> Result<Self> {
        match text.as_str() {
            "agent_reported" => Ok(Self::AgentReported),
            "local_runner" => Ok(Self::LocalRunner),
            "github_actions" => Ok(Self::GithubActions),
            other => Err(format!("Unknown evidence provenance {other:?} in database").into()),
        }
    }
}

impl Side {
    fn as_str(self) -> &'static str {
        match self {
            Side::New => "new",
            Side::Old => "old",
        }
    }

    fn parse(text: Option<String>) -> Result<Option<Self>> {
        Ok(match text.as_deref() {
            None => None,
            Some("new") => Some(Side::New),
            Some("old") => Some(Side::Old),
            Some(other) => return Err(format!("Unknown side {other:?} in database").into()),
        })
    }
}

pub struct NewReview<'a> {
    pub title: &'a str,
    pub request: Option<&'a str>,
    pub look_for: &'a [String],
    pub agent: Option<&'a str>,
    pub summary: Option<&'a str>,
    /// The agent session submitting it (`REVIEW_DESK_SESSION`), if known.
    pub session: Option<&'a str>,
}

pub struct NewComment<'a> {
    /// `None` comments on the change as a whole.
    pub path: Option<&'a str>,
    /// A 1-based line, on the given side of `path`.
    pub line: Option<(i64, Side)>,
    /// Optional inclusive 1-based end line on the same side as `line`.
    pub end_line: Option<i64>,
    pub body: &'a str,
}

pub struct NewEvidence<'a> {
    pub digest: &'a str,
    pub provider: &'a str,
    pub check_name: &'a str,
    pub result: &'a str,
    pub started_at: i64,
    pub finished_at: i64,
    pub run_id: Option<&'a str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Review {
    pub id: i64,
    pub title: String,
    pub request: Option<String>,
    pub look_for: Vec<String>,
    pub repo_root: String,
    pub agent: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub closed_at: Option<i64>,
    pub status: Status,
    pub rounds: Vec<RoundInfo>,
}

impl Review {
    pub fn latest(&self) -> Result<&RoundInfo> {
        self.rounds
            .last()
            .ok_or_else(|| format!("Review #{} has no rounds", self.id).into())
    }

    /// Short repository name for display.
    pub fn repo_name(&self) -> &str {
        Path::new(&self.repo_root)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(&self.repo_root)
    }

    /// Most recent round strictly before `before_round` that has a reviewer verdict.
    pub fn last_reviewed_round_before(&self, before_round: i64) -> Option<&RoundInfo> {
        self.rounds
            .iter()
            .filter(|round| round.number < before_round && round.verdict.is_some())
            .max_by_key(|round| round.number)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RoundInfo {
    pub id: i64,
    pub number: i64,
    pub summary: Option<String>,
    pub base: String,
    pub head: Option<String>,
    pub branch: Option<String>,
    pub verdict: Option<Verdict>,
    pub verdict_at: Option<i64>,
    pub submitted_at: i64,
    pub file_count: i64,
    /// Identity of the exact snapshot captured for this round.
    pub snapshot_digest: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoundFile {
    #[serde(flatten)]
    pub file: FileChange,
    pub viewed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Round {
    pub info: RoundInfo,
    pub files: Vec<RoundFile>,
    pub comments: Vec<Comment>,
    pub evidence: Vec<Evidence>,
    /// The digest of the repository as it exists now, when the repository is
    /// available. This lets the UI distinguish the reviewed snapshot from
    /// later working-tree changes.
    pub current_snapshot_digest: Option<String>,
    /// Rule-based review cues. These are advisory and never change review state.
    pub attention: Vec<AttentionSignal>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AttentionSignal {
    pub code: String,
    pub level: AttentionLevel,
    pub title: String,
    pub detail: String,
    /// Always true: signals help a human decide what to inspect; they are not
    /// correctness judgments and cannot approve, reject, or trust evidence.
    pub advisory: bool,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AttentionLevel {
    Info,
    Caution,
    High,
}

#[derive(Debug, Clone, Serialize)]
pub struct Evidence {
    pub id: i64,
    pub digest: String,
    pub provider: String,
    #[serde(rename = "check")]
    pub check_name: String,
    pub result: String,
    pub started_at: i64,
    pub finished_at: i64,
    pub provenance: EvidenceProvenance,
    pub run_id: Option<String>,
    pub verified: bool,
    pub stale: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Comment {
    pub id: i64,
    pub path: Option<String>,
    pub line: Option<i64>,
    pub end_line: Option<i64>,
    pub side: Option<Side>,
    pub body: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReviewSummary {
    pub id: i64,
    pub title: String,
    pub repo_root: String,
    pub agent: Option<String>,
    pub status: Status,
    pub rounds: i64,
    pub files: i64,
    pub viewed_files: i64,
    pub added_lines: i64,
    pub removed_lines: i64,
    pub updated_at: i64,
}

/// Versioned, machine-readable export of one complete review and its rounds.
/// The export contains captured source and comments and should be handled as
/// sensitive data.
#[derive(Debug, Serialize)]
pub struct ReviewExport {
    pub format: &'static str,
    pub version: u32,
    pub exported_at: i64,
    pub review: Review,
    pub rounds: Vec<Round>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DeleteVerification {
    pub scope: DeleteScope,
    pub deleted_reviews: i64,
    pub deleted_rounds: i64,
    pub deleted_files: i64,
    pub deleted_comments: i64,
    pub deleted_evidence: i64,
    pub remaining_reviews: i64,
    pub remaining_rounds: i64,
    pub remaining_files: i64,
    pub remaining_comments: i64,
    pub remaining_evidence: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeleteScope {
    Review,
    AllReviews,
}

/// `REVIEW_DESK_DB` if set, otherwise the platform's application data folder.
pub fn default_path() -> Result<PathBuf> {
    resolve_default_path(
        std::env::var_os("REVIEW_DESK_DB").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|path| !path.as_os_str().is_empty()),
        cfg!(target_os = "macos"),
        cfg!(target_os = "windows"),
    )
}

fn resolve_default_path(
    explicit: Option<PathBuf>,
    home: Option<PathBuf>,
    xdg_data_home: Option<PathBuf>,
    local_app_data: Option<PathBuf>,
    is_macos: bool,
    is_windows: bool,
) -> Result<PathBuf> {
    if let Some(path) = explicit {
        return Ok(path);
    }
    if is_windows {
        return Ok(local_app_data
            .filter(|path| !path.as_os_str().is_empty())
            .ok_or("LOCALAPPDATA is not set. Set REVIEW_DESK_DB to a database file.")?
            .join("Review Desk/reviews.db"));
    }
    let home = home.ok_or("HOME is not set. Set REVIEW_DESK_DB to a database file.")?;
    Ok(if is_macos {
        home.join("Library/Application Support/Review Desk/reviews.db")
    } else {
        xdg_data_home
            .unwrap_or_else(|| home.join(".local/share"))
            .join("review-desk/reviews.db")
    })
}

pub fn now() -> Result<i64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64)
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open_default() -> Result<Self> {
        Self::open(&default_path()?)
    }

    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with(path, MIGRATIONS)
    }

    /// `open`, with the migration list as a parameter so tests can exercise
    /// upgrades before a real migration exists.
    #[doc(hidden)]
    pub fn open_with(path: &Path, migrations: &[&str]) -> Result<Self> {
        let current = 1 + migrations.len() as i64;
        if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
            fs::create_dir_all(dir)
                .map_err(|error| format!("Cannot create {}: {error}", dir.display()))?;
        }
        prepare_private_database(path)?;
        let mut conn = Connection::open(path)
            .map_err(|error| format!("Cannot open {}: {error}", path.display()))?;
        secure_file_permissions(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", true)?;
        // WAL lets the app read while an agent's CLI call writes.
        let _mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        let found: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if found > current {
            return Err(too_new(path, found, current).into());
        }
        if found < current {
            if (1..current).contains(&found) {
                back_up(&conn, path, found)?;
            }
            // Another process may be creating or upgrading the schema at the same
            // moment, so decide again under the write lock.
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let version: i64 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
            if version > current {
                return Err(too_new(path, version, current).into());
            }
            if version < current {
                if version == 0 {
                    tx.execute_batch(SCHEMA)?;
                }
                for (index, migration) in migrations
                    .iter()
                    .enumerate()
                    .skip((version.max(1) - 1) as usize)
                {
                    tx.execute_batch(migration).map_err(|error| {
                        format!(
                            "Upgrading {} to schema version {} failed: {error}",
                            path.display(),
                            index + 2
                        )
                    })?;
                }
                tx.pragma_update(None, "user_version", current)?;
            }
            tx.commit()?;
        }
        Ok(Self { conn })
    }

    /// Create a review whose first round is `snapshot`. Returns the review ID.
    pub fn create_review(&mut self, new: &NewReview, snapshot: &Snapshot) -> Result<i64> {
        let now = now()?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO reviews (title, request, look_for, repo_root, agent, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
            params![
                new.title,
                new.request,
                serde_json::to_string(new.look_for)?,
                snapshot.root,
                new.agent,
                now
            ],
        )?;
        let id = tx.last_insert_rowid();
        insert_round(&tx, id, 1, new.summary, new.session, snapshot, now)?;
        crate::metrics::record_activation(&tx, now)?;
        crate::metrics::record_event(&tx, crate::metrics::Event::ReviewStarted, now)?;
        tx.commit()?;
        Ok(id)
    }

    /// Add the agent's next attempt. Returns the new round number.
    pub fn add_round(
        &mut self,
        review_id: i64,
        summary: Option<&str>,
        session: Option<&str>,
        snapshot: &Snapshot,
    ) -> Result<i64> {
        self.add_round_if_latest(review_id, None, summary, session, snapshot)
    }

    /// Add a round, optionally requiring that `expected_round` is still the
    /// latest round. MCP uses this compare-and-set form so a delayed agent
    /// write cannot silently append after another agent has resubmitted.
    pub fn add_round_if_latest(
        &mut self,
        review_id: i64,
        expected_round: Option<i64>,
        summary: Option<&str>,
        session: Option<&str>,
        snapshot: &Snapshot,
    ) -> Result<i64> {
        let now = now()?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let review = load_review(&tx, review_id)?;
        match review.status {
            Status::Approved => {
                return Err(format!(
                    "Review #{review_id} is already approved. Start a new review for more work."
                )
                .into());
            }
            Status::Closed => return Err(format!("Review #{review_id} is closed.").into()),
            Status::NeedsReview | Status::ChangesRequested => {}
        }
        let latest = review.latest()?;
        if latest.verdict == Some(Verdict::Approved) {
            return Err(format!(
                "Review #{review_id} is already approved. Start a new review for more work."
            )
            .into());
        }
        if let Some(expected) = expected_round
            && latest.number != expected
        {
            return Err(format!(
                "Review #{review_id} changed from round {expected} to round {}. Read the current status before resubmitting.",
                latest.number
            )
            .into());
        }
        if snapshot.root != review.repo_root {
            return Err(format!(
                "Review #{review_id} belongs to {}, not {}.",
                review.repo_root, snapshot.root
            )
            .into());
        }
        let number = latest.number + 1;
        insert_round(&tx, review_id, number, summary, session, snapshot, now)?;
        crate::metrics::record_event(&tx, crate::metrics::Event::RoundSubmitted, now)?;
        touch(&tx, review_id, now)?;
        tx.commit()?;
        Ok(number)
    }

    pub fn review(&self, id: i64) -> Result<Review> {
        load_review(&self.conn, id)
    }

    /// Export all stored data belonging to one review. This is a read-only
    /// operation and never changes approval, verdict, or audit state.
    pub fn export_review(&self, id: i64) -> Result<ReviewExport> {
        self.export_review_after_read(id, || {})
    }

    fn export_review_after_read(&self, id: i64, after_read: impl FnOnce()) -> Result<ReviewExport> {
        let tx = self.conn.unchecked_transaction()?;
        let review = self.review(id)?;
        after_read();
        let rounds = review
            .rounds
            .iter()
            .map(|round| self.round_stored(id, Some(round.number)))
            .collect::<Result<Vec<_>>>()?;
        tx.commit()?;
        Ok(ReviewExport {
            format: "review-desk.review-export",
            version: 1,
            exported_at: now()?,
            review,
            rounds,
        })
    }

    /// Permanently delete one review and verify that its cascaded rows are
    /// gone after the transaction commits.
    pub fn delete_review(&mut self, id: i64) -> Result<DeleteVerification> {
        self.delete_scope(DeleteScope::Review, Some(id))
    }

    /// Permanently delete every review and verify the database has no review
    /// rows or dependent captured data left.
    pub fn delete_all_reviews(&mut self) -> Result<DeleteVerification> {
        self.delete_scope(DeleteScope::AllReviews, None)
    }

    fn delete_scope(&mut self, scope: DeleteScope, id: Option<i64>) -> Result<DeleteVerification> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let before = counts(&tx, id)?;
        if before.reviews == 0 {
            return Err(match id {
                Some(id) => format!("Review #{id} does not exist.").into(),
                None => "There are no reviews to delete.".into(),
            });
        }
        match id {
            Some(id) => {
                tx.execute("DELETE FROM reviews WHERE id = ?1", [id])?;
            }
            None => {
                tx.execute("DELETE FROM reviews", [])?;
            }
        }
        tx.commit()?;

        let after = counts(&self.conn, id)?;
        if after != Counts::default() {
            return Err(format!(
                "Delete verification failed: {} review rows and dependent rows remain.",
                after.reviews
            )
            .into());
        }
        Ok(DeleteVerification {
            scope,
            deleted_reviews: before.reviews,
            deleted_rounds: before.rounds,
            deleted_files: before.files,
            deleted_comments: before.comments,
            deleted_evidence: before.evidence,
            remaining_reviews: after.reviews,
            remaining_rounds: after.rounds,
            remaining_files: after.files,
            remaining_comments: after.comments,
            remaining_evidence: after.evidence,
        })
    }

    /// Open reviews whose latest round `session` submitted: the work that
    /// session still owes the reviewer, oldest first. A round submitted by a
    /// later session hands the review over to that session.
    pub fn waiting_on_session(&self, session: &str) -> Result<Vec<(Review, i64)>> {
        let mut statement = self.conn.prepare(
            "SELECT r.id, latest.number
             FROM reviews r
             JOIN rounds latest ON latest.review_id = r.id
              AND latest.number = (SELECT MAX(number) FROM rounds y WHERE y.review_id = r.id)
             WHERE r.closed_at IS NULL
               AND latest.verdict IS DISTINCT FROM 'approved'
               AND latest.session = ?1
             ORDER BY r.id",
        )?;
        let ids = statement
            .query_map([session], |row| Ok((row.get::<_, i64>(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<(i64, i64)>>>()?;
        ids.into_iter()
            .filter_map(|(id, round)| match load_review(&self.conn, id) {
                Ok(review)
                    if matches!(
                        review.status,
                        Status::NeedsReview | Status::ChangesRequested
                    ) =>
                {
                    Some(Ok((review, round)))
                }
                Ok(_) => None,
                Err(error) => Some(Err(error)),
            })
            .collect()
    }

    /// Reviews, most recently updated first. Approved and closed reviews are
    /// included only when `include_done` is set.
    pub fn list(&self, include_done: bool) -> Result<Vec<ReviewSummary>> {
        let mut statement = self.conn.prepare(
            "SELECT r.id, r.title, r.repo_root, r.agent, r.updated_at, r.closed_at,
                    (SELECT COUNT(*) FROM rounds x WHERE x.review_id = r.id),
                    latest.verdict,
                    f.id,
                    f.viewed,
                    f.patch
             FROM reviews r
             JOIN rounds latest ON latest.review_id = r.id
              AND latest.number = (SELECT MAX(number) FROM rounds y WHERE y.review_id = r.id)
             LEFT JOIN round_files f ON f.round_id = latest.id
             WHERE (?1 != 0 OR (r.closed_at IS NULL AND latest.verdict IS DISTINCT FROM 'approved'))
             ORDER BY r.updated_at DESC, r.id DESC, f.position ASC",
        )?;
        let mut rows = statement.query([include_done])?;
        let mut reviews: Vec<ReviewSummary> = Vec::new();
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            if reviews.last().is_none_or(|last| last.id != id) {
                let title: String = row.get(1)?;
                let repo_root: String = row.get(2)?;
                let agent: Option<String> = row.get(3)?;
                let updated_at: i64 = row.get(4)?;
                let closed_at: Option<i64> = row.get(5)?;
                let rounds: i64 = row.get(6)?;
                let verdict: Option<String> = row.get(7)?;
                let parsed_verdict = Verdict::parse(verdict)?;
                let status = Status::derive(closed_at, parsed_verdict);
                reviews.push(ReviewSummary {
                    id,
                    title,
                    repo_root,
                    agent,
                    status,
                    rounds,
                    files: 0,
                    viewed_files: 0,
                    added_lines: 0,
                    removed_lines: 0,
                    updated_at,
                });
            }
            if let Some(summary) = reviews.last_mut()
                && row.get::<_, Option<i64>>(8)?.is_some()
            {
                summary.files += 1;
                if row.get::<_, i64>(9)? != 0 {
                    summary.viewed_files += 1;
                }
                if let Some(patch) = row.get_ref(10)?.as_str_or_null()? {
                    let (added, removed) = snapshot::patch_line_stats(patch);
                    summary.added_lines += added as i64;
                    summary.removed_lines += removed as i64;
                }
            }
        }
        Ok(reviews)
    }

    /// A fast, read-only revision token that changes whenever review data in
    /// the database changes, allowing background pollers to skip full reloads
    /// when idle.
    pub fn revision(&self) -> Result<String> {
        let data_version: i64 = self
            .conn
            .query_row("PRAGMA data_version", [], |row| row.get(0))?;
        let evidence_sql = if has_table(&self.conn, "evidence")? {
            "(SELECT COUNT(*) || ':' || COALESCE(MAX(id), 0) FROM evidence)"
        } else {
            "'0:0'"
        };
        let sql = format!(
            "SELECT
                (SELECT COUNT(*) || ':' || COALESCE(MAX(id), 0) || ':' || COALESCE(MAX(updated_at), 0) || ':' || COUNT(closed_at) FROM reviews),
                (SELECT COUNT(*) || ':' || COALESCE(MAX(id), 0) || ':' || COUNT(verdict) || ':' || COALESCE(MAX(verdict_at), 0) FROM rounds),
                (SELECT COUNT(*) || ':' || COALESCE(MAX(id), 0) FROM comments),
                (SELECT COALESCE(SUM(viewed), 0) || ':' || COALESCE(SUM(CASE WHEN viewed != 0 THEN id ELSE 0 END), 0) FROM round_files),
                {evidence_sql}"
        );
        let (reviews, rounds, comments, viewed, evidence): (
            String,
            String,
            String,
            String,
            String,
        ) = self.conn.query_row(&sql, [], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?;
        Ok(format!(
            "{data_version}|{reviews}|{rounds}|{comments}|{viewed}|{evidence}"
        ))
    }

    /// A round loaded purely from SQLite without inspecting the live working
    /// tree. Used for interdiffs, exports, and historical lookups.
    pub fn round_stored(&self, review_id: i64, number: Option<i64>) -> Result<Round> {
        self.load_round(review_id, number, false)
    }

    /// Compare `target_round` (or the latest round when `None`) against the last
    /// reviewed/decided round before it, falling back to the immediately preceding
    /// round if none was decided yet. Reads only stored rounds without invoking Git.
    pub fn interdiff_since_last_reviewed(
        &self,
        review_id: i64,
        target_round: Option<i64>,
    ) -> Result<crate::interdiff::Comparison> {
        let review = self.review(review_id)?;
        let to = match target_round {
            Some(number) => {
                if !review.rounds.iter().any(|round| round.number == number) {
                    return Err(format!("Review #{review_id} has no round {number}").into());
                }
                number
            }
            None => review.latest()?.number,
        };
        let baseline = crate::interdiff::default_baseline(&review.rounds, to)
            .ok_or_else(|| format!("Round {to} has no earlier round."))?;
        let earlier = self.round_stored(review_id, Some(baseline.round))?;
        let later = self.round_stored(review_id, Some(to))?;
        Ok(crate::interdiff::compare(&earlier, &later, baseline.reason))
    }

    /// Compare two explicit stored rounds (`earlier < later`) without invoking Git.
    pub fn interdiff_between(
        &self,
        review_id: i64,
        earlier: i64,
        later: i64,
    ) -> Result<crate::interdiff::Comparison> {
        if earlier < 1 || earlier >= later {
            return Err(format!(
                "Interdiff baseline round {earlier} must be at least 1 and before round {later}."
            )
            .into());
        }
        let earlier_round = self.round_stored(review_id, Some(earlier))?;
        let later_round = self.round_stored(review_id, Some(later))?;
        Ok(crate::interdiff::compare(
            &earlier_round,
            &later_round,
            crate::interdiff::BaselineReason::Explicit,
        ))
    }

    /// A round with its files and comments; the latest round when `number` is `None`.
    pub fn round(&self, review_id: i64, number: Option<i64>) -> Result<Round> {
        self.load_round(review_id, number, true)
    }

    fn load_round(
        &self,
        review_id: i64,
        number: Option<i64>,
        check_live_snapshot: bool,
    ) -> Result<Round> {
        let review = self.review(review_id)?;
        let latest = review.latest()?;
        let info = match number {
            None => latest.clone(),
            Some(number) => review
                .rounds
                .iter()
                .find(|round| round.number == number)
                .cloned()
                .ok_or_else(|| format!("Review #{review_id} has no round {number}"))?,
        };
        let files = load_files(&self.conn, info.id)?;
        let comments = load_comments(&self.conn, info.id)?;
        let evidence = load_evidence(
            &self.conn,
            info.id,
            Some(latest.id),
            info.snapshot_digest.as_deref(),
        )?;
        let should_check_live = check_live_snapshot
            && info.number == latest.number
            && review.status == Status::NeedsReview
            && info.verdict.is_none()
            && Path::new(&review.repo_root).exists();
        let current_snapshot_digest = if should_check_live {
            current_snapshot_digest(&review.repo_root, &info, &files)
                .ok()
                .flatten()
        } else {
            None
        };
        let attention = attention_signals(
            &info,
            &files,
            &comments,
            &evidence,
            should_check_live,
            current_snapshot_digest.as_deref(),
        );
        Ok(Round {
            info,
            files,
            comments,
            evidence,
            current_snapshot_digest,
            attention,
        })
    }

    /// Record agent-reported evidence. It is always unverified, regardless
    /// of the claimed provenance or result; only a future trusted integration
    /// may create verified evidence.
    pub fn add_agent_evidence(
        &mut self,
        review_id: i64,
        round: i64,
        evidence: &NewEvidence,
    ) -> Result<i64> {
        let digest = nonempty_evidence(evidence.digest, "digest")?;
        let provider = nonempty_evidence(evidence.provider, "provider")?;
        let check_name = nonempty_evidence(evidence.check_name, "check")?;
        let result = nonempty_evidence(evidence.result, "result")?;
        if evidence.started_at < 0 || evidence.finished_at < evidence.started_at {
            return Err("Evidence times must be non-negative and finish after they start.".into());
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let review = load_review(&tx, review_id)?;
        let round = round_on_screen(&review, round)?;
        tx.execute(
            "INSERT INTO evidence (round_id, digest, provider, check_name, result, started_at, finished_at, provenance, run_id, verified)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'agent_reported', ?8, 0)",
            params![round.id, digest, provider, check_name, result, evidence.started_at, evidence.finished_at, evidence.run_id],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(id)
    }

    /// Record a GitHub Actions workflow run bound strictly to the round's exact
    /// commit SHA (`head`) and `snapshot_digest`. Always stores `verified = 0`
    /// because offline JSON imports are not cryptographically attested.
    pub fn add_github_actions_evidence(
        &mut self,
        review_id: i64,
        round: i64,
        expected_digest: &str,
        run: &crate::github_actions::ImportedRun,
    ) -> Result<i64> {
        let digest = nonempty_evidence(expected_digest, "digest")?;
        let run_sha =
            crate::github_actions::normalize_sha(&run.head_sha, "GitHub Actions head_sha")?;
        let check_name = nonempty_evidence(&run.check_name, "check")?;
        let result = nonempty_evidence(&run.result, "result")?;
        let run_id = nonempty_evidence(&run.run_id, "run_id")?;
        if run.started_at < 0 || run.finished_at < run.started_at {
            return Err("Evidence times must be non-negative and finish after they start.".into());
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let review = load_review(&tx, review_id)?;
        let round_info = round_on_screen(&review, round)?;
        let Some(round_head) = round_info.head.as_deref() else {
            return Err(format!(
                "Round {} of review #{review_id} has no recorded commit SHA; cannot bind GitHub Actions run.",
                round_info.number
            )
            .into());
        };
        let round_sha = crate::github_actions::normalize_sha(round_head, "Round head commit SHA")?;
        if run_sha != round_sha {
            return Err(format!(
                "GitHub Actions run commit ({run_sha}) does not match round {} commit ({round_sha}).",
                round_info.number
            )
            .into());
        }
        let Some(round_digest) = round_info.snapshot_digest.as_deref() else {
            return Err(format!(
                "Round {} of review #{review_id} has no snapshot digest; cannot bind GitHub Actions run.",
                round_info.number
            )
            .into());
        };
        if digest != round_digest {
            return Err(format!(
                "Provided snapshot digest ({digest}) does not match round {} digest ({round_digest}).",
                round_info.number
            )
            .into());
        }
        tx.execute(
            "INSERT INTO evidence (round_id, digest, provider, check_name, result, started_at, finished_at, provenance, run_id, verified)
             VALUES (?1, ?2, 'github_actions', ?3, ?4, ?5, ?6, 'github_actions', ?7, 0)",
            params![round_info.id, digest, check_name, result, run.started_at, run.finished_at, run_id],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(id)
    }

    /// Comment on round `round`, which must still be the latest and undecided.
    /// Returns the comment ID.
    pub fn add_comment(&mut self, review_id: i64, round: i64, comment: &NewComment) -> Result<i64> {
        let body = comment.body.trim();
        if body.is_empty() {
            return Err("A comment needs some text.".into());
        }
        if body.chars().count() > MAX_COMMENT {
            return Err(format!("Comments are limited to {MAX_COMMENT} characters.").into());
        }
        let now = now()?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let review = load_review(&tx, review_id)?;
        let round = round_on_screen(&review, round)?;
        undecided(review_id, round)?;
        if comment.end_line.is_some() && comment.line.is_none() {
            return Err("An end line requires a starting --line or --old-line.".into());
        }
        let mut end_line = None;
        if let Some(path) = comment.path {
            let files = load_files(&tx, round.id)?;
            let file = files
                .iter()
                .find(|file| file.file.path == path)
                .ok_or_else(|| {
                    format!(
                        "{path} is not part of round {} of review #{review_id}.",
                        round.number
                    )
                })?;
            if let Some((line, side)) = comment.line {
                let text = match side {
                    Side::New => file.file.after.as_deref(),
                    Side::Old => file.file.before.as_deref(),
                };
                let version = match side {
                    Side::New => "current",
                    Side::Old => "base",
                };
                let text = text.ok_or_else(|| {
                    format!("{path} has no readable {version} version to comment on by line. Leave a file comment instead.")
                })?;
                let count = text.lines().count() as i64;
                if line < 1 || line > count {
                    return Err(format!(
                        "Line {line} is outside the {version} version of {path}, which has {count} lines."
                    )
                    .into());
                }
                if let Some(end) = comment.end_line {
                    if end < line {
                        return Err(format!(
                            "End line {end} must be at or after start line {line}."
                        )
                        .into());
                    }
                    if end > count {
                        return Err(format!(
                            "End line {end} is outside the {version} version of {path}, which has {count} lines."
                        )
                        .into());
                    }
                    if end > line {
                        end_line = Some(end);
                    }
                }
            }
        } else if comment.line.is_some() {
            return Err("A line comment needs a file.".into());
        }
        let (line, side) = comment.line.map_or((None, None), |(line, side)| {
            (Some(line), Some(side.as_str()))
        });
        if has_column(&tx, "comments", "end_line")? {
            tx.execute(
                "INSERT INTO comments (round_id, path, line, end_line, side, body, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![round.id, comment.path, line, end_line, side, body, now],
            )?;
        } else {
            if end_line.is_some() {
                return Err("Multi-line range comments require schema version 6.".into());
            }
            tx.execute(
                "INSERT INTO comments (round_id, path, line, side, body, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![round.id, comment.path, line, side, body, now],
            )?;
        }
        let id = tx.last_insert_rowid();
        touch(&tx, review_id, now)?;
        tx.commit()?;
        Ok(id)
    }

    /// Decide round `round`, which must still be the latest. A decision is
    /// final: the agent acts on it as soon as it appears.
    pub fn set_verdict(
        &mut self,
        review_id: i64,
        round: i64,
        verdict: Verdict,
        note: Option<&str>,
    ) -> Result<()> {
        // Check live working-tree freshness before opening BEGIN IMMEDIATE so
        // Git capture never holds the SQLite write lock.
        let live_digest = if verdict == Verdict::Approved {
            let pre_review = load_review(&self.conn, review_id)?;
            let pre_round = round_on_screen(&pre_review, round)?;
            undecided(review_id, pre_round)?;
            let current = live_snapshot_digest(&pre_review.repo_root, &pre_round.base)?;
            if let (Some(expected), Some(current)) =
                (pre_round.snapshot_digest.as_deref(), current.as_deref())
                && expected != current
            {
                return Err(format!(
                    "The repository changed since round {} was captured. Read and submit the current snapshot before approving.",
                    pre_round.number
                )
                .into());
            }
            current
        } else {
            None
        };
        let now = now()?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        // A v1 round has all captured material but no digest column. Backfill
        // it before a verdict can bind approval to an exact snapshot.
        backfill_snapshot_digests(&tx)?;
        let review = load_review(&tx, review_id)?;
        let round = round_on_screen(&review, round)?;
        undecided(review_id, round)?;
        if verdict == Verdict::Approved
            && let Some(current) = live_digest.as_deref()
            && round.snapshot_digest.as_deref() != Some(current)
        {
            return Err(format!(
                "The repository changed since round {} was captured. Read and submit the current snapshot before approving.",
                round.number
            )
            .into());
        }
        let note = note.map(str::trim).filter(|note| !note.is_empty());
        if let Some(note) = note {
            tx.execute(
                "INSERT INTO comments (round_id, body, created_at) VALUES (?1, ?2, ?3)",
                params![round.id, note, now],
            )?;
        }
        if verdict == Verdict::ChangesRequested && load_comments(&tx, round.id)?.is_empty() {
            return Err(
                "Say what should change: add a comment or a note before requesting changes.".into(),
            );
        }
        // Compare-and-set: only an undecided round can take a decision.
        let changed = tx.execute(
            "UPDATE rounds SET verdict = ?1, verdict_at = ?2 WHERE id = ?3 AND verdict IS NULL",
            params![verdict.as_str(), now, round.id],
        )?;
        if changed != 1 {
            return Err(format!(
                "Round {} of review #{review_id} already has a decision.",
                round.number
            )
            .into());
        }
        crate::metrics::record_event(
            &tx,
            match verdict {
                Verdict::Approved => crate::metrics::Event::ReviewApproved,
                Verdict::ChangesRequested => crate::metrics::Event::ReviewChangesRequested,
            },
            now,
        )?;
        touch(&tx, review_id, now)?;
        tx.commit()?;
        Ok(())
    }

    /// Mark a file in round `round` (still the latest) as viewed or not.
    pub fn set_viewed(
        &mut self,
        review_id: i64,
        round: i64,
        path: &str,
        viewed: bool,
    ) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let review = load_review(&tx, review_id)?;
        let round = round_on_screen(&review, round)?;
        let changed = tx.execute(
            "UPDATE round_files SET viewed = ?1 WHERE round_id = ?2 AND path = ?3",
            params![viewed, round.id, path],
        )?;
        if changed == 0 {
            return Err(format!(
                "{path} is not part of round {} of review #{review_id}.",
                round.number
            )
            .into());
        }
        tx.commit()?;
        Ok(())
    }

    /// Remove a comment written by mistake, before the round is decided.
    pub fn delete_comment(&mut self, review_id: i64, round: i64, comment_id: i64) -> Result<()> {
        let now = now()?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let review = load_review(&tx, review_id)?;
        let round = round_on_screen(&review, round)?;
        undecided(review_id, round)?;
        let removed = tx.execute(
            "DELETE FROM comments WHERE id = ?1 AND round_id = ?2",
            params![comment_id, round.id],
        )?;
        if removed == 0 {
            return Err(format!(
                "Comment {comment_id} is not on round {} of review #{review_id}.",
                round.number
            )
            .into());
        }
        touch(&tx, review_id, now)?;
        tx.commit()?;
        Ok(())
    }

    pub fn close(&mut self, review_id: i64) -> Result<()> {
        let now = now()?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let existing: Option<Option<i64>> = tx
            .query_row(
                "SELECT closed_at FROM reviews WHERE id = ?1",
                [review_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(closed_at) = existing else {
            return Err(format!("Review #{review_id} does not exist.").into());
        };
        if closed_at.is_none() {
            tx.execute(
                "UPDATE reviews SET closed_at = ?1, updated_at = ?1 WHERE id = ?2 AND closed_at IS NULL",
                params![now, review_id],
            )?;
            crate::metrics::record_event(&tx, crate::metrics::Event::ReviewClosed, now)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn metrics_status(&self) -> Result<crate::metrics::Status> {
        crate::metrics::status(&self.conn)
    }

    pub fn enable_metrics(&mut self) -> Result<()> {
        crate::metrics::set_enabled(&self.conn, true, now()?)
    }

    pub fn disable_metrics(&mut self) -> Result<()> {
        crate::metrics::set_enabled(&self.conn, false, now()?)
    }

    pub fn delete_metrics(&mut self) -> Result<()> {
        crate::metrics::delete(&self.conn)
    }

    pub fn record_metric_failure(&mut self) -> Result<()> {
        crate::metrics::record_event(&self.conn, crate::metrics::Event::CommandFailed, now()?)
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Counts {
    reviews: i64,
    rounds: i64,
    files: i64,
    comments: i64,
    evidence: i64,
}

fn counts(conn: &Connection, id: Option<i64>) -> Result<Counts> {
    let where_review = id.map_or_else(|| "".to_owned(), |_| " WHERE review_id = ?1".to_owned());
    let review_count: i64 = match id {
        Some(id) => conn.query_row("SELECT COUNT(*) FROM reviews WHERE id = ?1", [id], |row| {
            row.get(0)
        })?,
        None => conn.query_row("SELECT COUNT(*) FROM reviews", [], |row| row.get(0))?,
    };
    let round_count = count_dependent(
        conn,
        &format!("SELECT COUNT(*) FROM rounds{where_review}"),
        id,
    )?;
    let file_count = count_dependent(
        conn,
        &format!(
            "SELECT COUNT(*) FROM round_files WHERE round_id IN (SELECT id FROM rounds{where_review})"
        ),
        id,
    )?;
    let comment_count = count_dependent(
        conn,
        &format!(
            "SELECT COUNT(*) FROM comments WHERE round_id IN (SELECT id FROM rounds{where_review})"
        ),
        id,
    )?;
    let evidence_count = count_dependent(
        conn,
        &format!(
            "SELECT COUNT(*) FROM evidence WHERE round_id IN (SELECT id FROM rounds{where_review})"
        ),
        id,
    )?;
    Ok(Counts {
        reviews: review_count,
        rounds: round_count,
        files: file_count,
        comments: comment_count,
        evidence: evidence_count,
    })
}

fn count_dependent(conn: &Connection, sql: &str, id: Option<i64>) -> Result<i64> {
    Ok(match id {
        Some(id) => conn.query_row(sql, [id], |row| row.get(0))?,
        None => conn.query_row(sql, [], |row| row.get(0))?,
    })
}

fn too_new(path: &Path, found: i64, current: i64) -> String {
    format!(
        "{} was written by a newer Review Desk (schema version {found}; this one understands {current}). Update Review Desk.",
        path.display()
    )
}

/// Copy the database before upgrading it, once per old version, so a failed or
/// regretted upgrade can be undone by hand.
fn back_up(conn: &Connection, path: &Path, version: i64) -> Result<()> {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".v{version}.backup"));
    let backup = PathBuf::from(name);
    if backup.exists() {
        return validate_backup(&backup, version);
    }
    prepare_private_database(&backup)?;
    let target = backup.to_str().ok_or("Database path is not UTF-8")?;
    match conn.execute("VACUUM INTO ?1", [target]) {
        Ok(_) => {
            secure_file_permissions(&backup)?;
            validate_backup(&backup, version)
        }
        // A failed VACUUM may leave a partial file. Only accept another
        // process's backup if it is a readable, complete database of this version.
        Err(error) if backup.exists() => validate_backup(&backup, version).map_err(|validation| {
            format!(
                "Could not back up {}: {error}; {validation}",
                path.display()
            )
            .into()
        }),
        Err(error) => Err(format!(
            "Could not back up {} before upgrading it: {error}",
            path.display()
        )
        .into()),
    }
}

fn validate_backup(path: &Path, version: i64) -> Result<()> {
    secure_file_permissions(path)?;
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let integrity: String = conn.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
    let found: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if integrity != "ok" || found != version {
        return Err(format!("{} is not a complete schema version {version} backup. Preserve it elsewhere and retry the upgrade.", path.display()).into());
    }
    Ok(())
}

#[cfg(unix)]
fn prepare_private_database(path: &Path) -> Result<()> {
    use std::fs::OpenOptions;
    use std::os::unix::fs::OpenOptionsExt;
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
    {
        Ok(_) => (),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
        Err(error) => return Err(error.into()),
    }
    secure_file_permissions(path)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        let sidecar = PathBuf::from(name);
        match fs::symlink_metadata(&sidecar) {
            Ok(_) => secure_file_permissions(&sidecar)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn prepare_private_database(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(unix)]
fn secure_file_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if !fs::symlink_metadata(path)?.file_type().is_file() {
        return Err(format!("Database path must be a regular file: {}", path.display()).into());
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(())
}

#[cfg(not(unix))]
fn secure_file_permissions(_path: &Path) -> Result<()> {
    Ok(())
}

/// The latest round, provided it is the round the reviewer was looking at.
///
/// An agent can submit a new round at any moment. Every reviewer write names
/// the round it is about, like an HTTP If-Match header, so a comment or a
/// decision meant for the round on screen can never land on one nobody read.
fn round_on_screen(review: &Review, expected: i64) -> Result<&RoundInfo> {
    if review.status == Status::Closed {
        return Err(format!("Review #{} is closed.", review.id).into());
    }
    let latest = review.latest()?;
    if expected > latest.number || expected < 1 {
        return Err(format!("Review #{} has no round {expected}.", review.id).into());
    }
    if latest.number != expected {
        return Err(format!(
            "Round {} of review #{} arrived while you were on round {expected}. Read round {} first.",
            latest.number, review.id, latest.number
        )
        .into());
    }
    Ok(latest)
}

/// A decided round is final: the agent acts on the decision as soon as it sees it.
fn undecided(review_id: i64, round: &RoundInfo) -> Result<()> {
    let Some(verdict) = round.verdict else {
        return Ok(());
    };
    let decision = match verdict {
        Verdict::Approved => "approved",
        Verdict::ChangesRequested => "sent back to the agent",
    };
    Err(format!(
        "Round {} of review #{review_id} was already {decision}, so it can't change now.",
        round.number
    )
    .into())
}

fn touch(conn: &Connection, review_id: i64, now: i64) -> Result<()> {
    conn.execute(
        "UPDATE reviews SET updated_at = ?1 WHERE id = ?2",
        params![now, review_id],
    )?;
    Ok(())
}

fn insert_round(
    conn: &Connection,
    review_id: i64,
    number: i64,
    summary: Option<&str>,
    session: Option<&str>,
    snapshot: &Snapshot,
    now: i64,
) -> Result<()> {
    conn.execute(
        "INSERT INTO rounds (review_id, number, summary, base, head, branch, submitted_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            review_id,
            number,
            summary.map(str::trim).filter(|summary| !summary.is_empty()),
            snapshot.base,
            snapshot.head,
            snapshot.branch,
            now
        ],
    )?;
    let round_id = conn.last_insert_rowid();
    // Only written when known, so stores opened at an older schema version
    // (the migration tests) keep working without the column.
    if let Some(session) = session {
        conn.execute(
            "UPDATE rounds SET session = ?1 WHERE id = ?2",
            params![session, round_id],
        )?;
    }
    if has_column(conn, "rounds", "snapshot_digest")? {
        conn.execute(
            "UPDATE rounds SET snapshot_digest = ?1 WHERE id = ?2",
            params![snapshot.digest()?, round_id],
        )?;
    }
    let mut statement = conn.prepare(
        "INSERT INTO round_files (round_id, position, path, previous_path, change, patch, notice, before, after)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )?;
    for (position, file) in snapshot.files.iter().enumerate() {
        statement.execute(params![
            round_id,
            position as i64,
            file.path,
            file.previous_path,
            file.change.as_str(),
            file.patch,
            file.notice,
            file.before,
            file.after
        ])?;
    }
    Ok(())
}

fn has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let mut statement = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    Ok(statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .iter()
        .any(|name| name == column))
}

/// Older databases have all of the captured material, but not its digest.
/// Fill it from that material before any caller can approve a round.
fn backfill_snapshot_digests(conn: &Connection) -> Result<()> {
    if !has_column(conn, "rounds", "snapshot_digest")? {
        return Ok(());
    }
    let mut statement = conn.prepare(
        "SELECT r.id, v.repo_root, r.branch, r.head, r.base
         FROM rounds r JOIN reviews v ON v.id = r.review_id
         WHERE r.snapshot_digest IS NULL",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, root, branch, head, base) in rows {
        let files = load_files(conn, id)?
            .into_iter()
            .map(|file| file.file)
            .collect();
        let snapshot = crate::snapshot::Snapshot {
            root,
            branch,
            head,
            base,
            files,
        };
        conn.execute(
            "UPDATE rounds SET snapshot_digest = ?1 WHERE id = ?2",
            params![snapshot.digest()?, id],
        )?;
    }
    Ok(())
}

fn live_snapshot_digest(root: &str, base: &str) -> Result<Option<String>> {
    let path = Path::new(root);
    if !path.exists() {
        return Ok(None);
    }
    Ok(Some(snapshot::capture(path, base)?.digest()?))
}

fn current_snapshot_digest(
    root: &str,
    info: &RoundInfo,
    files: &[RoundFile],
) -> Result<Option<String>> {
    let path = Path::new(root);
    if !path.exists() {
        return Ok(None);
    }
    if let Some(digest) = info.snapshot_digest.as_deref() {
        let stored: Vec<&FileChange> = files.iter().map(|file| &file.file).collect();
        if snapshot::working_tree_matches_round(
            path,
            &info.base,
            info.head.as_deref(),
            info.branch.as_deref(),
            &stored,
        )
        .unwrap_or(false)
        {
            return Ok(Some(digest.to_owned()));
        }
    }
    live_snapshot_digest(root, &info.base)
}

fn load_review(conn: &Connection, id: i64) -> Result<Review> {
    type Row = (
        String,
        Option<String>,
        String,
        String,
        Option<String>,
        i64,
        i64,
        Option<i64>,
    );
    let row: Option<Row> = conn
        .query_row(
            "SELECT title, request, look_for, repo_root, agent, created_at, updated_at, closed_at
             FROM reviews WHERE id = ?1",
            [id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            },
        )
        .optional()?;
    let (title, request, look_for, repo_root, agent, created_at, updated_at, closed_at) =
        row.ok_or_else(|| format!("Review #{id} does not exist."))?;
    let rounds = load_rounds(conn, id)?;
    let status = Status::derive(closed_at, rounds.last().and_then(|round| round.verdict));
    Ok(Review {
        id,
        title,
        request,
        look_for: serde_json::from_str(&look_for)?,
        repo_root,
        agent,
        created_at,
        updated_at,
        closed_at,
        status,
        rounds,
    })
}

fn load_rounds(conn: &Connection, review_id: i64) -> Result<Vec<RoundInfo>> {
    let digest = if has_column(conn, "rounds", "snapshot_digest")? {
        "r.snapshot_digest"
    } else {
        "NULL"
    };
    let mut statement = conn.prepare(&format!(
        "SELECT r.id, r.number, r.summary, r.base, r.head, r.branch, r.verdict, r.verdict_at,
                    r.submitted_at, (SELECT COUNT(*) FROM round_files f WHERE f.round_id = r.id),
                    {digest}
             FROM rounds r WHERE r.review_id = ?1 ORDER BY r.number"
    ))?;
    let rows = statement.query_map([review_id], |row| {
        Ok((
            (
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ),
            (
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
                row.get(10)?,
            ),
        ))
    })?;
    let mut rounds = Vec::new();
    for row in rows {
        let (
            (id, number, summary, base, head),
            (branch, verdict, verdict_at, submitted_at, file_count, snapshot_digest),
        ) = row?;
        rounds.push(RoundInfo {
            id,
            number,
            summary,
            base,
            head,
            branch,
            verdict: Verdict::parse(verdict)?,
            verdict_at,
            submitted_at,
            file_count,
            snapshot_digest,
        });
    }
    Ok(rounds)
}

fn load_files(conn: &Connection, round_id: i64) -> Result<Vec<RoundFile>> {
    let mut statement = conn.prepare(
        "SELECT path, previous_path, change, patch, notice, before, after, viewed
         FROM round_files WHERE round_id = ?1 ORDER BY position",
    )?;
    let rows = statement.query_map([round_id], |row| {
        Ok((
            (
                row.get(0)?,
                row.get(1)?,
                row.get::<_, String>(2)?,
                row.get(3)?,
            ),
            (row.get(4)?, row.get(5)?, row.get(6)?, row.get(7)?),
        ))
    })?;
    let mut files = Vec::new();
    for row in rows {
        let ((path, previous_path, change, patch), (notice, before, after, viewed)) = row?;
        files.push(RoundFile {
            file: FileChange {
                path,
                previous_path,
                change: Change::parse(&change)
                    .ok_or_else(|| format!("Unknown change type {change:?} in database"))?,
                patch,
                notice,
                before,
                after,
            },
            viewed,
        });
    }
    Ok(files)
}

fn load_comments(conn: &Connection, round_id: i64) -> Result<Vec<Comment>> {
    let end_line = if has_column(conn, "comments", "end_line")? {
        "end_line"
    } else {
        "NULL"
    };
    let mut statement = conn.prepare(&format!(
        "SELECT id, path, line, {end_line}, side, body, created_at FROM comments
         WHERE round_id = ?1 ORDER BY id"
    ))?;
    let rows = statement.query_map([round_id], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
            row.get(5)?,
            row.get(6)?,
        ))
    })?;
    let mut comments = Vec::new();
    for row in rows {
        let (id, path, line, end_line, side, body, created_at) = row?;
        comments.push(Comment {
            id,
            path,
            line,
            end_line,
            side: Side::parse(side)?,
            body,
            created_at,
        });
    }
    Ok(comments)
}

fn load_evidence(
    conn: &Connection,
    round_id: i64,
    latest_round_id: Option<i64>,
    snapshot_digest: Option<&str>,
) -> Result<Vec<Evidence>> {
    if !has_table(conn, "evidence")? {
        return Ok(Vec::new());
    }
    let mut statement = conn.prepare(
        "SELECT id, digest, provider, check_name, result, started_at, finished_at,
                provenance, run_id, verified
         FROM evidence WHERE round_id = ?1 ORDER BY id",
    )?;
    let rows = statement.query_map([round_id], |row| {
        Ok((
            row.get(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, i64>(5)?,
            row.get::<_, i64>(6)?,
            row.get::<_, String>(7)?,
            row.get::<_, Option<String>>(8)?,
            row.get::<_, i64>(9)? != 0,
        ))
    })?;
    rows.map(|row| {
        let (
            id,
            digest,
            provider,
            check_name,
            result,
            started_at,
            finished_at,
            provenance,
            run_id,
            verified,
        ) = row?;
        Ok(Evidence {
            id,
            stale: latest_round_id != Some(round_id) || snapshot_digest != Some(digest.as_str()),
            digest,
            provider,
            check_name,
            result,
            started_at,
            finished_at,
            provenance: EvidenceProvenance::parse(provenance)?,
            run_id,
            verified,
        })
    })
    .collect()
}

fn attention_signals(
    info: &RoundInfo,
    files: &[RoundFile],
    comments: &[Comment],
    evidence: &[Evidence],
    check_live_snapshot: bool,
    current_snapshot_digest: Option<&str>,
) -> Vec<AttentionSignal> {
    let mut signals = Vec::new();
    let mut add = |code: &str, level: AttentionLevel, title: String, detail: String| {
        signals.push(AttentionSignal {
            code: code.into(),
            level,
            title,
            detail,
            advisory: true,
        });
    };

    if check_live_snapshot
        && info.verdict.is_none()
        && let Some(captured) = info.snapshot_digest.as_deref()
    {
        match current_snapshot_digest {
            Some(current) if current != captured => add(
                "snapshot_changed",
                AttentionLevel::High,
                "Snapshot changed since capture".into(),
                "The current working tree differs from the snapshot shown in this round; inspect the latest round before deciding.".into(),
            ),
            None => add(
                "snapshot_unavailable",
                AttentionLevel::Caution,
                "Current snapshot unavailable".into(),
                "The repository could not be re-captured, so the current working tree cannot be compared here.".into(),
            ),
            _ => {}
        }
    }

    let unviewed = files.iter().filter(|file| !file.viewed).count();
    if unviewed > 0 {
        add(
            "unviewed_files",
            AttentionLevel::Caution,
            "Files remain unmarked as viewed".into(),
            format!(
                "{unviewed} of {} captured files are not marked viewed; this is a review-progress cue, not proof that they were not inspected.",
                files.len()
            ),
        );
    }

    let omitted: Vec<&str> = files
        .iter()
        .filter(|file| is_diff_omitted(&file.file))
        .map(|file| file.file.path.as_str())
        .collect();
    if !omitted.is_empty() {
        let preview = if omitted.len() <= 3 {
            omitted.join(", ")
        } else {
            format!(
                "{}, and {} more",
                omitted[..3].join(", "),
                omitted.len() - 3
            )
        };
        add(
            "omitted_file_diffs",
            AttentionLevel::Caution,
            if omitted.len() == 1 {
                "1 file has an omitted or truncated diff".into()
            } else {
                format!("{} files have omitted or truncated diffs", omitted.len())
            },
            format!(
                "{preview} could not be diffed as text (binary, over the 512 KiB limit, symlink, or submodule). Inspect them directly in the repository before approving."
            ),
        );
    }

    let stale = evidence.iter().filter(|item| item.stale).count();
    if stale > 0 {
        add(
            "stale_evidence",
            AttentionLevel::High,
            "Evidence is stale".into(),
            format!("{stale} check record(s) do not match this round's current snapshot or round."),
        );
    }

    let unverified = evidence.iter().filter(|item| !item.verified).count();
    if unverified > 0 {
        add(
            "unverified_evidence",
            AttentionLevel::Caution,
            "Evidence is unverified".into(),
            format!(
                "{unverified} check record(s) are marked unverified; reported results still need human interpretation."
            ),
        );
    }

    let reported_failures = evidence
        .iter()
        .filter(|item| crate::github_actions::is_failure_result(&item.result))
        .count();
    if reported_failures > 0 {
        add(
            "reported_check_failure",
            AttentionLevel::High,
            "A check reported a failure".into(),
            format!(
                "{reported_failures} recorded check result(s) look unsuccessful; verify the check and its scope."
            ),
        );
    }

    if evidence.is_empty() {
        add(
            "no_evidence",
            AttentionLevel::Info,
            "No check evidence recorded".into(),
            "No checks are attached to this round; absence of evidence is not evidence that checks failed or passed.".into(),
        );
    }

    if info.verdict.is_none() && comments.is_empty() && !files.is_empty() {
        add(
            "no_reviewer_notes",
            AttentionLevel::Info,
            "No reviewer notes yet".into(),
            "The round has no comments or decision; use the diff and evidence to form your own review judgment.".into(),
        );
    }

    signals
}

fn is_diff_omitted(file: &FileChange) -> bool {
    file.patch.is_none()
        && ((file.change != Change::Added && file.before.is_none())
            || (file.change != Change::Deleted && file.after.is_none()))
}

fn has_table(conn: &Connection, table: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [table],
        |row| row.get(0),
    )?)
}

fn nonempty_evidence<'a>(value: &'a str, label: &str) -> Result<&'a str> {
    let value = value.trim();
    if value.is_empty() {
        Err(format!("Evidence {label} must not be empty.").into())
    } else if value.chars().count() > 1_000 {
        Err(format!("Evidence {label} is limited to 1,000 characters.").into())
    } else {
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::resolve_default_path;
    use std::path::PathBuf;

    #[test]
    fn export_keeps_snapshot_when_another_connection_deletes_review() {
        use super::*;
        let path =
            std::env::temp_dir().join(format!("rd-export-snapshot-{}.db", std::process::id()));
        let mut store = Store::open(&path).unwrap();
        let snapshot = Snapshot {
            root: "/missing".into(),
            branch: None,
            head: None,
            base: "base".into(),
            files: vec![],
        };
        let id = store
            .create_review(
                &NewReview {
                    title: "snapshot",
                    request: None,
                    look_for: &[],
                    agent: None,
                    summary: None,
                    session: None,
                },
                &snapshot,
            )
            .unwrap();
        let mut writer = Store::open(&path).unwrap();
        let exported = store
            .export_review_after_read(id, || {
                writer.delete_review(id).unwrap();
            })
            .unwrap();
        assert_eq!(exported.rounds.len(), 1);
        assert_eq!(exported.review.title, "snapshot");
        assert!(store.review(id).is_err());
        drop(writer);
        drop(store);
        std::fs::remove_file(path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn database_files_are_private_to_the_owner() {
        use super::Store;
        use std::fs;
        use std::os::unix::fs::PermissionsExt;

        let path = std::env::temp_dir().join(format!(
            "review-desk-permissions-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _store = Store::open(&path).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        drop(_store);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn explicit_database_override_wins_without_platform_directories() {
        let path = PathBuf::from("custom/reviews.db");
        assert_eq!(
            resolve_default_path(Some(path.clone()), None, None, None, false, true).unwrap(),
            path
        );
    }

    #[test]
    fn windows_default_uses_local_app_data() {
        // This tests the Windows branch of the resolver on every host. Native
        // Windows execution is still required to validate the target cfg and
        // the value supplied by the Windows environment.
        let local_app_data = PathBuf::from(r"C:\Users\Reviewer\AppData\Local");
        assert_eq!(
            resolve_default_path(None, None, None, Some(local_app_data.clone()), false, true,)
                .unwrap(),
            local_app_data.join("Review Desk/reviews.db")
        );
    }

    #[test]
    fn macos_default_keeps_application_support_location() {
        assert_eq!(
            resolve_default_path(
                None,
                Some(PathBuf::from("/Users/reviewer")),
                None,
                None,
                true,
                false,
            )
            .unwrap(),
            PathBuf::from("/Users/reviewer/Library/Application Support/Review Desk/reviews.db")
        );
    }

    #[test]
    fn default_resolution_fails_without_usable_user_directory() {
        let error = resolve_default_path(None, None, None, None, false, true).unwrap_err();
        assert!(error.to_string().contains("LOCALAPPDATA"));

        let error =
            resolve_default_path(None, None, None, Some(PathBuf::new()), false, true).unwrap_err();
        assert!(error.to_string().contains("LOCALAPPDATA"));

        let error = resolve_default_path(None, None, None, None, true, false).unwrap_err();
        assert!(error.to_string().contains("HOME"));
    }
}
