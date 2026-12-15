//! `POST /reports`: the anonymous in-client bug report, its caps and its GitHub issue (#197;
//! docs/ARCHITECTURE.md, Reports).
//!
//! A local mock GitHub listener records the one request the server makes and answers it, so the
//! test sees exactly the issue the porter would get.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tower::ServiceExt;

use iwbtg_server::db;
use iwbtg_server::mail::Mailer;
use iwbtg_server::reports::GitHub;
use iwbtg_sim::input::InputFrame;
use iwbtg_sim::mods::ModSet;
use iwbtg_sim::replay::{Header, MAGIC, REPLAY_FORMAT, Replay, StartMode, Trailer};
use iwbtg_sim::stripped::PlayMode;

use crate::support::TempDir;

/// A canonical, empty run with the fields an issue should name.
fn replay_bytes() -> Vec<u8> {
    Replay {
        header: Header {
            magic: MAGIC,
            replay_format: REPLAY_FORMAT,
            sim_version: 1,
            package_id: "test.pkg".to_owned(),
            gameplay_hash: [7; 32],
            engine_rev: 0,
            rng_seed: 11,
            start_mode: StartMode::NewGame,
            play_mode: PlayMode::Stripped,
            map: "main".to_owned(),
            mods: ModSet::NONE,
            client_build_id: "iwbtg-client test".to_owned(),
        },
        inputs: vec![InputFrame::EMPTY; 42],
        trailer: Trailer {
            total_ticks: 42,
            splits: Vec::new(),
            ranked_ticks: 0,
            pauses: Vec::new(),
            checkpoints: Vec::new(),
            final_hash: [0; 32],
        },
    }
    .encode()
    .expect("a valid replay")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn report_json(description: &str) -> Value {
    json!({
        "description": description,
        "client": "iwbtg-client 0.1.0 (abc1234)",
        "log_hex": hex(b"the client log\n"),
        "replay_hex": hex(&replay_bytes()),
    })
}

/// A minimal HTTP server: answers every POST with `status` and `reply`, and reports each raw
/// request. `seen` counts the requests even when the channel is not read.
async fn mock_github(
    status: u16,
    reply: &'static str,
) -> (SocketAddr, mpsc::Receiver<String>, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind a mock GitHub");
    let addr = listener.local_addr().expect("mock address");
    let (tx, rx) = mpsc::channel(16);
    let seen = Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::Relaxed);
            let mut raw = Vec::new();
            let mut buffer = [0u8; 4096];
            // Read the headers, then exactly Content-Length bytes.
            loop {
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                if read == 0 {
                    break;
                }
                raw.extend_from_slice(&buffer[..read]);
                if let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&raw[..end]).to_lowercase();
                    let length = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if raw.len() >= end + 4 + length {
                        break;
                    }
                }
            }
            let _ = tx.send(String::from_utf8_lossy(&raw).into_owned()).await;
            let _ = socket
                .write_all(
                    format!(
                        "HTTP/1.1 {status} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                        reply.len()
                    )
                    .as_bytes(),
                )
                .await;
            let _ = socket.shutdown().await;
        }
    });
    (addr, rx, seen)
}

async fn fixture(tag: &str, github: GitHub) -> (TempDir, SqlitePool, Router) {
    let dir = TempDir::new(tag);
    let pool = db::connect(&dir.path().join("iwbtg.db"))
        .await
        .expect("open and migrate the database");
    let router = iwbtg_server::app_with_github(pool.clone(), None, Mailer::disabled(), None, github);
    (dir, pool, router)
}

