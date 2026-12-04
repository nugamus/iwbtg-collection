//! Accounts: registration, password sign-in, sessions and the auth forms (#156, #157;
//! docs/ARCHITECTURE.md, Accounts and sign-in).
//!
//! JSON (the native client, and the tests):
//!
//! - `POST /auth/register` `{username, email?, password}` -> `201 {id, username}`
//! - `POST /auth/login` `{login, password}` -> `200 {id, username}` and a session cookie
//! - `POST /auth/logout` -> `204` and a cookie that clears the session; idempotent
//!
//! Server-rendered forms (the web client; CSRF-protected):
//!
//! - `GET /register`, `GET /login`: HTML with a hidden token and a `__Host-iwbtg_csrf` cookie
//! - `POST /register`, `POST /login`: form-encoded, same rules, session cookie on sign-in
//! - `POST /logout`: form-encoded, the same sign-out behind the CSRF pair
//! - `GET /reset`, `GET /reset/code`: the reset request and code forms (#1545)
//! - `POST /reset`, `POST /reset/confirm`: form-encoded, the same reset code as the JSON paths
//!
//! Privacy and account self-service (#69):
//!
//! - `GET /privacy`: public; what the server stores, what deletion removes and keeps
//! - `GET /account`: signed-in; the name, email, export link and delete form
//! - `GET /account/export`: signed-in; the caller's JSON export as an attachment
//! - `POST /account/delete`: signed-in; CSRF-protected soft delete that frees the email
//!
//! Google and Discord sign in on the website only (#158): `GET /auth/oidc/{provider}` and its
//! `callback`, `name` and `password` routes; the protocol lives in [`crate::oidc`].
//!
//! Passwords are Argon2id at the documented OWASP parameters (m=19456 KiB, t=2, p=1) and only the
//! PHC string is stored. Hashing runs on a blocking worker: it is deliberately expensive, and the
//! async runtime must keep serving the other requests meanwhile. A password of 8-14 characters is
//! accepted only when it is not in the committed breach list (#1475); 15 or more needs no check.
//!
//! A sign-in creates a new session: 32 random bytes are the opaque token, only its SHA-256 is
//! stored, and the row expires after 30 days. A sign-out deletes the row and clears the cookie;
//! expired rows are purged at startup and when a presented token matches no live row. The web
//! receives it in a `__Host-iwbtg_session`
//! cookie (`HttpOnly; Secure; SameSite=Lax`), so script cannot read it and a cross-site form
//! cannot send it. CSRF is the double-submit pattern: the form page sets a separate
//! `__Host-iwbtg_csrf` cookie and embeds the same random token in a hidden field; a POST whose two
//! halves do not match never reaches the credential check.
//!
//! Session lookup for protected endpoints arrives with the first consumer (#162).
//!
//! Sign-in and registration are also rate limited per client (#161). The key is
//! `CF-Connecting-IP`; `X-Forwarded-For` is never read. A login allows 10 attempts per 5 minutes
//! per address and per account, a registration 5 per hour per address; over the window the answer
//! is 429 with `Retry-After`. That caps the request rate; the hashing semaphore below caps the
//! work in flight, and neither substitutes for the other.
//!
//! Every hash holds [`ARGON2_M_COST`] KiB, so the endpoints are memory-bounded by [`HASH_PERMITS`]
//! rather than by the request rate (#1505): a request waits up to [`HASH_WAIT`] for a slot and is
//! then answered `429` with `Retry-After`. `compose.yaml` sizes the container from that number;
//! change one and change the other.
//!
//! Registration collides on a canonical username or a lowercased email. The two cases answer with
//! one message on purpose: a distinct "that email exists" would enumerate accounts. Login answers
//! the same 401 for an unknown account and a wrong password, and hashes against a fixed salt in
//! the unknown case so the response time does not reveal which happened. A banned account is
//! indistinguishable from an unknown one at sign-in (#1586).

use std::time::Duration;

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use axum::Form;
use axum::Json;
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tokio::sync::{Semaphore, SemaphorePermit};

use crate::AppState;
use crate::admin::escape_html;
use crate::oidc::{self, Provider};
use crate::rate_limit::ClientIp;

/// The documented OWASP parameters (docs/ARCHITECTURE.md, Accounts and sign-in).
const ARGON2_M_COST: u32 = 19_456;
const ARGON2_T_COST: u32 = 2;
const ARGON2_P_COST: u32 = 1;

/// The documented minimum is 15 characters, or 8 plus a breached-password check (#1475). The
/// upper bound caps the work a hostile request can ask for.
const MIN_PASSWORD_CHARS: usize = 8;
const STRONG_PASSWORD_CHARS: usize = 15;
const MAX_PASSWORD_BYTES: usize = 1024;

/// A committed breach list, so registration makes no third-party request with the password or its
/// hash: the Probable-Wordlists v2 top 12,000, lowercase, entries of 8-14 characters only.
const BREACHED_PASSWORDS: &str = include_str!("breached_passwords.txt");

/// A valid salt for the timing-equalizing hash of an unknown account. It is never stored.
const DUMMY_SALT: &str = "c29tZXNhbHRzb21lc2FsdA";

/// The web session cookie. The `__Host-` prefix requires `Secure`, `Path=/` and no `Domain`
/// (docs/ARCHITECTURE.md, Accounts and sign-in).
const SESSION_COOKIE: &str = "__Host-iwbtg_session";

/// The CSRF double-submit cookie; the form carries the same value in a hidden field.
const CSRF_COOKIE: &str = "__Host-iwbtg_csrf";

/// "Remember me for 30 days" is the default; there is no shorter session yet.
const SESSION_MAX_AGE_SECONDS: u64 = 30 * 24 * 60 * 60;

/// Shown when the hidden token and the cookie disagree, or the cookie is missing.
const CSRF_ERROR: &str = "Your form expired. Please try again.";

/// Sign-in attempts per client address, and separately per account identifier, in the window
/// (docs/ARCHITECTURE.md, Security rules, rule 1; #161).
const LOGIN_LIMIT: u32 = 10;
const LOGIN_WINDOW: Duration = Duration::from_secs(5 * 60);

/// Registrations per client address: one address creating many accounts is the abuse case.
const REGISTER_LIMIT: u32 = 5;
const REGISTER_WINDOW: Duration = Duration::from_secs(60 * 60);

/// Each Google/Discord step (start, callback, name, password) per client address (#158).
const OIDC_LIMIT: u32 = 10;
const OIDC_WINDOW: Duration = Duration::from_secs(5 * 60);

/// The one-time cookie carrying an unsaved provider sign-in to the name form. `__Host-` requires
/// `Secure`, `Path=/` and no `Domain`, like the session cookie.
const OIDC_PENDING_COOKIE: &str = "__Host-iwbtg_oidc";
const OIDC_PENDING_MAX_AGE_SECONDS: u64 = 10 * 60;

/// One message for every provider failure in the callback, so the page never says which.
const OIDC_FAILED: &str = "sign-in could not be completed; please try again";

/// Password-reset requests per client address and per submitted address (#160).
const RESET_REQUEST_LIMIT: u32 = 5;
const RESET_REQUEST_WINDOW: Duration = Duration::from_secs(60 * 60);

/// Reset confirmations (code guesses) per client address and per submitted address, on top of
/// the per-code attempt cap.
const RESET_CONFIRM_LIMIT: u32 = 10;
const RESET_CONFIRM_WINDOW: Duration = Duration::from_secs(5 * 60);

/// A code dies after five wrong guesses; the row itself expires 15 minutes after it was issued.
const RESET_MAX_ATTEMPTS: i64 = 5;

/// The one error a wrong, expired or missing code produces, so nothing says which.
const RESET_CODE_ERROR: &str = "invalid or expired code";

/// Both reset-request branches wait at least this long before answering. The database write for
/// a real account is far below it, so the response time does not say whether the address exists.
/// The email send happens in a background task and cannot affect it either.
const RESET_RESPONSE_FLOOR: Duration = Duration::from_millis(10);

/// How many Argon2 hashes may run at once (#1505). Each holds [`ARGON2_M_COST`] KiB, so this is
/// what bounds the account endpoints' memory; `compose.yaml` sizes its limit from this number.
const HASH_PERMITS: usize = 4;

/// How long a request may wait for a hashing slot before it is asked to retry. Waiting absorbs a
/// short burst without failing it; the timeout turns a sustained flood into `429`, not a queue.
const HASH_WAIT: Duration = Duration::from_secs(2);

/// The process-wide hashing bound; never closed, so acquiring only fails on the timeout.
static HASHING: Semaphore = Semaphore::const_new(HASH_PERMITS);

#[derive(Deserialize)]
pub struct RegisterRequest {
    username: String,
    /// Optional: OIDC-only accounts have no address, and the schema allows NULL.
    email: Option<String>,
    password: String,
}

#[derive(Deserialize)]
pub struct LoginRequest {
    /// Username or email (docs/ARCHITECTURE.md: "login by username or email").
    #[serde(alias = "username")]
    login: String,
    password: String,
}

/// The `POST /register` form body (docs/ARCHITECTURE.md: server-rendered forms).
#[derive(Deserialize)]
pub struct RegisterForm {
    username: String,
    email: Option<String>,
    password: String,
    csrf: String,
}

/// The `POST /login` form body.
#[derive(Deserialize)]
pub struct LoginForm {
    login: String,
    password: String,
    csrf: String,
}

/// The `POST /logout` form body.
#[derive(Deserialize)]
pub struct LogoutForm {
    csrf: String,
}

/// `POST /auth/reset/request` (docs/ARCHITECTURE.md: password reset by emailed code).
#[derive(Deserialize)]
pub struct ResetRequest {
    email: String,
}

/// `POST /auth/reset/confirm`.
#[derive(Deserialize)]
pub struct ResetConfirm {
    email: String,
    code: String,
    password: String,
}

/// The `POST /reset` form body (#1545).
#[derive(Deserialize)]
pub struct ResetRequestForm {
    email: String,
    csrf: String,
}

