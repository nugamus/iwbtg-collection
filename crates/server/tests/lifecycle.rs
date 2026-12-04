//! The port lifecycle: the admin status action and the engine-revision check (#62;
//! docs/format/game-metadata.md, Port status and Fidelity proof).

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower::ServiceExt;

use iwbtg_format::verify::{load_strict, run_def};
use iwbtg_format::{LoadMode, PackageFiles, iwbz};
use iwbtg_server::admin::{self, AdminConfig};
use iwbtg_server::db;
use iwbtg_server::mail::Mailer;
use iwbtg_server::upgrade;
use iwbtg_sim::input::InputFrame;
use iwbtg_sim::mods::ModSet;
use iwbtg_sim::replay::{Header, MAGIC, REPLAY_FORMAT, Replay, StartMode, Trailer};
use iwbtg_sim::room::StartPoint;
use iwbtg_sim::stripped::PlayMode;
use iwbtg_sim::{SIM_VERSION, SimOptions};

use crate::support::{TempDir, hash_slot};

const PASSWORD: &str = "fifteen chars!!";
const TOTP_SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA====";
const SESSION: &str = "__Host-iwbtg_session";
const ADMIN_COOKIE: &str = "__Host-iwbtg_admin";
const ADMIN_CSRF: &str = "__Host-iwbtg_admin_csrf";

fn package_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../client/tests/fixtures/clear.pkg")
}

