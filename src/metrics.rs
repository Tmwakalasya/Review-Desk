//! Opt-in, local-only product metrics. There is deliberately no network path.
//! Events are fixed metadata and never contain review or repository content.
use crate::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::time::{SystemTime, UNIX_EPOCH};

pub const RETENTION_DAYS: i64 = 90;

#[derive(Debug, Clone, Copy)]
pub enum Event {
    ReviewStarted,
    RoundSubmitted,
    ReviewApproved,
    ReviewChangesRequested,
    ReviewClosed,
    CommandFailed,
}

impl Event {
    fn as_str(self) -> &'static str {
        match self {
            Self::ReviewStarted => "review_started",
            Self::RoundSubmitted => "round_submitted",
            Self::ReviewApproved => "review_approved",
            Self::ReviewChangesRequested => "review_changes_requested",
            Self::ReviewClosed => "review_closed",
            Self::CommandFailed => "command_failed",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Status {
    pub enabled: bool,
    pub event_count: i64,
    pub oldest_event_at: Option<i64>,
    pub retention_days: i64,
}

pub fn record_activation(conn: &Connection, occurred_at: i64) -> Result<()> {
    if !enabled(conn)? {
        return Ok(());
    }
    let exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM metrics_events WHERE event = 'activation')",
        [],
        |row| row.get(0),
    )?;
    if !exists {
        insert(conn, "activation", occurred_at)?;
    }
    prune(conn, occurred_at)
}

pub fn record_event(conn: &Connection, event: Event, occurred_at: i64) -> Result<()> {
    if !enabled(conn)? {
        return Ok(());
    }
    insert(conn, event.as_str(), occurred_at)?;
    prune(conn, occurred_at)
}

pub fn status(conn: &Connection) -> Result<Status> {
    let cutoff = retention_cutoff(current_time()?);
    let enabled = enabled(conn)?;
    let (event_count, oldest_event_at) = conn.query_row(
        "SELECT COUNT(*), MIN(occurred_at) FROM metrics_events WHERE occurred_at >= ?1",
        [cutoff],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(Status {
        enabled,
        event_count,
        oldest_event_at,
        retention_days: RETENTION_DAYS,
    })
}

pub fn set_enabled(conn: &Connection, value: bool, updated_at: i64) -> Result<()> {
    prune(conn, updated_at)?;
    conn.execute(
        "UPDATE metrics_settings SET enabled = ?1, updated_at = ?2 WHERE id = 1",
        params![value, updated_at],
    )?;
    Ok(())
}

fn current_time() -> Result<i64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64)
}

pub fn delete(conn: &Connection) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM metrics_events", [])?;
    tx.execute(
        "UPDATE metrics_settings SET enabled = 0, updated_at = 0 WHERE id = 1",
        [],
    )?;
    tx.commit()?;
    Ok(())
}

fn enabled(conn: &Connection) -> Result<bool> {
    let present: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'metrics_settings')",
        [],
        |row| row.get(0),
    )?;
    if !present {
        return Ok(false);
    }
    Ok(conn
        .query_row(
            "SELECT enabled FROM metrics_settings WHERE id = 1",
            [],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .unwrap_or(0)
        != 0)
}

fn insert(conn: &Connection, event: &str, occurred_at: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO metrics_events (event, occurred_at, app_version, platform) VALUES (?1, ?2, ?3, ?4)",
        params![event, occurred_at, env!("CARGO_PKG_VERSION"), platform()],
    )?;
    Ok(())
}

fn retention_cutoff(now: i64) -> i64 {
    now.saturating_sub(RETENTION_DAYS * 24 * 60 * 60)
}

fn prune(conn: &Connection, now: i64) -> Result<()> {
    let cutoff = retention_cutoff(now);
    conn.execute(
        "DELETE FROM metrics_events WHERE occurred_at < ?1",
        [cutoff],
    )?;
    Ok(())
}

fn platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "other"
    }
}
