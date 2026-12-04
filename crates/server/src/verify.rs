//! Replay verification in child processes (#163; docs/ARCHITECTURE.md, Server).
//!
//! The server never simulates a submitted replay in its own process. The worker claims a queued
//! `verify_jobs` row and runs `iwbtg-server verify --run <id>` as a child with a cleared
//! environment, `kill_on_drop`, a wall-clock timeout and (Unix) memory and CPU rlimits, at most
//! [`MAX_CHILDREN`] at once. A hostile replay can stall or kill only its own child: the job ends
//! `failed` and the run stays `pending`, never `rejected`. The child writes the outcome itself;
//! the parent only steps in when the child never got to (crash, timeout, kill).
//!
//! The child applies the rlimits itself at the top of [`verify_child`], before it reads the
//! replay. `setrlimit` between fork and exec needs `unsafe`, which the workspace forbids, and
//! nothing untrusted runs before the limits are in place.
//!
//! The simulation is [`iwbtg_format::verify`], the same code `iwbtg replay verify` runs; the
//! server adds no comparison of its own.

use std::path::{Path, PathBuf};
use std::time::Duration;

use iwbtg_format::LoadMode;
use iwbtg_format::verify::{load_strict, verify};
use iwbtg_sim::replay::Replay;
use sqlx::SqlitePool;
use tokio::process::Command;
use tokio::task::JoinSet;

use crate::db;

/// At most this many verifier children run at once (security rule 2).
pub const MAX_CHILDREN: usize = 2;

/// How long the worker waits before looking for new jobs again.
const POLL: Duration = Duration::from_millis(500);

/// Wall-clock limit for one child. The sim is far faster than the game's 50 ticks per second, so
/// a clean replay finishes well within this even at the 8,640,000-tick replay ceiling.
pub const CHILD_TIMEOUT: Duration = Duration::from_secs(300);

/// Address-space cap for one child: a 1 MiB run-length replay can expand past a gigabyte of input
/// frames, so the child must die instead of the server.
#[cfg(unix)]
const MEMORY_LIMIT: u64 = 1024 * 1024 * 1024;

/// CPU seconds a child gets beyond its wall-clock timeout, so it dies even if the parent's timer
/// is blocked or the process stops responding.
#[cfg(unix)]
const CPU_GRACE_SECS: u64 = 10;

/// What the worker needs to start a child.
#[derive(Clone, Debug)]
pub struct WorkerConfig {
    /// The `iwbtg-server` binary to run for each job.
    pub executable: PathBuf,
    /// Database file the child opens.
    pub db: PathBuf,
    /// Folder with `catalog.json` and `files/<hash>.iwbz`.
    pub catalog_dir: PathBuf,
    /// Wall-clock limit for one child.
    pub timeout: Duration,
}

/// The endless worker `serve` starts. Jobs left `running` by a restart go back to `queued` first,
/// because the process that claimed them is gone (the run itself stays `pending`).
pub async fn worker(pool: SqlitePool, config: WorkerConfig) {
    match requeue_running(&pool).await {
        Ok(0) => {}
        Ok(jobs) => tracing::warn!(jobs, "returned interrupted verification jobs to the queue"),
        Err(error) => tracing::error!(%error, "could not requeue interrupted verification jobs"),
    }
    loop {
        if let Err(error) = run_until_idle(pool.clone(), config.clone()).await {
            tracing::error!(%error, "verification worker");
        }
        tokio::time::sleep(POLL).await;
    }
}

/// Processes every queued job, at most [`MAX_CHILDREN`] at a time, and returns when none is left.
/// The worker loops on it; the tests call it once.
pub async fn drain(pool: SqlitePool, config: WorkerConfig) -> Result<(), sqlx::Error> {
    requeue_running(&pool).await?;
    run_until_idle(pool, config).await
}

/// Every job left `running` belongs to a process that is gone: put it back in the queue.
pub async fn requeue_running(pool: &SqlitePool) -> Result<u64, sqlx::Error> {
    let result =
        sqlx::query("UPDATE verify_jobs SET state = 'queued', started_at = NULL WHERE state = 'running'")
            .execute(pool)
            .await?;
    Ok(result.rows_affected())
}

