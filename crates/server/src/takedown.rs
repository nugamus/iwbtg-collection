//! `GET /takedown`: the published process for asking that a game be removed (#68).
//!
//! The contact address is read from `IWBTG_TAKEDOWN_CONTACT` at startup, the way
//! [`crate::mail::Mailer::from_env`] reads `SMTP_URL`/`MAIL_FROM`, so it lives in the deployment's
//! `server.env` and never in this public repository. Without it the page still states the process
//! and leaves the link out.
//!
//! The page describes the same removal list every layer honours: `removals.json` at the repository
//! root is signed by `iwbtg removals sign` into `<catalog-dir>/removals.json`; the catalog and
//! release bundles drop listed ids, the server stops serving them, and clients delete their
//! library copy. Saves and replays stay.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;

use crate::AppState;
use crate::pages::{escape_html, html_page, page};

/// The deployment variable holding the address creators should write to.
pub const CONTACT_ENV: &str = "IWBTG_TAKEDOWN_CONTACT";

/// The configured contact, if the deployment set a non-empty one.
pub fn contact_from_env() -> Option<String> {
    std::env::var(CONTACT_ENV)
        .ok()
        .filter(|contact| !contact.trim().is_empty())
}

/// `GET /takedown` (docs/ARCHITECTURE.md, Removal list).
pub async fn takedown(State(state): State<AppState>) -> Response {
    html_page(StatusCode::OK, render(state.takedown_contact.as_deref()), None)
}

/// The page's body: the process always, and the link only when a contact is configured.
fn render(contact: Option<&str>) -> String {
    let contact = match contact {
        Some(contact) => {
            let contact = escape_html(contact);
            format!("<p>Contact: <a href=\"mailto:{contact}\">{contact}</a></p>")
        }
        None => String::new(),
    };
    page(
        "Takedown requests",
        &format!(
            "<h1>Takedown requests</h1>\
             <p>If you made a game in this collection and want it removed, write to us with the \
             game's id and title, and how you are connected to it.</p>\
             <p>We delete the package from the games repository, the catalog and the release \
             bundles, and add its id (reason: <code>takedown</code>) to the removal list. The \
             server stops serving it, and every client deletes its copy on the next start. A \
             player's saves and replays stay.</p>\
             {contact}"
        ),
    )
}