/// Publishes the `clear.pkg` fixture into `dir` and returns a canonical replay that reproduces on
/// it at its own revision (the same construction the verification tests use).
fn publish(dir: &Path) -> (PackageFiles, Vec<u8>) {
    let files = PackageFiles::load_dir(package_dir()).expect("the fixture loads");
    let def = load_strict(&files, LoadMode::Strict).expect("the fixture loads strictly");
    let gameplay_hash = iwbtg_format::load::load_report(&files, LoadMode::Strict)
        .gameplay_hash
        .expect("a gameplay hash");
    let bytes = iwbz::pack(&files).expect("pack the fixture");
    let name = format!("{:064x}.iwbz", 0u128);
    std::fs::create_dir_all(dir.join("files")).expect("create files/");
    std::fs::write(dir.join("files").join(&name), &bytes).expect("write the blob");
    let catalog = json!({
        "files": [{
            "id": def.id,
            "filename": name,
            "gameplay_hash": hex(&gameplay_hash),
        }]
    });
    std::fs::write(dir.join("catalog.json"), serde_json::to_vec(&catalog).unwrap())
        .expect("write catalog.json");

    let frames = vec![InputFrame::default(); 60];
    let summary = run_def(
        def.clone(),
        &frames,
        SimOptions {
            start: StartPoint::NewGame { difficulty: 0 },
            seed: 0,
            sound_model: None,
            mode: PlayMode::Original,
            map: None,
        },
        ModSet::NONE,
    )
    .expect("the fixture runs");
    let ticks = summary.ticks as usize;
    let replay = Replay {
        header: Header {
            magic: MAGIC,
            replay_format: REPLAY_FORMAT,
            sim_version: SIM_VERSION,
            package_id: def.id.clone(),
            gameplay_hash,
            engine_rev: def.engine_rev,
            rng_seed: 0,
            start_mode: StartMode::NewGame,
            play_mode: PlayMode::Original,
            map: summary.map.clone(),
            mods: ModSet::NONE,
            client_build_id: "test".to_owned(),
        },
        inputs: frames[..ticks].to_vec(),
        trailer: Trailer {
            total_ticks: summary.ticks,
            splits: summary
                .splits
                .iter()
                .map(|split| (split.index, split.tick))
                .collect(),
            ranked_ticks: summary.ranked_ticks,
            pauses: Vec::new(),
            checkpoints: summary.checkpoints.clone(),
            final_hash: summary.hash,
        },
    };
    (files, replay.encode().expect("the replay encodes"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

async fn account(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO accounts (username, username_canonical) VALUES ('runner', 'runner')
         RETURNING id",
    )
    .fetch_one(pool)
    .await
    .expect("insert an account")
}

/// Stores a verified run for the fixture package.
async fn insert_run(pool: &SqlitePool, account_id: i64, replay: &[u8]) -> i64 {
    let header = Replay::decode(replay).expect("a decodable replay").header;
    sqlx::query_scalar(
        "INSERT INTO runs
             (account_id, package_id, map_id, mods, gameplay_hash, rng_seed, replay,
              replay_sha256, ticks, status)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'verified')
         RETURNING id",
    )
    .bind(account_id)
    .bind(&header.package_id)
    .bind(&header.map)
    .bind(i64::from(header.mods.bits()))
    .bind(&header.gameplay_hash[..])
    .bind(header.rng_seed.to_be_bytes().as_slice())
    .bind(replay)
    .bind(vec![1_u8; 32])
    .bind(0_i64)
    .fetch_one(pool)
    .await
    .expect("insert a verified run")
}

fn config(db: PathBuf, catalog_dir: PathBuf) -> upgrade::Config {
    upgrade::Config {
        executable: PathBuf::from(env!("CARGO_BIN_EXE_iwbtg-server")),
        db,
        catalog_dir,
        timeout: Duration::from_secs(120),
        recipients: Vec::new(),
    }
}

fn due(package_id: &str) -> upgrade::Due {
    upgrade::Due {
        package_id: package_id.to_owned(),
        from_revision: 0,
        to_revision: 0,
        gameplay_hash: None,
    }
}

/// A revision the stored runs reproduce on is SAFE and is recorded (#62).
#[tokio::test]
async fn a_reproducing_revision_is_safe_and_recorded() {
    let dir = TempDir::new("upgrade-safe");
    let db_path = dir.path().join("iwbtg.db");
    let pool = db::connect(&db_path).await.expect("open the database");
    let catalog_dir = dir.path().join("catalog");
    let (_, replay) = publish(&catalog_dir);
    let account_id = account(&pool).await;
    insert_run(&pool, account_id, &replay).await;
    iwbtg_server::lifecycle::set(&pool, "demo_clear", "ranked", None, account_id)
        .await
        .expect("store a status");

    upgrade::check(
        &pool,
        &config(db_path, catalog_dir),
        &Mailer::disabled(),
        due("demo_clear"),
    )
    .await
    .expect("the check runs");

    let status = iwbtg_server::lifecycle::get(&pool, "demo_clear")
        .await
        .expect("read the status")
        .expect("a status row");
    assert_eq!(status.status, "ranked", "a revision check changed the status");

    let row: (String, i64, i64, Option<Vec<u8>>) = sqlx::query_as(
        "SELECT verdict, from_revision, to_revision, gameplay_hash
         FROM upgrade_verdicts WHERE package_id = 'demo_clear'",
    )
    .fetch_one(&pool)
    .await
    .expect("a verdict");
    assert_eq!(row.0, "safe");
    assert_eq!(row.1, 0);
    assert_eq!(row.2, 0, "the tested revision is recorded");
    assert_eq!(
        row.3.map(|hash| hash.len()),
        Some(32),
        "the package hash is recorded"
    );
    assert_eq!(
        upgrade::current_revision(&pool, "demo_clear")
            .await
            .expect("read the current revision"),
        0
    );
}

/// A tampered trailer is NOT SAFE, names the run and the field, and does not advance the game.
#[tokio::test]
async fn a_changed_run_is_not_safe_and_names_the_run() {
    let dir = TempDir::new("upgrade-not-safe");
    let db_path = dir.path().join("iwbtg.db");
    let pool = db::connect(&db_path).await.expect("open the database");
    let catalog_dir = dir.path().join("catalog");
    let (_, replay) = publish(&catalog_dir);
    let mut tampered = Replay::decode(&replay).expect("decode");
    tampered.trailer.final_hash[0] ^= 1;
    let tampered = tampered.encode().expect("encode");
    let account_id = account(&pool).await;
    let run_id = insert_run(&pool, account_id, &tampered).await;

    upgrade::check(
        &pool,
        &config(db_path, catalog_dir),
        &Mailer::disabled(),
        due("demo_clear"),
    )
    .await
    .expect("the check runs");

    let (verdict, differences): (String, Option<String>) =
        sqlx::query_as("SELECT verdict, differences FROM upgrade_verdicts WHERE package_id = 'demo_clear'")
            .fetch_one(&pool)
            .await
            .expect("a verdict");
    assert_eq!(verdict, "not-safe");
    let differences = differences.expect("differences are recorded");
    assert!(
        differences.contains(&format!("\"run_id\":{run_id}")),
        "the report names the run: {differences}"
    );
    assert!(
        differences.contains("final hash"),
        "the report names the field: {differences}"
    );
    let safe: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM upgrade_verdicts WHERE package_id = 'demo_clear' AND verdict = 'safe'",
    )
    .fetch_one(&pool)
    .await
    .expect("count safe verdicts");
    assert_eq!(safe, 0, "NOT SAFE must not mark the game current");
}

