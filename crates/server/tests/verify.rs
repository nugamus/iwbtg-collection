//! The verification worker: `iwbtg-server verify` children, their database outcomes and their
//! isolation from the server (#163; docs/ARCHITECTURE.md, Server).

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;
use sqlx::SqlitePool;

use iwbtg_format::verify::{load_strict, run_def};
use iwbtg_format::{LoadMode, PackageFiles, iwbz};
use iwbtg_server::db;
use iwbtg_server::verify::{self, WorkerConfig};
use iwbtg_sim::SimOptions;
use iwbtg_sim::input::InputFrame;
use iwbtg_sim::mods::ModSet;
use iwbtg_sim::replay::{Header, MAGIC, REPLAY_FORMAT, Replay, StartMode, Trailer};
use iwbtg_sim::room::StartPoint;
use iwbtg_sim::sound::DllMode;
use iwbtg_sim::stripped::PlayMode;

use crate::support::TempDir;

/// The real package the verification runs against.
fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../format/tests/valid/stripped")
}

fn files() -> PackageFiles {
    PackageFiles::load_dir(fixture()).expect("the stripped fixture loads")
}

/// Writes a catalog holding `files` under a hashed name, the layout the worker reads.
fn catalog(dir: &Path, files: &PackageFiles) {
    let bytes = iwbz::pack(files).expect("pack the fixture");
    let name = format!("{:064x}.iwbz", 0x1234_5678_u64);
    std::fs::create_dir_all(dir.join("files")).expect("create files/");
    std::fs::write(dir.join("files").join(&name), bytes).expect("write the blob");
    let gameplay_hash = iwbtg_format::load::load_report(files, LoadMode::Strict)
        .gameplay_hash
        .expect("a gameplay hash");
    let hex: String = gameplay_hash.iter().map(|byte| format!("{byte:02x}")).collect();
    let catalog = json!({ "files": [{
        "id": "stripped_example",
        "filename": name,
        "version": "1.0.0",
        "gameplay_hash": hex,
    }] });
    std::fs::write(dir.join("catalog.json"), catalog.to_string()).expect("write catalog.json");
}

/// A replay that reproduces: the trailer is what a headless run of the same inputs gives.
fn reproducing_replay(files: &PackageFiles) -> (Vec<u8>, u64) {
    let def = load_strict(files, LoadMode::Strict).expect("the package loads");
    let gameplay_hash = iwbtg_format::load::load_report(files, LoadMode::Strict)
        .gameplay_hash
        .expect("a gameplay hash");
    let frames = vec![InputFrame::default(); 60];
    let summary = run_def(
        def.clone(),
        &frames,
        SimOptions {
            start: StartPoint::NewGame { difficulty: 0 },
            seed: 0,
            dll_mode: DllMode::Model,
            mode: PlayMode::Stripped,
            map: Some("hard".to_owned()),
        },
        ModSet::NONE,
    )
    .expect("the run happens");
    let replay = Replay {
        header: Header {
            magic: MAGIC,
            replay_format: REPLAY_FORMAT,
            sim_version: iwbtg_sim::SIM_VERSION,
            package_id: def.id.clone(),
            gameplay_hash,
            engine_rev: def.engine_rev,
            rng_seed: 0,
            start_mode: StartMode::NewGame,
            play_mode: PlayMode::Stripped,
            map: "hard".to_owned(),
            mods: ModSet::NONE,
            client_build_id: "test".to_owned(),
        },
        inputs: frames,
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
    (replay.encode().expect("the replay encodes"), summary.ranked_ticks)
}

async fn account(pool: &SqlitePool) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO accounts (username, username_canonical) VALUES ('verifier', 'verifier')
         RETURNING id",
    )
    .fetch_one(pool)
    .await
    .expect("insert an account")
}

