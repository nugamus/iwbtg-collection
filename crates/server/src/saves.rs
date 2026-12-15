//! Cloud saves for Classic runs (#61; docs/ARCHITECTURE.md, Server).
//!
//! One save per account and package (`saves/<game id>.save` on the client), keyed to the
//! `Session` account so a caller never reaches another account's row: an unknown package and
//! another account's package are the same `404`. `PUT` upserts the raw body and `DELETE` is
//! idempotent, so the client can repeat either after a failed request. The bytes are the client's
//! own save envelope: the server stores and returns them but never decodes or executes them.

use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::AppState;
use crate::auth::{AuthError, Session};
use crate::rate_limit::ClientIp;

/// The save cap (docs/ARCHITECTURE.md, Server): a Classic save is package provenance and a
/// checkpoint, a few KB at most. The per-route body limit refuses a larger `PUT` before storage.
pub const MAX_SAVE_BYTES: usize = 64 * 1024;

/// The longest package id accepted. Package ids are the short dotted names `game.toml` carries.
const MAX_PACKAGE_ID: usize = 128;

/// Save requests per client address in the window. A run pulls once and pushes once, so the
/// limit is far above normal use and only stops a runaway client.
const SYNC_LIMIT: u32 = 30;
const SYNC_WINDOW: Duration = Duration::from_secs(60);

/// `GET /saves/{package_id}`: the account's save for the package, `404` when it has none.
pub(crate) async fn download(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Session { account_id }: Session,
    UrlPath(package_id): UrlPath<String>,
) -> Result<Response, AuthError> {
    check_package_id(&package_id)?;
    limit_sync(&state, &ip)?;
    let bytes: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT bytes FROM saves WHERE account_id = ?1 AND package_id = ?2")
            .bind(account_id)
            .bind(&package_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(|err| database_error(err, "read a save"))?;
    match bytes {
        Some(bytes) => {
            let mut response = bytes.into_response();
            let headers = response.headers_mut();
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            );
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            Ok(response)
        }
        None => Ok(StatusCode::NOT_FOUND.into_response()),
    }
}

/// `PUT /saves/{package_id}`: store the raw body as the account's save for the package.
pub(crate) async fn upload(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Session { account_id }: Session,
    UrlPath(package_id): UrlPath<String>,
    body: Bytes,
) -> Result<StatusCode, AuthError> {
    check_package_id(&package_id)?;
    limit_sync(&state, &ip)?;
    sqlx::query(
        "INSERT INTO saves (account_id, package_id, bytes) VALUES (?1, ?2, ?3)
         ON CONFLICT (account_id, package_id) DO UPDATE
             SET bytes = excluded.bytes,
                 updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
    )
    .bind(account_id)
    .bind(&package_id)
    .bind(body.as_ref())
    .execute(&state.pool)
    .await
    .map_err(|err| database_error(err, "write a save"))?;
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /saves/{package_id}`: remove the account's save, idempotently.
pub(crate) async fn remove(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Session { account_id }: Session,
    UrlPath(package_id): UrlPath<String>,
) -> Result<StatusCode, AuthError> {
    check_package_id(&package_id)?;
    limit_sync(&state, &ip)?;
    sqlx::query("DELETE FROM saves WHERE account_id = ?1 AND package_id = ?2")
        .bind(account_id)
        .bind(&package_id)
        .execute(&state.pool)
        .await
        .map_err(|err| database_error(err, "delete a save"))?;
    Ok(StatusCode::NO_CONTENT)
}

/// The package id comes from the URL; a cap keeps a hostile one out of the database.
fn check_package_id(package_id: &str) -> Result<(), AuthError> {
    if package_id.is_empty() || package_id.len() > MAX_PACKAGE_ID {
        return Err(AuthError::BadRequest("the package id is not valid"));
    }
    Ok(())
}

fn limit_sync(state: &AppState, ip: &str) -> Result<(), AuthError> {
    state
        .limiter
        .check(&format!("save-ip:{ip}"), SYNC_LIMIT, SYNC_WINDOW)
        .map_err(AuthError::RateLimited)
}

fn database_error(error: sqlx::Error, context: &'static str) -> AuthError {
    tracing::error!(%error, context = context, "save database error");
    AuthError::Internal
}