/// A game with no verified run is `unproven`, never SAFE (#62).
#[tokio::test]
async fn a_game_with_no_verified_run_is_unproven() {
    let dir = TempDir::new("upgrade-unproven");
    let db_path = dir.path().join("iwbtg.db");
    let pool = db::connect(&db_path).await.expect("open the database");
    let catalog_dir = dir.path().join("catalog");
    publish(&catalog_dir);

    upgrade::check(
        &pool,
        &config(db_path, catalog_dir),
        &Mailer::disabled(),
        due("demo_clear"),
    )
    .await
    .expect("the check runs");

    let verdict: String =
        sqlx::query_scalar("SELECT verdict FROM upgrade_verdicts WHERE package_id = 'demo_clear'")
            .fetch_one(&pool)
            .await
            .expect("a verdict");
    assert_eq!(verdict, "unproven");
}

/// A child that does not start records `failed` and leaves the server running (#62).
#[tokio::test]
async fn a_child_that_cannot_start_records_failed() {
    let dir = TempDir::new("upgrade-failed");
    let db_path = dir.path().join("iwbtg.db");
    let pool = db::connect(&db_path).await.expect("open the database");
    let catalog_dir = dir.path().join("catalog");
    let (_, replay) = publish(&catalog_dir);
    let account_id = account(&pool).await;
    insert_run(&pool, account_id, &replay).await;
    let mut config = config(db_path, catalog_dir);
    config.executable = PathBuf::from("iwbtg-server-does-not-exist");

    upgrade::check(&pool, &config, &Mailer::disabled(), due("demo_clear"))
        .await
        .expect("the check survives the failure");

    let verdict: String =
        sqlx::query_scalar("SELECT verdict FROM upgrade_verdicts WHERE package_id = 'demo_clear'")
            .fetch_one(&pool)
            .await
            .expect("a verdict");
    assert_eq!(verdict, "failed");
    assert_eq!(
        upgrade::current_revision(&pool, "demo_clear")
            .await
            .expect("current revision"),
        0,
        "a failed check does not mark the revision tested"
    );
}

/// A second check for the same revision stores no new verdict (#62).
#[tokio::test]
async fn a_second_check_for_the_same_revision_is_a_no_op() {
    let dir = TempDir::new("upgrade-idempotent");
    let db_path = dir.path().join("iwbtg.db");
    let pool = db::connect(&db_path).await.expect("open the database");
    let catalog_dir = dir.path().join("catalog");
    let (_, replay) = publish(&catalog_dir);
    let account_id = account(&pool).await;
    insert_run(&pool, account_id, &replay).await;
    let config = config(db_path, catalog_dir);

    upgrade::check(&pool, &config, &Mailer::disabled(), due("demo_clear"))
        .await
        .expect("the first check runs");
    upgrade::check(&pool, &config, &Mailer::disabled(), due("demo_clear"))
        .await
        .expect("the second check runs");

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM upgrade_verdicts")
        .fetch_one(&pool)
        .await
        .expect("count verdicts");
    assert_eq!(count, 1, "an unchanged revision ran twice");
}

