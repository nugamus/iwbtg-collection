//! Privacy, export and account deletion (#69; docs/ARCHITECTURE.md, Server).

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::support::{TempDir, hash_slot, hidden_csrf, pool, set_cookie};

/// Exactly 15 characters: accepted without the breach check.
const PASSWORD: &str = "fifteen chars!!";

async fn fixture(tag: &str) -> (TempDir, SqlitePool, Router) {
    let (dir, pool) = pool(tag).await;
    let router = iwbtg_server::app(pool.clone(), None);
    (dir, pool, router)
}

/// Every helper takes the hashing gate: the test binary shares one semaphore and one rate limiter
/// per router, and a hashing request must not wait behind another test's burst.
async fn send(router: &Router, request: Request<Body>) -> (StatusCode, HeaderMap, Vec<u8>) {
    let _hash_slot = hash_slot().await;
    crate::support::send(router, request).await
}

async fn get(router: &Router, uri: &str, cookie: Option<&str>) -> (StatusCode, HeaderMap, String) {
    let (status, headers, bytes) = get_bytes(router, uri, cookie).await;
    (status, headers, String::from_utf8(bytes).expect("HTML"))
}

async fn get_bytes(router: &Router, uri: &str, cookie: Option<&str>) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut request = Request::get(uri);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    send(router, request.body(Body::empty()).expect("a request")).await
}

async fn get_json(router: &Router, uri: &str, cookie: Option<&str>) -> (StatusCode, HeaderMap, Value) {
    let (status, headers, bytes) = get_bytes(router, uri, cookie).await;
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("a JSON body")
    };
    (status, headers, body)
}

async fn register(
    router: &Router,
    username: &str,
    email: Option<&str>,
    password: &str,
) -> (StatusCode, Value) {
    let body = json!({ "username": username, "email": email, "password": password });
    let request = Request::post("/auth/register")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("a request");
    let (status, _headers, bytes) = send(router, request).await;
    (status, serde_json::from_slice(&bytes).expect("a JSON body"))
}

async fn login(router: &Router, login: &str, password: &str) -> StatusCode {
    let body = json!({ "login": login, "password": password });
    let request = Request::post("/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("a request");
    send(router, request).await.0
}

/// Signs in and returns the session token the cookie carried.
async fn sign_in(router: &Router, login_name: &str, password: &str) -> String {
    let body = json!({ "login": login_name, "password": password });
    let request = Request::post("/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .expect("a request");
    let (status, headers, _) = send(router, request).await;
    assert_eq!(status, StatusCode::OK);
    set_cookie(&headers, "__Host-iwbtg_session").expect("a session cookie")
}

fn session_cookie(token: &str) -> String {
    format!("__Host-iwbtg_session={token}")
}

async fn insert_run(pool: &SqlitePool, account_id: i64, tag: u8) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO runs (account_id, package_id, map_id, gameplay_hash, replay, replay_sha256,
                           ticks, status)
         VALUES (?1, 'test.pkg', 'main', ?2, ?3, ?4, 10, 'verified')
         RETURNING id",
    )
    .bind(account_id)
    .bind(vec![tag; 32])
    .bind(vec![tag; 8])
    .bind(vec![tag; 32])
    .fetch_one(pool)
    .await
    .expect("insert a run")
}

/// Opens `/account`, reads its CSRF pair, then posts the delete form with both halves.
async fn delete_account(router: &Router, session: &str) -> (StatusCode, HeaderMap) {
    let (status, headers, html) = get(router, "/account", Some(&session_cookie(session))).await;
    assert_eq!(status, StatusCode::OK);
    let csrf = hidden_csrf(&html);
    let csrf_cookie = set_cookie(&headers, "__Host-iwbtg_csrf").expect("a csrf cookie");
    let cookie = format!("{}; __Host-iwbtg_csrf={csrf_cookie}", session_cookie(session));
    let body = serde_urlencoded::to_string([("csrf", csrf.as_str())]).expect("a form body");
    let request = Request::post("/account/delete")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::COOKIE, cookie)
        .body(Body::from(body))
        .expect("a request");
    let (status, headers, _) = send(router, request).await;
    (status, headers)
}