/// Stores a run in the state `POST /submissions` leaves it in and queues its job.
async fn queue(pool: &SqlitePool, account_id: i64, replay: &[u8]) -> i64 {
    let header = Replay::decode(replay).expect("a decodable replay").header;
    let rng_seed = header.rng_seed.to_be_bytes();
    let run_id: i64 = sqlx::query_scalar(
        "INSERT INTO runs
             (account_id, package_id, map_id, mods, gameplay_hash, rng_seed, replay, replay_sha256)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         RETURNING id",
    )
    .bind(account_id)
    .bind(&header.package_id)
    .bind(&header.map)
    .bind(i64::from(header.mods.bits()))
    .bind(&header.gameplay_hash[..])
    .bind(rng_seed.as_slice())
    .bind(replay)
    .bind(vec![0_u8; 32])
    .fetch_one(pool)
    .await
    .expect("insert a run");
    sqlx::query("INSERT INTO verify_jobs (run_id) VALUES (?1)")
        .bind(run_id)
        .execute(pool)
        .await
        .expect("queue the job");
    run_id
}

fn config(db: PathBuf, catalog_dir: PathBuf, timeout: Duration) -> WorkerConfig {
    WorkerConfig {
        executable: PathBuf::from(env!("CARGO_BIN_EXE_iwbtg-server")),
        db,
        catalog_dir,
        timeout,
    }
}

/// One `(status, ticks, verified_at)` row.
async fn run_row(pool: &SqlitePool, run_id: i64) -> (String, Option<i64>, Option<String>) {
    sqlx::query_as("SELECT status, ticks, verified_at FROM runs WHERE id = ?1")
        .bind(run_id)
        .fetch_one(pool)
        .await
        .expect("read the run")
}

/// One `(state, attempts, error)` row.
async fn job_row(pool: &SqlitePool, run_id: i64) -> (String, i64, Option<String>) {
    sqlx::query_as("SELECT state, attempts, error FROM verify_jobs WHERE run_id = ?1")
        .bind(run_id)
        .fetch_one(pool)
        .await
        .expect("read the job")
}

/// The board fields a verified run stores: `(deaths, version)`.
async fn board_row(pool: &SqlitePool, run_id: i64) -> (Option<i64>, Option<String>) {
    sqlx::query_as("SELECT deaths, version FROM runs WHERE id = ?1")
        .bind(run_id)
        .fetch_one(pool)
        .await
        .expect("read the board fields")
}

#[tokio::test]
async fn a_reproducing_replay_is_verified_with_its_run_time() {
    let dir = TempDir::new("verify-verified");
    let db_path = dir.path().join("iwbtg.db");
    let pool = db::connect(&db_path).await.expect("open the database");
    let files = files();
    let catalog_dir = dir.path().join("catalog");
    catalog(&catalog_dir, &files);
    let (replay, ranked_ticks) = reproducing_replay(&files);
    let account_id = account(&pool).await;
    let run_id = queue(&pool, account_id, &replay).await;

    verify::drain(
        pool.clone(),
        config(db_path, catalog_dir, Duration::from_secs(120)),
    )
    .await
    .expect("drain");

    let (status, ticks, verified_at) = run_row(&pool, run_id).await;
    assert_eq!(status, "verified");
    // No pauses in this replay, so the run time is the ranked ticks.
    assert_eq!(ticks, Some(ranked_ticks as i64));
    assert!(verified_at.is_some(), "verified_at must be set");
    let (deaths, version) = board_row(&pool, run_id).await;
    assert_eq!(deaths, Some(0), "the verified run stores its death count");
    assert_eq!(
        version.as_deref(),
        Some("1.0.0"),
        "the verified run stores its version"
    );
    let (state, attempts, error) = job_row(&pool, run_id).await;
    assert_eq!(state, "done");
    assert_eq!(attempts, 1);
    assert_eq!(error, None);
}

