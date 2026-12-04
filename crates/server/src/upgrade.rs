//! Engine-revision checks for stored runs (#62; docs/format/versioning.md, docs/format/game-metadata.md).
//!
//! When a catalog package declares an `engine_rev` above the game's last SAFE revision, this job
//! re-runs every verified run the server holds against that revision and stores one
//! `upgrade_verdicts` row:
//!
//! - `safe`: at least one verified run and every one reproduces from/to; the revision is tested.
//! - `not-safe`: some run differs; `differences` names the run and the field, and the game keeps
//!   its old revision because only SAFE advances it.
//! - `unproven`: the game has no verified run, so nothing can be proven.
//! - `failed`: the child could not run or timed out; retried on the next scan.
//!
//! The package and the player-submitted replays are untrusted, so the simulation runs in an
//! `iwbtg-server upgrade` child (the #163 path), never in the server process.

use std::path::{Path, PathBuf};
use std::time::Duration;

use iwbtg_format::LoadMode;
use iwbtg_format::verify::{load_strict, replay_input, run_def};
use iwbtg_sim::SimOptions;
use iwbtg_sim::replay::Replay;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tokio::process::Command;

use crate::mail::Mailer;

/// What the startup job and the tests need to start one child.
#[derive(Clone, Debug)]
pub struct Config {
    /// The `iwbtg-server` binary to run for each check.
    pub executable: PathBuf,
    /// Database file the child opens.
    pub db: PathBuf,
    /// Folder with `catalog.json` and `files/<hash>.iwbz`.
    pub catalog_dir: PathBuf,
    /// Wall-clock limit for one child.
    pub timeout: Duration,
    /// Who is mailed about a NOT SAFE report: admin accounts until creator claims (#74).
    pub recipients: Vec<i64>,
}

/// One catalog entry that needs a check.
#[derive(Clone, Debug)]
pub struct Due {
    pub package_id: String,
    pub from_revision: u16,
    pub to_revision: u16,
    pub gameplay_hash: Option<Vec<u8>>,
}

/// One differing field in one run.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Difference {
    pub run_id: i64,
    /// `ticks`, `splits`, `checkpoints` or `final hash`.
    pub field: String,
    pub expected: String,
    pub actual: String,
}

/// The startup scan: one pass over the catalog, then it stops. Errors are logged, never fatal.
pub async fn run_due(pool: SqlitePool, config: Config, mailer: Mailer) {
    let due = match due_checks(&pool, &config.catalog_dir).await {
        Ok(due) => due,
        Err(error) => {
            tracing::warn!(%error, "engine revision scan skipped");
            return;
        }
    };
    for item in due {
        if let Err(error) = check(&pool, &config, &mailer, item.clone()).await {
            tracing::error!(%error, package = %item.package_id, "engine revision check failed");
        }
    }
}

/// Every catalog package whose declared revision is above the game's last SAFE revision and that
/// has no verdict for that revision yet. `failed` verdicts do not count, so they are retried.
pub async fn due_checks(pool: &SqlitePool, dir: &Path) -> Result<Vec<Due>, String> {
    let mut due = Vec::new();
    for entry in catalog_entries(dir)? {
        let declared = match declared_revision(dir, &entry.filename) {
            Ok(revision) => revision,
            Err(error) => {
                tracing::warn!(package = %entry.id, %error, "cannot read the declared revision");
                continue;
            }
        };
        let current = current_revision(pool, &entry.id)
            .await
            .map_err(|error| error.to_string())?;
        if declared <= current {
            continue;
        }
        let tested: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM upgrade_verdicts
             WHERE package_id = ?1 AND to_revision = ?2 AND verdict <> 'failed'",
        )
        .bind(&entry.id)
        .bind(i64::from(declared))
        .fetch_one(pool)
        .await
        .map_err(|error| error.to_string())?;
        if tested > 0 {
            continue;
        }
        due.push(Due {
            package_id: entry.id,
            from_revision: current,
            to_revision: declared,
            gameplay_hash: entry.gameplay_hash,
        });
    }
    Ok(due)
}

/// The last revision this game passed: the highest SAFE `to_revision` (0 when none).
pub async fn current_revision(pool: &SqlitePool, package_id: &str) -> Result<u16, sqlx::Error> {
    let revision: Option<i64> = sqlx::query_scalar(
        "SELECT MAX(to_revision) FROM upgrade_verdicts
         WHERE package_id = ?1 AND verdict = 'safe'",
    )
    .bind(package_id)
    .fetch_one(pool)
    .await?;
    Ok(revision.and_then(|value| u16::try_from(value).ok()).unwrap_or(0))
}