/// The `POST /reset/confirm` form body.
#[derive(Deserialize)]
pub struct ResetConfirmForm {
    email: String,
    code: String,
    password: String,
    csrf: String,
}

#[derive(Serialize)]
pub struct AccountResponse {
    id: i64,
    username: String,
}

#[derive(Serialize)]
struct ErrorBody {
    error: &'static str,
}

/// The answers these handlers give. Every failure is a JSON `{"error": ...}`.
#[derive(Debug)]
pub(crate) enum AuthError {
    BadRequest(&'static str),
    Conflict,
    Unauthorized,
    /// Every hashing slot stayed busy for [`HASH_WAIT`]; the caller should retry.
    Busy,
    /// The client's request window is exhausted; the value is the Retry-After seconds (#161).
    RateLimited(u64),
    /// A replay body that does not decode as a canonical replay (#162).
    BadReplay,
    /// No valid session cookie or bearer token (#162).
    SessionRequired,
    /// No such route: an unknown or disabled OIDC provider (#158).
    NotFound,
    Internal,
}

impl AuthError {
    fn status(&self) -> StatusCode {
        match self {
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Conflict => StatusCode::CONFLICT,
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Busy | Self::RateLimited(_) => StatusCode::TOO_MANY_REQUESTS,
            Self::BadReplay => StatusCode::BAD_REQUEST,
            Self::SessionRequired => StatusCode::UNAUTHORIZED,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn message(&self) -> &'static str {
        match self {
            Self::BadRequest(error) => error,
            Self::Conflict => "username or email is already registered",
            Self::Unauthorized => "invalid username or password",
            Self::Busy => "the sign-in queue is full; retry shortly",
            Self::RateLimited(_) => "too many requests; retry shortly",
            Self::BadReplay => "the replay is not valid",
            Self::SessionRequired => "sign in required",
            Self::NotFound => "not found",
            Self::Internal => "the account could not be processed",
        }
    }

    fn retry_after(&self) -> Option<u64> {
        match self {
            // One second is longer than a queued hash takes in practice.
            Self::Busy => Some(1),
            Self::RateLimited(seconds) => Some(*seconds),
            _ => None,
        }
    }
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        let retry_after = self.retry_after();
        let body = Json(ErrorBody {
            error: self.message(),
        });
        let mut response = (self.status(), body).into_response();
        if let Some(seconds) = retry_after {
            response.headers_mut().insert(
                header::RETRY_AFTER,
                HeaderValue::from_str(&seconds.to_string()).expect("ASCII seconds"),
            );
        }
        response
    }
}

/// Copies `Retry-After` onto an HTML response rendered from an error.
fn with_retry_after(mut response: Response, error: &AuthError) -> Response {
    if let Some(seconds) = error.retry_after() {
        response.headers_mut().insert(
            header::RETRY_AFTER,
            HeaderValue::from_str(&seconds.to_string()).expect("ASCII seconds"),
        );
    }
    response
}

/// Counts one sign-in against both the client address and the account identifier.
fn limit_login(state: &AppState, ip: &str, login: &str) -> Result<(), AuthError> {
    state
        .limiter
        .check(&format!("login-ip:{ip}"), LOGIN_LIMIT, LOGIN_WINDOW)
        .and_then(|()| {
            state.limiter.check(
                &format!("login-account:{}", account_key(login)),
                LOGIN_LIMIT,
                LOGIN_WINDOW,
            )
        })
        .map_err(AuthError::RateLimited)
}

/// Counts one registration against the client address.
fn limit_register(state: &AppState, ip: &str) -> Result<(), AuthError> {
    state
        .limiter
        .check(&format!("register-ip:{ip}"), REGISTER_LIMIT, REGISTER_WINDOW)
        .map_err(AuthError::RateLimited)
}

/// Counts one reset step against the client address and the submitted address. The submitted
/// address is the key even when no account has it, so the window does not reveal existence.
fn limit_reset(
    state: &AppState,
    scope: &str,
    ip: &str,
    submitted: &str,
    limit: u32,
    window: Duration,
) -> Result<(), AuthError> {
    state
        .limiter
        .check(&format!("{scope}-ip:{ip}"), limit, window)
        .and_then(|()| {
            state.limiter.check(
                &format!("{scope}-email:{}", account_key(submitted)),
                limit,
                window,
            )
        })
        .map_err(AuthError::RateLimited)
}

/// The account half of the login key: canonical for a username, lowercased for an email, capped
/// so a huge identifier cannot become a huge map key.
fn account_key(login: &str) -> String {
    let login = login.trim();
    let key = if login.contains('@') {
        login.to_ascii_lowercase()
    } else {
        canonical_username(login)
    };
    key.chars().take(64).collect()
}

/// `POST /auth/register` (docs/ARCHITECTURE.md, Accounts and sign-in).
pub(crate) async fn register(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(request): Json<RegisterRequest>,
) -> Result<(StatusCode, Json<AccountResponse>), AuthError> {
    limit_register(&state, &ip)?;
    let account = create_account(
        &state.pool,
        request.username,
        request.email.as_deref(),
        request.password,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(account)))
}

/// `POST /auth/login`, JSON, setting the session cookie like the form does.
pub(crate) async fn login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(request): Json<LoginRequest>,
) -> Result<Response, AuthError> {
    let login = request.login.trim();
    limit_login(&state, &ip, login)?;
    let (account, cookie) = authenticate(&state.pool, login, request.password).await?;
    let mut response = Json(account).into_response();
    set_cookie(&mut response, &cookie);
    Ok(response)
}