async fn run_until_idle(pool: SqlitePool, config: WorkerConfig) -> Result<(), sqlx::Error> {
    let mut children = JoinSet::new();
    loop {
        while let Some(result) = children.try_join_next() {
            if let Err(error) = result {
                tracing::error!(%error, "a verification child task panicked");
            }
        }
        while children.len() < MAX_CHILDREN {
            let Some((job_id, run_id)) = claim(&pool).await? else {
                break;
            };
            children.spawn(run_child(pool.clone(), config.clone(), job_id, run_id));
        }
        if children.is_empty() {
            return Ok(());
        }
        // A slot frees when a child ends; the poll covers a child that ends silently.
        tokio::select! {
            _ = children.join_next() => {}
            () = tokio::time::sleep(POLL) => {}
        }
    }
}

/// Atomically claims the oldest queued job and counts the attempt.
async fn claim(pool: &SqlitePool) -> Result<Option<(i64, i64)>, sqlx::Error> {
    sqlx::query_as::<_, (i64, i64)>(
        "UPDATE verify_jobs
         SET state = 'running', attempts = attempts + 1,
             started_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = (SELECT id FROM verify_jobs WHERE state = 'queued' ORDER BY id LIMIT 1)
         RETURNING id, run_id",
    )
    .fetch_optional(pool)
    .await
}

/// A child gets nothing from the server's environment: no database password, no mail password,
/// no OIDC secret (security rule 2). `--db` and `--catalog-dir` are passed as arguments.
fn hardened(executable: &Path) -> Command {
    let mut command = Command::new(executable);
    command.env_clear().kill_on_drop(true);
    command
}

async fn run_child(pool: SqlitePool, config: WorkerConfig, job_id: i64, run_id: i64) {
    let mut command = hardened(&config.executable);
    command
        .arg("verify")
        .arg("--db")
        .arg(&config.db)
        .arg("--catalog-dir")
        .arg(&config.catalog_dir)
        .arg("--run")
        .arg(run_id.to_string());

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            fail_job(&pool, job_id, &format!("the verifier could not start: {error}")).await;
            return;
        }
    };
    match tokio::time::timeout(config.timeout, child.wait()).await {
        Ok(Ok(status)) if status.success() => {}
        Ok(Ok(status)) => {
            fail_job(&pool, job_id, &format!("the verifier exited with {status}")).await;
        }
        Ok(Err(error)) => {
            fail_job(
                &pool,
                job_id,
                &format!("waiting for the verifier failed: {error}"),
            )
            .await;
        }
        Err(_) => {
            // `kill_on_drop` also covers a panic between here and the drop; this makes the kill
            // explicit and waits, so the slot is really free on the next claim.
            let _ = child.start_kill();
            let _ = child.wait().await;
            fail_job(
                &pool,
                job_id,
                &format!("the verifier timed out after {:?}", config.timeout),
            )
            .await;
        }
    }
}

/// Marks a job `failed` only while it is still `running`: a child that finished (verified or
/// rejected) already wrote its row, and must not be overwritten. The run is left alone, so it
/// stays `pending` and can be verified again.
async fn fail_job(pool: &SqlitePool, job_id: i64, error: &str) {
    if let Err(error) = sqlx::query(
        "UPDATE verify_jobs
         SET state = 'failed', finished_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), error = ?2
         WHERE id = ?1 AND state = 'running'",
    )
    .bind(job_id)
    .bind(error)
    .execute(pool)
    .await
    {
        tracing::error!(%error, job = job_id, "could not record a failed verification job");
    }
}

/// The child entry point (`iwbtg-server verify`): verify one run, then write the outcome.
///
/// A failure that is the replay's (`verify` says it does not reproduce, or it is over
/// `max_ticks`) marks the run `rejected` and the job `failed` with the first reason. A failure
/// that is ours (package missing, catalog unreadable) fails the job and leaves the run `pending`.
pub async fn verify_child(
    db_path: &Path,
    catalog_dir: &Path,
    run_id: i64,
) -> Result<(), Box<dyn std::error::Error>> {
    apply_limits()?;
    let pool = db::connect(db_path).await?;
    let row = sqlx::query_as::<_, (String, Vec<u8>)>("SELECT package_id, replay FROM runs WHERE id = ?1")
        .bind(run_id)
        .fetch_optional(&pool)
        .await?;
    let Some((package_id, replay)) = row else {
        finish(
            &pool,
            run_id,
            Outcome::Unavailable {
                reason: "the run no longer exists".to_owned(),
            },
        )
        .await?;
        return Ok(());
    };

    let outcome = verify_replay(catalog_dir, &package_id, &replay);
    finish(&pool, run_id, outcome).await?;
    Ok(())
}

