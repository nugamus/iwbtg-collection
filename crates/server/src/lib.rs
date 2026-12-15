//! The leaderboard server's HTTP surface (docs/ARCHITECTURE.md).
//!
//! The binary (`src/main.rs`) opens the database ([`db::connect`]), parses the bind address and
//! serves [`app`]; the tests drive the same router in-process (`tower::ServiceExt::oneshot`), so
//! they never need a port.

pub mod admin;
pub mod auth;
pub mod boards;
pub mod catalog;
pub mod claims;
pub mod db;
pub mod health;
pub mod lifecycle;
pub mod mail;
pub mod oidc;
pub mod pages;
pub mod profile;
pub mod rate_limit;
pub mod removal;
pub mod replays;
pub mod reports;
pub mod saves;
pub mod submissions;
pub mod takedown;
pub mod upgrade;
pub mod verify;

use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::StatusCode;
use axum::routing::{get, post};
use sqlx::SqlitePool;

/// The router state: the database pool, the folder `/catalog.json` and `/files/*` are served
/// from (docs/ARCHITECTURE.md, Game downloads), the per-client request limiter (#161), and the reset
/// mailer (#160).
///
/// The catalog folder is optional: unset, those two routes answer 404 and the rest of the server
/// works, so nothing depends on the deploy having published a catalog yet.
#[derive(Clone)]
pub struct AppState {
    pub pool: SqlitePool,
    pub catalog_dir: Option<PathBuf>,
    pub limiter: Arc<rate_limit::RateLimiter>,
    pub mailer: Arc<mail::Mailer>,
    /// The GitHub issue opener for in-client bug reports (#197); disabled with no token.
    pub github: Arc<reports::GitHub>,
    /// Google/Discord sign-in; `None` leaves those routes answering 404 (#158).
    pub oidc: Option<Arc<oidc::OidcConfig>>,
    /// Where creators ask for a takedown; `None` leaves the link off `GET /takedown` (#68).
    pub takedown_contact: Option<String>,
}

/// The whole HTTP surface. Routes added later (accounts, submissions) go here, so the tests see
/// exactly what the binary serves.
///
/// The state is the router state: handlers take `State<AppState>` (or an extractor built on it).
/// `/healthz` takes none, so liveness works even when the database is the thing that is down.
pub fn app(pool: SqlitePool, catalog_dir: Option<PathBuf>) -> Router {
    app_with_mailer(pool, catalog_dir, mail::Mailer::disabled())
}

/// The router state, so the binary can serve the admin listener from the same pool (#58).
pub fn app_state(pool: SqlitePool, catalog_dir: Option<PathBuf>, mailer: mail::Mailer) -> AppState {
    app_state_with_oidc(pool, catalog_dir, mailer, None)
}

/// [`app_state`] with provider config, so the binary and the OIDC tests share one constructor
/// (#158).
pub fn app_state_with_oidc(
    pool: SqlitePool,
    catalog_dir: Option<PathBuf>,
    mailer: mail::Mailer,
    oidc: Option<oidc::OidcConfig>,
) -> AppState {
    AppState {
        pool,
        catalog_dir,
        limiter: Arc::new(rate_limit::RateLimiter::new()),
        mailer: Arc::new(mailer),
        github: Arc::new(reports::GitHub::disabled()),
        oidc: oidc.map(Arc::new),
        takedown_contact: takedown::contact_from_env(),
    }
}

/// [`app`] with an explicit mailer: the binary builds one from `SMTP_URL`/`MAIL_FROM`, the reset
/// tests point one at a local mock SMTP listener (#160). OIDC stays disabled.
pub fn app_with_mailer(pool: SqlitePool, catalog_dir: Option<PathBuf>, mailer: mail::Mailer) -> Router {
    app_with_oidc(pool, catalog_dir, mailer, None)
}

/// [`app_with_mailer`] with Google/Discord sign-in enabled (#158). A provider whose pair is absent
/// from `oidc` answers 404, like the catalog without `IWBTG_CATALOG_DIR`.
pub fn app_with_oidc(
    pool: SqlitePool,
    catalog_dir: Option<PathBuf>,
    mailer: mail::Mailer,
    oidc: Option<oidc::OidcConfig>,
) -> Router {
    app_with_github(pool, catalog_dir, mailer, oidc, reports::GitHub::disabled())
}

