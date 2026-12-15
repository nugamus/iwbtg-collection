//! `GET /takedown` through the real router, in-process (#68; docs/ARCHITECTURE.md, Removal list).

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use tower::ServiceExt;

use crate::support;

/// Drives the router with a state carrying `contact`, as `IWBTG_TAKEDOWN_CONTACT` would at startup.
async fn get(contact: Option<&str>) -> (StatusCode, HeaderMap, String) {
    let mut state = iwbtg_server::app_state(
        support::memory_pool().await,
        None,
        iwbtg_server::mail::Mailer::disabled(),
    );
    state.takedown_contact = contact.map(str::to_owned);
    let response = iwbtg_server::routes(state)
        .oneshot(Request::get("/takedown").body(Body::empty()).unwrap())
        .await
        .expect("router must answer");
    let status = response.status();
    let headers = response.headers().clone();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("read the body");
    (
        status,
        headers,
        String::from_utf8(body.to_vec()).expect("utf-8 page"),
    )
}

#[tokio::test]
async fn the_takedown_page_names_the_contact() {
    let (status, headers, body) = get(Some("takedown@example.com")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers
            .get(&header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
        Some("text/html; charset=utf-8")
    );
    assert!(
        body.contains("mailto:takedown@example.com"),
        "the page links the contact: {body}"
    );
    assert!(body.contains("saves and replays stay"), "{body}");
}

#[tokio::test]
async fn without_a_contact_the_page_still_states_the_process() {
    let (status, _, body) = get(None).await;

    assert_eq!(status, StatusCode::OK);
    assert!(!body.contains("mailto:"), "no link without a contact: {body}");
    assert!(body.contains("removal list"), "{body}");
}