/// What one verification found.
enum Outcome {
    /// Every trailer claim reproduced; `run_time` is the ranked ticks plus the claimed pauses.
    Verified {
        run_time: u64,
        deaths: u32,
        /// The catalog package version that matched the replay's gameplay hash.
        version: Option<String>,
    },
    /// The replay is bad: `runs.status = 'rejected'`.
    Rejected { reason: String },
    /// We could not verify it (missing package): the job fails, the run stays `pending`.
    Unavailable { reason: String },
}

/// Writes one outcome to `runs` and `verify_jobs` in one transaction.
async fn finish(pool: &SqlitePool, run_id: i64, outcome: Outcome) -> Result<(), sqlx::Error> {
    let mut transaction = pool.begin().await?;
    match outcome {
        Outcome::Verified {
            run_time,
            deaths,
            version,
        } => {
            sqlx::query(
                "UPDATE runs
                 SET status = 'verified', ticks = ?1, deaths = ?2, version = ?3,
                     verified_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                 WHERE id = ?4",
            )
            .bind(i64::try_from(run_time).unwrap_or(i64::MAX))
            .bind(i64::from(deaths))
            .bind(version)
            .bind(run_id)
            .execute(&mut *transaction)
            .await?;
            sqlx::query(
                "UPDATE verify_jobs
                 SET state = 'done', finished_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
                     error = NULL
                 WHERE run_id = ?1",
            )
            .bind(run_id)
            .execute(&mut *transaction)
            .await?;
        }
        Outcome::Rejected { reason } => {
            sqlx::query("UPDATE runs SET status = 'rejected' WHERE id = ?1")
                .bind(run_id)
                .execute(&mut *transaction)
                .await?;
            fail_in(&mut transaction, run_id, &reason).await?;
        }
        Outcome::Unavailable { reason } => {
            fail_in(&mut transaction, run_id, &reason).await?;
        }
    }
    transaction.commit().await
}

async fn fail_in(
    transaction: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    run_id: i64,
    error: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE verify_jobs
         SET state = 'failed', finished_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), error = ?2
         WHERE run_id = ?1",
    )
    .bind(run_id)
    .bind(error)
    .execute(&mut **transaction)
    .await?;
    Ok(())
}

/// Loads the package the run names and runs the shared verification.
fn verify_replay(catalog_dir: &Path, package_id: &str, bytes: &[u8]) -> Outcome {
    let replay = match Replay::decode(bytes) {
        Ok(replay) => replay,
        Err(error) => {
            return Outcome::Rejected {
                reason: format!("the replay does not decode: {error}"),
            };
        }
    };
    let package = match load_catalog_package(catalog_dir, package_id) {
        Ok(package) => package,
        Err(reason) => return Outcome::Unavailable { reason },
    };
    let files = &package.files;
    let def = match load_strict(files, LoadMode::Strict) {
        Ok(def) => def,
        Err(error) => {
            return Outcome::Unavailable {
                reason: format!("the package does not load: {error}"),
            };
        }
    };
    // The package's own ceiling, checked before the sim so a long run costs no CPU (#56).
    let ticks = replay.trailer.total_ticks;
    if ticks > def.max_ticks {
        return Outcome::Rejected {
            reason: format!(
                "the replay has {ticks} ticks, more than the package's max_ticks {}",
                def.max_ticks
            ),
        };
    }
    match verify(files, bytes, "the replay") {
        Ok(result) if result.verified => Outcome::Verified {
            run_time: result.run_time,
            deaths: result.summary.as_ref().map_or(0, |summary| summary.deaths),
            // Only the entry that names this replay's gameplay hash gives its version.
            version: package
                .version
                .filter(|_| package.gameplay_hash == hex(&replay.header.gameplay_hash)),
        },
        Ok(result) => Outcome::Rejected {
            reason: result
                .mismatches
                .first()
                .cloned()
                .unwrap_or_else(|| "the run does not reproduce".to_owned()),
        },
        Err(error) => Outcome::Rejected {
            reason: format!("the run does not reproduce: {error}"),
        },
    }
}

