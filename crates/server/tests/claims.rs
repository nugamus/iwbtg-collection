//! Creator claims and the claimed creator's page controls (#74; docs/format/game-metadata.md).
//!
//! The public router is driven in-process, and the moderator's decision goes through the admin
//! router with the same TOTP fixture the admin tests use. The mailer points at a local SMTP
//! listener, so a takedown notice is seen as a real message.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use serde_json::Value;
use sqlx::SqlitePool;
use tokio::sync::mpsc;
use tower::ServiceExt;

use iwbtg_server::admin::{self, AdminConfig};
use iwbtg_server::db;
use iwbtg_server::mail::Mailer;

use crate::support::{self, TempDir, hash_slot};

const PASSWORD: &str = "fifteen chars!!";
/// The RFC 6238 SHA-256 secret the admin unit test pins.
const TOTP_SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA====";
const SESSION: &str = "__Host-iwbtg_session";
const CSRF: &str = "__Host-iwbtg_csrf";
const ADMIN_COOKIE: &str = "__Host-iwbtg_admin";
const ADMIN_CSRF: &str = "__Host-iwbtg_admin_csrf";
const PACKAGE: &str = "test.game";
const VERSION: &str = "1.2.3";
const HASH: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

struct Fixture {
    _dir: TempDir,
    pool: SqlitePool,
    public: Router,
    admin: Router,
    emails: mpsc::Receiver<String>,
}

async fn fixture(tag: &str) -> Fixture {
    let dir = TempDir::new(tag);
    let pool = db::connect(&dir.path().join("iwbtg.db"))
        .await
        .expect("open and migrate the database");
    let catalog = serde_json::json!({
        "files": [{
            "id": PACKAGE,
            "version": VERSION,
            "filename": format!("{HASH}.iwbz"),
            "gameplay_hash": HASH,
        }],
    });
    std::fs::write(dir.path().join("catalog.json"), catalog.to_string()).expect("write the catalog");

    let (addr, emails) = crate::reset::mock_smtp().await;
    let mailer = Mailer::from_url(&format!("smtp://{addr}"), "noreply@example.com")
        .expect("a mock mailer")
        .with_admin_addresses(vec!["admin@example.com".to_owned()]);
    let public = iwbtg_server::app_with_mailer(pool.clone(), Some(dir.path().to_path_buf()), mailer);

    let admin_id = register(&public, "203.0.113.90", "Root").await;
    let state = iwbtg_server::app_state(pool.clone(), None, Mailer::disabled());
    let config = AdminConfig::new(vec![admin_id], TOTP_SECRET).expect("the test admin config");
    Fixture {
        _dir: dir,
        pool,
        public,
        admin: admin::app(state, config),
        emails,
    }
}

async fn register(public: &Router, ip: &str, username: &str) -> i64 {
    let _hash_slot = hash_slot().await;
    let response = public
        .clone()
        .oneshot(
            Request::post("/auth/register")
                .header(header::CONTENT_TYPE, "application/json")
                .header("cf-connecting-ip", ip)
                .body(Body::from(
                    serde_json::json!({ "username": username, "password": PASSWORD }).to_string(),
                ))
                .expect("a request"),
        )
        .await
        .expect("router must answer");
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("read the body");
    let body: Value = serde_json::from_slice(&bytes).expect("a JSON body");
    body["id"].as_i64().expect("an account id")
}

async fn sign_in(public: &Router, ip: &str, username: &str) -> String {
    let _hash_slot = hash_slot().await;
    let response = public
        .clone()
        .oneshot(
            Request::post("/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .header("cf-connecting-ip", ip)
                .body(Body::from(
                    serde_json::json!({ "login": username, "password": PASSWORD }).to_string(),
                ))
                .expect("a request"),
        )
        .await
        .expect("router must answer");
    let status = response.status();
    let headers = response.headers().clone();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("read the body");
    assert_eq!(
        status,
        StatusCode::OK,
        "sign-in as {username} failed: {}",
        String::from_utf8_lossy(&body)
    );
    support::set_cookie(&headers, SESSION).expect("the session cookie")
}

fn cookies(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("; ")
}

async fn get(router: &Router, uri: &str, pairs: &[(&str, &str)]) -> (StatusCode, HeaderMap, String) {
    let mut request = Request::get(uri);
    if !pairs.is_empty() {
        request = request.header(header::COOKIE, cookies(pairs));
    }
    let response = router
        .clone()
        .oneshot(request.body(Body::empty()).expect("a request"))
        .await
        .expect("router must answer");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("read the body");
    (status, headers, String::from_utf8_lossy(&bytes).into_owned())
}

async fn post_form(
    router: &Router,
    uri: &str,
    pairs: &[(&str, &str)],
    fields: &[(&str, &str)],
) -> StatusCode {
    let body = serde_urlencoded::to_string(fields).expect("a form body");
    let response = router
        .clone()
        .oneshot(
            Request::post(uri)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .header(header::COOKIE, cookies(pairs))
                .body(Body::from(body))
                .expect("a request"),
        )
        .await
        .expect("router must answer");
    response.status()
}

fn code_now() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("a modern clock")
        .as_secs();
    AdminConfig::new(vec![1], TOTP_SECRET)
        .expect("the test config")
        .code_at(now)
}

