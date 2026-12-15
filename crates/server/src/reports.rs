//! In-client bug reports (#197; docs/ARCHITECTURE.md, Reports).
//!
//! `POST /reports` takes JSON `{description, client, log_hex, replay_hex}` from the client's script
//! error screen. It needs no session: an anonymous report is the point, and a session only adds
//! `account_id`. The log is the client's last 256 KiB and the replay is its newest `.iwbr` (both
//! lowercase hex, so no base64 or multipart crate); the replay is decoded with the same
//! `iwbtg_sim::replay` the submissions use, which is how the issue names the package, map, mods,
//! seed and tick count.
//!
//! The report is stored first, then one issue is opened through a narrowly scoped GitHub token
//! ([`GitHub`]). The attachments stay on the server and are never pasted into the public issue.
//! GitHub failing answers `502` and keeps the row; no token answers `503` and stores nothing.

use std::time::Duration;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::AppState;
use crate::auth::Session;
use crate::rate_limit::ClientIp;

/// The route's body cap: 2x the log (512 KiB) plus 2x the replay (2 MiB) with room for JSON.
pub(crate) const MAX_REPORT_BODY: usize = 4 * 1024 * 1024;
/// The log tail the client sends (docs/ARCHITECTURE.md, Reports).
pub(crate) const MAX_LOG_BYTES: usize = 256 * 1024;
/// The replay cap, the same as a submission's.
pub(crate) const MAX_REPLAY_BYTES: usize = 1024 * 1024;

/// Reports per client address in the window.
const REPORT_LIMIT: u32 = 5;
const REPORT_WINDOW: Duration = Duration::from_secs(3600);

/// The GitHub repository the report becomes an issue in, with the label the porter triages by.
const REPO: &str = "nugamus/iwbtg-collection";
const LABEL: &str = "triage";
/// GitHub's API rejects a request without a user agent (403).
const USER_AGENT: &str = "iwbtg-collection-server";
/// The issue read is a few hundred bytes.
const MAX_GITHUB_REPLY: u64 = 64 * 1024;

/// What the client sends. The hex fields are decoded here, so a malformed one is a plain `400`.
#[derive(Deserialize)]
struct Sent {
    description: String,
    client: String,
    #[serde(default)]
    log_hex: String,
    #[serde(default)]
    replay_hex: String,
}

#[derive(Serialize)]
pub(crate) struct Filed {
    report_id: i64,
    issue: IssueRef,
}

#[derive(Serialize)]
pub(crate) struct IssueRef {
    number: u64,
    url: String,
}