/// `POST /auth/reset/request` (docs/ARCHITECTURE.md, Accounts and sign-in; #160).
///
/// Always `204`: a registered address, an unknown one and a malformed one get the same answer.
/// Both branches generate and hash a code, and both wait [`RESET_RESPONSE_FLOOR`]; the email is
/// sent from a background task, so its latency is not observable either.
pub(crate) async fn reset_request(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(request): Json<ResetRequest>,
) -> Result<StatusCode, AuthError> {
    request_reset_code(&state, &ip, &request.email).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The reset-request body shared by the JSON endpoint and the form (#1545): the same limits, the
/// same code, the same email task, so the two paths cannot drift apart.
async fn request_reset_code(state: &AppState, ip: &str, email: &str) -> Result<(), AuthError> {
    let submitted = email.trim().to_ascii_lowercase();
    limit_reset(
        state,
        "reset-request",
        ip,
        &submitted,
        RESET_REQUEST_LIMIT,
        RESET_REQUEST_WINDOW,
    )?;

    // The same work whether or not the account exists.
    let code = reset_code();
    let code_hash = hash_code(&code);
    let email = normalize_email(Some(&submitted)).unwrap_or(None);
    let account_id: Option<i64> = match &email {
        Some(email) => sqlx::query_scalar(
            "SELECT accounts.id
             FROM accounts
             JOIN password_credentials ON password_credentials.account_id = accounts.id
             WHERE accounts.deleted_at IS NULL AND accounts.email = ?1",
        )
        .bind(email)
        .fetch_optional(&state.pool)
        .await
        .map_err(|err| database_error(err, "look up reset address"))?,
        None => None,
    };

    if let Some(account_id) = account_id {
        sqlx::query(
            "INSERT INTO password_resets (account_id, code_hash, expires_at, attempts)
             VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+15 minutes'), 0)
             ON CONFLICT(account_id) DO UPDATE SET
                 code_hash = excluded.code_hash,
                 expires_at = excluded.expires_at,
                 attempts = 0,
                 created_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
        )
        .bind(account_id)
        .bind(&code_hash)
        .execute(&state.pool)
        .await
        .map_err(|err| database_error(err, "store reset code"))?;

        // Sending happens off the request path: the send latency must not distinguish the cases.
        let mailer = state.mailer.clone();
        let to = submitted.clone();
        tokio::spawn(async move {
            match tokio::task::spawn_blocking(move || mailer.send_reset_code(&to, &code)).await {
                Ok(Ok(())) => tracing::debug!("password reset email sent"),
                Ok(Err(error)) => {
                    // The transport error can name the recipient; keep it out of the warn line.
                    tracing::debug!(%error, "password reset email error");
                    tracing::warn!("password reset email not sent");
                }
                Err(error) => {
                    tracing::debug!(%error, "password reset email task failed");
                    tracing::warn!("password reset email not sent");
                }
            }
        });
    }

    tokio::time::sleep(RESET_RESPONSE_FLOOR).await;
    Ok(())
}

/// `POST /auth/reset/confirm`: a code and the new password.
///
/// A missing account, an expired code and a wrong code all answer the same `400`. The new
/// password goes through the same Argon2id path (and permit) as registration; success revokes
/// every session, because a reset proves the mailbox, not the old sign-in.
pub(crate) async fn reset_confirm(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(request): Json<ResetConfirm>,
) -> Result<StatusCode, AuthError> {
    confirm_reset_code(&state, &ip, &request.email, &request.code, request.password).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The reset-confirm body shared by the JSON endpoint and the form (#1545).
async fn confirm_reset_code(
    state: &AppState,
    ip: &str,
    email: &str,
    code: &str,
    password: String,
) -> Result<(), AuthError> {
    let submitted = email.trim().to_ascii_lowercase();
    limit_reset(
        state,
        "reset-confirm",
        ip,
        &submitted,
        RESET_CONFIRM_LIMIT,
        RESET_CONFIRM_WINDOW,
    )?;
    validate_password(&password)?;

    let Ok(Some(email)) = normalize_email(Some(&submitted)) else {
        return Err(AuthError::BadRequest(RESET_CODE_ERROR));
    };
    let stored: Option<(i64, Vec<u8>, i64)> = sqlx::query_as(
        "SELECT password_resets.account_id, password_resets.code_hash, password_resets.attempts
         FROM password_resets
         JOIN accounts ON accounts.id = password_resets.account_id
         JOIN password_credentials ON password_credentials.account_id = accounts.id
         WHERE accounts.email = ?1
           AND accounts.deleted_at IS NULL
           AND password_resets.expires_at > strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
    )
    .bind(&email)
    .fetch_optional(&state.pool)
    .await
    .map_err(|err| database_error(err, "look up reset code"))?;
    let Some((account_id, code_hash, attempts)) = stored else {
        return Err(AuthError::BadRequest(RESET_CODE_ERROR));
    };
    if attempts >= RESET_MAX_ATTEMPTS {
        return Err(AuthError::BadRequest(RESET_CODE_ERROR));
    }
    if !constant_time_eq(&code_hash, &hash_code(code.trim())) {
        sqlx::query("UPDATE password_resets SET attempts = attempts + 1 WHERE account_id = ?1")
            .bind(account_id)
            .execute(&state.pool)
            .await
            .map_err(|err| database_error(err, "count reset attempt"))?;
        return Err(AuthError::BadRequest(RESET_CODE_ERROR));
    }

    let password_hash = {
        let _permit = hash_permit().await?;
        hash_off_thread(password).await?
    };
    let mut transaction = state
        .pool
        .begin()
        .await
        .map_err(|err| database_error(err, "begin password reset"))?;
    sqlx::query(
        "UPDATE password_credentials
         SET password_hash = ?2, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE account_id = ?1",
    )
    .bind(account_id)
    .bind(&password_hash)
    .execute(&mut *transaction)
    .await
    .map_err(|err| database_error(err, "update password"))?;
    sqlx::query("DELETE FROM password_resets WHERE account_id = ?1")
        .bind(account_id)
        .execute(&mut *transaction)
        .await
        .map_err(|err| database_error(err, "clear reset code"))?;
    // A reset proves the mailbox, not the old sign-in: every existing session is revoked.
    sqlx::query("DELETE FROM sessions WHERE account_id = ?1")
        .bind(account_id)
        .execute(&mut *transaction)
        .await
        .map_err(|err| database_error(err, "revoke sessions"))?;
    transaction
        .commit()
        .await
        .map_err(|err| database_error(err, "commit password reset"))?;

    Ok(())
}

/// A uniformly random six-digit code.
fn reset_code() -> String {
    let mut bytes = [0u8; 4];
    OsRng.fill_bytes(&mut bytes);
    format!("{:06}", u32::from_le_bytes(bytes) % 1_000_000)
}

fn hash_code(code: &str) -> Vec<u8> {
    Sha256::digest(code.as_bytes()).to_vec()
}

/// Compares two hashes without an early exit; lengths are equal by construction.
fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0u8, |difference, (left, right)| difference | (left ^ right))
            == 0
}

/// Validates, hashes and stores a new account; the shared body of the JSON and form handlers.
async fn create_account(
    pool: &SqlitePool,
    username: String,
    email: Option<&str>,
    password: String,
) -> Result<AccountResponse, AuthError> {
    let (username, canonical) = validate_username(&username)?;
    let email = normalize_email(email)?;
    validate_password(&password)?;

    // Hash before opening the transaction: this is the slow part and holds no database lock. The
    // permit is scoped to the hash, so database work does not occupy a hashing slot.
    let password_hash = {
        let _permit = hash_permit().await?;
        hash_off_thread(password).await?
    };

    let mut transaction = pool
        .begin()
        .await
        .map_err(|err| database_error(err, "begin registration"))?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO accounts (username, username_canonical, email)
         VALUES (?1, ?2, ?3)
         RETURNING id",
    )
    .bind(&username)
    .bind(&canonical)
    .bind(&email)
    .fetch_one(&mut *transaction)
    .await
    .map_err(|err| database_error(err, "insert account"))?;
    sqlx::query("INSERT INTO password_credentials (account_id, password_hash) VALUES (?1, ?2)")
        .bind(id)
        .bind(&password_hash)
        .execute(&mut *transaction)
        .await
        .map_err(|err| database_error(err, "insert password credential"))?;
    transaction
        .commit()
        .await
        .map_err(|err| database_error(err, "commit registration"))?;

    Ok(AccountResponse { id, username })
}

/// Checks the credentials, then starts a new session; the shared body of both sign-ins.
async fn authenticate(
    pool: &SqlitePool,
    login: &str,
    password: String,
) -> Result<(AccountResponse, String), AuthError> {
    let stored = lookup(pool, login).await?;
    let (password_hash, account) = match stored {
        Some((id, username, hash)) => (Some(hash), Some((id, username))),
        None => (None, None),
    };
    let verified = {
        let _permit = hash_permit().await?;
        verify_off_thread(password, password_hash).await?
    };

    match (verified, account) {
        (true, Some((id, username))) => {
            let cookie = create_session(pool, id).await?;
            Ok((AccountResponse { id, username }, cookie))
        }
        _ => Err(AuthError::Unauthorized),
    }
}

/// A new opaque session: the token goes to the client, only its SHA-256 is stored.
///
/// The `expires_at` default is computed by SQLite in the schema's timestamp format, so the server
/// needs no date library.
async fn create_session(pool: &SqlitePool, account_id: i64) -> Result<String, AuthError> {
    let token = random_hex(32);
    let id = random_hex(16);
    let token_hash = Sha256::digest(token.as_bytes()).to_vec();
    sqlx::query(
        "INSERT INTO sessions (id, account_id, token_hash, expires_at)
         VALUES (?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+30 days'))",
    )
    .bind(&id)
    .bind(account_id)
    .bind(&token_hash)
    .execute(pool)
    .await
    .map_err(|err| database_error(err, "insert session"))?;

    Ok(format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; Secure; SameSite=Lax; \
         Max-Age={SESSION_MAX_AGE_SECONDS}"
    ))
}

/// 32 random bytes as 64 hex characters: opaque, URL- and header-safe, no base64 dependency.
pub(crate) fn random_hex(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    OsRng.fill_bytes(&mut buffer);
    buffer.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn set_cookie(response: &mut Response, cookie: &str) {
    response.headers_mut().insert(
        header::SET_COOKIE,
        HeaderValue::from_str(cookie).expect("an ASCII cookie"),
    );
}

/// `GET /register`: the form with a fresh CSRF token in a hidden field and its cookie.
pub(crate) async fn register_page() -> Response {
    let token = random_hex(32);
    html_page(
        StatusCode::OK,
        render_register(None, &token),
        Some(csrf_cookie(&token)),
    )
}

/// `GET /login`: the same for signing in.
pub(crate) async fn login_page() -> Response {
    let token = random_hex(32);
    html_page(
        StatusCode::OK,
        render_login(None, &token),
        Some(csrf_cookie(&token)),
    )
}

/// `POST /register`: the form path through the same account rules as the JSON endpoint.
pub(crate) async fn register_form(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Form(form): Form<RegisterForm>,
) -> Response {
    if !csrf_matches(&headers, &form.csrf) {
        return csrf_rejection(render_register);
    }
    if let Err(error) = limit_register(&state, &ip) {
        return form_error(render_register, error);
    }
    match create_account(&state.pool, form.username, form.email.as_deref(), form.password).await {
        Ok(account) => html_page(
            StatusCode::OK,
            success_page(
                &format!("Account created, {}.", account.username),
                "/login",
                "Sign in",
            ),
            None,
        ),
        Err(error) => form_error(render_register, error),
    }
}

/// `POST /login`: credentials plus a new session cookie.
pub(crate) async fn login_form(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Form(form): Form<LoginForm>,
) -> Response {
    if !csrf_matches(&headers, &form.csrf) {
        return csrf_rejection(render_login);
    }
    if let Err(error) = limit_login(&state, &ip, &form.login) {
        return form_error(render_login, error);
    }
    match authenticate(&state.pool, form.login.trim(), form.password).await {
        Ok((account, cookie)) => html_page(
            StatusCode::OK,
            notice_page(&format!("Signed in as {}.", account.username)),
            Some(cookie),
        ),
        Err(error) => form_error(render_login, error),
    }
}

/// `POST /auth/logout` (the native client): `204` and a cookie that clears the session.
///
/// Idempotent: an unknown or already-expired token still answers `204` and creates no row.
pub(crate) async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, AuthError> {
    end_session(&state.pool, &headers).await?;
    let mut response = StatusCode::NO_CONTENT.into_response();
    set_cookie(&mut response, &clear_session_cookie());
    Ok(response)
}

/// `POST /logout` (the web form): the same sign-out behind the CSRF pair, then a signed-out page.
pub(crate) async fn logout_form(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<LogoutForm>,
) -> Response {
    if !csrf_matches(&headers, &form.csrf) {
        return csrf_rejection(render_logout);
    }
    match end_session(&state.pool, &headers).await {
        Ok(()) => html_page(
            StatusCode::OK,
            success_page("Signed out.", "/login", "Sign in"),
            Some(clear_session_cookie()),
        ),
        Err(error) => form_error(render_logout, error),
    }
}

/// Deletes the session named by the request's bearer token or session cookie, if any.
async fn end_session(pool: &SqlitePool, headers: &HeaderMap) -> Result<(), AuthError> {
    let token = bearer_token(headers).or_else(|| cookie_value(headers, SESSION_COOKIE));
    let Some(token) = token else {
        return Ok(());
    };
    let token_hash = Sha256::digest(token.as_bytes()).to_vec();
    sqlx::query("DELETE FROM sessions WHERE token_hash = ?1")
        .bind(token_hash)
        .execute(pool)
        .await
        .map_err(|err| database_error(err, "delete session"))?;
    Ok(())
}

/// A cookie that tells the client to drop the session token.
fn clear_session_cookie() -> String {
    format!("{SESSION_COOKIE}=; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=0")
}

// --- Privacy, export and deletion (#69; docs/ARCHITECTURE.md, Server) ---

/// The `POST /account/delete` form body: the CSRF pair is all it carries.
#[derive(Deserialize)]
pub struct DeleteAccountForm {
    csrf: String,
}

#[derive(Serialize)]
struct AccountExport {
    account: ExportAccount,
    has_password: bool,
    identities: Vec<ExportIdentity>,
    sessions: Vec<ExportSession>,
    runs: Vec<ExportRun>,
}

#[derive(Serialize)]
struct ExportAccount {
    id: i64,
    username: String,
    email: Option<String>,
    created_at: String,
    email_verified: bool,
}

#[derive(Serialize)]
struct ExportIdentity {
    provider: String,
    subject: String,
    created_at: String,
}

#[derive(Serialize)]
struct ExportSession {
    created_at: String,
    expires_at: String,
}

/// The export's run row as stored: hashes and the seed stay raw bytes until serialized.
type RunRow = (
    i64,
    String,
    String,
    i64,
    Vec<u8>,
    Vec<u8>,
    Option<i64>,
    String,
    String,
    Option<String>,
    Option<Vec<u8>>,
    i64,
);

#[derive(Serialize)]
struct ExportRun {
    id: i64,
    package_id: String,
    map_id: String,
    mods: i64,
    gameplay_hash: String,
    replay_sha256: String,
    ticks: Option<i64>,
    status: String,
    submitted_at: String,
    verified_at: Option<String>,
    rng_seed: Option<String>,
    replay_bytes: i64,
}

/// `GET /privacy`: public, in the same style as the account forms.
pub(crate) async fn privacy_page() -> Response {
    html_page(StatusCode::OK, render_privacy(), None)
}

/// `GET /account`: the signed-in player's account, with the export link and the delete form.
pub(crate) async fn account_page(
    State(state): State<AppState>,
    session: Session,
) -> Result<Response, AuthError> {
    let (username, email): (String, Option<String>) =
        sqlx::query_as("SELECT username, email FROM accounts WHERE id = ?1")
            .bind(session.account_id)
            .fetch_one(&state.pool)
            .await
            .map_err(|err| database_error(err, "read account page"))?;
    let token = random_hex(32);
    Ok(html_page(
        StatusCode::OK,
        render_account(&username, email.as_deref(), &token),
        Some(csrf_cookie(&token)),
    ))
}

/// `GET /account/export`: the caller's account, sign-ins, sessions and run metadata as JSON.
///
/// Replay blobs are withheld (each can reach 1 MiB); only their length is given. Session tokens
/// and password hashes never leave the server.
pub(crate) async fn account_export(
    State(state): State<AppState>,
    session: Session,
) -> Result<Response, AuthError> {
    let account = sqlx::query_as::<_, (i64, String, Option<String>, String, i64)>(
        "SELECT id, username, email, created_at, email_verified FROM accounts WHERE id = ?1",
    )
    .bind(session.account_id)
    .fetch_one(&state.pool)
    .await
    .map_err(|err| database_error(err, "export account"))?;
    let has_password: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM password_credentials WHERE account_id = ?1")
            .bind(session.account_id)
            .fetch_one(&state.pool)
            .await
            .map_err(|err| database_error(err, "export password state"))?;
    let identities: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT provider, subject, created_at FROM identities WHERE account_id = ?1 ORDER BY id",
    )
    .bind(session.account_id)
    .fetch_all(&state.pool)
    .await
    .map_err(|err| database_error(err, "export identities"))?;
    let sessions: Vec<(String, String)> = sqlx::query_as(
        "SELECT created_at, expires_at FROM sessions WHERE account_id = ?1 ORDER BY created_at",
    )
    .bind(session.account_id)
    .fetch_all(&state.pool)
    .await
    .map_err(|err| database_error(err, "export sessions"))?;
    let runs: Vec<RunRow> = sqlx::query_as(
        "SELECT id, package_id, map_id, mods, gameplay_hash, replay_sha256, ticks, status,
                    submitted_at, verified_at, rng_seed, length(replay)
             FROM runs WHERE account_id = ?1 ORDER BY id",
    )
    .bind(session.account_id)
    .fetch_all(&state.pool)
    .await
    .map_err(|err| database_error(err, "export runs"))?;

    let export = AccountExport {
        account: ExportAccount {
            id: account.0,
            username: account.1,
            email: account.2,
            created_at: account.3,
            email_verified: account.4 != 0,
        },
        has_password: has_password > 0,
        identities: identities
            .into_iter()
            .map(|(provider, subject, created_at)| ExportIdentity {
                provider,
                subject,
                created_at,
            })
            .collect(),
        sessions: sessions
            .into_iter()
            .map(|(created_at, expires_at)| ExportSession {
                created_at,
                expires_at,
            })
            .collect(),
        runs: runs
            .into_iter()
            .map(
                |(
                    id,
                    package_id,
                    map_id,
                    mods,
                    gameplay_hash,
                    replay_sha256,
                    ticks,
                    status,
                    submitted_at,
                    verified_at,
                    rng_seed,
                    replay_bytes,
                )| ExportRun {
                    id,
                    package_id,
                    map_id,
                    mods,
                    gameplay_hash: hex(&gameplay_hash),
                    replay_sha256: hex(&replay_sha256),
                    ticks,
                    status,
                    submitted_at,
                    verified_at,
                    rng_seed: rng_seed.as_deref().map(hex),
                    replay_bytes,
                },
            )
            .collect(),
    };

    let mut response = Json(export).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"account-export.json\""),
    );
    Ok(response)
}

