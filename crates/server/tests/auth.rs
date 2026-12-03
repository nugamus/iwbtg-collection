//! Registration and password sign-in through the real router (#156; docs/ARCHITECTURE.md, Accounts
//! and sign-in).

use std::time::Duration;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tower::ServiceExt;

use iwbtg_server::db;

use crate::support::{TempDir, hash_slot};

/// Exactly 15 characters: the documented floor without a breach list.
const PASSWORD: &str = "fifteen chars!!";

/// A real migrated file database: registration writes rows, so the in-memory schema-less pool
/// the other tests use is not enough.
async fn pool(tag: &str) -> (TempDir, SqlitePool) {
    let dir = TempDir::new(tag);
    let path = dir.path().join("iwbtg.db");
    let pool = db::connect(&path).await.expect("open and migrate the database");
    (dir, pool)
}

/// Sends one request through the real router and returns the raw pieces.
async fn send(pool: &SqlitePool, request: Request<Body>) -> (StatusCode, HeaderMap, Vec<u8>) {
    let _hash_slot = hash_slot().await;
    let response = iwbtg_server::app(pool.clone(), None)
        .oneshot(request)
        .await
        .expect("router must answer");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("read the body")
        .to_vec();
    (status, headers, bytes)
}

async fn json_post(pool: &SqlitePool, uri: &str, body: Value) -> (StatusCode, HeaderMap, Value) {
    let request = Request::post(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let (status, headers, bytes) = send(pool, request).await;
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("a JSON body")
    };
    (status, headers, body)
}

async fn post(pool: &SqlitePool, uri: &str, body: Value) -> (StatusCode, Value) {
    let (status, _headers, body) = json_post(pool, uri, body).await;
    (status, body)
}

async fn get_page(pool: &SqlitePool, uri: &str) -> (StatusCode, HeaderMap, String) {
    let (status, headers, bytes) =
        send(pool, Request::get(uri).body(Body::empty()).expect("a request")).await;
    (status, headers, String::from_utf8(bytes).expect("HTML"))
}

async fn form_post(
    pool: &SqlitePool,
    uri: &str,
    fields: &[(&str, &str)],
    cookie: Option<&str>,
) -> (StatusCode, HeaderMap, String) {
    let body = serde_urlencoded::to_string(fields).expect("a form body");
    let mut request = Request::post(uri).header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    let (status, headers, bytes) = send(pool, request.body(Body::from(body)).unwrap()).await;
    (status, headers, String::from_utf8(bytes).expect("HTML"))
}

/// The value of one `Set-Cookie` header, without its attributes.
fn set_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|value| {
            let (key, rest) = value.split_once('=')?;
            (key == name).then(|| rest.split(';').next().unwrap_or_default().to_owned())
        })
}

/// The hidden CSRF field the form page rendered.
fn hidden_csrf(html: &str) -> String {
    let marker = "name=\"csrf\" value=\"";
    let start = html.find(marker).expect("a csrf field") + marker.len();
    let rest = &html[start..];
    rest[..rest.find('"').expect("the closing quote")].to_owned()
}

async fn register(
    pool: &SqlitePool,
    username: &str,
    email: Option<&str>,
    password: &str,
) -> (StatusCode, Value) {
    let mut body = json!({ "username": username, "password": password });
    if let Some(email) = email {
        body["email"] = json!(email);
    }
    post(pool, "/auth/register", body).await
}

async fn sign_in(pool: &SqlitePool, login: &str, password: &str) -> (StatusCode, Value) {
    post(
        pool,
        "/auth/login",
        json!({ "login": login, "password": password }),
    )
    .await
}

async fn count(pool: &SqlitePool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.expect("count rows")
}