// ---------------------------------------------------------------------------
// The admin status action.
// ---------------------------------------------------------------------------

struct AdminFixture {
    _dir: TempDir,
    pool: SqlitePool,
    public: Router,
    admin: Router,
    admin_id: i64,
}

async fn admin_fixture(tag: &str) -> AdminFixture {
    let dir = TempDir::new(tag);
    let pool = db::connect(&dir.path().join("iwbtg.db"))
        .await
        .expect("open the database");
    let public = iwbtg_server::app(pool.clone(), None);
    let admin_id = register(&public, "203.0.113.80").await;
    let state = iwbtg_server::app_state(pool.clone(), None, Mailer::disabled());
    let config = AdminConfig::new(vec![admin_id], TOTP_SECRET).expect("the test admin config");
    AdminFixture {
        _dir: dir,
        pool,
        public,
        admin: admin::app(state, config),
        admin_id,
    }
}

async fn register(public: &Router, ip: &str) -> i64 {
    let _hash_slot = hash_slot().await;
    let response = public
        .clone()
        .oneshot(
            Request::post("/auth/register")
                .header(header::CONTENT_TYPE, "application/json")
                .header("cf-connecting-ip", ip)
                .body(Body::from(
                    json!({ "username": "Root", "password": PASSWORD }).to_string(),
                ))
                .expect("a request"),
        )
        .await
        .expect("router must answer");
    assert_eq!(response.status(), StatusCode::CREATED);
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("read the body");
    let body: Value = serde_json::from_slice(&bytes).expect("a JSON body");
    body["id"].as_i64().expect("an account id")
}

async fn sign_in(public: &Router, ip: &str) -> String {
    let _hash_slot = hash_slot().await;
    let response = public
        .clone()
        .oneshot(
            Request::post("/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .header("cf-connecting-ip", ip)
                .body(Body::from(
                    json!({ "login": "Root", "password": PASSWORD }).to_string(),
                ))
                .expect("a request"),
        )
        .await
        .expect("router must answer");
    assert_eq!(response.status(), StatusCode::OK);
    cookie(response.headers(), SESSION).expect("the session cookie")
}

async fn get(router: &Router, uri: &str, cookies: &[(&str, &str)]) -> (StatusCode, HeaderMap, String) {
    let request = with_cookies(Request::get(uri), cookies);
    let response = router
        .clone()
        .oneshot(request.body(Body::empty()).expect("a request"))
        .await
        .expect("router must answer");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("read the body");
    (status, headers, String::from_utf8_lossy(&bytes).into_owned())
}

async fn post_form(
    router: &Router,
    uri: &str,
    cookies: &[(&str, &str)],
    form: &[(&str, &str)],
) -> (StatusCode, HeaderMap, String) {
    let body = form
        .iter()
        .map(|(name, value)| format!("{}={}", encode(name), encode(value)))
        .collect::<Vec<_>>()
        .join("&");
    let request = with_cookies(Request::post(uri), cookies)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    let response = router
        .clone()
        .oneshot(request.body(Body::from(body)).expect("a request"))
        .await
        .expect("router must answer");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .expect("read the body");
    (status, headers, String::from_utf8_lossy(&bytes).into_owned())
}

fn with_cookies(
    builder: axum::http::request::Builder,
    cookies: &[(&str, &str)],
) -> axum::http::request::Builder {
    if cookies.is_empty() {
        return builder;
    }
    let joined = cookies
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("; ");
    builder.header(header::COOKIE, joined)
}

fn encode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find_map(|value| {
            value
                .strip_prefix(&format!("{name}="))
                .and_then(|rest| rest.split(';').next())
                .map(str::to_owned)
        })
}

fn csrf(html: &str) -> String {
    let marker = "name=\"csrf\" value=\"";
    let start = html
        .find(marker)
        .unwrap_or_else(|| panic!("a CSRF field: {html}"))
        + marker.len();
    html[start..].split('"').next().expect("a CSRF value").to_owned()
}