/// `POST /account/delete` (docs/ARCHITECTURE.md, Server): a soft delete that frees the email.
///
/// The `accounts` row and its runs stay, so the username remains reserved and the boards keep
/// their entries. Every row tied to the credentials, sign-ins and sessions is removed.
pub(crate) async fn account_delete(
    State(state): State<AppState>,
    session: Session,
    headers: HeaderMap,
    Form(form): Form<DeleteAccountForm>,
) -> Response {
    if !csrf_matches(&headers, &form.csrf) {
        return html_page(StatusCode::FORBIDDEN, notice_page(CSRF_ERROR), None);
    }
    if let Err(error) = purge_account(&state.pool, session.account_id).await {
        return html_page(error.status(), notice_page(error.message()), None);
    }
    let mut response = html_page(
        StatusCode::OK,
        success_page("Your account was deleted.", "/privacy", "Privacy"),
        None,
    );
    set_cookie(&mut response, &clear_session_cookie());
    response
}

/// One transaction: clear the address, mark the row deleted, remove the per-account rows.
async fn purge_account(pool: &SqlitePool, account_id: i64) -> Result<(), AuthError> {
    let mut transaction = pool
        .begin()
        .await
        .map_err(|err| database_error(err, "begin account deletion"))?;
    sqlx::query(
        "UPDATE accounts
         SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), email = NULL, email_verified = 0
         WHERE id = ?1",
    )
    .bind(account_id)
    .execute(&mut *transaction)
    .await
    .map_err(|err| database_error(err, "mark account deleted"))?;
    // The account row and its runs stay; the credentials, sign-ins and sessions do not.
    for statement in [
        "DELETE FROM sessions WHERE account_id = ?1",
        "DELETE FROM admin_sessions WHERE account_id = ?1",
        "DELETE FROM password_credentials WHERE account_id = ?1",
        "DELETE FROM identities WHERE account_id = ?1",
        "DELETE FROM password_resets WHERE account_id = ?1",
    ] {
        sqlx::query(statement)
            .bind(account_id)
            .execute(&mut *transaction)
            .await
            .map_err(|err| database_error(err, "delete account rows"))?;
    }
    transaction
        .commit()
        .await
        .map_err(|err| database_error(err, "commit account deletion"))?;
    Ok(())
}

/// 32 raw bytes as lowercase hex, for the export's hashes and seed.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `GET /reset`: the reset-request form with a fresh token and its cookie (#1545).
pub(crate) async fn reset_page() -> Response {
    let token = random_hex(32);
    html_page(
        StatusCode::OK,
        render_reset(None, &token),
        Some(csrf_cookie(&token)),
    )
}

/// `GET /reset/code`: the code and new-password form, posting to `/reset/confirm`.
pub(crate) async fn reset_code_page() -> Response {
    let token = random_hex(32);
    html_page(
        StatusCode::OK,
        render_reset_code(None, &token),
        Some(csrf_cookie(&token)),
    )
}

/// `POST /reset`: the form path through the same reset-request body as the JSON endpoint.
///
/// The answer is the neutral sentence for every address, so the page cannot enumerate accounts;
/// it links on to the code form.
pub(crate) async fn reset_form(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Form(form): Form<ResetRequestForm>,
) -> Response {
    if !csrf_matches(&headers, &form.csrf) {
        return csrf_rejection(render_reset);
    }
    match request_reset_code(&state, &ip, &form.email).await {
        Ok(()) => html_page(
            StatusCode::OK,
            success_page(
                "If that address has an account, a reset code is on its way.",
                "/reset/code",
                "Enter the code",
            ),
            None,
        ),
        Err(error) => form_error(render_reset, error),
    }
}

/// `POST /reset/confirm`: the code form through the same confirm body as the JSON endpoint.
pub(crate) async fn reset_confirm_form(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Form(form): Form<ResetConfirmForm>,
) -> Response {
    if !csrf_matches(&headers, &form.csrf) {
        return csrf_rejection(render_reset_code);
    }
    match confirm_reset_code(&state, &ip, &form.email, &form.code, form.password).await {
        Ok(()) => html_page(
            StatusCode::OK,
            success_page("Password updated.", "/login", "Sign in"),
            None,
        ),
        Err(error) => form_error(render_reset_code, error),
    }
}

/// Re-renders a form with the error message (and a fresh CSRF token) and the error's headers.
fn form_error(render: fn(Option<&str>, &str) -> String, error: AuthError) -> Response {
    let token = random_hex(32);
    let response = html_page(
        error.status(),
        render(Some(error.message()), &token),
        Some(csrf_cookie(&token)),
    );
    with_retry_after(response, &error)
}

/// A failed CSRF check gets a fresh form (and token), never a credential check.
fn csrf_rejection(render: fn(Option<&str>, &str) -> String) -> Response {
    let token = random_hex(32);
    html_page(
        StatusCode::FORBIDDEN,
        render(Some(CSRF_ERROR), &token),
        Some(csrf_cookie(&token)),
    )
}

