//! Board reads (#57; docs/ARCHITECTURE.md, Server): time and deaths orders, separate mod boards,
//! visibility (quarantine and bans) and legacy gameplay hashes.

use std::path::Path;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower::ServiceExt;

use iwbtg_sim::mods::ModSet;

use crate::support::{self, TempDir};

const PACKAGE: &str = "test.pkg";
const MAP: &str = "main";
/// The current package hash, and an older one whose board stays readable as legacy.
const CURRENT: [u8; 32] = [1; 32];
const OLD: [u8; 32] = [2; 32];

async fn fixture(tag: &str) -> (TempDir, SqlitePool, Router) {
    let (dir, pool) = support::pool(tag).await;
    let router = iwbtg_server::app(pool.clone(), Some(dir.path().to_path_buf()));
    (dir, pool, router)
}

async fn account(pool: &SqlitePool, name: &str) -> i64 {
    sqlx::query_scalar("INSERT INTO accounts (username, username_canonical) VALUES (?1, ?1) RETURNING id")
        .bind(name)
        .fetch_one(pool)
        .await
        .expect("insert an account")
}

#[allow(clippy::too_many_arguments)]
async fn run(
    pool: &SqlitePool,
    account_id: i64,
    mods: u32,
    hash: [u8; 32],
    ticks: i64,
    deaths: i64,
    submitted_at: &str,
    version: Option<&str>,
) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO runs
             (account_id, package_id, map_id, mods, gameplay_hash, replay, replay_sha256,
              ticks, deaths, status, submitted_at, version)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'verified', ?10, ?11)
         RETURNING id",
    )
    .bind(account_id)
    .bind(PACKAGE)
    .bind(MAP)
    .bind(i64::from(mods))
    .bind(hash.as_slice())
    .bind(b"replay".as_slice())
    .bind(vec![0u8; 32])
    .bind(ticks)
    .bind(deaths)
    .bind(submitted_at)
    .bind(version)
    .fetch_one(pool)
    .await
    .expect("insert a run")
}

async fn get(router: &Router, uri: &str) -> (StatusCode, Value) {
    let response = router
        .clone()
        .oneshot(Request::get(uri).body(Body::empty()).expect("a request"))
        .await
        .expect("router must answer");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("read the body");
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("a JSON body")
    };
    (status, value)
}

/// Writes the catalog entry the boards take their current hash and version from.
fn catalog(dir: &Path, version: &str, hash: &[u8; 32]) {
    let hex: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    let catalog = json!({
        "files": [{
            "id": PACKAGE,
            "version": version,
            "gameplay_hash": hex,
            "filename": format!("{hex}.iwbz"),
        }],
    });
    std::fs::write(dir.join("catalog.json"), catalog.to_string()).expect("write catalog.json");
}

