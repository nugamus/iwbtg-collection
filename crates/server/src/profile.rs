//! The public profile page (`GET /u/{username}`; #60).
//!
//! A read-only page for one account: its name and join date, the games and maps it has cleared
//! in Time Attack, and each board's personal best and death count, plus the deaths of all its
//! verified runs. Nothing here is signed in; the account's email and any session are never read.
//!
//! A run counts only when it is board-visible by the same rule `GET /replays/{id}` uses
//! ([`crate::replays`]): `verified`, both `ticks` and `deaths` set, and not quarantined. A deleted
//! or banned account is not served; an unknown or deleted name answers 404.
//!
//! Classic is local-only and never uploaded (`crates/client/src/stats/mod.rs`), so this page is
//! Time Attack only. The board read is the one #57 will generalize; its key and visibility are
//! kept in step with [`crate::replays`].

use std::collections::BTreeMap;
use std::path::Path;

use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use iwbtg_sim::mods::ModSet;
use sqlx::FromRow;

use crate::AppState;

/// One run as the page reads it.
#[derive(FromRow)]
struct RunRow {
    package_id: String,
    map_id: String,
    mods: i64,
    gameplay_hash: Vec<u8>,
    ticks: i64,
    deaths: i64,
}

/// One board: the player's best run on it.
struct Board {
    game: String,
    map: String,
    mods: String,
    pb_ticks: i64,
    deaths: i64,
}

/// The account the page is about.
#[derive(FromRow)]
struct Account {
    id: i64,
    username: String,
    created_at: String,
}

/// `GET /u/{username}` (docs/ARCHITECTURE.md, Profiles).
pub async fn page(State(state): State<AppState>, UrlPath(username): UrlPath<String>) -> Response {
    let canonical = crate::auth::canonical_username(username.trim());
    let account: Result<Option<Account>, sqlx::Error> = sqlx::query_as(
        "SELECT id, username, created_at FROM accounts
         WHERE username_canonical = ?1 AND deleted_at IS NULL AND banned_at IS NULL",
    )
    .bind(&canonical)
    .fetch_optional(&state.pool)
    .await;
    let account = match account {
        Ok(Some(account)) => account,
        Ok(None) => return not_found(),
        Err(error) => {
            tracing::error!(%error, username = %canonical, "cannot read the profile's account");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };

    let runs: Result<Vec<RunRow>, sqlx::Error> = sqlx::query_as(
        "SELECT r.package_id, r.map_id, r.mods, r.gameplay_hash, r.ticks, r.deaths
         FROM runs r
         JOIN accounts a ON a.id = r.account_id
         LEFT JOIN run_reviews rv ON rv.run_id = r.id
         WHERE r.account_id = ?1
           AND a.deleted_at IS NULL
           AND a.banned_at IS NULL
           AND r.status = 'verified'
           AND r.ticks IS NOT NULL
           AND r.deaths IS NOT NULL
           AND COALESCE(rv.state, 'pending') != 'quarantined'
         ORDER BY r.package_id, r.map_id, r.mods, r.gameplay_hash,
                  r.ticks ASC, r.submitted_at ASC, r.id ASC",
    )
    .bind(account.id)
    .fetch_all(&state.pool)
    .await;
    let runs = match runs {
        Ok(runs) => runs,
        Err(error) => {
            tracing::error!(%error, account = account.id, "cannot read the profile's runs");
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        }
    };

    // The first run of each (game, map, mods, gameplay hash) board is its PB: the query sorted
    // time first. The key matches #57's board key.
    let mut boards: Vec<Board> = Vec::new();
    let mut seen: BTreeMap<(String, String, i64, Vec<u8>), usize> = BTreeMap::new();
    let mut total_deaths = 0u64;
    for run in runs {
        total_deaths = total_deaths.saturating_add(run.deaths.max(0) as u64);
        let key = (
            run.package_id.clone(),
            run.map_id.clone(),
            run.mods,
            run.gameplay_hash,
        );
        if seen.contains_key(&key) {
            continue;
        }
        seen.insert(key, boards.len());
        boards.push(Board {
            game: run.package_id,
            map: run.map_id,
            mods: mods_name(run.mods),
            pb_ticks: run.ticks,
            deaths: run.deaths.max(0),
        });
    }

    let titles = catalog_titles(state.catalog_dir.as_deref()).await;
    let games: BTreeMap<&str, ()> = boards.iter().map(|b| (b.game.as_str(), ())).collect();
    let maps: BTreeMap<(&str, &str), ()> = boards
        .iter()
        .map(|b| ((b.game.as_str(), b.map.as_str()), ()))
        .collect();
    let body = render(&account, &boards, &titles, games.len(), maps.len(), total_deaths);
    crate::auth::html_page(StatusCode::OK, body, None)
}

fn not_found() -> Response {
    crate::auth::html_page(
        StatusCode::NOT_FOUND,
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <title>Profile not found</title></head><body><main><h1>Profile not found</h1>\
         <p>There is no player with that name.</p></main></body></html>"
            .to_owned(),
        None,
    )
}

/// `mods` as `ModSet::codes` (`NM`, `SD+NB`), or the raw number if this build does not know it.
fn mods_name(mods: i64) -> String {
    u32::try_from(mods)
        .ok()
        .and_then(ModSet::from_bits)
        .map_or_else(|| mods.to_string(), |set| set.codes())
}

/// The catalog's `id -> title`, or an empty map when no catalog is configured or it does not
/// read.
async fn catalog_titles(dir: Option<&Path>) -> BTreeMap<String, String> {
    let Some(dir) = dir else {
        return BTreeMap::new();
    };
    let text = tokio::fs::read_to_string(dir.join("catalog.json"))
        .await
        .unwrap_or_default();
    let catalog: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    catalog
        .get("files")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let id = entry.get("id")?.as_str()?;
            let title = entry.get("title")?.as_str()?;
            Some((id.to_owned(), title.to_owned()))
        })
        .collect()
}