/// The double-submit check: the hidden field must equal the cookie the form page set.
pub(crate) fn csrf_matches(headers: &HeaderMap, submitted: &str) -> bool {
    !submitted.is_empty() && cookie_value(headers, CSRF_COOKIE).is_some_and(|cookie| cookie == submitted)
}

/// One cookie's value from a `Cookie` request header, if present.
fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|part| {
            let (key, value) = part.trim().split_once('=')?;
            (key == name).then(|| value.to_owned())
        })
}

pub(crate) fn csrf_cookie(token: &str) -> String {
    format!("{CSRF_COOKIE}={token}; Path=/; HttpOnly; Secure; SameSite=Lax")
}

pub(crate) fn html_page(status: StatusCode, html: String, cookie: Option<String>) -> Response {
    let mut response = html.into_response();
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    if let Some(cookie) = cookie {
        set_cookie(&mut response, &cookie);
    }
    response
}

pub(crate) fn page(title: &str, content: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{title}</title><style>{PAGE_STYLE}</style></head>\
         <body><main>{content}</main></body></html>"
    )
}

const PAGE_STYLE: &str = "body{font-family:system-ui,sans-serif;max-width:22rem;margin:3rem auto;\
padding:0 1rem;line-height:1.5}label{display:block;margin-top:.75rem}input{width:100%;box-sizing:\
border-box;padding:.45rem;font:inherit}button{margin-top:1.25rem;padding:.5rem 1rem;font:inherit}\
input:focus-visible,button:focus-visible,a:focus-visible{outline:2px solid #0b5fff;outline-offset:\
2px}.error{color:#b00020}.hint{color:#555;font-size:.9em}";

fn error_paragraph(error: Option<&str>) -> String {
    match error {
        Some(error) => format!("<p class=\"error\" role=\"alert\">{error}</p>"),
        None => String::new(),
    }
}

fn render_register(error: Option<&str>, csrf: &str) -> String {
    let form = format!(
        "<form method=\"post\" action=\"/register\">\
         <input type=\"hidden\" name=\"csrf\" value=\"{csrf}\">\
         <label for=\"username\">Username</label>\
         <input id=\"username\" name=\"username\" autocomplete=\"username\" required minlength=\"3\" \
         maxlength=\"15\">\
         <label for=\"email\">Email <span class=\"hint\">(optional)</span></label>\
         <input id=\"email\" name=\"email\" type=\"email\" autocomplete=\"email\">\
         <label for=\"password\">Password</label>\
         <input id=\"password\" name=\"password\" type=\"password\" autocomplete=\"new-password\" \
         required minlength=\"8\"><p class=\"hint\">At least 15 characters, or 8 if not a known \
         breached password.</p>\
         <button type=\"submit\">Create account</button></form>\
         <p>Already registered? <a href=\"/login\">Sign in</a>.</p>\
         <p><a href=\"/privacy\">Privacy</a></p>"
    );
    page(
        "Create an account",
        &format!("<h1>Create an account</h1>{}{form}", error_paragraph(error)),
    )
}

fn render_login(error: Option<&str>, csrf: &str) -> String {
    let form = format!(
        "<form method=\"post\" action=\"/login\">\
         <input type=\"hidden\" name=\"csrf\" value=\"{csrf}\">\
         <label for=\"login\">Username or email</label>\
         <input id=\"login\" name=\"login\" autocomplete=\"username\" required>\
         <label for=\"password\">Password</label>\
         <input id=\"password\" name=\"password\" type=\"password\" autocomplete=\"current-password\" \
         required>\
         <button type=\"submit\">Sign in</button></form>\
         <p>New here? <a href=\"/register\">Create an account</a>.</p>"
    );
    page(
        "Sign in",
        &format!(
            "<h1>Sign in</h1>{}{form}<p>Forgot your password? \
             <a href=\"/reset\">Reset it</a>.</p><p><a href=\"/privacy\">Privacy</a></p>",
            error_paragraph(error)
        ),
    )
}

/// The form `POST /logout` re-renders on a failed CSRF check, with a fresh token.
fn render_logout(error: Option<&str>, csrf: &str) -> String {
    let form = format!(
        "<form method=\"post\" action=\"/logout\">\
         <input type=\"hidden\" name=\"csrf\" value=\"{csrf}\">\
         <button type=\"submit\">Sign out</button></form>"
    );
    page(
        "Sign out",
        &format!("<h1>Sign out</h1>{}{form}", error_paragraph(error)),
    )
}

/// `GET /reset` (#1545): ask for the address; the answer never says whether it has an account.
fn render_reset(error: Option<&str>, csrf: &str) -> String {
    let form = format!(
        "<form method=\"post\" action=\"/reset\">\
         <input type=\"hidden\" name=\"csrf\" value=\"{csrf}\">\
         <label for=\"email\">Email</label>\
         <input id=\"email\" name=\"email\" type=\"email\" autocomplete=\"email\" required>\
         <button type=\"submit\">Send reset code</button></form>\
         <p class=\"hint\">If the address has an account, a six-digit code arrives by email.</p>\
         <p>Already have a code? <a href=\"/reset/code\">Enter it</a>.</p>"
    );
    page(
        "Reset your password",
        &format!("<h1>Reset your password</h1>{}{form}", error_paragraph(error)),
    )
}

/// `GET /reset/code` (#1545): the six-digit code and the new password. The address is repeated
/// because the code row is keyed by it and the form has no server-side session to carry it.
fn render_reset_code(error: Option<&str>, csrf: &str) -> String {
    let form = format!(
        "<form method=\"post\" action=\"/reset/confirm\">\
         <input type=\"hidden\" name=\"csrf\" value=\"{csrf}\">\
         <label for=\"email\">Email</label>\
         <input id=\"email\" name=\"email\" type=\"email\" autocomplete=\"email\" required>\
         <label for=\"code\">Six-digit code</label>\
         <input id=\"code\" name=\"code\" autocomplete=\"one-time-code\" inputmode=\"numeric\" \
         pattern=\"[0-9]{{6}}\" required>\
         <label for=\"password\">New password</label>\
         <input id=\"password\" name=\"password\" type=\"password\" autocomplete=\"new-password\" \
         required minlength=\"8\"><p class=\"hint\">At least 15 characters, or 8 if not a known \
         breached password.</p>\
         <button type=\"submit\">Set new password</button></form>\
         <p>Need a code? <a href=\"/reset\">Request one</a>.</p>"
    );
    page(
        "Enter your reset code",
        &format!("<h1>Enter your reset code</h1>{}{form}", error_paragraph(error)),
    )
}

/// `GET /privacy` (#69): what is stored, what deletion removes, and what it leaves behind.
fn render_privacy() -> String {
    page(
        "Privacy",
        "<h1>Privacy</h1>\
         <p>IWBTG Collection stores, for each account:</p>\
         <ul>\
         <li>the player name you chose and, optionally, your email address;</li>\
         <li>your password as an Argon2id hash, never the password itself;</li>\
         <li>sign-in sessions, which end after 30 days;</li>\
         <li>a linked Google or Discord account, if you signed in that way;</li>\
         <li>the runs you submit, with their replay files.</li>\
         </ul>\
         <p>You can export your account data as JSON and delete your account from \
         <a href=\"/account\">your account page</a>.</p>\
         <p>Deleting your account removes your email address, password, sessions and linked \
         sign-ins. Your player name stays reserved so nobody can pose as you, and the runs you \
         submitted stay on the boards with their replays.</p>",
    )
}

/// `GET /account` (#69): the signed-in name and address, the export link and the delete form.
fn render_account(username: &str, email: Option<&str>, csrf: &str) -> String {
    let email = match email {
        Some(email) => escape_html(email),
        None => "not set".to_owned(),
    };
    let form = format!(
        "<form method=\"post\" action=\"/account/delete\">\
         <input type=\"hidden\" name=\"csrf\" value=\"{csrf}\">\
         <button type=\"submit\">Delete my account</button></form>"
    );
    page(
        "Your account",
        &format!(
            "<h1>Your account</h1>\
             <p>Player name: <strong>{}</strong></p>\
             <p>Email: {email}</p>\
             <p><a href=\"/account/export\">Export your data</a></p>\
             <h2>Delete your account</h2>\
             <p>This removes your email address, password, sessions and linked sign-ins. Your \
             player name stays reserved and your submitted runs stay on the boards.</p>{form}",
            escape_html(username)
        ),
    )
}

fn success_page(message: &str, href: &str, label: &str) -> String {
    page(
        "IWBTG Collection",
        &format!("<h1>{message}</h1><p><a href=\"{href}\">{label}</a></p>"),
    )
}

fn notice_page(message: &str) -> String {
    page("IWBTG Collection", &format!("<h1>{message}</h1>"))
}

/// The account's id, typed username and password hash, found by username or email.
async fn lookup(pool: &SqlitePool, login: &str) -> Result<Option<(i64, String, String)>, AuthError> {
    // A username can never contain `@`, so the two lookups cannot overlap. A malformed address
    // at login is simply an unknown account (401 after the same work), not a validation error:
    // registration is where the rules are explained.
    let row = if login.contains('@') {
        let Ok(Some(email)) = normalize_email(Some(login)) else {
            return Ok(None);
        };
        sqlx::query_as(
            "SELECT accounts.id, accounts.username, password_credentials.password_hash
             FROM accounts
             JOIN password_credentials ON password_credentials.account_id = accounts.id
             WHERE accounts.deleted_at IS NULL AND accounts.banned_at IS NULL
               AND accounts.email = ?1",
        )
        .bind(email)
        .fetch_optional(pool)
        .await
    } else {
        let canonical = canonical_username(login);
        sqlx::query_as(
            "SELECT accounts.id, accounts.username, password_credentials.password_hash
             FROM accounts
             JOIN password_credentials ON password_credentials.account_id = accounts.id
             WHERE accounts.deleted_at IS NULL AND accounts.banned_at IS NULL
               AND accounts.username_canonical = ?1",
        )
        .bind(canonical)
        .fetch_optional(pool)
        .await
    };
    row.map_err(|err| database_error(err, "look up account"))
}

