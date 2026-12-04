//! `GET`/`PUT`/`DELETE /saves/{package_id}`: session auth, account scoping, the 64 KiB cap and the
//! per-client window (#61; docs/ARCHITECTURE.md, Server).

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use tower::ServiceExt;

use iwbtg_server::db;
use iwbtg_server::saves::MAX_SAVE_BYTES;

use crate::submissions::{sign_in, sign_in_as};
use crate::support::TempDir;

const PACKAGE: &str = "test.pkg";

async fn fixture(tag: &str) -> (TempDir, Router) {
    let dir = TempDir::new(tag);
    let pool = db::connect(&dir.path().join("iwbtg.db"))
        .await
        .expect("open and migrate the database");
    let router = iwbtg_server::app(pool, None);
    (dir, router)
}

/// One save request with an optional bearer token, CF address and forged forwarding header.
async fn call(
    router: &Router,
    method: Method,
    package: &str,
    token: Option<&str>,
    ip: &str,
    forwarded: Option<&str>,
    body: Vec<u8>,
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut request = Request::builder()
        .method(method)
        .uri(format!("/saves/{package}"))
        .header("cf-connecting-ip", ip);
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    if let Some(forwarded) = forwarded {
        request = request.header("x-forwarded-for", forwarded);
    }
    let response = router
        .clone()
        .oneshot(request.body(Body::from(body)).expect("a request"))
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

async fn put(router: &Router, token: &str, ip: &str, bytes: Vec<u8>) -> StatusCode {
    call(router, Method::PUT, PACKAGE, Some(token), ip, None, bytes)
        .await
        .0
}

async fn get(router: &Router, token: &str, ip: &str) -> (StatusCode, HeaderMap, Vec<u8>) {
    call(router, Method::GET, PACKAGE, Some(token), ip, None, Vec::new()).await
}

async fn delete(router: &Router, token: &str, ip: &str) -> StatusCode {
    call(router, Method::DELETE, PACKAGE, Some(token), ip, None, Vec::new())
        .await
        .0
}

/// The bytes the client stored are the bytes it gets back, as an opaque save file.
#[tokio::test]
async fn put_then_get_returns_the_exact_bytes() {
    let (_dir, router) = fixture("saves-roundtrip").await;
    let token = sign_in(&router, "198.51.100.1").await;
    let bytes = b"save envelope, opaque to the server".to_vec();

    assert_eq!(
        put(&router, &token, "198.51.100.1", bytes.clone()).await,
        StatusCode::NO_CONTENT
    );

    let (status, headers, body) = get(&router, &token, "198.51.100.1").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, bytes);
    assert_eq!(
        headers.get(header::CONTENT_TYPE).expect("a content type"),
        "application/octet-stream"
    );
    assert_eq!(
        headers.get(header::CACHE_CONTROL).expect("a cache control"),
        "no-store"
    );
}

