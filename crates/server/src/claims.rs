//! Creator claims and the claimed creator's page controls (#74; docs/format/game-metadata.md).
//!
//! A signed-in account claims a catalog game with an evidence note; a moderator approves or
//! rejects the claim on the admin listener ([`crate::admin`]). Only an approved claim grants the
//! controls: edit the description, toggle the asset-reuse opt-out, mark the catalog's current
//! version approved and queue a takedown request. The page fields are written to `game_pages`, the
//! server half of `/catalog.json`; the catalog file itself is never touched.
//!
//! There is no email verification today, so a signed-in account plus an approved claim is what
//! "verified creator" means here.

use std::time::Duration;

use axum::Form;
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use serde_json::Value;
use sqlx::SqlitePool;

use crate::AppState;
use crate::admin::escape_html;
use crate::auth::{self, AuthError, Session};
use crate::catalog;
use crate::rate_limit::ClientIp;

/// The longest evidence note and description kept; anything longer is refused, not truncated.
const MAX_EVIDENCE_CHARS: usize = 2_000;
const MAX_DESCRIPTION_CHARS: usize = 4_000;
const MAX_REASON_CHARS: usize = 2_000;

/// Claims per client address: asking for several games at once is the abuse case.
const CLAIM_LIMIT: u32 = 10;
const CLAIM_WINDOW: Duration = Duration::from_secs(60 * 60);

/// One claim on the signed-in account's page.
#[derive(sqlx::FromRow)]
struct ClaimRow {
    package_id: String,
    state: String,
    description: Option<String>,
    reuse_locked: Option<i64>,
    approved_version: Option<String>,
}

/// `GET /games/{id}/claim`: the evidence form for a catalog game.
pub(crate) async fn claim_page(
    State(state): State<AppState>,
    UrlPath(package_id): UrlPath<String>,
    session: Result<Session, AuthError>,
) -> Response {
    let Ok(_session) = session else {
        return Redirect::to("/login").into_response();
    };
    if catalog_entry(&state, &package_id).await.is_none() {
        return (StatusCode::NOT_FOUND, "no such game").into_response();
    }
    let token = auth::random_hex(32);
    auth::html_page(
        StatusCode::OK,
        render_claim(&package_id, None, &token),
        Some(auth::csrf_cookie(&token)),
    )
}

/// `POST /games/{id}/claim`: stores the pending claim; an unknown id is 404 and an existing
/// claim for this account is 409.
pub(crate) async fn claim(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    UrlPath(package_id): UrlPath<String>,
    headers: HeaderMap,
    session: Result<Session, AuthError>,
    Form(form): Form<ClaimForm>,
) -> Response {
    let Ok(session) = session else {
        return Redirect::to("/login").into_response();
    };
    if catalog_entry(&state, &package_id).await.is_none() {
        return (StatusCode::NOT_FOUND, "no such game").into_response();
    }
    if !auth::csrf_matches(&headers, &form.csrf) {
        return csrf_error();
    }
    if let Err(error) = state
        .limiter
        .check(&format!("claim-ip:{ip}"), CLAIM_LIMIT, CLAIM_WINDOW)
    {
        return AuthError::RateLimited(error).into_response();
    }
    let evidence = form.evidence.trim();
    if evidence.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            "A claim needs an evidence note: the original game page or another contact.",
        )
            .into_response();
    }
    if evidence.chars().count() > MAX_EVIDENCE_CHARS {
        return (StatusCode::BAD_REQUEST, "The evidence note is too long.").into_response();
    }
    match sqlx::query("INSERT INTO creator_claims (package_id, account_id, evidence) VALUES (?1, ?2, ?3)")
        .bind(&package_id)
        .bind(session.account_id)
        .bind(evidence)
        .execute(&state.pool)
        .await
    {
        Ok(_) => Redirect::to("/creator").into_response(),
        Err(error) if is_unique(&error) => {
            (StatusCode::CONFLICT, "You have already claimed this game.").into_response()
        }
        Err(error) => internal(error, "insert the claim"),
    }
}