/// Validates the typed name and returns it with its canonical form (docs/ARCHITECTURE.md).
///
/// The canonical form (lowercase, spaces as `_`) is what the unique index holds, so "Foo Bar" and
/// "foo_bar" cannot both exist while the player keeps the name they typed.
fn validate_username(raw: &str) -> Result<(String, String), AuthError> {
    let username = raw.trim();
    let length = username.chars().count();
    if !(3..=15).contains(&length) {
        return Err(AuthError::BadRequest("username must be 3 to 15 characters"));
    }
    if !username.chars().all(|character| {
        character.is_ascii_alphanumeric() || matches!(character, ' ' | '_' | '-' | '[' | ']')
    }) {
        return Err(AuthError::BadRequest(
            "username may only use letters, digits, spaces, _ - [ ]",
        ));
    }
    if username.contains("  ") {
        return Err(AuthError::BadRequest("username has doubled spaces"));
    }
    let canonical = canonical_username(username);
    if username_is_blocked(&canonical) {
        return Err(AuthError::BadRequest("username is not allowed"));
    }
    Ok((username.to_owned(), canonical))
}

/// Lowercase and spaces as `_`; the unique form of a typed username.
pub(crate) fn canonical_username(username: &str) -> String {
    username
        .chars()
        .map(|character| match character {
            ' ' => '_',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

/// Moderation's refusals, one term per line; `#` comments and blank lines are ignored (#1474).
const USERNAME_BLOCKLIST: &str = include_str!("username_blocklist.txt");

/// Whether a typed name's canonical form equals a listed term.
fn username_is_blocked(canonical: &str) -> bool {
    let key = normalize_username(canonical);
    USERNAME_BLOCKLIST.lines().any(|line| {
        let term = line.trim();
        !term.is_empty() && !term.starts_with('#') && normalize_username(term) == key
    })
}

/// The blocklist key: lowercase, common leet digits folded, letters and digits only, so `Admin`,
/// `4dm1n` and `a_d_m_i_n` all compare equal. Exact equality; never a substring match.
fn normalize_username(username: &str) -> String {
    username
        .chars()
        .filter_map(|character| {
            let folded = match character.to_ascii_lowercase() {
                '0' => 'o',
                '1' => 'i',
                '3' => 'e',
                '4' => 'a',
                '5' => 's',
                '7' => 't',
                other => other,
            };
            folded.is_ascii_alphanumeric().then_some(folded)
        })
        .collect()
}

/// Lowercases and validates an address; `None` stays `None`, and an empty string means none.
fn normalize_email(raw: Option<&str>) -> Result<Option<String>, AuthError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let email = raw.trim().to_ascii_lowercase();
    if email.is_empty() {
        return Ok(None);
    }
    let invalid = || AuthError::BadRequest("email is not valid");
    if email.len() > 254 || email.chars().any(char::is_whitespace) {
        return Err(invalid());
    }
    let mut parts = email.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err(invalid());
    };
    if local.is_empty()
        || domain.is_empty()
        || domain.starts_with('.')
        || domain.ends_with('.')
        || domain.contains("..")
        || !domain.contains('.')
    {
        return Err(invalid());
    }
    Ok(Some(email))
}

/// The documented rule, with a cap so a huge body cannot turn into a long Argon2 run.
///
/// 15 or more characters is always accepted; 8-14 only when the password is not in the breach
/// list. A hit answers the same JSON `400` as the length rule and never echoes the password
/// (#1475).
fn validate_password(password: &str) -> Result<(), AuthError> {
    if password.len() > MAX_PASSWORD_BYTES {
        return Err(AuthError::BadRequest("password is too long"));
    }
    let length = password.chars().count();
    if length < MIN_PASSWORD_CHARS {
        return Err(AuthError::BadRequest(
            "password must be at least 15 characters, or 8 if it is not a known breached password",
        ));
    }
    if length < STRONG_PASSWORD_CHARS && is_breached_password(password) {
        return Err(AuthError::BadRequest(
            "password is a known breached password; use 15 characters or more, or a different one",
        ));
    }
    Ok(())
}

/// Whether the password is in the committed breach list, ignoring case.
fn is_breached_password(password: &str) -> bool {
    let password = password.to_lowercase();
    BREACHED_PASSWORDS
        .lines()
        .filter(|line| !line.starts_with('#'))
        .any(|line| line == password)
}

/// Argon2id at the documented parameters.
fn argon2() -> Argon2<'static> {
    let params = Params::new(ARGON2_M_COST, ARGON2_T_COST, ARGON2_P_COST, None)
        .expect("the documented Argon2id parameters are valid");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    argon2()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|err| err.to_string())
}

fn verify_password(password: &str, password_hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(password_hash) else {
        tracing::error!("stored password hash is not a valid PHC string");
        return false;
    };
    argon2().verify_password(password.as_bytes(), &parsed).is_ok()
}

/// Spend the same work as a real verification when the account does not exist, so login timing
/// does not say whether a username or email is registered.
fn burn_password_time(password: &str) {
    if let Ok(salt) = SaltString::from_b64(DUMMY_SALT) {
        let _ = argon2().hash_password(password.as_bytes(), &salt);
    }
}

/// One hashing slot, waiting at most [`HASH_WAIT`] before the request is told to retry.
async fn hash_permit() -> Result<SemaphorePermit<'static>, AuthError> {
    hash_permit_for(HASH_WAIT).await
}

/// [`hash_permit`] with an explicit wait, so a test can prove the refusal without sleeping for
/// the production timeout.
async fn hash_permit_for(wait: Duration) -> Result<SemaphorePermit<'static>, AuthError> {
    match tokio::time::timeout(wait, HASHING.acquire()).await {
        Ok(Ok(permit)) => Ok(permit),
        // Nothing closes the semaphore; a closed one is a bug, not a burst.
        Ok(Err(_)) => Err(AuthError::Internal),
        Err(_) => Err(AuthError::Busy),
    }
}

async fn hash_off_thread(password: String) -> Result<String, AuthError> {
    tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(|err| {
            tracing::error!(%err, "password hashing task failed");
            AuthError::Internal
        })?
        .map_err(|err| {
            tracing::error!(%err, "password hashing failed");
            AuthError::Internal
        })
}

async fn verify_off_thread(password: String, password_hash: Option<String>) -> Result<bool, AuthError> {
    tokio::task::spawn_blocking(move || match password_hash {
        Some(password_hash) => verify_password(&password, &password_hash),
        None => {
            burn_password_time(&password);
            false
        }
    })
    .await
    .map_err(|err| {
        tracing::error!(%err, "password verification task failed");
        AuthError::Internal
    })
}

/// A unique violation is a registration collision; anything else is ours to investigate.
fn database_error(error: sqlx::Error, context: &'static str) -> AuthError {
    if let sqlx::Error::Database(ref database_error) = error
        && database_error.is_unique_violation()
    {
        return AuthError::Conflict;
    }
    tracing::error!(%error, context = context, "auth database error");
    AuthError::Internal
}

/// A signed-in account, from the session cookie or `Authorization: Bearer` (docs/ARCHITECTURE.md,
/// Accounts and sign-in; the first consumer is submissions, #162).
pub(crate) struct Session {
    pub account_id: i64,
}

impl FromRequestParts<AppState> for Session {
    type Rejection = AuthError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let token = bearer_token(&parts.headers)
            .or_else(|| cookie_value(&parts.headers, SESSION_COOKIE))
            .ok_or(AuthError::SessionRequired)?;
        let token_hash = Sha256::digest(token.as_bytes()).to_vec();
        let account_id: Option<i64> = sqlx::query_scalar(
            "SELECT sessions.account_id FROM sessions
             JOIN accounts ON accounts.id = sessions.account_id
             WHERE sessions.token_hash = ?1
               AND sessions.expires_at > strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
               AND accounts.banned_at IS NULL",
        )
        .bind(token_hash)
        .fetch_optional(&state.pool)
        .await
        .map_err(|err| database_error(err, "look up session"))?;
        match account_id {
            Some(account_id) => Ok(Self { account_id }),
            None => {
                // The token is unknown or expired: clear out expired rows on the way out.
                if let Err(error) = purge_expired_sessions(&state.pool).await {
                    tracing::warn!(%error, "session purge failed");
                }
                Err(AuthError::SessionRequired)
            }
        }
    }
}

/// Deletes every session row whose `expires_at` has passed, so `sessions` cannot grow forever.
///
/// Runs at startup ([`crate::db::connect`]) and when a presented token matches no live row.
pub(crate) async fn purge_expired_sessions(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM sessions WHERE expires_at <= strftime('%Y-%m-%dT%H:%M:%fZ', 'now')")
        .execute(pool)
        .await?;
    Ok(())
}

/// The `Bearer <token>` half of an `Authorization` header, case-insensitive in the scheme.
fn bearer_token(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then(|| token.to_owned())
}

// --- Google and Discord sign-in (#158; docs/ARCHITECTURE.md, Accounts and sign-in) ---
//
// Browser only. `GET /auth/oidc/{provider}` stores the state/nonce/PKCE verifier and redirects to
// the provider; the callback exchanges the code, verifies the ID token, and either signs in an
// existing identity or parks a new one behind a one-time cookie for the name form. A new account
// then gets a session, and the password form lets the player add a client password or skip it.
// The native client never sees this flow: it uses the password or the device code (#55).

/// Parses the provider path segment and returns its config, or 404 when it is unknown or off.
fn oidc_provider<'a>(
    state: &'a AppState,
    name: &str,
) -> Result<(Provider, &'a oidc::ProviderConfig), AuthError> {
    let provider = Provider::from_path(name).ok_or(AuthError::NotFound)?;
    let config = state
        .oidc
        .as_ref()
        .and_then(|config| config.provider(provider))
        .ok_or(AuthError::NotFound)?;
    Ok((provider, config))
}

