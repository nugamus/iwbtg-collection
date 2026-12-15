//! `/catalog.json` and `/files/<sha256>` through the real router, in-process (#807;
//! docs/ARCHITECTURE.md, Game downloads).

use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower::ServiceExt;

use crate::support::{self, TempDir};

/// SHA-256 of the empty input: any 64 lowercase hex characters would do.
const HASH: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// Drives the router the binary serves, with (or without) a catalog folder.
async fn get(catalog_dir: Option<PathBuf>, uri: &str) -> (StatusCode, HeaderMap, Vec<u8>) {
    get_with(catalog_dir, uri, &[]).await
}

/// The same, with request headers (`Range`).
async fn get_with(
    catalog_dir: Option<PathBuf>,
    uri: &str,
    request_headers: &[(&str, &str)],
) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut request = Request::get(uri);
    for (name, value) in request_headers {
        request = request.header(*name, *value);
    }
    // A migrated pool: the catalog handler joins `game_pages` even when there is no overlay.
    let (_db, pool) = support::pool("catalog-router").await;
    let response = iwbtg_server::app(pool, catalog_dir)
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .expect("router must answer");
    let status = response.status();
    let headers = response.headers().clone();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("read the body")
        .to_vec();
    (status, headers, body)
}

fn header<'a>(headers: &'a HeaderMap, name: &header::HeaderName) -> &'a str {
    headers
        .get(name)
        .unwrap_or_else(|| panic!("missing {name}"))
        .to_str()
        .expect("header is ASCII")
}

/// A catalog folder with a catalog and one published file.
fn publish(tag: &str) -> TempDir {
    let dir = TempDir::new(tag);
    std::fs::create_dir_all(dir.path().join("files")).expect("create files folder");
    std::fs::write(dir.path().join("catalog.json"), br#"{"files":[]}"#).expect("write catalog");
    std::fs::write(files_dir(dir.path()).join(HASH), b"package bytes").expect("write file");
    std::fs::write(files_dir(dir.path()).join(format!("{HASH}.iwbz")), b"zipped").expect("write file");
    dir
}

fn files_dir(dir: &Path) -> PathBuf {
    dir.join("files")
}

#[tokio::test]
async fn catalog_is_served_with_a_short_cache() {
    let dir = publish("catalog-json");
    let (status, headers, body) = get(Some(dir.path().to_path_buf()), "/catalog.json").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(header(&headers, &header::CONTENT_TYPE), "application/json");
    // The catalog changes as games are published, so it may not be cached for long.
    assert_eq!(header(&headers, &header::CACHE_CONTROL), "public, max-age=60");
    assert_eq!(body, br#"{"files":[]}"#);
}

#[tokio::test]
async fn a_hashed_file_is_served_with_an_immutable_cache() {
    let dir = publish("file-plain");
    let (status, headers, body) = get(Some(dir.path().to_path_buf()), &format!("/files/{HASH}")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        header(&headers, &header::CONTENT_TYPE),
        "application/octet-stream"
    );
    // The name is the hash: these bytes can never change under this URL.
    assert_eq!(
        header(&headers, &header::CACHE_CONTROL),
        "public, max-age=31536000, immutable"
    );
    // Every file response says a dropped download may resume.
    assert_eq!(header(&headers, &header::ACCEPT_RANGES), "bytes");
    assert!(headers.get(&header::CONTENT_RANGE).is_none());
    // The body streams, so the size still has to be declared up front.
    assert_eq!(header(&headers, &header::CONTENT_LENGTH), "13");
    assert_eq!(body, b"package bytes");
}

#[tokio::test]
async fn a_file_with_an_extension_keeps_its_type() {
    let dir = publish("file-ext");
    let (status, headers, body) = get(Some(dir.path().to_path_buf()), &format!("/files/{HASH}.iwbz")).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(header(&headers, &header::CONTENT_TYPE), "application/zip");
    assert_eq!(body, b"zipped");
}

/// A second content hash, for the package that stays.
const KEPT: &str = "a948904f2f0f479b8f8197694b30184b0d2ed1c1cd2a1ec0fb85d299a192a447";

fn entry(id: &str, hash: &str) -> String {
    format!(
        r#"{{"id": "{id}", "filename": "{hash}.iwbz", "content_hash": "{hash}", "url": "/files/{hash}.iwbz"}}"#
    )
}

/// A signed-shaped removal list naming one id. The server checks the shape and leaves the
/// signature to the client, like `/removals.json`.
fn removal_list(id: &str) -> String {
    format!(
        r#"{{
  "version": 1,
  "key_id": "2026-11",
  "generated_at": "2026-11-24T12:00:00Z",
  "removals": [{{"package_id": "{id}", "reason": "takedown", "at": "2026-11-20T00:00:00Z"}}],
  "signature": "{}"
}}"#,
        "0".repeat(128)
    )
}