async fn post_report(
    router: &Router,
    ip: &str,
    bearer: Option<&str>,
    body: Value,
) -> (StatusCode, HeaderMap, Value) {
    let mut request = Request::post("/reports")
        .header(header::CONTENT_TYPE, "application/json")
        .header("cf-connecting-ip", ip);
    if let Some(token) = bearer {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = router
        .clone()
        .oneshot(request.body(Body::from(body.to_string())).expect("a request"))
        .await
        .expect("router must answer");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("read the body")
        .to_vec();
    (
        status,
        headers,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn count(pool: &SqlitePool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.expect("count rows")
}

#[tokio::test]
async fn a_report_is_stored_and_filed_as_a_triage_issue() {
    let (addr, mut requests, _) = mock_github(
        201,
        r#"{"number":42,"html_url":"https://github.com/nugamus/iwbtg-collection/issues/42"}"#,
    )
    .await;
    let github = GitHub::at(format!("http://{addr}"), "test-token");
    let (_dir, pool, router) = fixture("report-filed", github).await;

    let (status, _, body) = post_report(
        &router,
        "203.0.113.90",
        None,
        report_json("scripts/boss.rhai: boom"),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let report_id = body["report_id"].as_i64().expect("a report id");
    assert_eq!(body["issue"]["number"], 42);
    assert_eq!(
        body["issue"]["url"],
        "https://github.com/nugamus/iwbtg-collection/issues/42"
    );

    let request = requests.recv().await.expect("the mock received the issue");
    assert!(
        request.starts_with("POST /repos/nugamus/iwbtg-collection/issues HTTP/1.1"),
        "{request}"
    );
    let lower = request.to_lowercase();
    assert!(lower.contains("authorization: bearer test-token"), "{request}");
    assert!(lower.contains("user-agent: iwbtg-collection-server"), "{request}");
    for want in [
        "\"labels\":[\"triage\"]",
        "scripts/boss.rhai: boom",
        "test.pkg",
        "main",
        "seed: 11",
        "ticks: 42",
    ] {
        assert!(request.contains(want), "missing {want}: {request}");
    }

    let row: (Vec<u8>, Vec<u8>, Option<i64>, Option<String>) =
        sqlx::query_as("SELECT log, replay, github_issue, github_error FROM reports WHERE id = ?1")
            .bind(report_id)
            .fetch_one(&pool)
            .await
            .expect("read the report");
    assert_eq!(row.0, b"the client log\n");
    assert_eq!(row.1, replay_bytes());
    assert_eq!(row.2, Some(42));
    assert_eq!(row.3, None);
}

#[tokio::test]
async fn the_sixth_report_in_an_hour_is_limited_and_x_forwarded_for_does_not_reset_it() {
    let (addr, _requests, _) = mock_github(201, r#"{"number":1,"html_url":"https://example/1"}"#).await;
    let github = GitHub::at(format!("http://{addr}"), "test-token");
    let (_dir, _pool, router) = fixture("report-limit", github).await;

    for attempt in 0..5 {
        let (status, _, body) = post_report(&router, "203.0.113.91", None, report_json("boom")).await;
        assert_eq!(status, StatusCode::CREATED, "report {attempt}: {body}");
    }
    let request = Request::post("/reports")
        .header(header::CONTENT_TYPE, "application/json")
        .header("cf-connecting-ip", "203.0.113.91")
        .header("x-forwarded-for", "198.51.100.1")
        .body(Body::from(report_json("boom").to_string()))
        .expect("a request");
    let response = router.clone().oneshot(request).await.expect("router must answer");
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(
        response.headers().get(header::RETRY_AFTER).is_some(),
        "a Retry-After"
    );
}

#[tokio::test]
async fn bad_json_hex_sizes_and_replays_are_refused_before_github() {
    let (addr, _requests, seen) = mock_github(201, r#"{"number":1,"html_url":"https://example/1"}"#).await;
    let github = GitHub::at(format!("http://{addr}"), "test-token");
    let (_dir, pool, router) = fixture("report-bad", github).await;

    let mut cases = Vec::new();
    let mut over_log = report_json("boom");
    over_log["log_hex"] = json!(hex(&vec![0u8; 256 * 1024 + 1]));
    cases.push((over_log, StatusCode::PAYLOAD_TOO_LARGE));
    let mut over_replay = report_json("boom");
    over_replay["replay_hex"] = json!(hex(&vec![0u8; 1024 * 1024 + 1]));
    cases.push((over_replay, StatusCode::PAYLOAD_TOO_LARGE));
    let mut odd_hex = report_json("boom");
    odd_hex["log_hex"] = json!("abc");
    cases.push((odd_hex, StatusCode::BAD_REQUEST));
    let mut bad_hex = report_json("boom");
    bad_hex["replay_hex"] = json!("zz");
    cases.push((bad_hex, StatusCode::BAD_REQUEST));
    let mut bad_replay = report_json("boom");
    bad_replay["replay_hex"] = json!("00");
    cases.push((bad_replay, StatusCode::BAD_REQUEST));

    for (index, (body, want)) in cases.into_iter().enumerate() {
        let (status, _, answer) = post_report(&router, "203.0.113.92", None, body).await;
        assert_eq!(status, want, "case {index}: {answer}");
    }
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM reports").await, 0);
    assert_eq!(seen.load(Ordering::Relaxed), 0, "no issue was posted");
}

#[tokio::test]
async fn an_over_four_mib_body_is_refused_before_the_handler() {
    let (addr, _requests, seen) = mock_github(201, r#"{"number":1,"html_url":"https://example/1"}"#).await;
    let github = GitHub::at(format!("http://{addr}"), "test-token");
    let (_dir, pool, router) = fixture("report-body-cap", github).await;

    let huge = "x".repeat(4 * 1024 * 1024 + 1);
    let request = Request::post("/reports")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(huge))
        .expect("a request");
    let response = router.clone().oneshot(request).await.expect("router must answer");
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM reports").await, 0);
    assert_eq!(seen.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn github_failing_keeps_the_row_and_no_token_stores_nothing() {
    let github = GitHub::at("http://127.0.0.1:1", "test-token");
    let (_dir, pool, router) = fixture("report-unreachable", github).await;
    let (status, _, body) = post_report(&router, "203.0.113.93", None, report_json("boom")).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{body}");
    assert!(body["report_id"].as_i64().is_some(), "{body}");
    let row: (i64, Option<i64>, Option<String>) =
        sqlx::query_as("SELECT COUNT(*), MAX(github_issue), MAX(github_error) FROM reports")
            .fetch_one(&pool)
            .await
            .expect("read the report");
    assert_eq!(row.0, 1, "the row stays");
    assert_eq!(row.1, None);
    assert!(row.2.is_some(), "the GitHub error is kept");

    let (_dir, pool, router) = fixture("report-disabled", GitHub::disabled()).await;
    let (status, _, _) = post_report(&router, "203.0.113.94", None, report_json("boom")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM reports").await, 0);
}

#[tokio::test]
async fn a_session_fills_the_account_and_no_header_leaves_it_null() {
    let (addr, _requests, _) = mock_github(201, r#"{"number":1,"html_url":"https://example/1"}"#).await;
    let github = GitHub::at(format!("http://{addr}"), "test-token");
    let (_dir, pool, router) = fixture("report-account", github).await;
    let token = crate::submissions::sign_in(&router, "203.0.113.95").await;

    let (status, _, _) = post_report(&router, "203.0.113.96", Some(&token), report_json("mine")).await;
    assert_eq!(status, StatusCode::CREATED);
    let signed: Option<i64> = sqlx::query_scalar("SELECT account_id FROM reports WHERE description = 'mine'")
        .fetch_one(&pool)
        .await
        .expect("read the row");
    assert!(signed.is_some(), "a session fills the account");

    let (status, _, _) = post_report(&router, "203.0.113.97", None, report_json("anon")).await;
    assert_eq!(status, StatusCode::CREATED);
    let anon: Option<i64> = sqlx::query_scalar("SELECT account_id FROM reports WHERE description = 'anon'")
        .fetch_one(&pool)
        .await
        .expect("read the row");
    assert_eq!(anon, None);
}