/// Runs one check unless a verdict for `to_revision` already exists. A child failure records a
/// `failed` verdict instead of propagating; only a database error is returned.
pub async fn check(
    pool: &SqlitePool,
    config: &Config,
    mailer: &Mailer,
    item: Due,
) -> Result<(), sqlx::Error> {
    if verdict_exists(pool, &item.package_id, item.to_revision).await? {
        return Ok(());
    }
    let failed = run_child(config, &item).await.err();
    if let Some(reason) = failed {
        record(pool, &item, "failed", None).await?;
        tracing::warn!(package = %item.package_id, %reason, "engine revision child failed");
    }
    let verdict: Option<String> =
        sqlx::query_scalar("SELECT verdict FROM upgrade_verdicts WHERE package_id = ?1 AND to_revision = ?2")
            .bind(&item.package_id)
            .bind(i64::from(item.to_revision))
            .fetch_optional(pool)
            .await?;
    if verdict.as_deref() == Some("not-safe") {
        mail_report(pool, mailer, config, &item).await;
    }
    Ok(())
}

async fn verdict_exists(pool: &SqlitePool, package_id: &str, revision: u16) -> Result<bool, sqlx::Error> {
    let found: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM upgrade_verdicts WHERE package_id = ?1 AND to_revision = ?2")
            .bind(package_id)
            .bind(i64::from(revision))
            .fetch_optional(pool)
            .await?;
    Ok(found.is_some())
}

async fn run_child(config: &Config, item: &Due) -> Result<(), String> {
    let mut command = Command::new(&config.executable);
    command.env_clear().kill_on_drop(true);
    command
        .arg("upgrade")
        .arg("--db")
        .arg(&config.db)
        .arg("--catalog-dir")
        .arg(&config.catalog_dir)
        .arg("--package")
        .arg(&item.package_id)
        .arg("--from")
        .arg(item.from_revision.to_string())
        .arg("--to")
        .arg(item.to_revision.to_string());
    let mut child = command
        .spawn()
        .map_err(|error| format!("the upgrade child could not start: {error}"))?;
    match tokio::time::timeout(config.timeout, child.wait()).await {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Ok(status)) => Err(format!("the upgrade child exited with {status}")),
        Ok(Err(error)) => Err(format!("waiting for the upgrade child failed: {error}")),
        Err(_) => {
            let _ = child.start_kill();
            let _ = child.wait().await;
            Err(format!("the upgrade child timed out after {:?}", config.timeout))
        }
    }
}

async fn record(
    pool: &SqlitePool,
    item: &Due,
    verdict: &str,
    differences: Option<&[Difference]>,
) -> Result<(), sqlx::Error> {
    let differences = differences.map(|list| serde_json::to_string(list).unwrap_or_default());
    // `ON CONFLICT DO NOTHING`: a child that wrote a verdict keeps it even if the parent also saw
    // a non-zero exit.
    sqlx::query(
        "INSERT INTO upgrade_verdicts
             (package_id, from_revision, to_revision, gameplay_hash, verdict, differences)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (package_id, to_revision) DO NOTHING",
    )
    .bind(&item.package_id)
    .bind(i64::from(item.from_revision))
    .bind(i64::from(item.to_revision))
    .bind(item.gameplay_hash.as_deref())
    .bind(verdict)
    .bind(differences)
    .execute(pool)
    .await?;
    Ok(())
}

/// Mails a NOT SAFE report to the configured recipients that have an address (#74 will add the
/// porter and creator). Best effort: a missing mailer or a send failure only logs.
async fn mail_report(pool: &SqlitePool, mailer: &Mailer, config: &Config, item: &Due) {
    if !mailer.is_enabled() || config.recipients.is_empty() {
        return;
    }
    let report = match report_text(pool, item).await {
        Ok(report) => report,
        Err(error) => {
            tracing::warn!(%error, "could not read the NOT SAFE report");
            return;
        }
    };
    let recipients: Vec<(i64, String)> =
        match sqlx::query_as("SELECT id, email FROM accounts WHERE email IS NOT NULL AND deleted_at IS NULL")
            .fetch_all(pool)
            .await
        {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(%error, "could not read the report recipients");
                return;
            }
        };
    for (id, address) in recipients {
        if !config.recipients.contains(&id) {
            continue;
        }
        let mailer = mailer.clone();
        let package_id = item.package_id.clone();
        let report = report.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if let Err(error) = mailer.send_upgrade_report(&address, &package_id, &report) {
                tracing::warn!(%error, "could not mail a NOT SAFE report");
            }
        })
        .await;
    }
}