/// A catalog with one removed and one kept package, and the list beside it.
fn publish_with_removal(tag: &str) -> TempDir {
    let dir = TempDir::new(tag);
    std::fs::create_dir_all(dir.path().join("files")).expect("create files folder");
    let catalog = format!(
        r#"{{"files": [{}, {}]}}"#,
        entry("removed.game", HASH),
        entry("kept.game", KEPT)
    );
    std::fs::write(dir.path().join("catalog.json"), catalog).expect("write catalog");
    std::fs::write(dir.path().join("removals.json"), removal_list("removed.game")).expect("write removals");
    for hash in [HASH, KEPT] {
        std::fs::write(
            dir.path().join("files").join(format!("{hash}.iwbz")),
            b"package bytes",
        )
        .expect("write file");
    }
    dir
}

#[tokio::test]
async fn the_catalog_omits_a_removed_package() {
    let dir = publish_with_removal("catalog-removed");
    let (status, _, body) = get(Some(dir.path().to_path_buf()), "/catalog.json").await;

    assert_eq!(status, StatusCode::OK);
    let catalog: serde_json::Value = serde_json::from_slice(&body).expect("JSON catalog");
    let ids: Vec<&str> = catalog["files"]
        .as_array()
        .expect("files array")
        .iter()
        .filter_map(|entry| entry["id"].as_str())
        .collect();
    assert_eq!(ids, vec!["kept.game"]);
}