#[tokio::test]
async fn privacy_is_public_and_the_account_forms_link_to_it() {
    let (_dir, _pool, router) = fixture("privacy").await;

    let (status, _headers, body) = get(&router, "/privacy", None).await;
    assert_eq!(status, StatusCode::OK);
    let lower = body.to_lowercase();
    assert!(lower.contains("export"), "the page does more than mention it");
    assert!(lower.contains("delet"));
    assert!(body.contains("/account"));

    let (status, _headers, login) = get(&router, "/login", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(login.contains("href=\"/privacy\""));
}

#[tokio::test]
async fn the_export_holds_only_the_callers_account_identities_sessions_and_runs() {
    let (_dir, pool, router) = fixture("export").await;
    let (status, alice) = register(&router, "Alice", Some("alice@example.com"), PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED);
    let alice_id = alice["id"].as_i64().expect("an id");
    let (status, bobby) = register(&router, "Bobby", Some("bobby@example.com"), PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED);
    let bobby_id = bobby["id"].as_i64().expect("an id");

    let alice_run = insert_run(&pool, alice_id, 1).await;
    insert_run(&pool, bobby_id, 2).await;
    for (account_id, subject) in [(alice_id, "alice-subject"), (bobby_id, "bobby-subject")] {
        sqlx::query("INSERT INTO identities (account_id, provider, subject) VALUES (?1, 'google', ?2)")
            .bind(account_id)
            .bind(subject)
            .execute(&pool)
            .await
            .expect("insert an identity");
    }

    let session = sign_in(&router, "Alice", PASSWORD).await;
    let (status, headers, body) = get_json(&router, "/account/export", Some(&session_cookie(&session))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers
            .get(header::CONTENT_DISPOSITION)
            .and_then(|value| value.to_str().ok()),
        Some("attachment; filename=\"account-export.json\"")
    );
    assert_eq!(
        headers
            .get(header::CACHE_CONTROL)
            .and_then(|value| value.to_str().ok()),
        Some("no-store")
    );

    assert_eq!(body["account"]["username"], "Alice");
    assert_eq!(body["account"]["email"], "alice@example.com");
    assert_eq!(body["has_password"], true);

    let identities = body["identities"].as_array().expect("identities");
    assert_eq!(identities.len(), 1);
    assert_eq!(identities[0]["subject"], "alice-subject");

    assert_eq!(body["sessions"].as_array().expect("sessions").len(), 1);

    let runs = body["runs"].as_array().expect("runs");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["id"], alice_run);
    assert_eq!(runs[0]["gameplay_hash"], "01".repeat(32));
    assert_eq!(runs[0]["replay_sha256"], "01".repeat(32));
    assert_eq!(runs[0]["replay_bytes"], 8);

    let text = body.to_string();
    assert!(!text.contains("token_hash"), "a session token left the server");
    assert!(!text.contains("password_hash"), "a password hash left the server");
}

