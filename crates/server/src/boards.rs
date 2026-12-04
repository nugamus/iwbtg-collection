//! Leaderboard reads (#57; docs/ARCHITECTURE.md, Server).
//!
//! A board is one `(package, map, mod set, gameplay_hash)`. A row is a verified run with both
//! `ticks` and `deaths`, not quarantined by moderation, and whose account is not banned.
//! `sort=time` orders by ticks, `sort=deaths` by fewest deaths, both with ties to the earlier
//! submission. A board whose hash is not the catalog's current one is legacy; a map's boards
//! list every verified hash, current first.

use axum::Json;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::StatusCode;
use iwbtg_sim::mods::ModSet;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::AppState;

/// Rows returned when `limit` is absent, and the most any request may ask for.
const LIMIT: i64 = 100;

/// A board read's query string.
#[derive(Deserialize)]
pub struct BoardQuery {
    mods: Option<String>,
    sort: Option<String>,
    hash: Option<String>,
    limit: Option<i64>,
}

/// A boards-list read's query string.
#[derive(Deserialize)]
pub struct VersionsQuery {
    mods: Option<String>,
}

/// Which column a board ranks on.
#[derive(Clone, Copy)]
enum Sort {
    Time,
    Deaths,
}

/// The catalog's current entry for a package: the hash new runs are verified against.
struct CatalogBoard {
    hash: [u8; 32],
    version: Option<String>,
}