fn hex(hash: &[u8; 32]) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[tokio::test]
async fn time_order_puts_equal_ticks_in_submission_order() {
    let (_dir, pool, router) = fixture("boards-time").await;
    let alice = account(&pool, "alice").await;
    let bob = account(&pool, "bob").await;
    let first = run(&pool, alice, 0, CURRENT, 100, 4, "2026-01-01T00:00:00.000Z", None).await;
    let second = run(&pool, bob, 0, CURRENT, 100, 1, "2026-01-02T00:00:00.000Z", None).await;

    let (status, body) = get(&router, &format!("/boards/{PACKAGE}/{MAP}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["sort"], "time");
    assert_eq!(body["legacy"], false);
    let rows = body["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["run_id"], first, "the tie goes to the earlier submission");
    assert_eq!(rows[1]["run_id"], second);
    assert_eq!(rows[0]["rank"], 1);
    assert_eq!(rows[0]["deaths"], 4);
}

#[tokio::test]
async fn deaths_order_puts_fewest_deaths_first() {
    let (_dir, pool, router) = fixture("boards-deaths").await;
    let alice = account(&pool, "alice").await;
    let slow = run(&pool, alice, 0, CURRENT, 100, 5, "2026-01-01T00:00:00.000Z", None).await;
    let clean = run(&pool, alice, 0, CURRENT, 200, 1, "2026-01-02T00:00:00.000Z", None).await;

    let (status, body) = get(&router, &format!("/boards/{PACKAGE}/{MAP}?sort=deaths")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["sort"], "deaths");
    let rows = body["rows"].as_array().expect("rows");
    assert_eq!(rows[0]["run_id"], clean, "one death beats five, even when slower");
    assert_eq!(rows[1]["run_id"], slow);
}

#[tokio::test]
async fn different_mod_sets_are_different_boards_and_an_unranked_set_is_400() {
    let (_dir, pool, router) = fixture("boards-mods").await;
    let alice = account(&pool, "alice").await;
    let plain = ModSet::NONE.bits();
    let sudden_death = ModSet::parse("SD").expect("SD").bits();
    let both = ModSet::parse("SD+NB").expect("SD+NB").bits();
    run(
        &pool,
        alice,
        plain,
        CURRENT,
        100,
        0,
        "2026-01-01T00:00:00.000Z",
        None,
    )
    .await;
    run(
        &pool,
        alice,
        sudden_death,
        CURRENT,
        200,
        1,
        "2026-01-02T00:00:00.000Z",
        None,
    )
    .await;
    run(
        &pool,
        alice,
        both,
        CURRENT,
        300,
        2,
        "2026-01-03T00:00:00.000Z",
        None,
    )
    .await;

    for (mods, ticks) in [("NM", 100), ("SD", 200), ("SD%2BNB", 300)] {
        let (status, body) = get(&router, &format!("/boards/{PACKAGE}/{MAP}?mods={mods}")).await;
        assert_eq!(status, StatusCode::OK, "mods={mods}");
        let rows = body["rows"].as_array().expect("rows");
        assert_eq!(rows.len(), 1, "mods={mods} leaked another board");
        assert_eq!(rows[0]["ticks"], ticks);
    }

    let (status, _) = get(&router, &format!("/boards/{PACKAGE}/{MAP}?mods=HB")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "Hitboxes never has a board");
}

#[tokio::test]
async fn a_quarantined_run_and_a_banned_account_are_hidden() {
    let (_dir, pool, router) = fixture("boards-hidden").await;
    let alice = account(&pool, "alice").await;
    let cheater = account(&pool, "cheater").await;
    let visible = run(&pool, alice, 0, CURRENT, 100, 0, "2026-01-01T00:00:00.000Z", None).await;
    let quarantined = run(&pool, alice, 0, CURRENT, 50, 0, "2026-01-02T00:00:00.000Z", None).await;
    let banned = run(
        &pool,
        cheater,
        0,
        CURRENT,
        40,
        0,
        "2026-01-03T00:00:00.000Z",
        None,
    )
    .await;
    sqlx::query("INSERT INTO run_reviews (run_id, state) VALUES (?1, 'quarantined')")
        .bind(quarantined)
        .execute(&pool)
        .await
        .expect("quarantine the run");
    sqlx::query("UPDATE accounts SET banned_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1")
        .bind(cheater)
        .execute(&pool)
        .await
        .expect("ban the account");

    let (status, body) = get(&router, &format!("/boards/{PACKAGE}/{MAP}")).await;
    assert_eq!(status, StatusCode::OK);
    let rows = body["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["run_id"], visible);
    assert_ne!(rows[0]["run_id"], quarantined);
    assert_ne!(rows[0]["run_id"], banned);

    // The versions read's run count omits them too.
    let (_, body) = get(&router, &format!("/boards/{PACKAGE}/{MAP}/versions")).await;
    assert_eq!(body["boards"][0]["runs"], 1);
}

#[tokio::test]
async fn versions_marks_the_catalog_hash_current_and_older_hashes_legacy() {
    let (dir, pool, router) = fixture("boards-legacy").await;
    let alice = account(&pool, "alice").await;
    catalog(dir.path(), "1.1.0", &CURRENT);
    run(
        &pool,
        alice,
        0,
        CURRENT,
        100,
        0,
        "2026-01-02T00:00:00.000Z",
        Some("1.1.0"),
    )
    .await;
    run(
        &pool,
        alice,
        0,
        OLD,
        200,
        1,
        "2026-01-01T00:00:00.000Z",
        Some("1.0.0"),
    )
    .await;

    let (status, body) = get(&router, &format!("/boards/{PACKAGE}/{MAP}/versions")).await;
    assert_eq!(status, StatusCode::OK);
    let boards = body["boards"].as_array().expect("boards");
    assert_eq!(boards.len(), 2);
    assert_eq!(boards[0]["gameplay_hash"], hex(&CURRENT));
    assert_eq!(boards[0]["legacy"], false);
    assert_eq!(boards[0]["version"], "1.1.0");
    assert_eq!(boards[1]["gameplay_hash"], hex(&OLD));
    assert_eq!(boards[1]["legacy"], true);
    assert_eq!(boards[1]["version"], "1.0.0");
    assert_eq!(boards[1]["runs"], 1);

    // Reading the old hash directly gives its own board, marked legacy.
    let (status, body) = get(&router, &format!("/boards/{PACKAGE}/{MAP}?hash={}", hex(&OLD))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["gameplay_hash"], hex(&OLD));
    assert_eq!(body["legacy"], true);
    assert_eq!(body["rows"][0]["ticks"], 200);
}