/// Counts one OIDC step against the client address.
fn limit_oidc(state: &AppState, step: &str, ip: &str) -> Result<(), AuthError> {
    state
        .limiter
        .check(&format!("oidc-{step}-ip:{ip}"), OIDC_LIMIT, OIDC_WINDOW)
        .map_err(AuthError::RateLimited)
}

/// A 302/303 with a `Location` header and no body.
fn redirect_to(status: StatusCode, location: String) -> Response {
    let mut response = status.into_response();
    response.headers_mut().insert(
        header::LOCATION,
        HeaderValue::from_str(&location).expect("an ASCII location"),
    );
    response
}

fn oidc_pending_cookie(token: &str) -> String {
    format!(
        "{OIDC_PENDING_COOKIE}={token}; Path=/; HttpOnly; Secure; SameSite=Lax; \
         Max-Age={OIDC_PENDING_MAX_AGE_SECONDS}"
    )
}

/// The provider call failed: the callback answers one generic 400 and logs the reason privately.
fn provider_failure(error: String) -> AuthError {
    tracing::debug!(%error, "OIDC sign-in refused");
    AuthError::BadRequest(OIDC_FAILED)
}

/// `GET /auth/oidc/{provider}`: discovery, then a redirect carrying `state`, `nonce` and the S256
/// PKCE challenge. The state row lives for ten minutes.
pub(crate) async fn oidc_start(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(provider_name): Path<String>,
) -> Result<Response, AuthError> {
    limit_oidc(&state, "start", &ip)?;
    let (provider, config) = oidc_provider(&state, &provider_name)?;
    let discovery = oidc::discover(config).await.map_err(|error| {
        tracing::warn!(%error, "OIDC discovery failed");
        AuthError::Internal
    })?;

    let state_token = random_hex(32);
    let nonce = random_hex(32);
    let verifier = random_hex(32);
    let challenge = oidc::code_challenge(&verifier);
    let state_hash = Sha256::digest(state_token.as_bytes()).to_vec();
    sqlx::query(
        "INSERT INTO oidc_states (state_hash, provider, nonce, code_verifier, expires_at)
         VALUES (?1, ?2, ?3, ?4, strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+10 minutes'))",
    )
    .bind(state_hash)
    .bind(provider.id())
    .bind(&nonce)
    .bind(&verifier)
    .execute(&state.pool)
    .await
    .map_err(|err| database_error(err, "insert OIDC state"))?;

    let public = state.oidc.as_ref().expect("the provider was looked up");
    let url = oidc::authorize_url(
        &discovery.authorization_endpoint,
        &config.client_id,
        &public.redirect_uri(provider),
        provider.scopes(),
        &state_token,
        &nonce,
        &challenge,
    );
    Ok(redirect_to(StatusCode::FOUND, url))
}

#[derive(Deserialize)]
pub(crate) struct OidcCallbackQuery {
    code: Option<String>,
    state: Option<String>,
}

/// `GET /auth/oidc/{provider}/callback`: consumes the state, exchanges the code, verifies the ID
/// token, then signs in an existing identity or starts the name page for a new one.
pub(crate) async fn oidc_callback(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(provider_name): Path<String>,
    Query(query): Query<OidcCallbackQuery>,
) -> Result<Response, AuthError> {
    limit_oidc(&state, "callback", &ip)?;
    let (provider, config) = oidc_provider(&state, &provider_name)?;
    let (Some(code), Some(state_token)) = (query.code, query.state) else {
        return Err(AuthError::BadRequest(OIDC_FAILED));
    };

    // Delete and return in one statement: a replay finds no row before any provider call.
    let state_hash = Sha256::digest(state_token.as_bytes()).to_vec();
    let stored: Option<(String, String, String, i64)> = sqlx::query_as(
        "DELETE FROM oidc_states WHERE state_hash = ?1
         RETURNING provider, nonce, code_verifier,
                   (expires_at > strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
    )
    .bind(state_hash)
    .fetch_optional(&state.pool)
    .await
    .map_err(|err| database_error(err, "consume OIDC state"))?;
    let Some((stored_provider, nonce, verifier, live)) = stored else {
        return Err(AuthError::BadRequest(OIDC_FAILED));
    };
    if live == 0 || stored_provider != provider.id() {
        return Err(AuthError::BadRequest(OIDC_FAILED));
    }

    let discovery = oidc::discover(config).await.map_err(|error| {
        tracing::warn!(%error, "OIDC discovery failed");
        AuthError::Internal
    })?;
    let redirect_uri = state
        .oidc
        .as_ref()
        .expect("the provider was looked up")
        .redirect_uri(provider);
    let id_token = oidc::exchange_code(&discovery, config, &code, &verifier, &redirect_uri)
        .await
        .map_err(provider_failure)?;
    let identity = oidc::verify_id_token(&discovery, &config.client_id, &nonce, &id_token)
        .await
        .map_err(provider_failure)?;

    // An identity already tied to an account signs straight in. A banned or deleted account is
    // refused like an unknown password (#1586), never offered a fresh account.
    let existing: Option<(i64, String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT accounts.id, accounts.username, accounts.banned_at, accounts.deleted_at
         FROM identities
         JOIN accounts ON accounts.id = identities.account_id
         WHERE identities.provider = ?1 AND identities.subject = ?2",
    )
    .bind(provider.id())
    .bind(&identity.subject)
    .fetch_optional(&state.pool)
    .await
    .map_err(|err| database_error(err, "look up OIDC identity"))?;
    if let Some((account_id, username, banned_at, deleted_at)) = existing {
        if banned_at.is_some() || deleted_at.is_some() {
            return Err(AuthError::Unauthorized);
        }
        let cookie = create_session(&state.pool, account_id).await?;
        return Ok(html_page(
            StatusCode::OK,
            notice_page(&format!("Signed in as {username}.")),
            Some(cookie),
        ));
    }

    // New identity: park it behind a one-time cookie until the name form consumes the row.
    let token = random_hex(32);
    let token_hash = Sha256::digest(token.as_bytes()).to_vec();
    // An address the provider did not verify is not attached; it would claim a mailbox.
    let email = identity
        .email
        .as_deref()
        .filter(|_| identity.email_verified)
        .and_then(|email| normalize_email(Some(email)).ok().flatten());
    sqlx::query(
        "INSERT INTO oidc_pending (token_hash, provider, subject, email, email_verified, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '+10 minutes'))",
    )
    .bind(token_hash)
    .bind(provider.id())
    .bind(&identity.subject)
    .bind(&email)
    .bind(i64::from(identity.email_verified))
    .execute(&state.pool)
    .await
    .map_err(|err| database_error(err, "insert OIDC pending identity"))?;

    let mut response = redirect_to(
        StatusCode::SEE_OTHER,
        format!("/auth/oidc/{}/name", provider.id()),
    );
    set_cookie(&mut response, &oidc_pending_cookie(&token));
    Ok(response)
}

/// `GET /auth/oidc/{provider}/name`: the player-name form for an unsaved identity.
pub(crate) async fn oidc_name_page(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(provider_name): Path<String>,
    headers: HeaderMap,
) -> Result<Response, AuthError> {
    limit_oidc(&state, "name", &ip)?;
    let (provider, _) = oidc_provider(&state, &provider_name)?;
    if pending_identity(&state.pool, &headers, provider).await?.is_none() {
        return Err(AuthError::BadRequest(OIDC_FAILED));
    }
    let token = random_hex(32);
    Ok(html_page(
        StatusCode::OK,
        render_oidc_name(None, &token),
        Some(csrf_cookie(&token)),
    ))
}

#[derive(Deserialize)]
pub(crate) struct OidcNameForm {
    username: String,
    csrf: String,
}

/// `POST /auth/oidc/{provider}/name`: validates the name, creates the account and identity in one
/// transaction, and starts the session that the password page uses.
pub(crate) async fn oidc_name_form(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(provider_name): Path<String>,
    headers: HeaderMap,
    Form(form): Form<OidcNameForm>,
) -> Response {
    if !csrf_matches(&headers, &form.csrf) {
        return csrf_rejection(render_oidc_name);
    }
    if let Err(error) = limit_oidc(&state, "name", &ip) {
        return form_error(render_oidc_name, error);
    }
    let Ok((provider, _)) = oidc_provider(&state, &provider_name) else {
        return AuthError::NotFound.into_response();
    };
    // Validate before touching the pending row, so an invalid name can be retyped.
    let (username, canonical) = match validate_username(&form.username) {
        Ok(name) => name,
        Err(error) => return form_error(render_oidc_name, error),
    };
    let Some(token) = cookie_value(&headers, OIDC_PENDING_COOKIE) else {
        return form_error(render_oidc_name, AuthError::BadRequest(OIDC_FAILED));
    };
    let token_hash = Sha256::digest(token.as_bytes()).to_vec();

    let mut transaction = match state.pool.begin().await {
        Ok(transaction) => transaction,
        Err(err) => return form_error(render_oidc_name, database_error(err, "begin OIDC sign-up")),
    };
    let pending: Option<(String, String, Option<String>, i64)> = match sqlx::query_as(
        "DELETE FROM oidc_pending WHERE token_hash = ?1
         RETURNING provider, subject, email, email_verified",
    )
    .bind(&token_hash)
    .fetch_optional(&mut *transaction)
    .await
    {
        Ok(pending) => pending,
        Err(err) => {
            return form_error(render_oidc_name, database_error(err, "consume OIDC pending"));
        }
    };
    let Some((stored_provider, subject, email, email_verified)) = pending else {
        return form_error(render_oidc_name, AuthError::BadRequest(OIDC_FAILED));
    };
    if stored_provider != provider.id() {
        return form_error(render_oidc_name, AuthError::BadRequest(OIDC_FAILED));
    }

    // The address is attached only when the provider verified it and no account holds it yet;
    // the unique index would otherwise reject the insert. No automatic linking (#158).
    let email = match (email, email_verified) {
        (Some(email), 1) => {
            let taken: Option<i64> = match sqlx::query_scalar("SELECT id FROM accounts WHERE email = ?1")
                .bind(&email)
                .fetch_optional(&mut *transaction)
                .await
            {
                Ok(taken) => taken,
                Err(err) => {
                    return form_error(render_oidc_name, database_error(err, "check OIDC email"));
                }
            };
            taken.is_none().then_some(email)
        }
        _ => None,
    };
    let email_verified = i64::from(email.is_some());

    let account_id: i64 = match sqlx::query_scalar(
        "INSERT INTO accounts (username, username_canonical, email, email_verified)
         VALUES (?1, ?2, ?3, ?4)
         RETURNING id",
    )
    .bind(&username)
    .bind(&canonical)
    .bind(&email)
    .bind(email_verified)
    .fetch_one(&mut *transaction)
    .await
    {
        Ok(id) => id,
        Err(err) => return form_error(render_oidc_name, database_error(err, "insert OIDC account")),
    };
    if let Err(err) =
        sqlx::query("INSERT INTO identities (account_id, provider, subject) VALUES (?1, ?2, ?3)")
            .bind(account_id)
            .bind(provider.id())
            .bind(&subject)
            .execute(&mut *transaction)
            .await
    {
        return form_error(render_oidc_name, database_error(err, "insert OIDC identity"));
    }
    if let Err(err) = transaction.commit().await {
        return form_error(render_oidc_name, database_error(err, "commit OIDC sign-up"));
    }

    let cookie = match create_session(&state.pool, account_id).await {
        Ok(cookie) => cookie,
        Err(error) => return form_error(render_oidc_name, error),
    };
    let mut response = redirect_to(
        StatusCode::SEE_OTHER,
        format!("/auth/oidc/{}/password", provider.id()),
    );
    set_cookie(&mut response, &cookie);
    response
}

/// `GET /auth/oidc/{provider}/password`: set a client password or skip.
pub(crate) async fn oidc_password_page(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(provider_name): Path<String>,
    _session: Session,
) -> Result<Response, AuthError> {
    limit_oidc(&state, "password", &ip)?;
    oidc_provider(&state, &provider_name)?;
    let token = random_hex(32);
    Ok(html_page(
        StatusCode::OK,
        render_oidc_password(None, &token),
        Some(csrf_cookie(&token)),
    ))
}

#[derive(Deserialize)]
pub(crate) struct OidcPasswordForm {
    password: Option<String>,
    action: String,
    csrf: String,
}

/// `POST /auth/oidc/{provider}/password`: Argon2id through the registration permit, or "skip"
/// leaving no credential, so the account signs in with the device code (#55).
pub(crate) async fn oidc_password_form(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Path(provider_name): Path<String>,
    session: Session,
    headers: HeaderMap,
    Form(form): Form<OidcPasswordForm>,
) -> Response {
    if !csrf_matches(&headers, &form.csrf) {
        return csrf_rejection(render_oidc_password);
    }
    if let Err(error) = limit_oidc(&state, "password", &ip) {
        return form_error(render_oidc_password, error);
    }
    if oidc_provider(&state, &provider_name).is_err() {
        return AuthError::NotFound.into_response();
    }
    if form.action == "skip" {
        return html_page(
            StatusCode::OK,
            notice_page("Account ready. Sign in to the client with the device code."),
            None,
        );
    }

    let password = form.password.unwrap_or_default();
    if let Err(error) = validate_password(&password) {
        return form_error(render_oidc_password, error);
    }
    let password_hash = match hash_permit().await {
        Ok(_permit) => match hash_off_thread(password).await {
            Ok(hash) => hash,
            Err(error) => return form_error(render_oidc_password, error),
        },
        Err(error) => return form_error(render_oidc_password, error),
    };
    if let Err(err) = sqlx::query(
        "INSERT INTO password_credentials (account_id, password_hash) VALUES (?1, ?2)
         ON CONFLICT(account_id) DO UPDATE SET
             password_hash = excluded.password_hash,
             updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
    )
    .bind(session.account_id)
    .bind(&password_hash)
    .execute(&state.pool)
    .await
    {
        return form_error(render_oidc_password, database_error(err, "save OIDC password"));
    }
    html_page(
        StatusCode::OK,
        notice_page("Password saved. Sign in to the client with your player name."),
        None,
    )
}

/// The pending identity named by the cookie, if it is live and belongs to this provider.
async fn pending_identity(
    pool: &SqlitePool,
    headers: &HeaderMap,
    provider: Provider,
) -> Result<Option<(String, String, Option<String>, i64)>, AuthError> {
    let Some(token) = cookie_value(headers, OIDC_PENDING_COOKIE) else {
        return Ok(None);
    };
    let token_hash = Sha256::digest(token.as_bytes()).to_vec();
    sqlx::query_as(
        "SELECT provider, subject, email, email_verified FROM oidc_pending
         WHERE token_hash = ?1 AND provider = ?2
           AND expires_at > strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
    )
    .bind(token_hash)
    .bind(provider.id())
    .fetch_optional(pool)
    .await
    .map_err(|err| database_error(err, "look up OIDC pending identity"))
}

/// The name form posts to its own URL, so one renderer serves every provider.
fn render_oidc_name(error: Option<&str>, csrf: &str) -> String {
    let form = format!(
        "<form method=\"post\">\
         <input type=\"hidden\" name=\"csrf\" value=\"{csrf}\">\
         <label for=\"username\">Player name</label>\
         <input id=\"username\" name=\"username\" autocomplete=\"username\" required minlength=\"3\" \
         maxlength=\"15\">\
         <p class=\"hint\">3 to 15 characters; this is how other players see you.</p>\
         <button type=\"submit\">Continue</button></form>"
    );
    page(
        "Choose a player name",
        &format!("<h1>Choose a player name</h1>{}{form}", error_paragraph(error)),
    )
}

/// The password form posts to its own URL; skipping leaves no `password_credentials` row.
fn render_oidc_password(error: Option<&str>, csrf: &str) -> String {
    let form = format!(
        "<form method=\"post\">\
         <input type=\"hidden\" name=\"csrf\" value=\"{csrf}\">\
         <label for=\"password\">Password <span class=\"hint\">(optional)</span></label>\
         <input id=\"password\" name=\"password\" type=\"password\" autocomplete=\"new-password\">\
         <p class=\"hint\">At least 15 characters, or 8 if not a known breached password. Skip it \
         to sign in to the client with the device code instead.</p>\
         <button type=\"submit\" name=\"action\" value=\"save\">Save password</button>\
         <button type=\"submit\" name=\"action\" value=\"skip\" formnovalidate>Skip for now</button>\
         </form>"
    );
    page(
        "Set a client password",
        &format!("<h1>Set a client password</h1>{}{form}", error_paragraph(error)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_username_lowercases_and_joins_spaces() {
        assert_eq!(canonical_username("Foo Bar"), "foo_bar");
        assert_eq!(canonical_username("foo_bar"), "foo_bar");
        assert_eq!(canonical_username("[Clan] Kid-1"), "[clan]_kid-1");
    }

    #[test]
    fn the_blocklist_normaliser_folds_case_leet_and_separators() {
        for typed in ["Admin", "4dm1n", "a_d_m_i_n"] {
            assert_eq!(normalize_username(&canonical_username(typed)), "admin", "{typed}");
            assert!(validate_username(typed).is_err(), "accepted {typed:?}");
        }
        assert!(validate_username("Player One").is_ok());
    }

    #[test]
    fn the_username_rules_match_the_documented_set() {
        assert!(validate_username("abc").is_ok());
        assert!(validate_username("  Foo Bar  ").is_ok());
        assert!(validate_username("[clan] Foo_1").is_ok());
        for invalid in [
            "ab",
            "this name is way too long",
            "bad!",
            "a  b",
            "tab\tname",
            "José",
        ] {
            assert!(validate_username(invalid).is_err(), "accepted {invalid:?}");
        }
    }

    #[test]
    fn emails_are_lowercased_and_empty_is_none() {
        assert_eq!(
            normalize_email(Some("  Foo@Example.COM ")).unwrap(),
            Some("foo@example.com".to_owned())
        );
        assert_eq!(normalize_email(None).unwrap(), None);
        assert_eq!(normalize_email(Some("   ")).unwrap(), None);
    }

    #[test]
    fn invalid_emails_are_rejected() {
        for invalid in [
            "no-at-sign",
            "@example.com",
            "foo@",
            "foo@example",
            "foo@@example.com",
            "foo@.example.com",
            "foo@example..com",
            "foo bar@example.com",
        ] {
            assert!(normalize_email(Some(invalid)).is_err(), "accepted {invalid:?}");
        }
    }

    #[test]
    fn passwords_of_eight_to_fourteen_need_a_clean_breach_check() {
        assert!(validate_password("seven77").is_err());
        assert!(validate_password("cleanpass8").is_ok());
        assert!(validate_password("password123").is_err());
        assert!(
            validate_password("PASSWORD123").is_err(),
            "the check ignores case"
        );
        assert!(
            validate_password("password123456789").is_ok(),
            "15+ needs no check"
        );
        assert!(validate_password(&"x".repeat(1025)).is_err());
    }

    #[tokio::test]
    async fn a_burst_beyond_the_permits_is_refused_after_the_wait() {
        // Hold every slot, then ask with a short wait: the request is told to retry instead of
        // queueing without a memory bound.
        let held: Vec<_> = (0..HASH_PERMITS)
            .map(|_| HASHING.try_acquire().expect("a free hashing slot"))
            .collect();
        let refused = match hash_permit_for(Duration::from_millis(10)).await {
            Ok(_) => panic!("a hashing slot was free while all were held"),
            Err(error) => error,
        };
        assert!(matches!(refused, AuthError::Busy));

        drop(held);
        assert!(
            hash_permit_for(Duration::from_millis(10)).await.is_ok(),
            "the slot is free again after the burst"
        );
    }

    #[test]
    fn a_busy_answer_is_429_with_retry_after() {
        let response = AuthError::Busy.into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(
            response
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok()),
            Some("1")
        );
    }
}
