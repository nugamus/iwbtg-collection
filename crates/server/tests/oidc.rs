//! Google and Discord sign-in through the real router, against a local stub provider (#158;
//! docs/ARCHITECTURE.md, Accounts and sign-in).
//!
//! CI never calls Google or Discord. The stub serves discovery, a JWKS and a token endpoint on
//! `127.0.0.1:0`, and signs ID tokens with a generated RSA key, so the whole flow runs offline.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::{Form, State};
use axum::http::{HeaderMap, Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine as _;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use rand_core::OsRng;
use rsa::RsaPrivateKey;
use rsa::pkcs8::{EncodePrivateKey, LineEnding};
use rsa::traits::PublicKeyParts;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use iwbtg_server::mail::Mailer;
use iwbtg_server::oidc::{OidcConfig, ProviderConfig};

use crate::support::{hash_slot, hidden_csrf, pool, send as send_bytes, set_cookie};

const CLIENT_ID: &str = "test-client";
const CLIENT_SECRET: &str = "test-secret";
/// Exactly 15 characters: the documented floor without a breach list.
const PASSWORD: &str = "fifteen chars!!";

const PENDING_COOKIE: &str = "__Host-iwbtg_oidc";
const CSRF_COOKIE: &str = "__Host-iwbtg_csrf";
const SESSION_COOKIE: &str = "__Host-iwbtg_session";

fn router(pool: &SqlitePool, stub: &StubProvider) -> Router {
    let provider = ProviderConfig {
        client_id: CLIENT_ID.to_owned(),
        client_secret: CLIENT_SECRET.to_owned(),
        base_url: stub.base_url.clone(),
    };
    let config = OidcConfig {
        public_url: "https://iwbtg.test".to_owned(),
        google: Some(provider.clone()),
        discord: Some(provider),
    };
    iwbtg_server::app_with_oidc(pool.clone(), None, Mailer::disabled(), Some(config))
}

async fn count(pool: &SqlitePool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.expect("count rows")
}

// --- the stub provider -------------------------------------------------------------------------

#[derive(Clone)]
struct StubProvider {
    base_url: String,
    private_pem: String,
    kid: String,
    token: Arc<Mutex<TokenSpec>>,
}

#[derive(Default, Clone)]
struct TokenSpec {
    id_token: String,
    reject: bool,
}

#[derive(Clone)]
struct StubState {
    issuer: String,
    jwks: Value,
    token: Arc<Mutex<TokenSpec>>,
}

impl StubProvider {
    /// The discovery host, its key, and a token endpoint that returns whatever the test published.
    async fn start() -> Self {
        let private = RsaPrivateKey::new(&mut OsRng, 2048).expect("generate a test RSA key");
        let public = private.to_public_key();
        let kid = "test-key".to_owned();
        let jwks = json!({
            "keys": [{
                "kty": "RSA",
                "kid": kid,
                "use": "sig",
                "alg": "RS256",
                "n": base64url(public.n().to_bytes_be()),
                "e": base64url(public.e().to_bytes_be()),
            }]
        });
        let private_pem = private
            .to_pkcs8_pem(LineEnding::LF)
            .expect("encode the test key")
            .to_string();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind the stub provider");
        let base_url = format!("http://{}", listener.local_addr().expect("a stub address"));
        let token = Arc::new(Mutex::new(TokenSpec::default()));
        let state = StubState {
            issuer: base_url.clone(),
            jwks,
            token: token.clone(),
        };
        let app = Router::new()
            .route("/.well-known/openid-configuration", get(discovery))
            .route("/jwks", get(jwks_endpoint))
            .route("/authorize", get(|| async { StatusCode::OK }))
            .route("/token", post(token_endpoint))
            .with_state(state);
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        Self {
            base_url,
            private_pem,
            kid,
            token,
        }
    }

    fn sign(&self, claims: &TestClaims) -> String {
        sign_with(&self.private_pem, &self.kid, claims)
    }

    fn publish(&self, id_token: String) {
        let mut spec = self.token.lock().expect("stub token lock");
        spec.id_token = id_token;
        spec.reject = false;
    }

    fn reject_exchange(&self) {
        self.token.lock().expect("stub token lock").reject = true;
    }
}

async fn discovery(State(stub): State<StubState>) -> Json<Value> {
    Json(json!({
        "issuer": stub.issuer,
        "authorization_endpoint": format!("{}/authorize", stub.issuer),
        "token_endpoint": format!("{}/token", stub.issuer),
        "jwks_uri": format!("{}/jwks", stub.issuer),
    }))
}

async fn jwks_endpoint(State(stub): State<StubState>) -> Json<Value> {
    Json(stub.jwks)
}

async fn token_endpoint(
    State(stub): State<StubState>,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let spec = stub.token.lock().expect("stub token lock").clone();
    // The verifier must reach the token endpoint; a stolen code is otherwise enough.
    let verifier_present = form
        .get("code_verifier")
        .is_some_and(|verifier| !verifier.is_empty());
    if spec.reject || !verifier_present {
        return StatusCode::BAD_REQUEST.into_response();
    }
    Json(json!({ "id_token": spec.id_token })).into_response()
}

#[derive(Serialize, Clone)]
struct TestClaims {
    sub: String,
    email: Option<String>,
    email_verified: Option<bool>,
    nonce: Option<String>,
    iss: String,
    aud: String,
    exp: u64,
}

impl TestClaims {
    fn new(stub: &StubProvider, sub: &str, email: Option<&str>, verified: bool, nonce: Option<&str>) -> Self {
        Self {
            sub: sub.to_owned(),
            email: email.map(str::to_owned),
            email_verified: email.map(|_| verified),
            nonce: nonce.map(str::to_owned),
            iss: stub.base_url.clone(),
            aud: CLIENT_ID.to_owned(),
            exp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("the clock is after the epoch")
                .as_secs()
                + 600,
        }
    }
}

fn sign_with(pem: &str, kid: &str, claims: &TestClaims) -> String {
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some(kid.to_owned());
    let key = EncodingKey::from_rsa_pem(pem.as_bytes()).expect("a test signing key");
    jsonwebtoken::encode(&header, claims, &key).expect("sign a test ID token")
}

/// A key the stub's JWKS does not contain.
fn untrusted_pem() -> String {
    RsaPrivateKey::new(&mut OsRng, 2048)
        .expect("generate another RSA key")
        .to_pkcs8_pem(LineEnding::LF)
        .expect("encode the other key")
        .to_string()
}

fn base64url(bytes: Vec<u8>) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

// --- request helpers ---------------------------------------------------------------------------

async fn send(router: &Router, request: Request<Body>) -> (StatusCode, HeaderMap, String) {
    let (status, headers, bytes) = send_bytes(router, request).await;
    (status, headers, String::from_utf8_lossy(&bytes).into_owned())
}

fn get_request(uri: &str, ip: &str, cookie: Option<&str>) -> Request<Body> {
    let mut request = Request::get(uri).header("cf-connecting-ip", ip);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.body(Body::empty()).expect("a request")
}

fn form_request(uri: &str, fields: &[(&str, &str)], ip: &str, cookie: Option<&str>) -> Request<Body> {
    let body = serde_urlencoded::to_string(fields).expect("a form body");
    let mut request = Request::post(uri)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("cf-connecting-ip", ip);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.body(Body::from(body)).expect("a request")
}

fn location(headers: &HeaderMap) -> String {
    headers
        .get(header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .expect("a Location header")
        .to_owned()
}

fn query_param(url: &str, name: &str) -> String {
    let query = url.split_once('?').expect("a query string").1;
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find_map(|(key, value)| (key == name).then(|| value.to_owned()))
        .unwrap_or_else(|| panic!("{name} missing from {url}"))
}

/// Starts a sign-in, then drives the callback with the ID token the test chose.
async fn callback_with(
    router: &Router,
    stub: &StubProvider,
    claims: impl FnOnce(&str) -> String,
    ip: &str,
) -> (StatusCode, HeaderMap, String) {
    let (state, nonce) = start(router, "google", ip).await;
    stub.publish(claims(&nonce));
    callback(router, "google", "code", &state, ip).await
}

async fn start(router: &Router, provider: &str, ip: &str) -> (String, String) {
    let (status, headers, _) = send(router, get_request(&format!("/auth/oidc/{provider}"), ip, None)).await;
    assert_eq!(status, StatusCode::FOUND, "start must redirect");
    let location = location(&headers);
    (query_param(&location, "state"), query_param(&location, "nonce"))
}

async fn callback(
    router: &Router,
    provider: &str,
    code: &str,
    state: &str,
    ip: &str,
) -> (StatusCode, HeaderMap, String) {
    send(
        router,
        get_request(
            &format!("/auth/oidc/{provider}/callback?code={code}&state={state}"),
            ip,
            None,
        ),
    )
    .await
}

/// Starts a sign-in and drives the callback for a fresh subject.
async fn new_identity(
    router: &Router,
    stub: &StubProvider,
    provider: &str,
    ip: &str,
    sub: &str,
    email: Option<&str>,
    verified: bool,
) -> (StatusCode, HeaderMap, String) {
    let (state, nonce) = start(router, provider, ip).await;
    let claims = TestClaims::new(stub, sub, email, verified, Some(&nonce));
    stub.publish(stub.sign(&claims));
    callback(router, provider, "code", &state, ip).await
}

/// A full sign-in that ends on the name page, returning that page's status and headers.
#[allow(clippy::too_many_arguments)]
async fn sign_up(
    router: &Router,
    stub: &StubProvider,
    provider: &str,
    ip: &str,
    sub: &str,
    email: Option<&str>,
    verified: bool,
    username: &str,
) -> (StatusCode, HeaderMap) {
    // The callback is driven directly so the pending cookie is visible.
    let (state, nonce) = start(router, provider, ip).await;
    let claims = TestClaims::new(stub, sub, email, verified, Some(&nonce));
    stub.publish(stub.sign(&claims));
    let (status, headers, _) = callback(router, provider, "code", &state, ip).await;
    assert_eq!(
        status,
        StatusCode::SEE_OTHER,
        "a new identity goes to the name page"
    );
    let pending = set_cookie(&headers, PENDING_COOKIE).expect("a pending cookie");

    let pending_cookie = format!("{PENDING_COOKIE}={pending}");
    let (status, headers, html) = send(
        router,
        get_request(&format!("/auth/oidc/{provider}/name"), ip, Some(&pending_cookie)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the name page renders");
    let csrf = hidden_csrf(&html);
    let csrf_cookie = set_cookie(&headers, CSRF_COOKIE).expect("a CSRF cookie");
    let cookie = format!("{PENDING_COOKIE}={pending}; {CSRF_COOKIE}={csrf_cookie}");

    let (status, headers, _) = send(
        router,
        form_request(
            &format!("/auth/oidc/{provider}/name"),
            &[("username", username), ("csrf", csrf.as_str())],
            ip,
            Some(&cookie),
        ),
    )
    .await;
    (status, headers)
}

async fn password_page(
    router: &Router,
    provider: &str,
    session: &str,
    ip: &str,
) -> (StatusCode, HeaderMap, String) {
    send(
        router,
        get_request(
            &format!("/auth/oidc/{provider}/password"),
            ip,
            Some(&format!("{SESSION_COOKIE}={session}")),
        ),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn password_post(
    router: &Router,
    provider: &str,
    session: &str,
    csrf_cookie: &str,
    csrf: &str,
    action: &str,
    password: Option<&str>,
    ip: &str,
) -> (StatusCode, HeaderMap, String) {
    let mut fields = vec![("action", action), ("csrf", csrf)];
    if let Some(password) = password {
        fields.push(("password", password));
    }
    let cookie = format!("{SESSION_COOKIE}={session}; {CSRF_COOKIE}={csrf_cookie}");
    send(
        router,
        form_request(
            &format!("/auth/oidc/{provider}/password"),
            &fields,
            ip,
            Some(&cookie),
        ),
    )
    .await
}

fn login_request(login: &str, password: &str) -> Request<Body> {
    Request::post("/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "login": login, "password": password }).to_string(),
        ))
        .expect("a request")
}

// --- tests -------------------------------------------------------------------------------------

#[tokio::test]
async fn start_redirects_with_state_nonce_and_pkce_and_an_unset_provider_is_404() {
    let (_dir, pool) = pool("oidc-start").await;
    let stub = StubProvider::start().await;
    let app = router(&pool, &stub);
    let ip = "203.0.113.1";

    let (status, headers, _) = send(&app, get_request("/auth/oidc/google", ip, None)).await;
    assert_eq!(status, StatusCode::FOUND);
    let location = location(&headers);
    assert!(location.starts_with(&format!("{}/authorize?", stub.base_url)));
    assert!(location.contains("response_type=code"));
    assert!(location.contains("code_challenge_method=S256"));
    assert!(!query_param(&location, "state").is_empty());
    assert!(!query_param(&location, "nonce").is_empty());
    assert!(!query_param(&location, "code_challenge").is_empty());
    assert!(location.contains("redirect_uri=https%3A%2F%2Fiwbtg.test%2Fauth%2Foidc%2Fgoogle%2Fcallback"));
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM oidc_states").await, 1);

    // No provider config, and an unknown provider, both answer 404.
    let disabled = iwbtg_server::app(pool.clone(), None);
    for uri in ["/auth/oidc/google", "/auth/oidc/github"] {
        let (status, _, _) = send(&disabled, get_request(uri, ip, None)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
    }
}

#[tokio::test]
async fn callback_refuses_a_bad_state_a_replay_and_a_failed_exchange() {
    let (_dir, pool) = pool("oidc-state").await;
    let stub = StubProvider::start().await;
    let app = router(&pool, &stub);
    let ip = "203.0.113.2";

    let (state, _nonce) = start(&app, "google", ip).await;

    // Unknown state: refused before any provider call.
    let (status, _, _) = callback(&app, "google", "code", "not-a-state", ip).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 0);

    // A failed exchange still consumes the state.
    stub.reject_exchange();
    let (status, _, _) = callback(&app, "google", "code", &state, ip).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Replaying the consumed state is refused without touching the provider.
    let (status, _, _) = callback(&app, "google", "code", &state, ip).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    assert_eq!(count(&pool, "SELECT COUNT(*) FROM accounts").await, 0);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM identities").await, 0);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 0);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM oidc_states").await, 0);
}

#[tokio::test]
async fn callback_refuses_a_wrong_nonce_issuer_audience_or_signature() {
    let (_dir, pool) = pool("oidc-token").await;
    let stub = StubProvider::start().await;
    let app = router(&pool, &stub);
    let ip = "203.0.113.3";

    let (status, _, _) = callback_with(
        &app,
        &stub,
        |nonce| {
            let mut claims = TestClaims::new(&stub, "wrong-nonce", None, false, Some(nonce));
            claims.nonce = Some("another-nonce".to_owned());
            stub.sign(&claims)
        },
        ip,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a wrong nonce");

    let (status, _, _) = callback_with(
        &app,
        &stub,
        |nonce| {
            let mut claims = TestClaims::new(&stub, "wrong-issuer", None, false, Some(nonce));
            claims.iss = "https://issuer.example".to_owned();
            stub.sign(&claims)
        },
        ip,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a wrong issuer");

    let (status, _, _) = callback_with(
        &app,
        &stub,
        |nonce| {
            let mut claims = TestClaims::new(&stub, "wrong-audience", None, false, Some(nonce));
            claims.aud = "another-client".to_owned();
            stub.sign(&claims)
        },
        ip,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a wrong audience");

    let untrusted = untrusted_pem();
    let (status, _, _) = callback_with(
        &app,
        &stub,
        |nonce| {
            let claims = TestClaims::new(&stub, "wrong-signature", None, false, Some(nonce));
            sign_with(&untrusted, "test-key", &claims)
        },
        ip,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "an untrusted signature");

    assert_eq!(count(&pool, "SELECT COUNT(*) FROM accounts").await, 0);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM identities").await, 0);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM sessions").await, 0);
}

#[tokio::test]
async fn a_new_identity_creates_one_account_and_identity_and_skip_leaves_no_password() {
    let (_dir, pool) = pool("oidc-new").await;
    let stub = StubProvider::start().await;
    let app = router(&pool, &stub);
    let ip = "203.0.113.4";

    let (status, headers) = sign_up(&app, &stub, "google", ip, "sub-new", None, false, "Player One").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(location(&headers), "/auth/oidc/google/password");
    let session = set_cookie(&headers, SESSION_COOKIE).expect("a session cookie");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM accounts").await, 1);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM identities").await, 1);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM oidc_pending").await, 0);

    let (status, headers, html) = password_page(&app, "google", &session, ip).await;
    assert_eq!(status, StatusCode::OK);
    let csrf = hidden_csrf(&html);
    let csrf_cookie = set_cookie(&headers, CSRF_COOKIE).expect("a CSRF cookie");

    let (status, _, _) = password_post(&app, "google", &session, &csrf_cookie, &csrf, "skip", None, ip).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        count(&pool, "SELECT COUNT(*) FROM password_credentials").await,
        0,
        "skip must leave no password credential"
    );

    // Without a password, signing in with the player name cannot succeed.
    let _gate = hash_slot().await;
    let (status, _, _) = send(&app, login_request("Player One", PASSWORD)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_password_saved_on_the_password_page_allows_login() {
    let (_dir, pool) = pool("oidc-password").await;
    let stub = StubProvider::start().await;
    let app = router(&pool, &stub);
    let ip = "203.0.113.5";

    let (status, headers) = sign_up(
        &app,
        &stub,
        "google",
        ip,
        "sub-password",
        None,
        false,
        "Player Two",
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let session = set_cookie(&headers, SESSION_COOKIE).expect("a session cookie");

    let (status, headers, html) = password_page(&app, "google", &session, ip).await;
    assert_eq!(status, StatusCode::OK);
    let csrf = hidden_csrf(&html);
    let csrf_cookie = set_cookie(&headers, CSRF_COOKIE).expect("a CSRF cookie");

    let _gate = hash_slot().await;
    let (status, _, _) = password_post(
        &app,
        "google",
        &session,
        &csrf_cookie,
        &csrf,
        "save",
        Some(PASSWORD),
        ip,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM password_credentials").await, 1);

    let (status, headers, _) = send(&app, login_request("Player Two", PASSWORD)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        set_cookie(&headers, SESSION_COOKIE).is_some(),
        "sign-in must set a session cookie"
    );
}

#[tokio::test]
async fn a_second_sign_in_with_the_same_subject_signs_in_without_the_name_page() {
    let (_dir, pool) = pool("oidc-repeat").await;
    let stub = StubProvider::start().await;
    let app = router(&pool, &stub);
    let ip = "203.0.113.6";

    let (status, _) = sign_up(
        &app,
        &stub,
        "google",
        ip,
        "sub-repeat",
        None,
        false,
        "Player Three",
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);

    let (state, nonce) = start(&app, "google", ip).await;
    let claims = TestClaims::new(&stub, "sub-repeat", None, false, Some(&nonce));
    stub.publish(stub.sign(&claims));
    let (status, headers, _) = callback(&app, "google", "code", &state, ip).await;
    assert_eq!(status, StatusCode::OK, "an existing identity signs straight in");
    assert!(set_cookie(&headers, SESSION_COOKIE).is_some());
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM accounts").await, 1);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM identities").await, 1);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM oidc_pending").await, 0);
}

#[tokio::test]
async fn a_second_provider_with_the_same_verified_email_is_a_separate_account() {
    let (_dir, pool) = pool("oidc-email").await;
    let stub = StubProvider::start().await;
    let app = router(&pool, &stub);
    let ip = "203.0.113.7";

    let (status, _) = sign_up(
        &app,
        &stub,
        "google",
        ip,
        "google-sub",
        Some("same@example.com"),
        true,
        "Alpha",
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (status, _) = sign_up(
        &app,
        &stub,
        "discord",
        ip,
        "discord-sub",
        Some("same@example.com"),
        true,
        "Beta",
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);

    assert_eq!(count(&pool, "SELECT COUNT(*) FROM accounts").await, 2);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM identities").await, 2);

    let (email, verified): (Option<String>, i64) =
        sqlx::query_as("SELECT email, email_verified FROM accounts WHERE username = 'Alpha'")
            .fetch_one(&pool)
            .await
            .expect("the first account");
    assert_eq!(email.as_deref(), Some("same@example.com"));
    assert_eq!(verified, 1);
    let alpha_identities: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM identities
         JOIN accounts ON accounts.id = identities.account_id
         WHERE accounts.username = 'Alpha'",
    )
    .fetch_one(&pool)
    .await
    .expect("count Alpha's identities");
    assert_eq!(alpha_identities, 1, "the first account gained an identity");

    let (email, verified): (Option<String>, i64) =
        sqlx::query_as("SELECT email, email_verified FROM accounts WHERE username = 'Beta'")
            .fetch_one(&pool)
            .await
            .expect("the second account");
    assert_eq!(email, None, "a taken address is not attached");
    assert_eq!(verified, 0);
}

/// Opens the name page for a pending identity, returning its CSRF field and cookie.
async fn open_name_page(router: &Router, provider: &str, pending: &str, ip: &str) -> (String, String) {
    let (status, headers, html) = send(
        router,
        get_request(
            &format!("/auth/oidc/{provider}/name"),
            ip,
            Some(&format!("{PENDING_COOKIE}={pending}")),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    (
        hidden_csrf(&html),
        set_cookie(&headers, CSRF_COOKIE).expect("a CSRF cookie"),
    )
}

async fn name_post(
    router: &Router,
    provider: &str,
    pending: &str,
    csrf_cookie: Option<&str>,
    csrf: &str,
    username: &str,
    ip: &str,
) -> (StatusCode, HeaderMap, String) {
    let mut cookie = format!("{PENDING_COOKIE}={pending}");
    if let Some(csrf_cookie) = csrf_cookie {
        cookie.push_str(&format!("; {CSRF_COOKIE}={csrf_cookie}"));
    }
    send(
        router,
        form_request(
            &format!("/auth/oidc/{provider}/name"),
            &[("username", username), ("csrf", csrf)],
            ip,
            Some(&cookie),
        ),
    )
    .await
}

#[tokio::test]
async fn an_invalid_or_taken_name_re_renders_and_creates_nothing() {
    let (_dir, pool) = pool("oidc-name").await;
    let stub = StubProvider::start().await;
    let app = router(&pool, &stub);
    let ip = "203.0.113.10";

    let (status, headers, _) = new_identity(&app, &stub, "google", ip, "sub-name", None, false).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let pending = set_cookie(&headers, PENDING_COOKIE).expect("a pending cookie");
    let (csrf, csrf_cookie) = open_name_page(&app, "google", &pending, ip).await;

    let (status, _, html) = name_post(&app, "google", &pending, Some(&csrf_cookie), &csrf, "ab", ip).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(html.contains("3 to 15"), "the form explains the rule");
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM accounts").await, 0);
    assert_eq!(
        count(&pool, "SELECT COUNT(*) FROM oidc_pending").await,
        1,
        "an invalid name keeps the pending identity for a retry"
    );

    // A name another account already holds is a conflict, and the transaction leaves no rows.
    sqlx::query("INSERT INTO accounts (username, username_canonical) VALUES ('Taken Name', 'taken_name')")
        .execute(&pool)
        .await
        .expect("insert the existing account");
    let (status, _, _) = name_post(
        &app,
        "google",
        &pending,
        Some(&csrf_cookie),
        &csrf,
        "Taken Name",
        ip,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM accounts").await, 1);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM identities").await, 0);
}

#[tokio::test]
async fn the_name_and_password_forms_require_the_csrf_pair() {
    let (_dir, pool) = pool("oidc-csrf").await;
    let stub = StubProvider::start().await;
    let app = router(&pool, &stub);
    let ip = "203.0.113.11";

    let (status, headers, _) = new_identity(&app, &stub, "google", ip, "sub-csrf", None, false).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let pending = set_cookie(&headers, PENDING_COOKIE).expect("a pending cookie");
    let (csrf, csrf_cookie) = open_name_page(&app, "google", &pending, ip).await;

    // The field without the cookie is not the pair: the form is re-rendered and nothing is made.
    let (status, _, _) = name_post(&app, "google", &pending, None, &csrf, "Player Csrf", ip).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM accounts").await, 0);

    let (status, headers, _) = name_post(
        &app,
        "google",
        &pending,
        Some(&csrf_cookie),
        &csrf,
        "Player Csrf",
        ip,
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let session = set_cookie(&headers, SESSION_COOKIE).expect("a session cookie");

    let (status, headers, html) = password_page(&app, "google", &session, ip).await;
    assert_eq!(status, StatusCode::OK);
    let password_csrf = hidden_csrf(&html);
    let password_csrf_cookie = set_cookie(&headers, CSRF_COOKIE).expect("a CSRF cookie");

    // The same pair rule guards the password form.
    let cookie = format!("{SESSION_COOKIE}={session}");
    let (status, _, _) = send(
        &app,
        form_request(
            "/auth/oidc/google/password",
            &[
                ("action", "save"),
                ("csrf", password_csrf.as_str()),
                ("password", PASSWORD),
            ],
            ip,
            Some(&cookie),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(count(&pool, "SELECT COUNT(*) FROM password_credentials").await, 0);

    let _gate = hash_slot().await;
    let (status, _, _) = password_post(
        &app,
        "google",
        &session,
        &password_csrf_cookie,
        &password_csrf,
        "save",
        Some(PASSWORD),
        ip,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn the_cf_header_is_the_key_and_x_forwarded_for_does_not_reset_the_oidc_window() {
    let (_dir, pool) = pool("oidc-rate").await;
    let stub = StubProvider::start().await;
    let app = router(&pool, &stub);
    let ip = "203.0.113.8";

    for attempt in 0..10 {
        let request = Request::get("/auth/oidc/google")
            .header("cf-connecting-ip", ip)
            .header("x-forwarded-for", format!("10.0.0.{attempt}"))
            .body(Body::empty())
            .expect("a request");
        let (status, _, _) = send(&app, request).await;
        assert_eq!(status, StatusCode::FOUND, "attempt {attempt}");
    }

    let request = Request::get("/auth/oidc/google")
        .header("cf-connecting-ip", ip)
        .header("x-forwarded-for", "198.18.0.1")
        .body(Body::empty())
        .expect("a request");
    let (status, headers, _) = send(&app, request).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(
        headers.get(header::RETRY_AFTER).is_some(),
        "a 429 without Retry-After"
    );

    // A different CF address has its own window.
    let (status, _, _) = send(&app, get_request("/auth/oidc/google", "203.0.113.9", None)).await;
    assert_eq!(status, StatusCode::FOUND);

    // The callback carries its own per-address window.
    let callback_ip = "203.0.113.20";
    for attempt in 0..10 {
        let (status, _, _) = callback(&app, "google", "code", "bad", callback_ip).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "attempt {attempt}");
    }
    let (status, _, _) = callback(&app, "google", "code", "bad", callback_ip).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}