fn render(
    account: &Account,
    boards: &[Board],
    titles: &BTreeMap<String, String>,
    games: usize,
    maps: usize,
    total_deaths: u64,
) -> String {
    let mut rows = String::new();
    for board in boards {
        let game = titles
            .get(&board.game)
            .map_or(board.game.as_str(), String::as_str);
        rows.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td></tr>",
            escape(game),
            escape(&board.map),
            escape(&board.mods),
            grouped(board.pb_ticks.max(0) as u64),
            grouped(board.deaths as u64),
        ));
    }
    let table = if boards.is_empty() {
        "<p class=\"hint\">No verified Time Attack runs yet.</p>".to_owned()
    } else {
        format!(
            "<table><thead><tr><th>Game</th><th>Map</th><th>Mods</th>\
             <th class=\"n\">PB (ticks)</th><th class=\"n\">Deaths</th></tr></thead>\
             <tbody>{rows}</tbody></table>"
        )
    };
    let since = account.created_at.get(..10).unwrap_or(&account.created_at);
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{} · Profile</title><style>{STYLE}</style></head><body><main>\
         <h1>{}</h1>\
         <p class=\"hint\">Member since {since} · {} games · {} maps cleared · {} deaths</p>\
         {table}</main></body></html>",
        escape(&account.username),
        escape(&account.username),
        games,
        maps,
        grouped(total_deaths),
    )
}

const STYLE: &str = "body{font-family:system-ui,sans-serif;max-width:56rem;margin:3rem auto;\
padding:0 1rem;line-height:1.5;color:#10121a}table{border-collapse:collapse;width:100%}\
th,td{text-align:left;padding:.4rem .6rem;border-bottom:1px solid #d8dae2}\
th{font-size:.8rem;text-transform:uppercase;letter-spacing:.08em;color:#555}.n{text-align:right;\
font-variant-numeric:tabular-nums}.hint{color:#555}";

/// `48213` as `48,213`.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// HTML text escaping for a name, title or id.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{escape, grouped, mods_name};

    #[test]
    fn numbers_and_names_are_escaped_for_the_page() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(48_213), "48,213");
        assert_eq!(
            escape("<b>Tom & Jerry's</b>"),
            "&lt;b&gt;Tom &amp; Jerry&#39;s&lt;/b&gt;"
        );
        assert_eq!(mods_name(0), "NM");
        assert_eq!(
            mods_name(-1),
            "-1",
            "a value this build cannot read stays a number"
        );
    }
}