/// `GET /creator`: the signed-in account's claims, and the controls for approved ones.
pub(crate) async fn creator_page(
    State(state): State<AppState>,
    session: Result<Session, AuthError>,
) -> Response {
    let Ok(session) = session else {
        return Redirect::to("/login").into_response();
    };
    let claims = match sqlx::query_as::<_, ClaimRow>(
        "SELECT c.package_id, c.state, g.description, g.reuse_locked, g.approved_version
         FROM creator_claims c
         LEFT JOIN game_pages g ON g.package_id = c.package_id
         WHERE c.account_id = ?1
         ORDER BY c.requested_at DESC",
    )
    .bind(session.account_id)
    .fetch_all(&state.pool)
    .await
    {
        Ok(claims) => claims,
        Err(error) => return internal(error, "load the creator claims"),
    };
    let token = auth::random_hex(32);
    auth::html_page(
        StatusCode::OK,
        render_creator(&claims, &token),
        Some(auth::csrf_cookie(&token)),
    )
}

/// `POST /creator/{id}`: the approved claimant edits the description and the reuse opt-out.
pub(crate) async fn edit_page(
    State(state): State<AppState>,
    UrlPath(package_id): UrlPath<String>,
    headers: HeaderMap,
    session: Result<Session, AuthError>,
    Form(form): Form<EditForm>,
) -> Response {
    let Ok(session) = session else {
        return Redirect::to("/login").into_response();
    };
    if !auth::csrf_matches(&headers, &form.csrf) {
        return csrf_error();
    }
    let approved = match approved_claimant(&state.pool, &package_id, session.account_id).await {
        Ok(approved) => approved,
        Err(error) => return internal(error, "check the claim"),
    };
    if !approved {
        return forbidden();
    }
    let description = form.description.trim();
    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        return (StatusCode::BAD_REQUEST, "The description is too long.").into_response();
    }
    let reuse_locked = form.reuse_locked.is_some();
    match sqlx::query(
        "INSERT INTO game_pages (package_id, description, reuse_locked, updated_by, updated_at)
         VALUES (?1, ?2, ?3, ?4, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
         ON CONFLICT (package_id) DO UPDATE SET
             description = excluded.description,
             reuse_locked = excluded.reuse_locked,
             updated_by = excluded.updated_by,
             updated_at = excluded.updated_at",
    )
    .bind(&package_id)
    .bind(description)
    .bind(reuse_locked)
    .bind(session.account_id)
    .execute(&state.pool)
    .await
    {
        Ok(_) => Redirect::to("/creator").into_response(),
        Err(error) => internal(error, "update the game page"),
    }
}