#[tokio::test]
async fn register_creates_the_account_and_signs_in_by_name_canonical_or_email() {
    let (_dir, pool) = pool("register").await;

    let (status, body) = register(&pool, "Foo Bar", Some("Foo@Example.com"), PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["username"], "Foo Bar");
    assert!(body["id"].as_i64().expect("an id") > 0);

    // Stored as typed, canonical and with the address lowercased (docs/ARCHITECTURE.md).
    let (canonical, email): (String, Option<String>) =
        sqlx::query_as("SELECT username_canonical, email FROM accounts")
            .fetch_one(&pool)
            .await
            .expect("read the account");
    assert_eq!(canonical, "foo_bar");
    assert_eq!(email.as_deref(), Some("foo@example.com"));

    for login in ["Foo Bar", "foo_bar", "foo@example.com"] {
        let (status, body) = sign_in(&pool, login, PASSWORD).await;
        assert_eq!(status, StatusCode::OK, "signing in as {login}");
        assert_eq!(body["username"], "Foo Bar");
    }

    // The request field may also be called `username`, as the native client's form will.
    let (status, _) = post(
        &pool,
        "/auth/login",
        json!({ "username": "Foo Bar", "password": PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn the_password_is_argon2id_at_the_documented_parameters() {
    let (_dir, pool) = pool("argon2").await;
    register(&pool, "Kid", None, PASSWORD).await;

    let hash: String = sqlx::query_scalar("SELECT password_hash FROM password_credentials")
        .fetch_one(&pool)
        .await
        .expect("read the hash");
    // PHC string: algorithm, version, and m=19456 KiB, t=2, p=1 (docs/ARCHITECTURE.md).
    assert!(
        hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
        "unexpected PHC string: {hash}"
    );
    assert!(!hash.contains(PASSWORD), "the password leaked into the hash");
}

#[tokio::test]
async fn canonical_usernames_are_unique() {
    let (_dir, pool) = pool("canonical").await;

    let (status, _) = register(&pool, "Foo Bar", None, PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED);

    // Same canonical form, different typing: one account only.
    let (status, _) = register(&pool, "foo_bar", None, PASSWORD).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM accounts").await, 1);
}

#[tokio::test]
async fn emails_are_unique_case_insensitively() {
    let (_dir, pool) = pool("email").await;

    let (status, _) = register(&pool, "One", Some("A@Example.com"), PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _) = register(&pool, "Two", Some("a@example.com"), PASSWORD).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM accounts").await, 1);
}

/// A deleted account releases its address but keeps its name reserved (#1052;
/// docs/ARCHITECTURE.md, Server).
#[tokio::test]
async fn a_deleted_account_frees_its_email_but_keeps_its_username() {
    let (_dir, pool) = pool("deleted").await;

    let (status, body) = register(&pool, "Gone", Some("gone@example.com"), PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED);
    let id = body["id"].as_i64().expect("an id");

    // The deletion endpoint (#69) is not built yet: mark the row the way it will.
    sqlx::query("UPDATE accounts SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?1")
        .bind(id)
        .execute(&pool)
        .await
        .expect("soft delete the account");

    // The address is cleared at deletion, so the same person can register again.
    let email: Option<String> = sqlx::query_scalar("SELECT email FROM accounts WHERE id = ?1")
        .bind(id)
        .fetch_one(&pool)
        .await
        .expect("read the deleted account");
    assert_eq!(email, None, "a deleted account kept its email");
    let (status, _) = register(&pool, "Back", Some("gone@example.com"), PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED);

    // The name stays reserved: nobody can pose as the old account, and it cannot sign in.
    let (status, _) = register(&pool, "Gone", None, PASSWORD).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = sign_in(&pool, "Gone", PASSWORD).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// A duplicate username and a duplicate email must not be distinguishable from the answer.
#[tokio::test]
async fn both_collisions_share_one_message() {
    let (_dir, pool) = pool("collisions").await;
    register(&pool, "Taken", Some("taken@example.com"), PASSWORD).await;

    let (username_status, username_body) = register(&pool, "Taken", None, PASSWORD).await;
    let (email_status, email_body) = register(&pool, "Other", Some("taken@example.com"), PASSWORD).await;

    assert_eq!(username_status, StatusCode::CONFLICT);
    assert_eq!(email_status, StatusCode::CONFLICT);
    assert_eq!(username_body, email_body);
    assert!(username_body["error"].as_str().is_some());
}

#[tokio::test]
async fn usernames_follow_the_documented_rules() {
    let (_dir, pool) = pool("usernames").await;

    for invalid in [
        "ab",                        // too short
        "this name is way too long", // too long
        "bad!",                      // punctuation outside the allowed set
        "a  b",                      // doubled spaces
        "tab\tname",                 // whitespace that is not a space
        "José",                      // not ASCII letters/digits
    ] {
        let (status, body) = register(&pool, invalid, None, PASSWORD).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "accepted {invalid:?}");
        assert!(body["error"].as_str().is_some(), "no error for {invalid:?}");
    }

    // Surrounding spaces are trimmed before the name is stored.
    let (status, body) = register(&pool, "  Trimmed Name  ", None, PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["username"], "Trimmed Name");
}

/// The data-file blocklist refuses a name in any spelling; both register paths share the gate.
#[tokio::test]
async fn blocked_usernames_are_rejected_on_register() {
    let (_dir, pool) = pool("blocklist").await;

    for blocked in ["Admin", "4dm1n", "a_d_m_i_n"] {
        let (status, body) = register(&pool, blocked, None, PASSWORD).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "accepted {blocked:?}");
        assert_eq!(body["error"], "username is not allowed", "for {blocked:?}");
    }

    // A non-ASCII lookalike never reaches the blocklist: the charset rule refuses it first.
    let (status, body) = register(&pool, "Аdmin", None, PASSWORD).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().is_some());

    // A name that normalises differently is created as typed.
    let (status, body) = register(&pool, "Player One", None, PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["username"], "Player One");
}

#[tokio::test]
async fn passwords_need_fifteen_characters_and_are_capped() {
    let (_dir, pool) = pool("passwords").await;

    let (status, _) = register(&pool, "Fourteen", None, "fourteen chars").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = register(&pool, "Fifteen", None, "fifteen chars!!").await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _) = register(&pool, "TooLong", None, &"x".repeat(1025)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

/// Login must not say whether it was the name or the password that was wrong, and the two cases
/// answer with the same body.
#[tokio::test]
async fn a_wrong_password_and_an_unknown_account_get_the_same_401() {
    let (_dir, pool) = pool("login401").await;
    register(&pool, "Known", None, PASSWORD).await;

    let (wrong_status, wrong_body) = sign_in(&pool, "Known", "wrong password!!").await;
    let (unknown_status, unknown_body) = sign_in(&pool, "Nobody", PASSWORD).await;

    assert_eq!(wrong_status, StatusCode::UNAUTHORIZED);
    assert_eq!(unknown_status, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong_body, unknown_body);
}

/// Sets or clears `banned_at`, the column the review queue's ban action writes (#1586).
async fn set_banned(pool: &SqlitePool, username: &str, banned: bool) {
    sqlx::query(
        "UPDATE accounts
         SET banned_at = CASE WHEN ?2 THEN strftime('%Y-%m-%dT%H:%M:%fZ', 'now') ELSE NULL END
         WHERE username_canonical = lower(?1)",
    )
    .bind(username)
    .bind(banned)
    .execute(pool)
    .await
    .expect("set banned_at");
}

/// A banned account is indistinguishable from an unknown one at sign-in (#1586).
#[tokio::test]
async fn a_banned_account_gets_the_generic_sign_in_failure() {
    let (_dir, pool) = pool("banned-login").await;
    register(&pool, "Banned", None, PASSWORD).await;
    register(&pool, "Known", None, PASSWORD).await;
    set_banned(&pool, "Banned", true).await;

    let (banned_status, banned_body) = sign_in(&pool, "Banned", PASSWORD).await;
    let (wrong_status, wrong_body) = sign_in(&pool, "Known", "wrong password!!").await;

    assert_eq!(banned_status, StatusCode::UNAUTHORIZED);
    assert_eq!(wrong_status, StatusCode::UNAUTHORIZED);
    assert_eq!(banned_body, wrong_body);
}

/// Clearing `banned_at` is the support unban and restores sign-in (#1586).
#[tokio::test]
async fn unbanning_restores_sign_in() {
    let (_dir, pool) = pool("unban").await;
    register(&pool, "Returning", None, PASSWORD).await;
    set_banned(&pool, "Returning", true).await;

    let (status, _) = sign_in(&pool, "Returning", PASSWORD).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    set_banned(&pool, "Returning", false).await;
    let (status, _) = sign_in(&pool, "Returning", PASSWORD).await;
    assert_eq!(status, StatusCode::OK);
}

/// A session issued before the ban is refused on every authenticated route (#1586).
#[tokio::test]
async fn a_ban_stops_an_existing_session() {
    let (_dir, pool) = pool("banned-session").await;
    register(&pool, "Sneaky", None, PASSWORD).await;
    let (status, headers, _) = json_post(
        &pool,
        "/auth/login",
        json!({ "login": "Sneaky", "password": PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let token = set_cookie(&headers, "__Host-iwbtg_session").expect("the session cookie");

    set_banned(&pool, "Sneaky", true).await;

    let request = Request::post("/submissions")
        .header(header::COOKIE, format!("__Host-iwbtg_session={token}"))
        .body(Body::empty())
        .expect("a request");
    let (status, _, _) = send(&pool, request).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// The request helpers take the shared hash gate, so a helper changed to bypass it fails here
/// instead of flaking in a full parallel run (#1634).
#[tokio::test]
async fn a_sign_in_waits_for_the_hash_gate() {
    let (_dir, pool) = pool("hash-gate").await;
    register(&pool, "Queued", None, PASSWORD).await;

    let slot = hash_slot().await;
    assert!(
        tokio::time::timeout(Duration::from_millis(50), sign_in(&pool, "Queued", PASSWORD))
            .await
            .is_err(),
        "the sign-in did not wait for the hash gate"
    );
    drop(slot);

    let (status, _) = sign_in(&pool, "Queued", PASSWORD).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn email_is_optional_and_missing_addresses_do_not_collide() {
    let (_dir, pool) = pool("no-email").await;

    let (status, _) = register(&pool, "One", None, PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = register(&pool, "Two", Some("   "), PASSWORD).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM accounts").await, 2);
}

#[tokio::test]
async fn invalid_emails_are_rejected() {
    let (_dir, pool) = pool("bad-email").await;

    for invalid in [
        "no-at-sign",
        "foo@",
        "@example.com",
        "foo@example",
        "foo@@example.com",
    ] {
        let (status, _) = register(&pool, "Kid", Some(invalid), PASSWORD).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "accepted {invalid:?}");
    }
}

/// Each sign-in is a fresh opaque session: a new token, only its hash stored, and the documented
/// `__Host-` cookie attributes (docs/ARCHITECTURE.md, Accounts and sign-in; #157).
#[tokio::test]
async fn a_sign_in_creates_a_new_hashed_session_and_sets_the_host_cookie() {
    let (_dir, pool) = pool("session").await;
    register(&pool, "Foo Bar", None, PASSWORD).await;

    let (status, first_headers, _) = json_post(
        &pool,
        "/auth/login",
        json!({ "login": "Foo Bar", "password": PASSWORD }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let first_token = set_cookie(&first_headers, "__Host-iwbtg_session").expect("a session cookie");
    assert_eq!(first_token.len(), 64, "the token is 32 bytes of hex");
    let raw_cookie = first_headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find(|value| value.starts_with("__Host-iwbtg_session="))
        .expect("the session Set-Cookie");
    for attribute in ["Path=/", "HttpOnly", "Secure", "SameSite=Lax", "Max-Age=2592000"] {
        assert!(
            raw_cookie.contains(attribute),
            "missing {attribute}: {raw_cookie}"
        );
    }

    let (_, second_headers, _) = json_post(
        &pool,
        "/auth/login",
        json!({ "login": "Foo Bar", "password": PASSWORD }),
    )
    .await;
    let second_token = set_cookie(&second_headers, "__Host-iwbtg_session").expect("a second session cookie");
    assert_ne!(first_token, second_token, "a sign-in reused a token");

    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 2);
    let hashes: Vec<Vec<u8>> = sqlx::query_scalar("SELECT token_hash FROM sessions")
        .fetch_all(&pool)
        .await
        .expect("read the token hashes");
    assert_eq!(hashes.len(), 2);
    for hash in hashes {
        assert_eq!(hash.len(), 32, "not a SHA-256");
        assert_ne!(hash, first_token.as_bytes(), "the token itself was stored");
    }
}

/// The form pages set the double-submit cookie and embed the same token.
#[tokio::test]
async fn form_pages_set_a_csrf_cookie_and_embed_the_token() {
    let (_dir, pool) = pool("csrf-pages").await;

    let (status, headers, html) = get_page(&pool, "/login").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers
            .get(header::CONTENT_TYPE)
            .expect("a content type")
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    let login_csrf = set_cookie(&headers, "__Host-iwbtg_csrf").expect("a csrf cookie");
    assert_eq!(hidden_csrf(&html), login_csrf);
    assert!(html.contains("autocomplete=\"current-password\""));
    assert!(html.contains("name=\"csrf\""));

    let (_, headers, html) = get_page(&pool, "/register").await;
    let register_csrf = set_cookie(&headers, "__Host-iwbtg_csrf").expect("a csrf cookie");
    assert_eq!(hidden_csrf(&html), register_csrf);
    assert!(html.contains("autocomplete=\"new-password\""));
    assert_ne!(login_csrf, register_csrf, "a token was reused across pages");
}

/// A form without the matching cookie/token pair never reaches the credential check.
#[tokio::test]
async fn a_form_post_without_the_csrf_pair_is_forbidden_and_changes_nothing() {
    let (_dir, pool) = pool("csrf-reject").await;
    register(&pool, "Foo Bar", None, PASSWORD).await;

    let (_, _headers, html) = get_page(&pool, "/login").await;
    let csrf = hidden_csrf(&html);
    let cookie = format!("__Host-iwbtg_csrf={csrf}");

    // No cookie at all.
    let (status, _, _) = form_post(
        &pool,
        "/login",
        &[("login", "Foo Bar"), ("password", PASSWORD), ("csrf", &csrf)],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // A cookie, but a different hidden token.
    let (status, _, html) = form_post(
        &pool,
        "/login",
        &[("login", "Foo Bar"), ("password", PASSWORD), ("csrf", "00")],
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(html.contains("form expired"));

    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 0);
}

/// The happy path: a CSRF-checked form sign-in creates a session and shows who it is.
#[tokio::test]
async fn a_form_sign_in_with_csrf_creates_a_session() {
    let (_dir, pool) = pool("form-login").await;
    register(&pool, "Foo Bar", None, PASSWORD).await;

    let (_, _headers, html) = get_page(&pool, "/login").await;
    let csrf = hidden_csrf(&html);
    let cookie = format!("__Host-iwbtg_csrf={csrf}");

    let (status, headers, html) = form_post(
        &pool,
        "/login",
        &[("login", "Foo Bar"), ("password", PASSWORD), ("csrf", &csrf)],
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Signed in as Foo Bar."), "{html}");
    assert!(set_cookie(&headers, "__Host-iwbtg_session").is_some());
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 1);
}

/// The register form goes through the same rules and creates the account, without a session.
#[tokio::test]
async fn a_form_registration_with_csrf_creates_the_account() {
    let (_dir, pool) = pool("form-register").await;

    let (_, _headers, html) = get_page(&pool, "/register").await;
    let csrf = hidden_csrf(&html);
    let cookie = format!("__Host-iwbtg_csrf={csrf}");

    let (status, _, html) = form_post(
        &pool,
        "/register",
        &[
            ("username", "Form Kid"),
            ("email", "Form@Example.com"),
            ("password", PASSWORD),
            ("csrf", &csrf),
        ],
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Account created, Form Kid."), "{html}");

    let (canonical, email): (String, Option<String>) =
        sqlx::query_as("SELECT username_canonical, email FROM accounts")
            .fetch_one(&pool)
            .await
            .expect("read the account");
    assert_eq!(canonical, "form_kid");
    assert_eq!(email.as_deref(), Some("form@example.com"));
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 0);
}

/// The form path reports the same validation answers as the JSON one, as HTML.
#[tokio::test]
async fn a_form_error_re_renders_the_form_with_the_message() {
    let (_dir, pool) = pool("form-error").await;

    let (_, _headers, html) = get_page(&pool, "/register").await;
    let csrf = hidden_csrf(&html);
    let cookie = format!("__Host-iwbtg_csrf={csrf}");

    let (status, _, html) = form_post(
        &pool,
        "/register",
        &[("username", "ab"), ("password", PASSWORD), ("csrf", &csrf)],
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(html.contains("username must be 3 to 15 characters"), "{html}");
    // The re-rendered form still carries a usable token and its cookie.
    assert!(html.contains("name=\"csrf\""));
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM accounts").await, 0);
}

/// Sends a request through an existing router, so limiter state survives across requests.
async fn shared(router: &axum::Router, request: Request<Body>) -> (StatusCode, HeaderMap, Vec<u8>) {
    let _hash_slot = hash_slot().await;
    let response = router.clone().oneshot(request).await.expect("router must answer");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("read the body")
        .to_vec();
    (status, headers, bytes)
}

async fn shared_status(router: &axum::Router, request: Request<Body>) -> (StatusCode, HeaderMap) {
    let (status, headers, _) = shared(router, request).await;
    (status, headers)
}

/// The `Set-Cookie` that clears the session: an empty value with `Max-Age=0`.
fn assert_clearing_session_cookie(headers: &HeaderMap) {
    let raw = headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find(|value| value.starts_with("__Host-iwbtg_session="))
        .expect("a clearing session cookie");
    assert!(raw.starts_with("__Host-iwbtg_session=;"), "{raw}");
    for attribute in ["Path=/", "HttpOnly", "Secure", "SameSite=Lax", "Max-Age=0"] {
        assert!(raw.contains(attribute), "missing {attribute}: {raw}");
    }
}

/// The token no longer opens a protected endpoint; `Session` answers before the body is read.
async fn assert_revoked(pool: &SqlitePool, token: &str) {
    let request = Request::post("/submissions")
        .header(header::COOKIE, format!("__Host-iwbtg_session={token}"))
        .body(Body::empty())
        .unwrap();
    let (status, _, _) = send(pool, request).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// A sign-out deletes the presented session and tells the client to drop the cookie. Repeat and
/// unknown tokens are still `204`, and no row is created (#1491).
#[tokio::test]
async fn logout_deletes_the_session_and_expires_the_cookie() {
    let (_dir, pool) = pool("logout").await;
    register(&pool, "Foo Bar", None, PASSWORD).await;

    let (_, first_headers, _) = json_post(
        &pool,
        "/auth/login",
        json!({ "login": "Foo Bar", "password": PASSWORD }),
    )
    .await;
    let first = set_cookie(&first_headers, "__Host-iwbtg_session").expect("a session cookie");
    let (_, second_headers, _) = json_post(
        &pool,
        "/auth/login",
        json!({ "login": "Foo Bar", "password": PASSWORD }),
    )
    .await;
    let second = set_cookie(&second_headers, "__Host-iwbtg_session").expect("a second session cookie");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 2);

    // The cookie token.
    let request = Request::post("/auth/logout")
        .header(header::COOKIE, format!("__Host-iwbtg_session={first}"))
        .body(Body::empty())
        .unwrap();
    let (status, headers, _) = send(&pool, request).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_clearing_session_cookie(&headers);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 1);
    assert_revoked(&pool, &first).await;

    // The bearer token.
    let request = Request::post("/auth/logout")
        .header(header::AUTHORIZATION, format!("Bearer {second}"))
        .body(Body::empty())
        .unwrap();
    let (status, headers, _) = send(&pool, request).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_clearing_session_cookie(&headers);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 0);
    assert_revoked(&pool, &second).await;

    // A repeat and an unknown token are both success, and add no row.
    for token in [first.as_str(), "no such token"] {
        let request = Request::post("/auth/logout")
            .header(header::COOKIE, format!("__Host-iwbtg_session={token}"))
            .body(Body::empty())
            .unwrap();
        let (status, headers, _) = send(&pool, request).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_clearing_session_cookie(&headers);
    }
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 0);
}

/// The web form needs the double-submit pair before it deletes anything (#1491).
#[tokio::test]
async fn a_form_logout_needs_the_csrf_pair() {
    let (_dir, pool) = pool("form-logout").await;
    register(&pool, "Foo Bar", None, PASSWORD).await;
    let (_, login_headers, _) = json_post(
        &pool,
        "/auth/login",
        json!({ "login": "Foo Bar", "password": PASSWORD }),
    )
    .await;
    let session = set_cookie(&login_headers, "__Host-iwbtg_session").expect("a session cookie");

    let (_, _headers, html) = get_page(&pool, "/login").await;
    let csrf = hidden_csrf(&html);
    let both = format!("__Host-iwbtg_session={session}; __Host-iwbtg_csrf={csrf}");

    // No CSRF cookie: the session stays.
    let (status, _, _) = form_post(
        &pool,
        "/logout",
        &[("csrf", &csrf)],
        Some(&format!("__Host-iwbtg_session={session}")),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 1);

    // A cookie, but a different hidden token: still nothing happens.
    let (status, _, html) = form_post(&pool, "/logout", &[("csrf", "00")], Some(&both)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(html.contains("form expired"));
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 1);

    // The pair deletes the row and clears the cookie.
    let (status, headers, html) = form_post(&pool, "/logout", &[("csrf", &csrf)], Some(&both)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Signed out."), "{html}");
    assert_clearing_session_cookie(&headers);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 0);
}

/// An expired token is rejected, and the lookup purges it; a live one still works (#1491).
#[tokio::test]
async fn an_expired_session_is_rejected_and_purged_on_lookup() {
    let (_dir, pool) = pool("expired").await;
    register(&pool, "Foo Bar", None, PASSWORD).await;
    let (_, headers, _) = json_post(
        &pool,
        "/auth/login",
        json!({ "login": "Foo Bar", "password": PASSWORD }),
    )
    .await;
    let live = set_cookie(&headers, "__Host-iwbtg_session").expect("a session cookie");

    let account_id: i64 = sqlx::query_scalar("SELECT id FROM accounts")
        .fetch_one(&pool)
        .await
        .expect("read the account id");
    let expired = "expired-session-token";
    sqlx::query(
        "INSERT INTO sessions (id, account_id, token_hash, expires_at)
         VALUES ('expired', ?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 minute'))",
    )
    .bind(account_id)
    .bind(Sha256::digest(expired.as_bytes()).to_vec())
    .execute(&pool)
    .await
    .expect("insert an expired session");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 2);

    // Rejected, and its row is gone; the live session is untouched.
    assert_revoked(&pool, expired).await;
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 1);

    // The live token still authenticates: an empty body is a bad replay, not a missing session.
    let request = Request::post("/submissions")
        .header(header::COOKIE, format!("__Host-iwbtg_session={live}"))
        .body(Body::empty())
        .unwrap();
    let (status, _, _) = send(&pool, request).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

/// Opening the database removes rows that expired while the server was down (#1491).
#[tokio::test]
async fn startup_purges_expired_sessions_only() {
    let dir = TempDir::new("startup-purge");
    let path = dir.path().join("iwbtg.db");
    let pool = db::connect(&path).await.expect("open and migrate the database");
    register(&pool, "Foo Bar", None, PASSWORD).await;
    let (_, headers, _) = json_post(
        &pool,
        "/auth/login",
        json!({ "login": "Foo Bar", "password": PASSWORD }),
    )
    .await;
    set_cookie(&headers, "__Host-iwbtg_session").expect("a session cookie");

    let account_id: i64 = sqlx::query_scalar("SELECT id FROM accounts")
        .fetch_one(&pool)
        .await
        .expect("read the account id");
    sqlx::query(
        "INSERT INTO sessions (id, account_id, token_hash, expires_at)
         VALUES ('expired', ?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 minute'))",
    )
    .bind(account_id)
    .bind(Sha256::digest(b"expired-session-token").to_vec())
    .execute(&pool)
    .await
    .expect("insert an expired session");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 2);

    pool.close().await;
    let pool = db::connect(&path).await.expect("reopen the database");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 1);
    let expired_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sessions
         WHERE expires_at <= strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
    )
    .fetch_one(&pool)
    .await
    .expect("count the expired rows");
    assert_eq!(expired_rows, 0);
}

fn login_request(ip: &str, forwarded: Option<&str>, login: &str) -> Request<Body> {
    let mut request = Request::post("/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .header("cf-connecting-ip", ip);
    if let Some(forwarded) = forwarded {
        request = request.header("x-forwarded-for", forwarded);
    }
    request
        .body(Body::from(
            json!({ "login": login, "password": PASSWORD }).to_string(),
        ))
        .expect("a request")
}

fn register_request(ip: &str, username: &str) -> Request<Body> {
    let body = json!({ "username": username, "password": PASSWORD }).to_string();
    Request::post("/auth/register")
        .header(header::CONTENT_TYPE, "application/json")
        .header("cf-connecting-ip", ip)
        .body(Body::from(body))
        .expect("a request")
}

/// Rule 1: the key is `CF-Connecting-IP`. Changing a forged `X-Forwarded-For` must not reset the
/// window, and a different real CF address must not share it (#161).
#[tokio::test]
async fn the_cf_header_is_the_key_and_x_forwarded_for_is_ignored() {
    let (_dir, pool) = pool("rate-ip").await;
    let router = iwbtg_server::app(pool.clone(), None);
    let ip = "203.0.113.7";

    for attempt in 0..10 {
        let request = login_request(
            ip,
            Some(&format!("10.0.0.{attempt}")),
            &format!("Nobody {attempt}"),
        );
        let (status, _) = shared_status(&router, request).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "attempt {attempt}");
    }

    // The same CF address with a brand-new forged X-Forwarded-For is still the same window.
    let (status, headers) =
        shared_status(&router, login_request(ip, Some("198.18.0.1"), "Nobody again")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(
        headers.get(header::RETRY_AFTER).is_some(),
        "a 429 without Retry-After"
    );

    // A different CF address has its own window.
    let (status, _) = shared_status(&router, login_request("203.0.113.8", None, "Nobody other")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// The account half of the limit travels across addresses: ten attempts against one name exhaust
/// it even when every attempt comes from a different CF IP.
#[tokio::test]
async fn a_login_is_limited_per_account_across_addresses() {
    let (_dir, pool) = pool("rate-account").await;
    let router = iwbtg_server::app(pool.clone(), None);

    for attempt in 0..10 {
        let ip = format!("198.51.100.{attempt}");
        let (status, _) = shared_status(&router, login_request(&ip, None, "Target")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "attempt {attempt}");
    }

    // Same canonical account, fresh address, different casing.
    let (status, headers) = shared_status(&router, login_request("198.51.100.200", None, "target")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(headers.get(header::RETRY_AFTER).is_some());
}

/// Registration is limited per address: five requests, then 429, while another address is fine.
#[tokio::test]
async fn registration_is_limited_per_address() {
    let (_dir, pool) = pool("rate-register").await;
    let router = iwbtg_server::app(pool.clone(), None);
    let ip = "203.0.113.9";

    // "ab" is invalid, so these are cheap 400s that still count against the window.
    for attempt in 0..5 {
        let (status, _) = shared_status(&router, register_request(ip, "ab")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "attempt {attempt}");
    }

    let (status, headers) = shared_status(&router, register_request(ip, "ab")).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(headers.get(header::RETRY_AFTER).is_some());
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM accounts").await, 0);

    let (status, _) = shared_status(&router, register_request("203.0.113.10", "ab")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "another address was limited");
}
