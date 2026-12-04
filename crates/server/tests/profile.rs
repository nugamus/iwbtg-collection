//! The public profile page (`GET /u/{username}`; #60).
//!
//! A profile counts exactly the runs a board shows: verified, with `ticks` and `deaths`, and not
//! quarantined. Pending and rejected runs, and a deleted account, never appear.

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use serde_json::json;
use sqlx::SqlitePool;

use crate::support::{TempDir, hash_slot, pool};

const PASSWORD: &str = "fifteen chars!!";

async fn get(pool: &SqlitePool, uri: &str) -> (StatusCode, HeaderMap, String) {
    let router = iwbtg_server::app(pool.clone(), None);
    let (status, headers, bytes) =
        crate::support::send(&router, Request::get(uri).body(Body::empty()).expect("a request")).await;
    (status, headers, String::from_utf8(bytes).expect("HTML"))
}

/// Registers `name` through the real route and returns its account id.
async fn account(pool: &SqlitePool, name: &str, email: &str) -> i64 {
    let _hash_slot = hash_slot().await;
    let router = iwbtg_server::app(pool.clone(), None);
    let body = json!({ "username": name, "email": email, "password": PASSWORD });
    let (status, _, _) = crate::support::send(
        &router,
        Request::post("/auth/register")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .expect("a request"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "register {name}");
    sqlx::query_scalar("SELECT id FROM accounts WHERE username_canonical = ?1")
        .bind(name.to_lowercase().replace(' ', "_"))
        .fetch_one(pool)
        .await
        .expect("the registered account")
}

/// One run in `status`, on `map` with `mods`, `ticks` and `deaths`; `deaths` is `None` for a run
/// that is not verified.
async fn run(
    pool: &SqlitePool,
    account: i64,
    map: &str,
    ticks: Option<i64>,
    deaths: Option<i64>,
    status: &str,
    tag: u8,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO runs
             (account_id, package_id, map_id, mods, gameplay_hash, replay, replay_sha256,
              ticks, deaths, status)
         VALUES (?1, 'game.one', ?2, 0, ?3, ?4, ?5, ?6, ?7, ?8)
         RETURNING id",
    )
    .bind(account)
    .bind(map)
    // Every run of one map shares its board's gameplay hash; the tag keeps replays distinct.
    .bind([map.as_bytes()[0]; 32].as_slice())
    .bind(b"replay".as_slice())
    .bind([tag.wrapping_add(1); 32].as_slice())
    .bind(ticks)
    .bind(deaths)
    .bind(status)
    .fetch_one(pool)
    .await
    .expect("insert a run")
}

#[tokio::test]
async fn a_profile_shows_only_visible_runs_with_the_boards_pb_and_deaths() {
    let (_dir, pool) = pool("profile-visible").await;
    let id = account(&pool, "Player One", "player@example.com").await;
    // Two clears of one board: the faster one is the PB. A second map, then the hidden states.
    run(&pool, id, "main", Some(120), Some(9), "verified", 1).await;
    run(&pool, id, "main", Some(90), Some(7), "verified", 2).await;
    run(&pool, id, "extra", Some(45), Some(3), "verified", 3).await;
    run(&pool, id, "pending", Some(10), Some(1), "pending", 4).await;
    run(&pool, id, "rejected", Some(10), Some(1), "rejected", 5).await;
    let quarantined = run(&pool, id, "hidden", Some(10), Some(1), "verified", 6).await;
    sqlx::query("INSERT INTO run_reviews (run_id, state) VALUES (?1, 'quarantined')")
        .bind(quarantined)
        .execute(&pool)
        .await
        .expect("quarantine the run");

    let (status, headers, body) = get(&pool, "/u/Player%20One").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()),
        Some("text/html; charset=utf-8")
    );
    assert!(body.contains("Player One"), "the name is shown");
    assert!(body.contains("1 games"), "one package, two cleared maps: {body}");
    // The PB of `main` is 90 ticks with 7 deaths; `extra` shows 45 and 3.
    assert!(
        body.contains("<td class=\"n\">90</td>"),
        "the PB is the fastest run"
    );
    assert!(body.contains("<td class=\"n\">7</td>"), "and its own death count");
    // Total deaths: 9 + 7 + 3 over the visible runs only (the faster clear still counts).
    assert!(body.contains("19 deaths"), "total over visible runs: {body}");
    for hidden in ["pending", "rejected", "hidden"] {
        assert!(!body.contains(hidden), "{hidden} is not shown");
    }
    assert!(!body.contains("player@example.com"), "never the email");
    assert!(!body.contains("iwbtg_session"), "no session is issued");
}

#[tokio::test]
async fn an_unknown_or_deleted_account_is_404() {
    let (_dir, pool) = pool("profile-missing").await;
    let id = account(&pool, "Going Away", "gone@example.com").await;
    sqlx::query("UPDATE accounts SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1")
        .bind(id)
        .execute(&pool)
        .await
        .expect("soft-delete the account");

    let (unknown, _, _) = get(&pool, "/u/nobody").await;
    assert_eq!(unknown, StatusCode::NOT_FOUND);
    let (deleted, _, _) = get(&pool, "/u/Going%20Away").await;
    assert_eq!(deleted, StatusCode::NOT_FOUND, "a deleted account is not served");
}

#[tokio::test]
async fn a_game_is_named_by_the_catalogs_title_when_one_is_configured() {
    let dir = TempDir::new("profile-catalog");
    let catalog = dir.path().join("catalog.json");
    std::fs::write(
        &catalog,
        br#"{"files":[{"id":"game.one","title":"I wanna be the Test"}]}"#,
    )
    .expect("write the catalog");

    let (_db_dir, pool) = pool("profile-catalog-db").await;
    let id = account(&pool, "Named", "named@example.com").await;
    run(&pool, id, "main", Some(100), Some(4), "verified", 7).await;

    let router = iwbtg_server::app(pool, Some(dir.path().to_path_buf()));
    let (status, _, bytes) = crate::support::send(
        &router,
        Request::get("/u/Named").body(Body::empty()).expect("a request"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let body = String::from_utf8(bytes).expect("HTML");
    assert!(
        body.contains("I wanna be the Test"),
        "the title replaces the id: {body}"
    );
    assert!(!body.contains("game.one"));
}