/// Signs in as the admin and unlocks the queue, returning the session and admin cookies.
async fn unlock(fixture: &Fixture, ip: &str) -> (String, String) {
    let session = sign_in(&fixture.public, ip, "Root").await;
    let (status, headers, html) = get(&fixture.admin, "/", &[(SESSION, &session)]).await;
    assert_eq!(status, StatusCode::OK);
    let token = support::hidden_csrf(&html);
    let csrf_cookie = support::set_cookie(&headers, ADMIN_CSRF).expect("the admin CSRF cookie");

    let body = serde_urlencoded::to_string([("code", code_now()), ("csrf", token)]).expect("a form body");
    let response = fixture
        .admin
        .clone()
        .oneshot(
            Request::post("/unlock")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .header(
                    header::COOKIE,
                    cookies(&[(SESSION, &session), (ADMIN_CSRF, &csrf_cookie)]),
                )
                .body(Body::from(body))
                .expect("a request"),
        )
        .await
        .expect("router must answer");
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let admin_cookie = support::set_cookie(response.headers(), ADMIN_COOKIE).expect("the admin cookie");
    (session, admin_cookie)
}

/// The admin queue page after unlocking: its CSRF field, cookie and HTML.
async fn queue_page(fixture: &Fixture, session: &str, admin: &str) -> (String, String, String) {
    let (status, headers, html) =
        get(&fixture.admin, "/", &[(SESSION, session), (ADMIN_COOKIE, admin)]).await;
    assert_eq!(status, StatusCode::OK);
    let token = support::hidden_csrf(&html);
    let cookie = support::set_cookie(&headers, ADMIN_CSRF).expect("the admin CSRF cookie");
    (token, cookie, html)
}

async fn decide(
    fixture: &Fixture,
    session: &str,
    admin: &str,
    csrf_cookie: &str,
    token: &str,
    action: &str,
    account_id: i64,
) -> StatusCode {
    post_form(
        &fixture.admin,
        &format!("/claim/{PACKAGE}/{action}"),
        &[
            (SESSION, session),
            (ADMIN_COOKIE, admin),
            (ADMIN_CSRF, csrf_cookie),
        ],
        &[("account_id", &account_id.to_string()), ("csrf", token)],
    )
    .await
}

/// Fetches the claim form for `PACKAGE` and returns its CSRF field and cookie.
async fn claim_form(public: &Router, session: &str) -> (String, String) {
    let (status, headers, html) =
        get(public, &format!("/games/{PACKAGE}/claim"), &[(SESSION, session)]).await;
    assert_eq!(status, StatusCode::OK);
    let token = support::hidden_csrf(&html);
    let cookie = support::set_cookie(&headers, CSRF).expect("the claim CSRF cookie");
    (token, cookie)
}

async fn request_claim(
    public: &Router,
    session: &str,
    token: &str,
    csrf_cookie: &str,
    evidence: &str,
) -> StatusCode {
    post_form(
        public,
        &format!("/games/{PACKAGE}/claim"),
        &[(SESSION, session), (CSRF, csrf_cookie)],
        &[("evidence", evidence), ("csrf", token)],
    )
    .await
}

async fn count(pool: &SqlitePool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.expect("count rows")
}