fn code_now() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("a modern clock")
        .as_secs();
    AdminConfig::new(vec![1], TOTP_SECRET)
        .expect("the test config")
        .code_at(now)
}

/// Signs in as the admin and unlocks the queue, returning the two cookies.
async fn unlocked(fixture: &AdminFixture) -> (String, String) {
    let session = sign_in(&fixture.public, "203.0.113.80").await;
    let (status, headers, html) = get(&fixture.admin, "/", &[(SESSION, &session)]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Unlock the review queue"), "not the unlock form");
    let token = csrf(&html);
    let csrf_cookie = cookie(&headers, ADMIN_CSRF).expect("the admin CSRF cookie");

    let (status, headers, _) = post_form(
        &fixture.admin,
        "/unlock",
        &[(SESSION, &session), (ADMIN_CSRF, &csrf_cookie)],
        &[("code", &code_now()), ("csrf", &token)],
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let admin_cookie = cookie(&headers, ADMIN_COOKIE).expect("the admin cookie");
    (session, admin_cookie)
}

/// `POST /status/{id}` refuses an unsigned request and stores the admin and time when allowed.
#[tokio::test]
async fn the_status_action_is_gated_and_records_who_and_when() {
    let fixture = admin_fixture("status-gated").await;

    // No session: the admin surface sends the browser to its sign-in.
    let (status, headers, _) = post_form(
        &fixture.admin,
        "/status/demo",
        &[],
        &[("status", "ranked"), ("csrf", "x")],
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers.get(header::LOCATION).unwrap().to_str().unwrap(), "/login");
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM port_status")
        .fetch_one(&fixture.pool)
        .await
        .expect("count statuses");
    assert_eq!(count, 0, "an unsigned request stored a status");

    let (session, admin_cookie) = unlocked(&fixture).await;
    let (_, headers, html) = get(
        &fixture.admin,
        "/",
        &[(SESSION, &session), (ADMIN_COOKIE, &admin_cookie)],
    )
    .await;
    let token = csrf(&html);
    let csrf_cookie = cookie(&headers, ADMIN_CSRF).expect("the CSRF cookie");

    let (status, _, _) = post_form(
        &fixture.admin,
        "/status/demo",
        &[
            (SESSION, &session),
            (ADMIN_COOKIE, &admin_cookie),
            (ADMIN_CSRF, &csrf_cookie),
        ],
        &[
            ("status", "ranked"),
            ("fidelity_state", "proven"),
            ("trace_cases", "12"),
            ("verified_clears", "1"),
            ("csrf", &token),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);

    let row: (String, String, i64, i64) = sqlx::query_as(
        "SELECT status, fidelity_state, trace_cases, verified_clears FROM port_status
         WHERE package_id = 'demo'",
    )
    .fetch_one(&fixture.pool)
    .await
    .expect("the status row");
    assert_eq!(row, ("ranked".to_owned(), "proven".to_owned(), 12, 1));
    let (set_by, set_at): (Option<i64>, Option<String>) =
        sqlx::query_as("SELECT set_by, set_at FROM port_status WHERE package_id = 'demo'")
            .fetch_one(&fixture.pool)
            .await
            .expect("the audit columns");
    assert_eq!(set_by, Some(fixture.admin_id));
    assert!(set_at.is_some(), "the action records when it happened");
}

/// Ranked needs proven fidelity with a verified clear; beta and loved take any fidelity (#2055).
#[tokio::test]
async fn ranked_needs_proven_fidelity_and_a_verified_clear() {
    let fixture = admin_fixture("status-ranked-gate").await;
    let (session, admin_cookie) = unlocked(&fixture).await;
    let (_, headers, html) = get(
        &fixture.admin,
        "/",
        &[(SESSION, &session), (ADMIN_COOKIE, &admin_cookie)],
    )
    .await;
    let token = csrf(&html);
    let csrf_cookie = cookie(&headers, ADMIN_CSRF).expect("the CSRF cookie");
    assert!(
        html.contains("Ranked requires fidelity proven and at least one verified clear"),
        "the form does not name the Ranked requirement"
    );

    let cookies = [
        (SESSION, session.as_str()),
        (ADMIN_COOKIE, admin_cookie.as_str()),
        (ADMIN_CSRF, csrf_cookie.as_str()),
    ];
    let refused = [
        ("no fidelity", vec![("status", "ranked")]),
        (
            "unproven",
            vec![
                ("status", "ranked"),
                ("fidelity_state", "unproven"),
                ("trace_cases", "12"),
                ("verified_clears", "1"),
            ],
        ),
        (
            "no verified clear",
            vec![
                ("status", "ranked"),
                ("fidelity_state", "proven"),
                ("trace_cases", "12"),
                ("verified_clears", "0"),
            ],
        ),
    ];
    for (case, mut form) in refused {
        form.push(("csrf", token.as_str()));
        let (status, _, _) = post_form(&fixture.admin, "/status/demo", &cookies, &form).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "ranked accepted: {case}");
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM port_status")
        .fetch_one(&fixture.pool)
        .await
        .expect("count statuses");
    assert_eq!(count, 0, "a refused ranked status was stored");

    for (status_value, fidelity) in [("beta", None), ("loved", Some("unproven"))] {
        let mut form = vec![("status", status_value)];
        if let Some(state) = fidelity {
            form.push(("fidelity_state", state));
        }
        form.push(("csrf", token.as_str()));
        let (code, _, _) = post_form(&fixture.admin, "/status/demo", &cookies, &form).await;
        assert_eq!(code, StatusCode::SEE_OTHER, "{status_value} was refused");
    }
    let row: (String, Option<String>) =
        sqlx::query_as("SELECT status, fidelity_state FROM port_status WHERE package_id = 'demo'")
            .fetch_one(&fixture.pool)
            .await
            .expect("the status row");
    assert_eq!(row, ("loved".to_owned(), Some("unproven".to_owned())));
}

/// A value outside the three statuses is refused with 400 and stores nothing (#62).
#[tokio::test]
async fn an_unknown_status_is_refused() {
    let fixture = admin_fixture("status-unknown").await;
    let (session, admin_cookie) = unlocked(&fixture).await;
    let (_, headers, html) = get(
        &fixture.admin,
        "/",
        &[(SESSION, &session), (ADMIN_COOKIE, &admin_cookie)],
    )
    .await;
    let token = csrf(&html);
    let csrf_cookie = cookie(&headers, ADMIN_CSRF).expect("the CSRF cookie");

    let (status, _, _) = post_form(
        &fixture.admin,
        "/status/demo",
        &[
            (SESSION, &session),
            (ADMIN_COOKIE, &admin_cookie),
            (ADMIN_CSRF, &csrf_cookie),
        ],
        &[("status", "excellent"), ("csrf", &token)],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM port_status")
        .fetch_one(&fixture.pool)
        .await
        .expect("count statuses");
    assert_eq!(count, 0);
}

/// A NOT SAFE report is listed in the admin queue (#62).
#[tokio::test]
async fn a_not_safe_report_is_listed_in_the_admin_queue() {
    let fixture = admin_fixture("report-listed").await;
    sqlx::query(
        "INSERT INTO upgrade_verdicts (package_id, from_revision, to_revision, verdict, differences)
         VALUES ('demo', 0, 1, 'not-safe', ?1)",
    )
    .bind(r#"[{"run_id":7,"field":"final hash","expected":"aa","actual":"bb"}]"#)
    .execute(&fixture.pool)
    .await
    .expect("insert a report");
    let (session, admin_cookie) = unlocked(&fixture).await;

    let (status, _, html) = get(
        &fixture.admin,
        "/",
        &[(SESSION, &session), (ADMIN_COOKIE, &admin_cookie)],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Engine upgrade reports"));
    assert!(html.contains("demo"), "the report is missing: {html}");
    assert!(
        html.contains("final hash"),
        "the differing field is missing: {html}"
    );
}