/// A second PUT replaces the first, and DELETE removes it.
#[tokio::test]
async fn put_replaces_and_delete_removes() {
    let (_dir, router) = fixture("saves-replace").await;
    let token = sign_in(&router, "198.51.100.2").await;

    assert_eq!(
        put(&router, &token, "198.51.100.2", b"first".to_vec()).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        put(&router, &token, "198.51.100.2", b"second".to_vec()).await,
        StatusCode::NO_CONTENT
    );
    let (_, _, body) = get(&router, &token, "198.51.100.2").await;
    assert_eq!(body, b"second");

    assert_eq!(
        delete(&router, &token, "198.51.100.2").await,
        StatusCode::NO_CONTENT
    );
    let (status, _, _) = get(&router, &token, "198.51.100.2").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// A delete with nothing stored is still a success: the client retries a failed sync.
#[tokio::test]
async fn delete_is_idempotent() {
    let (_dir, router) = fixture("saves-delete-idempotent").await;
    let token = sign_in(&router, "198.51.100.3").await;

    assert_eq!(
        put(&router, &token, "198.51.100.3", b"save".to_vec()).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        delete(&router, &token, "198.51.100.3").await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        delete(&router, &token, "198.51.100.3").await,
        StatusCode::NO_CONTENT
    );
}

/// One account never reads or replaces another account's save for the same package.
#[tokio::test]
async fn accounts_are_isolated() {
    let (_dir, router) = fixture("saves-accounts").await;
    let ip = "198.51.100.4";
    let alpha = sign_in_as(&router, ip, "Alpha").await;
    let beta = sign_in_as(&router, ip, "Beta").await;

    assert_eq!(
        put(&router, &alpha, ip, b"alpha's save".to_vec()).await,
        StatusCode::NO_CONTENT
    );
    // The other account has nothing for the package, though the package has a save.
    let (status, _, _) = get(&router, &beta, ip).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    assert_eq!(
        put(&router, &beta, ip, b"beta's save".to_vec()).await,
        StatusCode::NO_CONTENT
    );
    let (_, _, body) = get(&router, &alpha, ip).await;
    assert_eq!(body, b"alpha's save");
}

/// A package with nothing stored answers 404 rather than an empty save.
#[tokio::test]
async fn unknown_package_is_404() {
    let (_dir, router) = fixture("saves-unknown").await;
    let token = sign_in(&router, "198.51.100.5").await;

    let (status, _, _) = get(&router, &token, "198.51.100.5").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Every route needs a session; the anonymous request is refused before the body is stored.
#[tokio::test]
async fn no_session_is_401() {
    let (_dir, router) = fixture("saves-auth").await;
    let ip = "198.51.100.6";

    for method in [Method::GET, Method::PUT, Method::DELETE] {
        let (status, _, _) = call(&router, method.clone(), PACKAGE, None, ip, None, b"save".to_vec()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method}");
    }
    // The anonymous PUT stored nothing: a signed-in read of the package finds no save.
    let token = sign_in(&router, ip).await;
    let (status, _, _) = get(&router, &token, ip).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// A body over the cap is refused before storage.
#[tokio::test]
async fn a_put_over_the_cap_is_413() {
    let (_dir, router) = fixture("saves-cap").await;
    let token = sign_in(&router, "198.51.100.7").await;

    let (status, _, _) = call(
        &router,
        Method::PUT,
        PACKAGE,
        Some(&token),
        "198.51.100.7",
        None,
        vec![0u8; MAX_SAVE_BYTES + 1],
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);

    // The cap is inclusive: exactly the limit is stored.
    assert_eq!(
        put(&router, &token, "198.51.100.7", vec![0u8; MAX_SAVE_BYTES]).await,
        StatusCode::NO_CONTENT
    );
}

/// Rule 1 for saves: the key is `CF-Connecting-IP`, so a forged `X-Forwarded-For` never resets
/// the window, and a different CF address has its own.
#[tokio::test]
async fn the_window_is_per_cf_ip_and_x_forwarded_for_is_ignored() {
    let (_dir, router) = fixture("saves-rate").await;
    let ip = "203.0.113.9";
    let token = sign_in(&router, ip).await;

    let mut limited = None;
    for attempt in 0..100 {
        let forwarded = format!("10.0.0.{attempt}");
        let (status, headers, _) = call(
            &router,
            Method::GET,
            PACKAGE,
            Some(&token),
            ip,
            Some(&forwarded),
            Vec::new(),
        )
        .await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            limited = Some(headers);
            break;
        }
        assert_eq!(status, StatusCode::NOT_FOUND, "attempt {attempt}");
    }
    let headers = limited.expect("the window closes");
    assert!(
        headers.get(header::RETRY_AFTER).is_some(),
        "a 429 without Retry-After"
    );

    let (status, _, _) = call(
        &router,
        Method::GET,
        PACKAGE,
        Some(&token),
        "203.0.113.10",
        None,
        Vec::new(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
