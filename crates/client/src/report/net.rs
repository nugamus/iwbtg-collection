//! Posting one report to `POST /reports` (#197; docs/ARCHITECTURE.md, Reports).
//!
//! A worker thread, so a slow server never holds a frame; `ureq` is already the client's native
//! HTTP client (`updater::net`). The answer names the issue, or says the report was stored but not
//! filed, or why nothing was stored.

use std::sync::mpsc::Sender;
use std::time::Duration;

use bevy::log::tracing;

use serde::Deserialize;

/// What the server answered, ready for the dialog.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Sent { number: u64, url: String },
    Unfiled { report_id: i64 },
    Failed(String),
}

/// Posts `body` (JSON) to `endpoint` and sends the answer back. Runs on a worker thread.
pub(crate) fn run(endpoint: String, body: String, tx: Sender<Outcome>) {
    let _ = tx.send(post(&endpoint, &body));
}

fn post(endpoint: &str, body: &str) -> Outcome {
    // The OS trust store, as the updater does; a stripped system is a quiet failure.
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        // The error statuses carry a JSON reason the dialog shows.
        .http_status_as_error(false)
        .tls_config(tls)
        .build()
        .new_agent();
    let mut response = match agent
        .post(endpoint)
        .header("User-Agent", "iwbtg-collection-client")
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .send(body)
    {
        Ok(response) => response,
        Err(error) => return Outcome::Failed(format!("the report server could not be reached: {error}")),
    };
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .with_config()
        .limit(1 << 20)
        .read_to_string()
        .unwrap_or_default();
    parse(status, &text)
}

#[derive(Deserialize)]
struct Filed {
    issue: Issue,
}

#[derive(Deserialize)]
struct Issue {
    number: u64,
    url: String,
}

#[derive(Deserialize)]
struct Stored {
    report_id: i64,
}

#[derive(Deserialize)]
struct ErrorBody {
    #[serde(default)]
    error: String,
}

/// Turns the HTTP status and body into the dialog's next phase.
fn parse(status: u16, text: &str) -> Outcome {
    match status {
        201 => serde_json::from_str::<Filed>(text).map_or_else(
            |error| Outcome::Failed(format!("the report server's answer did not read: {error}")),
            |filed| Outcome::Sent {
                number: filed.issue.number,
                url: filed.issue.url,
            },
        ),
        502 => serde_json::from_str::<Stored>(text).map_or_else(
            |_| Outcome::Failed("the report was stored, but its number did not read".into()),
            |stored| Outcome::Unfiled {
                report_id: stored.report_id,
            },
        ),
        429 => Outcome::Failed("too many reports from here; try again later".into()),
        503 => Outcome::Failed("this server cannot file reports (it has no GitHub token)".into()),
        _ => {
            let error =
                serde_json::from_str::<ErrorBody>(text).map_or_else(|_| String::new(), |body| body.error);
            if error.is_empty() {
                tracing::warn!(status, "report server answered without a reason");
                Outcome::Failed(format!("the report server answered {status}"))
            } else {
                Outcome::Failed(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filed_report_names_its_issue() {
        assert_eq!(
            parse(
                201,
                r#"{"report_id":7,"issue":{"number":42,"url":"https://example/42"}}"#
            ),
            Outcome::Sent {
                number: 42,
                url: "https://example/42".into()
            }
        );
    }

    #[test]
    fn a_stored_but_unfiled_report_keeps_its_id() {
        assert_eq!(
            parse(502, r#"{"error":"...","report_id":7}"#),
            Outcome::Unfiled { report_id: 7 }
        );
    }

    #[test]
    fn a_refusal_shows_the_server_message() {
        assert_eq!(
            parse(400, r#"{"error":"the log is not hex"}"#),
            Outcome::Failed("the log is not hex".into())
        );
        assert_eq!(
            parse(503, ""),
            Outcome::Failed("this server cannot file reports (it has no GitHub token)".into())
        );
        assert_eq!(
            parse(429, ""),
            Outcome::Failed("too many reports from here; try again later".into())
        );
        assert_eq!(
            parse(500, "not json"),
            Outcome::Failed("the report server answered 500".into())
        );
    }

    #[test]
    fn a_201_that_does_not_read_is_an_error_not_a_panic() {
        assert!(matches!(parse(201, ""), Outcome::Failed(_)));
    }
}