/// The catalog package and the entry fields a verified run stores.
struct CatalogPackage {
    files: iwbtg_format::PackageFiles,
    version: Option<String>,
    /// The entry's `gameplay_hash` as the catalog writes it (lowercase hex).
    gameplay_hash: String,
}

/// The catalog's entry for `package_id`, unpacked (`catalog.json` and `files/<hash>.iwbz`, the
/// same layout `iwbtg pkg publish` writes and `catalog` serves).
fn load_catalog_package(dir: &Path, package_id: &str) -> Result<CatalogPackage, String> {
    let path = dir.join("catalog.json");
    let text = std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let catalog: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
    let entry = catalog
        .get("files")
        .and_then(serde_json::Value::as_array)
        .and_then(|files| {
            files
                .iter()
                .find(|entry| entry.get("id").and_then(serde_json::Value::as_str) == Some(package_id))
        })
        .ok_or_else(|| format!("the catalog has no package `{package_id}`"))?;
    let filename = entry
        .get("filename")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| format!("the catalog entry for `{package_id}` has no filename"))?;
    // The catalog is ours, but a name that is not a hash could leave `files/`; refuse it.
    if !crate::catalog::is_hashed_name(filename) {
        return Err(format!(
            "the catalog entry for `{package_id}` does not name a hashed file: {filename}"
        ));
    }
    let blob = dir.join("files").join(filename);
    let bytes = std::fs::read(&blob).map_err(|error| format!("{}: {error}", blob.display()))?;
    let files = iwbtg_format::iwbz::unpack(&bytes).map_err(|error| format!("{}: {error}", blob.display()))?;
    Ok(CatalogPackage {
        files,
        version: entry
            .get("version")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        gameplay_hash: entry
            .get("gameplay_hash")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    })
}

/// Lowercase hex, the catalog's spelling of a hash.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Lowers this process's resource limits before it touches a submitted replay.
#[cfg(unix)]
pub(crate) fn apply_limits() -> std::io::Result<()> {
    use rustix::process::{Resource, Rlimit, setrlimit};

    let cpu = CHILD_TIMEOUT.as_secs().saturating_add(CPU_GRACE_SECS);
    setrlimit(
        Resource::Cpu,
        Rlimit {
            current: Some(cpu),
            maximum: Some(cpu),
        },
    )?;
    // Not every Unix enforces RLIMIT_AS; a refusal is logged, never fatal.
    if let Err(error) = setrlimit(
        Resource::As,
        Rlimit {
            current: Some(MEMORY_LIMIT),
            maximum: Some(MEMORY_LIMIT),
        },
    ) {
        tracing::warn!(%error, "could not set the verifier's memory limit");
    }
    Ok(())
}

#[cfg(not(unix))]
pub(crate) fn apply_limits() -> std::io::Result<()> {
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::{CHILD_TIMEOUT, CPU_GRACE_SECS, MEMORY_LIMIT, apply_limits, hardened};
    use std::path::Path;

    #[tokio::test]
    async fn a_child_starts_with_a_cleared_environment() {
        // `/usr/bin/env` prints what the child inherited. The test process has variables, so an
        // empty output is the proof that `env_clear` reached the child.
        let output = hardened(Path::new("/usr/bin/env"))
            .output()
            .await
            .expect("spawn env");
        assert!(output.status.success());
        assert!(
            output.stdout.is_empty(),
            "the child inherited {:?}",
            String::from_utf8_lossy(&output.stdout)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_child_limits_are_applied() {
        // No child is spawned: this applies the same limits to this (nextest: one process per
        // test) process and reads them back.
        apply_limits().expect("set the limits");
        use rustix::process::{Resource, getrlimit};
        assert_eq!(
            getrlimit(Resource::Cpu).current,
            Some(CHILD_TIMEOUT.as_secs() + CPU_GRACE_SECS)
        );
        assert_eq!(getrlimit(Resource::As).current, Some(MEMORY_LIMIT));
    }
}