/// `GET /boards/{package_id}/{map_id}?mods=&sort=&hash=&limit=` (docs/ARCHITECTURE.md, Server).
pub async fn board(
    State(state): State<AppState>,
    UrlPath((package_id, map_id)): UrlPath<(String, String)>,
    Query(query): Query<BoardQuery>,
) -> Result<Json<Value>, StatusCode> {
    let mods = ranked_mods(&query.mods)?;
    let bits = i64::from(mods.bits());
    let sort = parse_sort(query.sort.as_deref())?;
    let limit = query.limit.unwrap_or(LIMIT).clamp(0, LIMIT);

    let catalog = catalog_board(&state, &package_id).await;
    let selected = match query.hash.as_deref() {
        Some(text) => parse_hash(text).ok_or(StatusCode::BAD_REQUEST)?.to_vec(),
        None => match &catalog {
            Some(entry) => entry.hash.to_vec(),
            None => latest_hash(&state, &package_id, &map_id, bits)
                .await
                .ok_or(StatusCode::NOT_FOUND)?,
        },
    };
    let current = match &catalog {
        Some(entry) => entry.hash.to_vec(),
        None => latest_hash(&state, &package_id, &map_id, bits)
            .await
            .unwrap_or_else(|| selected.clone()),
    };
    let version = board_version(&state, &package_id, &map_id, bits, &selected, &catalog).await;

    let order = match sort {
        Sort::Time => "r.ticks ASC, r.submitted_at ASC, r.id ASC",
        Sort::Deaths => "r.deaths ASC, r.ticks ASC, r.submitted_at ASC, r.id ASC",
    };
    let sql = format!(
        "SELECT ranked.rank, ranked.id, a.username, ranked.ticks, ranked.deaths,
                ranked.submitted_at
         FROM (
             SELECT r.id, r.account_id, r.ticks, r.deaths, r.submitted_at,
                    ROW_NUMBER() OVER (ORDER BY {order}) AS rank
             FROM runs r
             JOIN accounts a ON a.id = r.account_id
             LEFT JOIN run_reviews rv ON rv.run_id = r.id
             WHERE r.package_id = ?1 AND r.map_id = ?2 AND r.mods = ?3
               AND r.gameplay_hash = ?4
               AND r.status = 'verified'
               AND r.ticks IS NOT NULL AND r.deaths IS NOT NULL
               AND COALESCE(rv.state, 'pending') != 'quarantined'
               AND a.banned_at IS NULL
         ) ranked
         JOIN accounts a ON a.id = ranked.account_id
         ORDER BY ranked.rank
         LIMIT ?5"
    );
    let rows: Vec<(i64, i64, String, i64, i64, String)> =
        // The only dynamic part is `order`, a fixed string chosen from `Sort` above.
        sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(&package_id)
        .bind(&map_id)
        .bind(bits)
        .bind(&selected)
        .bind(limit)
        .fetch_all(&state.pool)
        .await
        .map_err(|error| {
            tracing::error!(%error, "cannot read a board");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    let rows: Vec<Value> = rows
        .into_iter()
        .map(|(rank, run_id, player, ticks, deaths, submitted_at)| {
            json!({
                "rank": rank,
                "run_id": run_id,
                "player": player,
                "ticks": ticks,
                "deaths": deaths,
                "submitted_at": submitted_at,
            })
        })
        .collect();
    Ok(Json(json!({
        "gameplay_hash": hex(&selected),
        "version": version,
        "legacy": selected != current,
        "sort": match sort { Sort::Time => "time", Sort::Deaths => "deaths" },
        "rows": rows,
    })))
}

/// One versions row: `(hash, runs, best ticks, fewest deaths, last submission, newest version)`.
type VersionsRow = (Vec<u8>, i64, i64, i64, String, Option<String>);

/// `GET /boards/{package_id}/{map_id}/versions?mods=` (docs/ARCHITECTURE.md, Server).
pub async fn versions(
    State(state): State<AppState>,
    UrlPath((package_id, map_id)): UrlPath<(String, String)>,
    Query(query): Query<VersionsQuery>,
) -> Result<Json<Value>, StatusCode> {
    let mods = ranked_mods(&query.mods)?;
    let bits = i64::from(mods.bits());
    let catalog = catalog_board(&state, &package_id).await;
    let current = match &catalog {
        Some(entry) => Some(entry.hash.to_vec()),
        None => latest_hash(&state, &package_id, &map_id, bits).await,
    };

    let rows: Vec<VersionsRow> = sqlx::query_as(
        "SELECT r.gameplay_hash,
                COUNT(*),
                MIN(r.ticks),
                MIN(r.deaths),
                MAX(r.submitted_at),
                (SELECT v.version FROM runs v
                   JOIN accounts va ON va.id = v.account_id
                   LEFT JOIN run_reviews vr ON vr.run_id = v.id
                  WHERE v.package_id = r.package_id AND v.map_id = r.map_id
                    AND v.mods = r.mods AND v.gameplay_hash = r.gameplay_hash
                    AND v.status = 'verified'
                    AND v.ticks IS NOT NULL AND v.deaths IS NOT NULL
                    AND COALESCE(vr.state, 'pending') != 'quarantined'
                    AND va.banned_at IS NULL
                  ORDER BY v.submitted_at DESC, v.id DESC
                  LIMIT 1) AS newest_version
         FROM runs r
         JOIN accounts a ON a.id = r.account_id
         LEFT JOIN run_reviews rv ON rv.run_id = r.id
         WHERE r.package_id = ?1 AND r.map_id = ?2 AND r.mods = ?3
           AND r.status = 'verified'
           AND r.ticks IS NOT NULL AND r.deaths IS NOT NULL
           AND COALESCE(rv.state, 'pending') != 'quarantined'
           AND a.banned_at IS NULL
         GROUP BY r.gameplay_hash
         ORDER BY MAX(r.submitted_at) DESC",
    )
    .bind(&package_id)
    .bind(&map_id)
    .bind(bits)
    .fetch_all(&state.pool)
    .await
    .map_err(|error| {
        tracing::error!(%error, "cannot read a map's boards");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let mut boards = Vec::with_capacity(rows.len());
    for (hash, runs, best_ticks, fewest_deaths, last_submitted, newest_version) in rows {
        let is_current = current.as_deref() == Some(hash.as_slice());
        let version = if is_current {
            catalog
                .as_ref()
                .and_then(|entry| entry.version.clone())
                .or(newest_version)
        } else {
            newest_version
        };
        boards.push((
            is_current,
            json!({
                "gameplay_hash": hex(&hash),
                "version": version,
                "legacy": !is_current,
                "runs": runs,
                "best_ticks": best_ticks,
                "fewest_deaths": fewest_deaths,
                "last_submitted": last_submitted,
            }),
        ));
    }
    // The SQL already has the newest board first; the current one goes above it.
    let (current_boards, legacy_boards): (Vec<_>, Vec<_>) =
        boards.into_iter().partition(|(is_current, _)| *is_current);
    let boards: Vec<Value> = current_boards
        .into_iter()
        .chain(legacy_boards)
        .map(|(_, value)| value)
        .collect();
    Ok(Json(json!({ "boards": boards })))
}

/// The mod set a board names; an unknown or never-ranked set is a `400`.
fn ranked_mods(text: &Option<String>) -> Result<ModSet, StatusCode> {
    let set = ModSet::parse(text.as_deref().unwrap_or("")).map_err(|_| StatusCode::BAD_REQUEST)?;
    if set.unranked_by().is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(set)
}

fn parse_sort(text: Option<&str>) -> Result<Sort, StatusCode> {
    match text.unwrap_or("time") {
        "time" => Ok(Sort::Time),
        "deaths" => Ok(Sort::Deaths),
        _ => Err(StatusCode::BAD_REQUEST),
    }
}

/// The catalog's entry for `package_id`, if a catalog is configured and names it.
async fn catalog_board(state: &AppState, package_id: &str) -> Option<CatalogBoard> {
    let dir = state.catalog_dir.as_ref()?;
    let text = tokio::fs::read_to_string(dir.join("catalog.json")).await.ok()?;
    let catalog: Value = serde_json::from_str(&text).ok()?;
    let entry = catalog
        .get("files")?
        .as_array()?
        .iter()
        .find(|entry| entry.get("id").and_then(Value::as_str) == Some(package_id))?;
    Some(CatalogBoard {
        hash: parse_hash(entry.get("gameplay_hash")?.as_str()?)?,
        version: entry.get("version").and_then(Value::as_str).map(str::to_owned),
    })
}

/// The hash of the most recently submitted visible run, which is the current board when the
/// catalog names none.
async fn latest_hash(state: &AppState, package_id: &str, map_id: &str, mods: i64) -> Option<Vec<u8>> {
    sqlx::query_scalar(
        "SELECT r.gameplay_hash FROM runs r
         JOIN accounts a ON a.id = r.account_id
         LEFT JOIN run_reviews rv ON rv.run_id = r.id
         WHERE r.package_id = ?1 AND r.map_id = ?2 AND r.mods = ?3
           AND r.status = 'verified'
           AND r.ticks IS NOT NULL AND r.deaths IS NOT NULL
           AND COALESCE(rv.state, 'pending') != 'quarantined'
           AND a.banned_at IS NULL
         ORDER BY r.submitted_at DESC, r.id DESC
         LIMIT 1",
    )
    .bind(package_id)
    .bind(map_id)
    .bind(mods)
    .fetch_optional(&state.pool)
    .await
    .ok()
    .flatten()
}

/// The version a board carries: the catalog's for its current hash, else the newest visible
/// run's stored version.
async fn board_version(
    state: &AppState,
    package_id: &str,
    map_id: &str,
    mods: i64,
    hash: &[u8],
    catalog: &Option<CatalogBoard>,
) -> Option<String> {
    if let Some(entry) = catalog
        && entry.hash.as_slice() == hash
    {
        return entry.version.clone();
    }
    let row: Option<Option<String>> = sqlx::query_scalar(
        "SELECT r.version FROM runs r
         JOIN accounts a ON a.id = r.account_id
         LEFT JOIN run_reviews rv ON rv.run_id = r.id
         WHERE r.package_id = ?1 AND r.map_id = ?2 AND r.mods = ?3
           AND r.gameplay_hash = ?4
           AND r.status = 'verified'
           AND r.ticks IS NOT NULL AND r.deaths IS NOT NULL
           AND COALESCE(rv.state, 'pending') != 'quarantined'
           AND a.banned_at IS NULL
         ORDER BY r.submitted_at DESC, r.id DESC
         LIMIT 1",
    )
    .bind(package_id)
    .bind(map_id)
    .bind(mods)
    .bind(hash)
    .fetch_optional(&state.pool)
    .await
    .ok()
    .flatten();
    row.flatten()
}

/// A 64-character lowercase or uppercase hex hash as its 32 bytes.
fn parse_hash(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut bytes = [0; 32];
    for (byte, chunk) in bytes.iter_mut().zip(text.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
    }
    Some(bytes)
}

/// Lowercase hex, the catalog's spelling of a hash.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// One of a player's boards: a visible verified run, with the board's key.
#[derive(sqlx::FromRow)]
pub(crate) struct PlayerRun {
    pub package_id: String,
    pub map_id: String,
    pub mods: i64,
    pub gameplay_hash: Vec<u8>,
    pub ticks: i64,
    pub deaths: i64,
}

/// Every board-visible run of `account_id`, board by board and fastest first, so the first run of
/// each `(package, map, mods, gameplay_hash)` is its PB. The key and visibility are [`board`]'s;
/// the public profile (#60) is the second reader of them.
pub(crate) async fn player_runs(
    pool: &sqlx::SqlitePool,
    account_id: i64,
) -> Result<Vec<PlayerRun>, sqlx::Error> {
    sqlx::query_as(
        "SELECT r.package_id, r.map_id, r.mods, r.gameplay_hash, r.ticks, r.deaths
         FROM runs r
         JOIN accounts a ON a.id = r.account_id
         LEFT JOIN run_reviews rv ON rv.run_id = r.id
         WHERE r.account_id = ?1
           AND r.status = 'verified'
           AND r.ticks IS NOT NULL AND r.deaths IS NOT NULL
           AND COALESCE(rv.state, 'pending') != 'quarantined'
           AND a.banned_at IS NULL
         ORDER BY r.package_id, r.map_id, r.mods, r.gameplay_hash,
                  r.ticks ASC, r.submitted_at ASC, r.id ASC",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await
}