#[tokio::test]
async fn deletion_clears_the_credentials_frees_the_email_and_keeps_the_runs() {
    let (_dir, pool, router) = fixture("delete").await;
    let (status, alice) = register(&router, "Alice", Some("alice@example.com"), PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED);
    let alice_id = alice["id"].as_i64().expect("an id");
    let run = insert_run(&pool, alice_id, 3).await;
    sqlx::query(
        "INSERT INTO password_resets (account_id, code_hash, expires_at)
         VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+15 minutes'))",
    )
    .bind(alice_id)
    .bind(vec![0u8; 32])
    .execute(&pool)
    .await
    .expect("insert a reset code");
    sqlx::query(
        "INSERT INTO admin_sessions (id, account_id, token_hash, expires_at)
         VALUES ('admin', ?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+8 hours'))",
    )
    .bind(alice_id)
    .bind(vec![1u8; 32])
    .execute(&pool)
    .await
    .expect("insert an admin session");

    let session = sign_in(&router, "Alice", PASSWORD).await;
    let (status, headers) = delete_account(&router, &session).await;
    assert_eq!(status, StatusCode::OK);

    // The answer clears the session cookie.
    let cleared = headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find(|value| value.starts_with("__Host-iwbtg_session="))
        .expect("a clearing cookie");
    assert!(cleared.contains("Max-Age=0"), "not a clearing cookie: {cleared}");

    let (deleted_at, email): (Option<String>, Option<String>) =
        sqlx::query_as("SELECT deleted_at, email FROM accounts WHERE id = ?1")
            .bind(alice_id)
            .fetch_one(&pool)
            .await
            .expect("read the account");
    assert!(deleted_at.is_some(), "deleted_at was not set");
    assert_eq!(email, None, "the email was not released");

    for (table, statement) in [
        ("sessions", "SELECT COUNT(*) FROM sessions WHERE account_id = ?1"),
        (
            "admin_sessions",
            "SELECT COUNT(*) FROM admin_sessions WHERE account_id = ?1",
        ),
        (
            "password_credentials",
            "SELECT COUNT(*) FROM password_credentials WHERE account_id = ?1",
        ),
        (
            "identities",
            "SELECT COUNT(*) FROM identities WHERE account_id = ?1",
        ),
        (
            "password_resets",
            "SELECT COUNT(*) FROM password_resets WHERE account_id = ?1",
        ),
    ] {
        let remaining: i64 = sqlx::query_scalar(statement)
            .bind(alice_id)
            .fetch_one(&pool)
            .await
            .expect("count account rows");
        assert_eq!(remaining, 0, "{table} still has rows");
    }
    let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM runs WHERE id = ?1")
        .bind(run)
        .fetch_one(&pool)
        .await
        .expect("count runs");
    assert_eq!(remaining, 1, "the run was removed");

    assert_eq!(login(&router, "Alice", PASSWORD).await, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_deleted_email_can_register_again_but_the_username_stays_reserved() {
    let (_dir, _pool, router) = fixture("reuse").await;
    let (status, _alice) = register(&router, "Alice", Some("alice@example.com"), PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED);
    let session = sign_in(&router, "Alice", PASSWORD).await;
    let (status, _headers) = delete_account(&router, &session).await;
    assert_eq!(status, StatusCode::OK);

    let (status, _bobby) = register(&router, "Bobby", Some("alice@example.com"), PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED, "the freed email was refused");

    let (status, _conflict) = register(&router, "alice", None, PASSWORD).await;
    assert_eq!(status, StatusCode::CONFLICT, "the reserved name was accepted");
}

#[tokio::test]
async fn a_delete_without_the_csrf_pair_is_refused_and_changes_nothing() {
    let (_dir, pool, router) = fixture("no-csrf").await;
    let (status, alice) = register(&router, "Alice", Some("alice@example.com"), PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED);
    let alice_id = alice["id"].as_i64().expect("an id");
    let session = sign_in(&router, "Alice", PASSWORD).await;

    let body = serde_urlencoded::to_string([("csrf", "")]).expect("a form body");
    let request = Request::post("/account/delete")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(header::COOKIE, session_cookie(&session))
        .body(Body::from(body))
        .expect("a request");
    let (status, _headers, _bytes) = send(&router, request).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let deleted_at: Option<String> = sqlx::query_scalar("SELECT deleted_at FROM accounts WHERE id = ?1")
        .bind(alice_id)
        .fetch_one(&pool)
        .await
        .expect("read the account");
    assert_eq!(deleted_at, None, "the refused delete changed the account");
}

#[tokio::test]
async fn the_account_page_and_export_need_a_session() {
    let (_dir, _pool, router) = fixture("no-session").await;
    for uri in ["/account", "/account/export"] {
        let (status, _headers, _body) = get_json(&router, uri, None).await;
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "{uri} let an anonymous caller in"
        );
    }
    // A made-up token is refused like no token at all.
    let (status, _headers, _body) = get_json(&router, "/account", Some(&session_cookie("not-a-token"))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