#[tokio::test]
async fn a_removed_packages_file_is_404() {
    let dir = publish_with_removal("file-removed");

    let (status, _, _) = get(Some(dir.path().to_path_buf()), &format!("/files/{HASH}.iwbz")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The kept package's bytes are still served.
    let (status, _, body) = get(Some(dir.path().to_path_buf()), &format!("/files/{KEPT}.iwbz")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"package bytes");
}

#[tokio::test]
async fn the_catalog_is_404_without_a_configured_folder() {
    let dir = publish("unconfigured");
    // The folder exists and holds the catalog, but the router was not told to serve it.
    let (status, _, _) = get(None, "/catalog.json").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, _) = get(None, &format!("/files/{HASH}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    drop(dir);
}

#[tokio::test]
async fn a_missing_catalog_or_file_is_404() {
    let dir = TempDir::new("empty");
    std::fs::create_dir_all(files_dir(dir.path())).expect("create files folder");

    let (status, _, _) = get(Some(dir.path().to_path_buf()), "/catalog.json").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A well-formed hash that was never published.
    let (status, _, _) = get(Some(dir.path().to_path_buf()), &format!("/files/{HASH}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_name_that_is_not_a_hash_is_404() {
    let dir = publish("not-a-hash");
    let uppercase = format!("/files/{}", HASH.to_uppercase());
    for uri in [
        "/files/notes.txt",
        "/files/catalog.json",
        "/files/../catalog.json",
        "/files/..%2Fcatalog.json",
        "/files/%2E%2E%2Fcatalog.json",
        "/files/..%5Ccatalog.json",
        &uppercase,
    ] {
        let (status, _, body) = get(Some(dir.path().to_path_buf()), uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri} was served");
        assert!(
            !body.windows(b"files".len()).any(|window| window == b"files"),
            "{uri} leaked content"
        );
    }
}

/// The traversal attempt that matters: a real file one folder up must not be readable.
#[tokio::test]
async fn traversal_cannot_reach_a_file_outside_the_files_folder() {
    let dir = TempDir::new("traversal");
    std::fs::create_dir_all(files_dir(dir.path())).expect("create files folder");
    let secret = b"do not serve me";
    std::fs::write(dir.path().join("secret.txt"), secret).expect("write the secret");

    for uri in [
        "/files/../secret.txt",
        "/files/..%2Fsecret.txt",
        "/files/%2e%2e%2fsecret.txt",
        "/files/..%5Csecret.txt",
    ] {
        let (status, _, body) = get(Some(dir.path().to_path_buf()), uri).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{uri} was served");
        assert_ne!(&body[..], secret, "{uri} leaked the file");
    }
}

/// A satisfiable single range: 206, the slice, and the bounds in `Content-Range`. The long cache
/// stays, because the bytes at these offsets can never change either.
#[tokio::test]
async fn a_range_request_returns_206_and_the_slice() {
    let dir = publish("range-206");
    let uri = format!("/files/{HASH}");
    for (range, expected, content_range) in [
        ("bytes=0-6", &b"package"[..], "bytes 0-6/13"),
        ("bytes=-5", &b"bytes"[..], "bytes 8-12/13"),
        ("bytes=8-", &b"bytes"[..], "bytes 8-12/13"),
        ("bytes=8-999", &b"bytes"[..], "bytes 8-12/13"),
        ("bytes=0-0", &b"p"[..], "bytes 0-0/13"),
    ] {
        let (status, headers, body) =
            get_with(Some(dir.path().to_path_buf()), &uri, &[("range", range)]).await;
        assert_eq!(status, StatusCode::PARTIAL_CONTENT, "{range}");
        assert_eq!(body, expected, "{range}");
        assert_eq!(
            header(&headers, &header::CONTENT_LENGTH),
            expected.len().to_string(),
            "{range}"
        );
        assert_eq!(header(&headers, &header::CONTENT_RANGE), content_range, "{range}");
        assert_eq!(header(&headers, &header::ACCEPT_RANGES), "bytes", "{range}");
        assert_eq!(
            header(&headers, &header::CACHE_CONTROL),
            "public, max-age=31536000, immutable",
            "{range}"
        );
    }
}

/// A syntactically valid range that selects no byte: 416 and the real length in `Content-Range`,
/// so the client can restart from the right place.
#[tokio::test]
async fn an_unsatisfiable_range_is_416() {
    let dir = publish("range-416");
    let uri = format!("/files/{HASH}");
    for range in ["bytes=13-", "bytes=13-99", "bytes=-0"] {
        let (status, headers, body) =
            get_with(Some(dir.path().to_path_buf()), &uri, &[("range", range)]).await;
        assert_eq!(status, StatusCode::RANGE_NOT_SATISFIABLE, "{range}");
        assert_eq!(header(&headers, &header::CONTENT_RANGE), "bytes */13", "{range}");
        assert_eq!(header(&headers, &header::ACCEPT_RANGES), "bytes", "{range}");
        assert!(body.is_empty(), "{range} carried a body");
    }
}

/// Invalid syntax, another unit and several ranges are all ignored: the full 200 is the answer,
/// never a half-understood 206.
#[tokio::test]
async fn an_invalid_or_multiple_range_is_a_full_200() {
    let dir = publish("range-invalid");
    let uri = format!("/files/{HASH}");
    for range in ["bytes=", "bytes=abc", "bytes=5-2", "bytes=0-1,3-4", "items=0-1"] {
        let (status, headers, body) =
            get_with(Some(dir.path().to_path_buf()), &uri, &[("range", range)]).await;
        assert_eq!(status, StatusCode::OK, "{range}");
        assert!(
            headers.get(&header::CONTENT_RANGE).is_none(),
            "{range} answered a range"
        );
        assert_eq!(header(&headers, &header::CONTENT_LENGTH), "13", "{range}");
        assert_eq!(body, b"package bytes", "{range}");
    }
}

/// Drives the router with a real (migrated) pool, so the server half can be seeded (#62).
async fn get_with_pool(pool: SqlitePool, catalog_dir: PathBuf, uri: &str) -> (StatusCode, Vec<u8>) {
    let response = iwbtg_server::app(pool, Some(catalog_dir))
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .expect("router must answer");
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("read the body")
        .to_vec();
    (status, body)
}

/// A catalog folder whose one entry is `demo`, with a known file on disk.
fn catalog_with_one_game(tag: &str) -> TempDir {
    let dir = TempDir::new(tag);
    std::fs::create_dir_all(dir.path().join("files")).expect("create files folder");
    let catalog = json!({
        "files": [{
            "id": "demo",
            "title": "Demo",
            "version": "1.0.0",
            "filename": format!("{HASH}.iwbz"),
        }]
    });
    std::fs::write(
        dir.path().join("catalog.json"),
        serde_json::to_vec(&catalog).unwrap(),
    )
    .expect("write catalog");
    dir
}

async fn account(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO accounts (username, username_canonical) VALUES ('admin', 'admin')
         RETURNING id",
    )
    .fetch_one(pool)
    .await
    .expect("insert an account")
}

/// The server half is joined into the answer by game id, and the file on disk never holds it
/// (#62; docs/format/game-metadata.md, Catalog).
#[tokio::test]
async fn the_catalog_overlays_port_status_and_fidelity() {
    let dir = catalog_with_one_game("catalog-overlay");
    let before = std::fs::read(dir.path().join("catalog.json")).unwrap();
    let (_db_dir, pool) = support::pool("catalog-overlay").await;
    let admin = account(&pool).await;
    iwbtg_server::lifecycle::set(
        &pool,
        "demo",
        "ranked",
        Some(("proven", Some(12), Some(1))),
        admin,
    )
    .await
    .expect("store the status");

    let (status, body) = get_with_pool(pool, dir.path().to_path_buf(), "/catalog.json").await;
    assert_eq!(status, StatusCode::OK);
    let catalog: Value = serde_json::from_slice(&body).expect("JSON");
    let entry = &catalog["files"][0];
    assert_eq!(entry["port_status"], "ranked");
    assert_eq!(entry["fidelity"]["state"], "proven");
    assert_eq!(entry["fidelity"]["trace_cases"], 12);
    assert_eq!(entry["fidelity"]["verified_clears"], 1);
    assert!(
        entry["fidelity"]["checked_at"].is_string(),
        "the action records when it was checked"
    );

    assert_eq!(
        std::fs::read(dir.path().join("catalog.json")).unwrap(),
        before,
        "the overlay must never write the server half to disk"
    );
}

/// A game with no stored status has neither field: absent is unknown, not a default (#62).
#[tokio::test]
async fn a_game_without_a_status_row_has_neither_server_field() {
    let dir = catalog_with_one_game("catalog-absent");
    let (_db_dir, pool) = support::pool("catalog-absent").await;

    let (status, body) = get_with_pool(pool, dir.path().to_path_buf(), "/catalog.json").await;
    assert_eq!(status, StatusCode::OK);
    let catalog: Value = serde_json::from_slice(&body).expect("JSON");
    let entry = &catalog["files"][0];
    assert!(entry.get("port_status").is_none(), "status leaked: {entry}");
    assert!(entry.get("fidelity").is_none(), "fidelity leaked: {entry}");
}