#[tokio::test]
async fn a_changed_trailer_is_rejected_with_the_first_mismatch() {
    let dir = TempDir::new("verify-changed");
    let db_path = dir.path().join("iwbtg.db");
    let pool = db::connect(&db_path).await.expect("open the database");
    let files = files();
    let catalog_dir = dir.path().join("catalog");
    catalog(&catalog_dir, &files);
    let (bytes, _) = reproducing_replay(&files);
    let mut replay = Replay::decode(&bytes).expect("decode");
    replay.trailer.final_hash[0] ^= 1;
    let tampered = replay.encode().expect("encode");
    let account_id = account(&pool).await;
    let run_id = queue(&pool, account_id, &tampered).await;

    verify::drain(
        pool.clone(),
        config(db_path, catalog_dir, Duration::from_secs(120)),
    )
    .await
    .expect("drain");

    let (status, ticks, _) = run_row(&pool, run_id).await;
    assert_eq!(status, "rejected");
    assert_eq!(ticks, None, "a rejected run keeps no time");
    let (state, _, error) = job_row(&pool, run_id).await;
    assert_eq!(state, "failed");
    let error = error.expect("the first mismatch is the job's error");
    assert!(error.contains("final hash"), "{error}");
}

#[tokio::test]
async fn another_sim_version_is_rejected_with_the_version_reason() {
    let dir = TempDir::new("verify-version");
    let db_path = dir.path().join("iwbtg.db");
    let pool = db::connect(&db_path).await.expect("open the database");
    let files = files();
    let catalog_dir = dir.path().join("catalog");
    catalog(&catalog_dir, &files);
    let (bytes, _) = reproducing_replay(&files);
    let mut replay = Replay::decode(&bytes).expect("decode");
    replay.header.sim_version = iwbtg_sim::SIM_VERSION + 1;
    let other = replay.encode().expect("encode");
    let account_id = account(&pool).await;
    let run_id = queue(&pool, account_id, &other).await;

    verify::drain(
        pool.clone(),
        config(db_path, catalog_dir, Duration::from_secs(120)),
    )
    .await
    .expect("drain");

    assert_eq!(run_row(&pool, run_id).await.0, "rejected");
    let (state, _, error) = job_row(&pool, run_id).await;
    assert_eq!(state, "failed");
    let error = error.expect("the mismatch names the versions");
    assert!(error.contains("sim_version"), "{error}");
}

#[tokio::test]
async fn a_replay_over_max_ticks_is_rejected_before_the_sim() {
    let dir = TempDir::new("verify-max-ticks");
    let db_path = dir.path().join("iwbtg.db");
    let pool = db::connect(&db_path).await.expect("open the database");
    let files = files();
    let catalog_dir = dir.path().join("catalog");
    catalog(&catalog_dir, &files);
    let max_ticks = load_strict(&files, LoadMode::Strict)
        .expect("the package loads")
        .max_ticks;
    let (bytes, _) = reproducing_replay(&files);
    let mut replay = Replay::decode(&bytes).expect("decode");
    replay.inputs = vec![InputFrame::default(); (max_ticks + 1) as usize];
    replay.trailer = Trailer {
        total_ticks: max_ticks + 1,
        ..Trailer::default()
    };
    let long = replay.encode().expect("encode");
    let account_id = account(&pool).await;
    let run_id = queue(&pool, account_id, &long).await;

    verify::drain(
        pool.clone(),
        config(db_path, catalog_dir, Duration::from_secs(120)),
    )
    .await
    .expect("drain");

    assert_eq!(run_row(&pool, run_id).await.0, "rejected");
    let (state, _, error) = job_row(&pool, run_id).await;
    assert_eq!(state, "failed");
    let error = error.expect("the reason names max_ticks");
    assert!(error.contains("max_ticks"), "{error}");
}