/// [`app_with_oidc`] with the bug-report issue opener (#197): the binary builds one from
/// `IWBTG_GITHUB_TOKEN`, the report tests point one at a mock GitHub listener.
pub fn app_with_github(
    pool: SqlitePool,
    catalog_dir: Option<PathBuf>,
    mailer: mail::Mailer,
    oidc: Option<oidc::OidcConfig>,
    github: reports::GitHub,
) -> Router {
    let mut state = app_state_with_oidc(pool, catalog_dir, mailer, oidc);
    state.github = Arc::new(github);
    routes(state)
}

/// The router for an already built state. Tests use it to set one field (the takedown contact)
/// the environment would otherwise supply.
pub fn routes(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/catalog.json", get(catalog::catalog))
        .route("/files/{name}", get(catalog::file))
        .route("/auth/register", post(auth::register))
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/reset/request", post(auth::reset_request))
        .route("/auth/reset/confirm", post(auth::reset_confirm))
        .route("/register", get(auth::register_page).post(auth::register_form))
        .route("/login", get(auth::login_page).post(auth::login_form))
        .route("/logout", post(auth::logout_form))
        .route("/reset", get(auth::reset_page).post(auth::reset_form))
        .route("/reset/code", get(auth::reset_code_page))
        .route("/reset/confirm", post(auth::reset_confirm_form))
        // Privacy and account self-service (#69).
        .route("/privacy", get(auth::privacy_page))
        .route("/account", get(auth::account_page))
        .route("/account/export", get(auth::account_export))
        .route("/account/delete", post(auth::account_delete))
        // Browser-only Google/Discord sign-in (#158): start, callback, name, password.
        .route("/auth/oidc/{provider}", get(auth::oidc_start))
        .route("/auth/oidc/{provider}/callback", get(auth::oidc_callback))
        .route(
            "/auth/oidc/{provider}/name",
            get(auth::oidc_name_page).post(auth::oidc_name_form),
        )
        .route(
            "/auth/oidc/{provider}/password",
            get(auth::oidc_password_page).post(auth::oidc_password_form),
        )
        // A public, read-only profile page (#60): Time Attack boards only.
        .route("/u/{username}", get(profile::page))
        .route("/removals.json", get(removal::removals))
        // The published process a creator follows, beside the claims flow (#68, #74).
        .route("/takedown", get(takedown::takedown))
        // Creator claims (#74): request one, then the approved claimant's page controls.
        .route(
            "/games/{package_id}/claim",
            get(claims::claim_page).post(claims::claim),
        )
        .route("/creator", get(claims::creator_page))
        .route("/creator/{package_id}", post(claims::edit_page))
        .route(
            "/creator/{package_id}/approve-version",
            post(claims::approve_version),
        )
        .route("/creator/{package_id}/takedown", post(claims::takedown))
        // Ranked reads (#57): one board, and the map's boards across gameplay hashes.
        .route("/boards/{package_id}/{map_id}", get(boards::board))
        .route("/boards/{package_id}/{map_id}/versions", get(boards::versions))
        // The per-route cap applies before the handler: an over-limit body never reaches the
        // decoder (#162; docs/ARCHITECTURE.md, Replays).
        .route(
            "/submissions",
            post(submissions::submit).layer(DefaultBodyLimit::max(submissions::MAX_REPLAY_BYTES)),
        )
        // In-client bug reports (#197). Anonymous; the JSON and its two hex attachments are
        // capped before the handler sees them.
        .route(
            "/reports",
            post(reports::create).layer(DefaultBodyLimit::max(reports::MAX_REPORT_BODY)),
        )
        .route("/replays/{run_id}", get(replays::download))
        // Cloud saves for Classic runs (#61). The cap applies before the handler, so an
        // over-limit body never reaches the database.
        .route(
            "/saves/{package_id}",
            get(saves::download)
                .put(saves::upload)
                .delete(saves::remove)
                .layer(DefaultBodyLimit::max(saves::MAX_SAVE_BYTES)),
        )
        .with_state(state)
}

/// Liveness for healthchecks.io (docs/ARCHITECTURE.md, Logs and monitoring): unauthenticated, no IO.
async fn healthz() -> (StatusCode, &'static str) {
    (StatusCode::OK, "ok")
}