/// How the report request failed.
pub(crate) enum ReportError {
    BadRequest(&'static str),
    TooLarge(&'static str),
    RateLimited(u64),
    /// The row is stored but GitHub did not take it; the client shows "stored, not filed".
    Unfiled(i64),
    /// No GitHub token: nothing was stored.
    Unavailable,
    Internal,
}

impl ReportError {
    fn status(&self) -> StatusCode {
        match self {
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::TooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            Self::RateLimited(_) => StatusCode::TOO_MANY_REQUESTS,
            Self::Unfiled(_) => StatusCode::BAD_GATEWAY,
            Self::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn message(&self) -> &'static str {
        match self {
            Self::BadRequest(message) | Self::TooLarge(message) => message,
            Self::RateLimited(_) => "too many reports; retry later",
            Self::Unfiled(_) => "the report was stored, but the issue could not be opened",
            Self::Unavailable => "reports are not configured on this server",
            Self::Internal => "the report could not be stored",
        }
    }

    fn report_id(&self) -> Option<i64> {
        match self {
            Self::Unfiled(id) => Some(*id),
            _ => None,
        }
    }
}

impl IntoResponse for ReportError {
    fn into_response(self) -> Response {
        let status = self.status();
        let body = serde_json::json!({ "error": self.message(), "report_id": self.report_id() });
        let mut response = (status, Json(body)).into_response();
        if let Self::RateLimited(seconds) = self {
            response.headers_mut().insert(
                header::RETRY_AFTER,
                HeaderValue::from_str(&seconds.to_string()).expect("ASCII seconds"),
            );
        }
        response
    }
}

/// The GitHub issue opener: the fine-grained token and the API base. With no token the route
/// answers `503` before it stores anything.
#[derive(Clone, Debug)]
pub struct GitHub {
    token: Option<String>,
    api: String,
    repo: String,
}

impl GitHub {
    /// `IWBTG_GITHUB_TOKEN`, else disabled. The API base and repository are the real ones; the
    /// tests override them with [`GitHub::at`].
    pub fn from_env() -> Self {
        Self {
            token: std::env::var("IWBTG_GITHUB_TOKEN").ok().filter(|t| !t.is_empty()),
            api: "https://api.github.com".to_owned(),
            repo: REPO.to_owned(),
        }
    }

    /// No token: reports are refused with `503`.
    pub fn disabled() -> Self {
        Self {
            token: None,
            api: "https://api.github.com".to_owned(),
            repo: REPO.to_owned(),
        }
    }

    /// A client pointed at `api` (the tests' mock listener) with `token`.
    pub fn at(api: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            token: Some(token.into()),
            api: api.into(),
            repo: REPO.to_owned(),
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.token.is_some()
    }

    /// Opens the issue and returns its number and URL. Blocking: call it on `spawn_blocking`.
    fn create_issue(&self, title: &str, body: &str) -> Result<(u64, String), String> {
        let token = self.token.as_deref().ok_or("no GitHub token")?;
        let url = format!("{}/repos/{}/issues", self.api.trim_end_matches('/'), self.repo);
        let payload = serde_json::json!({ "title": title, "body": body, "labels": [LABEL] }).to_string();
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .tls_config(tls)
            .build()
            .new_agent();
        let mut response = agent
            .post(url.as_str())
            .header("User-Agent", USER_AGENT)
            .header("Accept", "application/vnd.github+json")
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .send(payload)
            .map_err(|error| error.to_string())?;
        let text = response
            .body_mut()
            .with_config()
            .limit(MAX_GITHUB_REPLY)
            .read_to_string()
            .map_err(|error| error.to_string())?;
        #[derive(Deserialize)]
        struct Created {
            number: u64,
            html_url: String,
        }
        let created: Created = serde_json::from_str(&text)
            .map_err(|error| format!("the GitHub answer did not read: {error}"))?;
        Ok((created.number, created.html_url))
    }
}

/// `POST /reports` (docs/ARCHITECTURE.md, Reports; #197).
pub(crate) async fn create(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    session: Option<Session>,
    body: Bytes,
) -> Result<(StatusCode, Json<Filed>), ReportError> {
    state
        .limiter
        .check(&format!("report-ip:{ip}"), REPORT_LIMIT, REPORT_WINDOW)
        .map_err(ReportError::RateLimited)?;
    if !state.github.is_enabled() {
        return Err(ReportError::Unavailable);
    }

    let sent: Sent =
        serde_json::from_slice(&body).map_err(|_| ReportError::BadRequest("the report is not valid JSON"))?;
    let log = unhex(&sent.log_hex).ok_or(ReportError::BadRequest("the log is not hex"))?;
    let replay = unhex(&sent.replay_hex).ok_or(ReportError::BadRequest("the replay is not hex"))?;
    if log.len() > MAX_LOG_BYTES {
        return Err(ReportError::TooLarge("the log is over 256 KiB"));
    }
    if replay.len() > MAX_REPLAY_BYTES {
        return Err(ReportError::TooLarge("the replay is over 1 MiB"));
    }
    let decoded = if replay.is_empty() {
        None
    } else {
        Some(
            iwbtg_sim::replay::Replay::decode(&replay)
                .map_err(|_| ReportError::BadRequest("the replay is not valid"))?,
        )
    };
    let replay_sha256 = (!replay.is_empty()).then(|| Sha256::digest(&replay).to_vec());

    let report_id: i64 = sqlx::query_scalar(
        "INSERT INTO reports (account_id, description, client, log, replay, replay_sha256)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         RETURNING id",
    )
    .bind(session.map(|s| s.account_id))
    .bind(&sent.description)
    .bind(&sent.client)
    .bind(&log)
    .bind((!replay.is_empty()).then_some(replay.clone()))
    .bind(replay_sha256)
    .fetch_one(&state.pool)
    .await
    .map_err(|error| {
        tracing::error!(%error, "report insert failed");
        ReportError::Internal
    })?;

    let (title, issue_body) = issue_text(report_id, &sent, decoded.as_ref());
    let github = state.github.clone();
    let opened = tokio::task::spawn_blocking(move || github.create_issue(&title, &issue_body))
        .await
        .map_err(|error| {
            tracing::error!(%error, "report GitHub task failed");
            ReportError::Unfiled(report_id)
        })?;
    let (number, url) = match opened {
        Ok(issue) => issue,
        Err(error) => {
            tracing::warn!(%error, report = report_id, "report stored; GitHub refused the issue");
            if let Err(error) = sqlx::query("UPDATE reports SET github_error = ?1 WHERE id = ?2")
                .bind(&error)
                .bind(report_id)
                .execute(&state.pool)
                .await
            {
                tracing::error!(%error, "report GitHub error could not be stored");
            }
            return Err(ReportError::Unfiled(report_id));
        }
    };
    if let Err(error) = sqlx::query("UPDATE reports SET github_issue = ?1 WHERE id = ?2")
        .bind(i64::try_from(number).unwrap_or(i64::MAX))
        .bind(report_id)
        .execute(&state.pool)
        .await
    {
        tracing::error!(%error, "report issue number could not be stored");
        return Err(ReportError::Internal);
    }

    Ok((
        StatusCode::CREATED,
        Json(Filed {
            report_id,
            issue: IssueRef { number, url },
        }),
    ))
}

/// The issue title and body: the note, the decoded replay fields, the report id and the client
/// build. The log and replay bytes stay on the server.
fn issue_text(report_id: i64, sent: &Sent, replay: Option<&iwbtg_sim::replay::Replay>) -> (String, String) {
    let summary: String = sent
        .description
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .take(80)
        .collect();
    let package = replay.map_or("unknown package", |r| r.header.package_id.as_str());
    let title = if summary.is_empty() {
        format!("Report: {package}")
    } else {
        format!("{package}: {summary}")
    };
    // GitHub refuses a title over 256 characters; a hostile package id must not break filing.
    let title: String = title.chars().take(200).collect();
    let mut body = format!(
        "A player sent this report from the client's script error screen.\n\n\
         **Note**\n\n{}\n\n**Run**\n\n",
        sent.description.trim()
    );
    match replay {
        Some(replay) => {
            let h = &replay.header;
            body.push_str(&format!(
                "- package: `{}`\n- map: `{}`\n- mods: {}\n- seed: {}\n- ticks: {}\n\
                 - client build: `{}`\n",
                h.package_id,
                h.map,
                h.mods.bits(),
                h.rng_seed,
                replay.trailer.total_ticks,
                h.client_build_id,
            ));
        }
        None => body.push_str("- no replay was attached\n"),
    }
    body.push_str(&format!(
        "- report: #{report_id}\n- client: `{}`\n\n\
         The client log and replay are stored on the server and are not pasted here.\n",
        sent.client
    ));
    (title, body)
}

/// Lowercase or uppercase hex to bytes; an odd length or a non-hex byte is `None`.
fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_reads_both_cases_and_rejects_bad_input() {
        assert_eq!(unhex("00ffA1"), Some(vec![0, 255, 161]));
        assert_eq!(unhex(""), Some(Vec::new()));
        assert_eq!(unhex("abc"), None);
        assert_eq!(unhex("zz"), None);
    }

    #[test]
    fn a_report_without_a_replay_still_names_its_note() {
        let sent = Sent {
            description: "Script error — scripts/boss.rhai · line 9".to_owned(),
            client: "iwbtg-client 0.1.0 (abc1234)".to_owned(),
            log_hex: String::new(),
            replay_hex: String::new(),
        };
        let (title, body) = issue_text(7, &sent, None);
        assert!(title.contains("scripts/boss.rhai"), "{title}");
        assert!(body.contains("no replay was attached"), "{body}");
        assert!(body.contains("report: #7"), "{body}");
    }
}