/// `POST /creator/{id}/approve-version`: records the catalog's current `version` as approved.
///
/// This is an acknowledgement only; it neither hides nor gates a download.
pub(crate) async fn approve_version(
    State(state): State<AppState>,
    UrlPath(package_id): UrlPath<String>,
    headers: HeaderMap,
    session: Result<Session, AuthError>,
    Form(form): Form<CsrfForm>,
) -> Response {
    let Ok(session) = session else {
        return Redirect::to("/login").into_response();
    };
    if !auth::csrf_matches(&headers, &form.csrf) {
        return csrf_error();
    }
    let approved = match approved_claimant(&state.pool, &package_id, session.account_id).await {
        Ok(approved) => approved,
        Err(error) => return internal(error, "check the claim"),
    };
    if !approved {
        return forbidden();
    }
    let Some(entry) = catalog_entry(&state, &package_id).await else {
        return (StatusCode::NOT_FOUND, "no such game").into_response();
    };
    let Some(version) = entry.get("version").and_then(Value::as_str) else {
        return (StatusCode::BAD_REQUEST, "the catalog entry has no version").into_response();
    };
    match sqlx::query(
        "INSERT INTO game_pages (package_id, approved_version, updated_by, updated_at)
         VALUES (?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
         ON CONFLICT (package_id) DO UPDATE SET
             approved_version = excluded.approved_version,
             updated_by = excluded.updated_by,
             updated_at = excluded.updated_at",
    )
    .bind(&package_id)
    .bind(version)
    .bind(session.account_id)
    .execute(&state.pool)
    .await
    {
        Ok(_) => Redirect::to("/creator").into_response(),
        Err(error) => internal(error, "approve the version"),
    }
}

/// `POST /creator/{id}/takedown`: queues a takedown request and mails the admin addresses.
///
/// The signed removal list stays #68's; this only records the request.
pub(crate) async fn takedown(
    State(state): State<AppState>,
    UrlPath(package_id): UrlPath<String>,
    headers: HeaderMap,
    session: Result<Session, AuthError>,
    Form(form): Form<TakedownForm>,
) -> Response {
    let Ok(session) = session else {
        return Redirect::to("/login").into_response();
    };
    if !auth::csrf_matches(&headers, &form.csrf) {
        return csrf_error();
    }
    let approved = match approved_claimant(&state.pool, &package_id, session.account_id).await {
        Ok(approved) => approved,
        Err(error) => return internal(error, "check the claim"),
    };
    if !approved {
        return forbidden();
    }
    let reason = form
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|reason| !reason.is_empty());
    if reason.is_some_and(|reason| reason.chars().count() > MAX_REASON_CHARS) {
        return (StatusCode::BAD_REQUEST, "The reason is too long.").into_response();
    }
    if let Err(error) =
        sqlx::query("INSERT INTO takedown_requests (package_id, account_id, reason) VALUES (?1, ?2, ?3)")
            .bind(&package_id)
            .bind(session.account_id)
            .bind(reason)
            .execute(&state.pool)
            .await
    {
        return internal(error, "insert the takedown request");
    }

    let mailer = state.mailer.clone();
    let notice_package = package_id.clone();
    let notice_reason = reason.unwrap_or_default().to_owned();
    let account_id = session.account_id;
    let sent = tokio::task::spawn_blocking(move || {
        let subject = format!("Takedown request for {notice_package}");
        let body = format!(
            "Account {account_id} requested a takedown of {notice_package}.\n\n\
             Reason: {notice_reason}\n"
        );
        mailer.send_notice(&subject, &body)
    })
    .await;
    match sent {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::warn!(%error, "the takedown notice was not sent"),
        Err(error) => tracing::warn!(%error, "the takedown notice task failed"),
    }
    Redirect::to("/creator").into_response()
}

#[derive(Deserialize)]
pub(crate) struct ClaimForm {
    evidence: String,
    csrf: String,
}

#[derive(Deserialize)]
pub(crate) struct EditForm {
    description: String,
    reuse_locked: Option<String>,
    csrf: String,
}

#[derive(Deserialize)]
pub(crate) struct CsrfForm {
    csrf: String,
}

#[derive(Deserialize)]
pub(crate) struct TakedownForm {
    reason: Option<String>,
    csrf: String,
}

/// The catalog entry for `package_id`, or `None` when downloads are off or it is unpublished.
async fn catalog_entry(state: &AppState, package_id: &str) -> Option<Value> {
    let dir = state.catalog_dir.as_ref()?;
    catalog::entry(dir, package_id).await
}

/// Whether this account holds the game's single approved claim.
async fn approved_claimant(
    pool: &SqlitePool,
    package_id: &str,
    account_id: i64,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar::<_, i64>(
        "SELECT 1 FROM creator_claims
         WHERE package_id = ?1 AND account_id = ?2 AND state = 'approved'",
    )
    .bind(package_id)
    .bind(account_id)
    .fetch_optional(pool)
    .await
    .map(|found| found.is_some())
}

fn is_unique(error: &sqlx::Error) -> bool {
    matches!(error, sqlx::Error::Database(database) if database.is_unique_violation())
}

