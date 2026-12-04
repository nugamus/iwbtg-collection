//! Server-owned port status and fidelity (#62; docs/format/game-metadata.md, Server-owned).
//!
//! The catalog on disk is the package half. The status and its fidelity proof live here, in the
//! database, and [`overlay`] joins them into `/catalog.json` at request time, so a republish
//! replaces an entry without erasing them. A game with no row has neither field: absent means
//! unknown, never a default.

use serde_json::{Value, json};
use sqlx::SqlitePool;

/// The status values the lifecycle uses; there is no fourth (the amber Unranked marks a run).
pub const STATUSES: [&str; 3] = ["beta", "ranked", "loved"];

/// The fidelity states.
pub const FIDELITY_STATES: [&str; 2] = ["proven", "unproven"];

/// One `port_status` row.
#[derive(sqlx::FromRow)]
pub struct StatusRow {
    pub package_id: String,
    pub status: String,
    pub fidelity_state: Option<String>,
    pub trace_cases: Option<i64>,
    pub verified_clears: Option<i64>,
    pub fidelity_checked_at: Option<String>,
}

/// Adds the server half to every catalog entry that has a stored row:
/// `port_status` and `fidelity` (#62), and the claimed creator's `description` and
/// `reuse_locked` (#74).
///
/// The caller parsed the package half from disk; this only reads the server half. A database
/// error leaves the package half untouched: a static catalog and an unmigrated test pool must
/// both keep serving.
pub async fn overlay(pool: &SqlitePool, catalog: &mut Value) {
    let Some(files) = catalog.get_mut("files").and_then(Value::as_array_mut) else {
        return;
    };
    let rows: Vec<StatusRow> = match sqlx::query_as(
        "SELECT package_id, status, fidelity_state, trace_cases, verified_clears,
                fidelity_checked_at
         FROM port_status",
    )
    .fetch_all(pool)
    .await
    {
        Ok(rows) => rows,
        Err(error) => {
            tracing::warn!(%error, "catalog overlay: port status unavailable");
            Vec::new()
        }
    };
    let pages: Vec<(String, String, i64)> =
        match sqlx::query_as("SELECT package_id, description, reuse_locked FROM game_pages")
            .fetch_all(pool)
            .await
        {
            Ok(pages) => pages,
            Err(error) => {
                tracing::warn!(%error, "catalog overlay: game pages unavailable");
                Vec::new()
            }
        };
    for entry in files {
        let Some(id) = entry.get("id").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        if let Some(row) = rows.iter().find(|row| row.package_id == id) {
            entry["port_status"] = json!(row.status);
            if let Some(state) = &row.fidelity_state {
                let mut fidelity = json!({ "state": state });
                if let Some(trace_cases) = row.trace_cases {
                    fidelity["trace_cases"] = json!(trace_cases);
                }
                if let Some(verified_clears) = row.verified_clears {
                    fidelity["verified_clears"] = json!(verified_clears);
                }
                if let Some(checked_at) = &row.fidelity_checked_at {
                    fidelity["checked_at"] = json!(checked_at);
                }
                entry["fidelity"] = fidelity;
            }
        }
        if let Some((_, description, reuse_locked)) = pages
            .iter()
            .find(|(package_id, _, _)| package_id.as_str() == id.as_str())
        {
            entry["description"] = json!(description);
            entry["reuse_locked"] = json!(*reuse_locked != 0);
        }
    }
}

/// One game's stored status, if it has one.
pub async fn get(pool: &SqlitePool, package_id: &str) -> Result<Option<StatusRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT package_id, status, fidelity_state, trace_cases, verified_clears,
                fidelity_checked_at
         FROM port_status WHERE package_id = ?1",
    )
    .bind(package_id)
    .fetch_optional(pool)
    .await
}

/// Sets or replaces one game's status and fidelity, recording the admin and the time.
///
/// `fidelity` is `None` to store no proof (the field then stays absent from the catalog).
pub async fn set(
    pool: &SqlitePool,
    package_id: &str,
    status: &str,
    fidelity: Option<(&str, Option<i64>, Option<i64>)>,
    set_by: i64,
) -> Result<(), sqlx::Error> {
    let (state, trace_cases, verified_clears) = match fidelity {
        Some((state, trace_cases, verified_clears)) => (Some(state), trace_cases, verified_clears),
        None => (None, None, None),
    };
    sqlx::query(
        "INSERT INTO port_status
             (package_id, status, fidelity_state, trace_cases, verified_clears,
              fidelity_checked_at, set_by, set_at)
         VALUES (?1, ?2, ?3, ?4, ?5,
                 CASE WHEN ?3 IS NULL THEN NULL ELSE strftime('%Y-%m-%dT%H:%M:%fZ', 'now') END,
                 ?6, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
         ON CONFLICT (package_id) DO UPDATE SET
             status = excluded.status,
             fidelity_state = excluded.fidelity_state,
             trace_cases = excluded.trace_cases,
             verified_clears = excluded.verified_clears,
             fidelity_checked_at = excluded.fidelity_checked_at,
             set_by = excluded.set_by,
             set_at = excluded.set_at",
    )
    .bind(package_id)
    .bind(status)
    .bind(state)
    .bind(trace_cases)
    .bind(verified_clears)
    .bind(set_by)
    .execute(pool)
    .await?;
    Ok(())
}