#[tokio::test]
async fn a_child_that_times_out_leaves_the_run_pending_and_the_next_job_runs() {
    let dir = TempDir::new("verify-timeout");
    let db_path = dir.path().join("iwbtg.db");
    let pool = db::connect(&db_path).await.expect("open the database");
    let files = files();
    let catalog_dir = dir.path().join("catalog");
    catalog(&catalog_dir, &files);
    let (bytes, _) = reproducing_replay(&files);
    // A run the package allows but the sim will not finish within the test's timeout.
    let mut slow = Replay::decode(&bytes).expect("decode");
    slow.inputs = vec![InputFrame::default(); 180_000];
    slow.trailer = Trailer {
        total_ticks: 180_000,
        ..Trailer::default()
    };
    let slow = slow.encode().expect("encode");
    let account_id = account(&pool).await;
    let slow_id = queue(&pool, account_id, &slow).await;

    // A timeout this short kills the child before it can write anything.
    verify::drain(
        pool.clone(),
        config(db_path.clone(), catalog_dir.clone(), Duration::from_millis(20)),
    )
    .await
    .expect("drain");

    let (status, ticks, _) = run_row(&pool, slow_id).await;
    assert_eq!(status, "pending", "a killed child never rejects the run");
    assert_eq!(ticks, None);
    let (state, attempts, error) = job_row(&pool, slow_id).await;
    assert_eq!(state, "failed");
    assert_eq!(attempts, 1);
    assert!(
        error.expect("a reason").contains("timed out"),
        "the job names the timeout"
    );

    // The worker took the next job normally.
    let good_id = queue(&pool, account_id, &bytes).await;
    verify::drain(
        pool.clone(),
        config(db_path, catalog_dir, Duration::from_secs(120)),
    )
    .await
    .expect("drain");
    assert_eq!(run_row(&pool, good_id).await.0, "verified");
    assert_eq!(job_row(&pool, good_id).await.0, "done");
}

#[tokio::test]
async fn a_child_that_exits_non_zero_only_fails_its_job() {
    let dir = TempDir::new("verify-crash");
    let db_path = dir.path().join("iwbtg.db");
    let pool = db::connect(&db_path).await.expect("open the database");
    let files = files();
    let catalog_dir = dir.path().join("catalog");
    catalog(&catalog_dir, &files);
    let (bytes, _) = reproducing_replay(&files);
    let account_id = account(&pool).await;
    let run_id = queue(&pool, account_id, &bytes).await;

    // The test binary run with the worker's arguments errors on the unknown option and exits
    // non-zero: a stand-in for a verifier that crashes.
    let crash = std::env::current_exe().expect("the test binary");
    verify::drain(
        pool.clone(),
        WorkerConfig {
            executable: crash,
            db: db_path.clone(),
            catalog_dir: catalog_dir.clone(),
            timeout: Duration::from_secs(30),
        },
    )
    .await
    .expect("drain");

    let (status, ticks, _) = run_row(&pool, run_id).await;
    assert_eq!(status, "pending");
    assert_eq!(ticks, None);
    let (state, attempts, error) = job_row(&pool, run_id).await;
    assert_eq!(state, "failed");
    assert_eq!(attempts, 1);
    assert!(error.is_some(), "the job says why it failed");

    // And the next job still verifies.
    let good_id = queue(&pool, account_id, &bytes).await;
    verify::drain(
        pool.clone(),
        config(db_path, catalog_dir, Duration::from_secs(120)),
    )
    .await
    .expect("drain");
    assert_eq!(run_row(&pool, good_id).await.0, "verified");
}

#[tokio::test]
async fn jobs_left_running_by_a_restart_return_to_the_queue() {
    let dir = TempDir::new("verify-requeue");
    let db_path = dir.path().join("iwbtg.db");
    let pool = db::connect(&db_path).await.expect("open the database");
    let files = files();
    let catalog_dir = dir.path().join("catalog");
    catalog(&catalog_dir, &files);
    let (bytes, _) = reproducing_replay(&files);
    let account_id = account(&pool).await;
    let run_id = queue(&pool, account_id, &bytes).await;
    sqlx::query("UPDATE verify_jobs SET state = 'running' WHERE run_id = ?1")
        .bind(run_id)
        .execute(&pool)
        .await
        .expect("mark it running");

    verify::drain(
        pool.clone(),
        config(db_path, catalog_dir, Duration::from_secs(120)),
    )
    .await
    .expect("drain");

    assert_eq!(run_row(&pool, run_id).await.0, "verified");
    let (state, attempts, _) = job_row(&pool, run_id).await;
    assert_eq!(state, "done");
    // The interrupted attempt was not counted; the restarted worker's attempt was.
    assert_eq!(attempts, 1);
}