fn forbidden() -> Response {
    (
        StatusCode::FORBIDDEN,
        "only the approved claimant of this game can do that",
    )
        .into_response()
}

fn csrf_error() -> Response {
    (StatusCode::FORBIDDEN, "Your form expired. Please try again.").into_response()
}

fn internal(error: sqlx::Error, context: &'static str) -> Response {
    tracing::error!(%error, context = context, "creator request failed");
    (StatusCode::INTERNAL_SERVER_ERROR, "the creator request failed").into_response()
}

fn render_claim(package_id: &str, error: Option<&str>, csrf: &str) -> String {
    let error = error
        .map(|error| format!("<p class=\"error\" role=\"alert\">{}</p>", escape_html(error)))
        .unwrap_or_default();
    auth::page(
        "Claim a game",
        &format!(
            "<h1>Claim {package}</h1>{error}\
             <p>Tell the moderator how we can check that you made this game: the original game \
             page, your profile there, or another contact. An approved claim lets you edit the \
             page text, opt out of asset reuse and request a takedown.</p>\
             <form method=\"post\" action=\"/games/{package}/claim\">\
             <input type=\"hidden\" name=\"csrf\" value=\"{csrf}\">\
             <label for=\"evidence\">Evidence</label>\
             <textarea id=\"evidence\" name=\"evidence\" rows=\"5\" required \
             style=\"width:100%;box-sizing:border-box\"></textarea>\
             <button type=\"submit\">Request the claim</button></form>\
             <p><a href=\"/creator\">Your claims</a></p>",
            package = escape_html(package_id),
            error = error,
            csrf = csrf,
        ),
    )
}

fn render_creator(claims: &[ClaimRow], csrf: &str) -> String {
    let mut body = String::from("<h1>Your claims</h1>");
    if claims.is_empty() {
        body.push_str("<p>You have not claimed a game.</p>");
    }
    for claim in claims {
        body.push_str(&format!(
            "<h2>{package}</h2><p>State: {state}</p>",
            package = escape_html(&claim.package_id),
            state = escape_html(&claim.state),
        ));
        if claim.state != "approved" {
            continue;
        }
        let description = claim.description.as_deref().unwrap_or_default();
        let reuse_checked = if claim.reuse_locked.unwrap_or(0) != 0 {
            " checked"
        } else {
            ""
        };
        let approved_version = claim
            .approved_version
            .as_deref()
            .map(|version| format!("Approved version: {}.", escape_html(version)))
            .unwrap_or_else(|| "No version approved yet.".to_owned());
        body.push_str(&format!(
            "<form method=\"post\" action=\"/creator/{package}\">\
             <input type=\"hidden\" name=\"csrf\" value=\"{csrf}\">\
             <label for=\"description-{package}\">Description</label>\
             <textarea id=\"description-{package}\" name=\"description\" rows=\"6\" \
             style=\"width:100%;box-sizing:border-box\">{description}</textarea>\
             <label><input type=\"checkbox\" name=\"reuse_locked\" value=\"on\"{reuse_checked}> \
             Opt out of asset reuse</label>\
             <button type=\"submit\">Save the page</button></form>\
             <p>{approved_version}</p>\
             <form method=\"post\" action=\"/creator/{package}/approve-version\">\
             <input type=\"hidden\" name=\"csrf\" value=\"{csrf}\">\
             <button type=\"submit\">Approve the published version</button></form>\
             <form method=\"post\" action=\"/creator/{package}/takedown\">\
             <input type=\"hidden\" name=\"csrf\" value=\"{csrf}\">\
             <label for=\"reason-{package}\">Takedown reason (optional)</label>\
             <input id=\"reason-{package}\" name=\"reason\">\
             <button type=\"submit\">Request a takedown</button></form>",
            package = escape_html(&claim.package_id),
            csrf = csrf,
            description = escape_html(description),
            reuse_checked = reuse_checked,
            approved_version = approved_version,
        ));
    }
    auth::page("Your claims", &body)
}