/// The differences of one NOT SAFE verdict, as mail and admin text.
async fn report_text(pool: &SqlitePool, item: &Due) -> Result<String, sqlx::Error> {
    let differences: Option<String> = sqlx::query_scalar(
        "SELECT differences FROM upgrade_verdicts WHERE package_id = ?1 AND to_revision = ?2",
    )
    .bind(&item.package_id)
    .bind(i64::from(item.to_revision))
    .fetch_optional(pool)
    .await?
    .flatten();
    Ok(render_differences(differences.as_deref()))
}

/// A readable list of differences from the stored JSON.
pub fn render_differences(raw: Option<&str>) -> String {
    let Some(raw) = raw else {
        return String::new();
    };
    let Ok(differences) = serde_json::from_str::<Vec<Difference>>(raw) else {
        return raw.to_owned();
    };
    differences
        .iter()
        .map(|difference| {
            format!(
                "run {}: {} (expected {}, found {})",
                difference.run_id, difference.field, difference.expected, difference.actual
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The child entry point (`iwbtg-server upgrade`): check one package, then write its verdict.
pub async fn check_child(
    db_path: &Path,
    catalog_dir: &Path,
    mut item: Due,
) -> Result<(), Box<dyn std::error::Error>> {
    crate::verify::apply_limits()?;
    // The parent knows the catalog entry's hash but passes only ids; read it here so a failed
    // check still names the package it was about.
    if item.gameplay_hash.is_none()
        && let Ok(entries) = catalog_entries(catalog_dir)
    {
        item.gameplay_hash = entries
            .into_iter()
            .find(|entry| entry.id == item.package_id)
            .and_then(|entry| entry.gameplay_hash);
    }
    let pool = crate::db::connect(db_path).await?;
    let outcome = compare(&pool, catalog_dir, &item).await;
    match outcome {
        Ok((verdict, differences)) => record(&pool, &item, verdict, differences.as_deref()).await?,
        Err(reason) => {
            tracing::error!(package = %item.package_id, %reason, "cannot check the package");
            record(&pool, &item, "failed", None).await?;
        }
    }
    Ok(())
}

/// Unpacks the catalog package, sets its revision, and compares every stored verified run.
async fn compare(
    pool: &SqlitePool,
    catalog_dir: &Path,
    item: &Due,
) -> Result<(&'static str, Option<Vec<Difference>>), String> {
    let files = load_catalog_package(catalog_dir, &item.package_id)?;
    let mut def = load_strict(&files, LoadMode::Strict).map_err(|error| error.to_string())?;
    def.engine_rev = item.to_revision;

    let runs: Vec<(i64, Vec<u8>)> = sqlx::query_as(
        "SELECT id, replay FROM runs WHERE package_id = ?1 AND status = 'verified' ORDER BY id",
    )
    .bind(&item.package_id)
    .fetch_all(pool)
    .await
    .map_err(|error| error.to_string())?;
    if runs.is_empty() {
        return Ok(("unproven", None));
    }

    let mut differences = Vec::new();
    for (run_id, bytes) in runs {
        let replay = match Replay::decode(&bytes) {
            Ok(replay) => replay,
            Err(error) => {
                differences.push(Difference {
                    run_id,
                    field: "replay".to_owned(),
                    expected: "a decodable replay".to_owned(),
                    actual: error.to_string(),
                });
                continue;
            }
        };
        let input = match replay_input(&bytes, "the stored replay") {
            Ok(input) => input,
            Err(error) => {
                differences.push(Difference {
                    run_id,
                    field: "replay".to_owned(),
                    expected: "a replay that sets up the sim".to_owned(),
                    actual: error.to_string(),
                });
                continue;
            }
        };
        let start = match input.start(&def, 0) {
            Ok(start) => start,
            Err(error) => {
                differences.push(Difference {
                    run_id,
                    field: "start".to_owned(),
                    expected: "a resolvable start".to_owned(),
                    actual: error.to_string(),
                });
                continue;
            }
        };
        let options = SimOptions {
            start,
            seed: input.seed,
            sound_model: None,
            mode: input.mode,
            map: input.map.clone(),
        };
        let summary = match run_def(def.clone(), &input.frames, options, input.mods) {
            Ok(summary) => summary,
            Err(error) => {
                differences.push(Difference {
                    run_id,
                    field: "run".to_owned(),
                    expected: "a run that reaches the end".to_owned(),
                    actual: error.to_string(),
                });
                continue;
            }
        };
        let trailer = &replay.trailer;
        if summary.ticks != trailer.total_ticks {
            differences.push(Difference {
                run_id,
                field: "ticks".to_owned(),
                expected: trailer.total_ticks.to_string(),
                actual: summary.ticks.to_string(),
            });
        }
        let splits: Vec<(u16, u64)> = summary
            .splits
            .iter()
            .map(|split| (split.index, split.tick))
            .collect();
        if splits != trailer.splits {
            differences.push(Difference {
                run_id,
                field: "splits".to_owned(),
                expected: format!("{:?}", trailer.splits),
                actual: format!("{splits:?}"),
            });
        }
        if summary.checkpoints != trailer.checkpoints {
            differences.push(Difference {
                run_id,
                field: "checkpoints".to_owned(),
                expected: format!("{:?}", trailer.checkpoints),
                actual: format!("{:?}", summary.checkpoints),
            });
        }
        if summary.hash != trailer.final_hash {
            differences.push(Difference {
                run_id,
                field: "final hash".to_owned(),
                expected: hex(&trailer.final_hash),
                actual: hex(&summary.hash),
            });
        }
    }
    Ok(if differences.is_empty() {
        ("safe", None)
    } else {
        ("not-safe", Some(differences))
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// One catalog entry's id, blob name and gameplay hash.
struct CatalogEntry {
    id: String,
    filename: String,
    gameplay_hash: Option<Vec<u8>>,
}

fn catalog_entries(dir: &Path) -> Result<Vec<CatalogEntry>, String> {
    let path = dir.join("catalog.json");
    let text = std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let catalog: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
    let files = catalog
        .get("files")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| format!("{}: no files array", path.display()))?;
    let mut entries = Vec::new();
    for entry in files {
        let Some(id) = entry.get("id").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(filename) = entry.get("filename").and_then(serde_json::Value::as_str) else {
            continue;
        };
        // The catalog is ours, but a name that is not a hash could leave `files/`.
        if !crate::catalog::is_hashed_name(filename) {
            tracing::warn!(
                package = id,
                filename,
                "catalog entry does not name a hashed file"
            );
            continue;
        }
        entries.push(CatalogEntry {
            id: id.to_owned(),
            filename: filename.to_owned(),
            gameplay_hash: entry
                .get("gameplay_hash")
                .and_then(serde_json::Value::as_str)
                .and_then(parse_hex),
        });
    }
    Ok(entries)
}

fn parse_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).ok())
        .collect()
}

/// The declared `engine_rev` in the package's `game.toml` (format 1 spells it in `ruleset`).
fn declared_revision(dir: &Path, filename: &str) -> Result<u16, String> {
    let blob = dir.join("files").join(filename);
    let bytes = std::fs::read(&blob).map_err(|error| format!("{}: {error}", blob.display()))?;
    let files = iwbtg_format::iwbz::unpack(&bytes).map_err(|error| format!("{}: {error}", blob.display()))?;
    let mut diagnostics = Vec::new();
    let (manifest, _) = iwbtg_format::check::load_manifest(&files, &mut diagnostics)
        .ok_or_else(|| "game.toml does not read".to_owned())?;
    Ok(manifest.engine_rev().unwrap_or(0))
}

/// The same catalog lookup and unpack the verification worker uses.
fn load_catalog_package(dir: &Path, package_id: &str) -> Result<iwbtg_format::PackageFiles, String> {
    let entries = catalog_entries(dir)?;
    let entry = entries
        .into_iter()
        .find(|entry| entry.id == package_id)
        .ok_or_else(|| format!("the catalog has no package `{package_id}`"))?;
    let blob = dir.join("files").join(&entry.filename);
    let bytes = std::fs::read(&blob).map_err(|error| format!("{}: {error}", blob.display()))?;
    iwbtg_format::iwbz::unpack(&bytes).map_err(|error| format!("{}: {error}", blob.display()))
}