#[tokio::test]
async fn a_claim_needs_a_published_game_and_evidence() {
    let fixture = fixture("claims-validate").await;
    let _player = register(&fixture.public, "203.0.113.2", "Player").await;
    let session = sign_in(&fixture.public, "203.0.113.2", "Player").await;

    // An id absent from the catalog, or no catalog at all, is 404.
    let (status, _, _) = get(
        &fixture.public,
        "/games/not.published/claim",
        &[(SESSION, &session)],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (token, csrf_cookie) = claim_form(&fixture.public, &session).await;
    // The same CSRF pair against an id the catalog does not name is still 404.
    let status = post_form(
        &fixture.public,
        "/games/not.published/claim",
        &[(SESSION, &session), (CSRF, &csrf_cookie)],
        &[("evidence", "https://example.com"), ("csrf", &token)],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let status = request_claim(&fixture.public, &session, &token, &csrf_cookie, "   ").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        count(&fixture.pool, "SELECT COUNT(*) FROM creator_claims").await,
        0
    );

    let status = request_claim(
        &fixture.public,
        &session,
        &token,
        &csrf_cookie,
        "https://example.com/original",
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        count(
            &fixture.pool,
            "SELECT COUNT(*) FROM creator_claims WHERE state = 'pending'"
        )
        .await,
        1
    );

    // The same account asking again is the duplicate.
    let status = request_claim(
        &fixture.public,
        &session,
        &token,
        &csrf_cookie,
        "https://example.com/original",
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        count(&fixture.pool, "SELECT COUNT(*) FROM creator_claims").await,
        1
    );
}

#[tokio::test]
async fn an_approved_claim_grants_the_controls_and_the_catalog_overlay() {
    let mut fixture = fixture("claims-happy").await;
    let player_id = register(&fixture.public, "203.0.113.11", "Maker").await;
    let player = sign_in(&fixture.public, "203.0.113.11", "Maker").await;
    let _other_id = register(&fixture.public, "203.0.113.12", "Other").await;
    let other = sign_in(&fixture.public, "203.0.113.12", "Other").await;

    let (token, csrf_cookie) = claim_form(&fixture.public, &player).await;
    let status = request_claim(
        &fixture.public,
        &player,
        &token,
        &csrf_cookie,
        "https://example.com/original",
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);

    // Before approval the claimant and everyone else are refused, and nothing is written.
    let before_edit = post_form(
        &fixture.public,
        &format!("/creator/{PACKAGE}"),
        &[(SESSION, &player), (CSRF, &csrf_cookie)],
        &[("description", "too early"), ("csrf", &token)],
    )
    .await;
    assert_eq!(before_edit, StatusCode::FORBIDDEN);
    let other_edit = post_form(
        &fixture.public,
        &format!("/creator/{PACKAGE}"),
        &[(SESSION, &other), (CSRF, &csrf_cookie)],
        &[("description", "not mine"), ("csrf", &token)],
    )
    .await;
    assert_eq!(other_edit, StatusCode::FORBIDDEN);
    assert_eq!(count(&fixture.pool, "SELECT COUNT(*) FROM game_pages").await, 0);

    // The admin queue lists the pending claim, and the moderator approves it.
    let (admin_session, admin_cookie) = unlock(&fixture, "203.0.113.90").await;
    let (admin_token, admin_csrf, html) = queue_page(&fixture, &admin_session, &admin_cookie).await;
    assert!(html.contains("https://example.com/original"), "claim not listed");
    let status = decide(
        &fixture,
        &admin_session,
        &admin_cookie,
        &admin_csrf,
        &admin_token,
        "approve",
        player_id,
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);

    // The claimant now has the controls.
    let (status, headers, html) = get(&fixture.public, "/creator", &[(SESSION, &player)]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains(PACKAGE), "approved game missing from /creator");
    let creator_token = support::hidden_csrf(&html);
    let creator_cookie = support::set_cookie(&headers, CSRF).expect("the creator CSRF cookie");

    let description = "<b>Plain text & nothing more</b>";
    let status = post_form(
        &fixture.public,
        &format!("/creator/{PACKAGE}"),
        &[(SESSION, &player), (CSRF, &creator_cookie)],
        &[
            ("description", description),
            ("reuse_locked", "on"),
            ("csrf", &creator_token),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (stored_description, reuse_locked, updated_by): (String, i64, i64) =
        sqlx::query_as("SELECT description, reuse_locked, updated_by FROM game_pages WHERE package_id = ?1")
            .bind(PACKAGE)
            .fetch_one(&fixture.pool)
            .await
            .expect("the stored page");
    assert_eq!(stored_description, description);
    assert_eq!(reuse_locked, 1);
    assert_eq!(updated_by, player_id);

    // Plain text: the stored markup is escaped, never rendered as HTML.
    let (status, _, html) = get(&fixture.public, "/creator", &[(SESSION, &player)]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        html.contains("&lt;b&gt;Plain text &amp; nothing more&lt;/b&gt;"),
        "the description was not escaped"
    );
    assert!(
        !html.contains("<b>Plain text"),
        "the description rendered as HTML"
    );

    // Another account, even with the same CSRF pair, writes nothing.
    let status = post_form(
        &fixture.public,
        &format!("/creator/{PACKAGE}"),
        &[(SESSION, &other), (CSRF, &csrf_cookie)],
        &[("description", "not mine"), ("csrf", &creator_token)],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Version approval records the catalog's current version.
    let status = post_form(
        &fixture.public,
        &format!("/creator/{PACKAGE}/approve-version"),
        &[(SESSION, &player), (CSRF, &creator_cookie)],
        &[("csrf", &creator_token)],
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let approved: Option<String> =
        sqlx::query_scalar("SELECT approved_version FROM game_pages WHERE package_id = ?1")
            .bind(PACKAGE)
            .fetch_one(&fixture.pool)
            .await
            .expect("the stored page");
    assert_eq!(approved.as_deref(), Some(VERSION));

    // A takedown is stored and mailed to the admin addresses.
    let status = post_form(
        &fixture.public,
        &format!("/creator/{PACKAGE}/takedown"),
        &[(SESSION, &player), (CSRF, &creator_cookie)],
        &[("reason", "I want it gone"), ("csrf", &creator_token)],
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        count(
            &fixture.pool,
            "SELECT COUNT(*) FROM takedown_requests WHERE state = 'pending'"
        )
        .await,
        1
    );
    let email = tokio::time::timeout(Duration::from_secs(10), fixture.emails.recv())
        .await
        .expect("no takedown email arrived")
        .expect("the mock SMTP listener is alive");
    assert!(
        email.contains(PACKAGE),
        "the notice does not name the game: {email}"
    );

    // The admin queue shows the takedown.
    let (_, _, html) = queue_page(&fixture, &admin_session, &admin_cookie).await;
    assert!(html.contains("I want it gone"), "takedown not listed");

    // `/catalog.json` overlays the page fields and the file on disk stays package-only.
    let on_disk = std::fs::read(fixture._dir.path().join("catalog.json")).expect("the catalog file");
    let (status, _, body) = get(&fixture.public, "/catalog.json", &[]).await;
    assert_eq!(status, StatusCode::OK);
    let served: Value = serde_json::from_str(&body).expect("a JSON catalog");
    let entry = &served["files"][0];
    assert_eq!(entry["description"].as_str(), Some(description));
    assert_eq!(entry["reuse_locked"].as_bool(), Some(true));
    assert_eq!(
        std::fs::read(fixture._dir.path().join("catalog.json")).expect("the catalog file"),
        on_disk,
        "the catalog file was rewritten"
    );
}

#[tokio::test]
async fn a_rejected_claim_grants_nothing() {
    let fixture = fixture("claims-rejected").await;
    let first = register(&fixture.public, "203.0.113.21", "First").await;
    let first_session = sign_in(&fixture.public, "203.0.113.21", "First").await;
    let second = register(&fixture.public, "203.0.113.22", "Second").await;
    let second_session = sign_in(&fixture.public, "203.0.113.22", "Second").await;

    let (token, csrf_cookie) = claim_form(&fixture.public, &first_session).await;
    assert_eq!(
        request_claim(&fixture.public, &first_session, &token, &csrf_cookie, "first").await,
        StatusCode::SEE_OTHER
    );
    let (second_token, second_cookie) = claim_form(&fixture.public, &second_session).await;
    assert_eq!(
        request_claim(
            &fixture.public,
            &second_session,
            &second_token,
            &second_cookie,
            "second"
        )
        .await,
        StatusCode::SEE_OTHER
    );

    let (admin_session, admin_cookie) = unlock(&fixture, "203.0.113.90").await;
    let (admin_token, admin_csrf, _) = queue_page(&fixture, &admin_session, &admin_cookie).await;
    assert_eq!(
        decide(
            &fixture,
            &admin_session,
            &admin_cookie,
            &admin_csrf,
            &admin_token,
            "approve",
            first,
        )
        .await,
        StatusCode::SEE_OTHER
    );
    let (admin_token, admin_csrf, _) = queue_page(&fixture, &admin_session, &admin_cookie).await;
    assert_eq!(
        decide(
            &fixture,
            &admin_session,
            &admin_cookie,
            &admin_csrf,
            &admin_token,
            "reject",
            second,
        )
        .await,
        StatusCode::SEE_OTHER
    );

    let state: String =
        sqlx::query_scalar("SELECT state FROM creator_claims WHERE package_id = ?1 AND account_id = ?2")
            .bind(PACKAGE)
            .bind(second)
            .fetch_one(&fixture.pool)
            .await
            .expect("the second claim");
    assert_eq!(state, "rejected");

    // The rejected claimant gets 403 on every control.
    for (uri, fields) in [
        (
            format!("/creator/{PACKAGE}"),
            vec![("description", "no"), ("csrf", second_token.as_str())],
        ),
        (
            format!("/creator/{PACKAGE}/approve-version"),
            vec![("csrf", second_token.as_str())],
        ),
        (
            format!("/creator/{PACKAGE}/takedown"),
            vec![("reason", "no"), ("csrf", second_token.as_str())],
        ),
    ] {
        let status = post_form(
            &fixture.public,
            &uri,
            &[(SESSION, &second_session), (CSRF, &second_cookie)],
            &fields,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri} was allowed");
    }
    assert_eq!(count(&fixture.pool, "SELECT COUNT(*) FROM game_pages").await, 0);
    assert_eq!(
        count(&fixture.pool, "SELECT COUNT(*) FROM takedown_requests").await,
        0
    );
}
