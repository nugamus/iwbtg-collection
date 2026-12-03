//! `iwbtg trace sweep`: every trace case on every package, as one matrix (#785).
//!
//! CI cannot see the private research repo, so fidelity is checked by this command instead
//! (`cargo xtask test replay` and `cargo xtask fidelity`, docs/ARCHITECTURE.md). It runs
//! `trace check` for each package folder under `<research>/build/packages` (or, with
//! `--packages <games>`, each games-repo port, the converter output covering ids with no port)
//! in one process, prints one row per game
//! (OK / OPEN / FAIL counts), one line per case that is not OK and, per package, a
//! `missing-scripts <game> <n>` line for the status hook's port progress (#1425), and compares every case
//! status with a committed baseline: names and statuses only, no private data. A case whose
//! status got worse (OK to OPEN or FAIL, OPEN to FAIL), a new case that fails, or a baseline case
//! that disappeared is a regression; `--bless` rewrites the baseline with the current statuses
//! and is the only way to acknowledge a removed case. A missing or unreadable packages/cases
//! tree, and an unreadable baseline, are errors rather than an empty comparison (#1016).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use iwbtg_format::load::{LoadReport, load_report};

use crate::baseline::{
    FIDELITY_HEADER, PORT_HEADER, Status, Statuses, compare, format_baseline_with, one_line, parse_baseline,
    word,
};
use crate::trace_cmd::{ToolError, check_case, load_package, package_id, read_case};

/// One case's result: status and, when not OK, a one-line reason.
#[derive(Debug, Clone)]
pub struct CaseResult {
    pub status: Status,
    pub reason: String,
}

/// One game row: its package id (or folder name), an error that kept the package from
/// loading, its cases by name, and its missing-script count (#1425).
#[derive(Debug, Default)]
pub struct GameRow {
    pub note: Option<String>,
    pub cases: BTreeMap<String, CaseResult>,
    /// The `CR1, CR2` item count (objects whose script does not exist) from the trace-mode load;
    /// `None` when the package did not load and emitted no such warning.
    pub missing_scripts: Option<usize>,
}

/// The paths of every entry of `dir`; a read or entry failure names the folder.
fn read_dir_paths(dir: &Path) -> Result<Vec<PathBuf>, ToolError> {
    std::fs::read_dir(dir)
        .map_err(|e| ToolError::Message(format!("{}: {e}", dir.display())))?
        .map(|entry| {
            entry
                .map(|entry| entry.path())
                .map_err(|e| ToolError::Message(format!("{}: {e}", dir.display())))
        })
        .collect()
}

/// The case files of one package id, sorted.
///
/// A missing `cases/<id>` folder is an empty list: the package has no cases yet. Any other read
/// failure is an error, not an empty list (#1016): a folder that exists but cannot be enumerated
/// would otherwise drop every case it holds and the baseline comparison would never see them.
/// Baseline cases of a genuinely removed folder show up as gone in `compare` and fail the gate
/// until `--bless` acknowledges the removal.
fn case_paths(cases: &Path, id: &str) -> Result<Vec<PathBuf>, ToolError> {
    let dir = cases.join(id);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(ToolError::Message(format!("{}: {e}", dir.display()))),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| ToolError::Message(format!("{}: {e}", dir.display())))?;
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "toml") {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn fail(reason: impl Into<String>) -> CaseResult {
    CaseResult {
        status: Status::Fail,
        reason: reason.into(),
    }
}

/// Runs one case file; a panic in the sim is a FAIL, not the end of the sweep.
fn run_one(files: &iwbtg_format::PackageFiles, path: &Path, research: &Path) -> CaseResult {
    let case = match read_case(path) {
        Ok(c) => c,
        Err(e) => return fail(one_line(&e.to_string(), 100)),
    };
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        check_case(files, &case, research)
    }));
    match ran {
        Ok(Ok(d)) if d.is_clean() => CaseResult {
            status: Status::Ok,
            reason: String::new(),
        },
        Ok(Ok(d)) => fail(format!("DIFF {}", one_line(&d.to_string(), 100))),
        Ok(Err(ToolError::Open(reason))) => CaseResult {
            status: Status::Open,
            reason: one_line(&reason, 100),
        },
        Ok(Err(e)) => fail(one_line(&e.to_string(), 100)),
        Err(payload) => {
            let msg = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
                .unwrap_or("panic");
            fail(format!("panic: {}", one_line(msg, 100)))
        }
    }
}

/// One package folder to sweep: the folder to load, and the name to key its row by when it does
/// not load.
struct PackageDir {
    dir: PathBuf,
    hint: String,
}

/// Every package folder under `root`: a package folder (`game.toml`) or a games-repo game
/// (`<id>/package/game.toml`). Any other child (`_engines/`, `target/`) is not a package.
fn package_dirs(root: &Path) -> Result<Vec<PackageDir>, ToolError> {
    let mut out = Vec::new();
    for path in read_dir_paths(root)? {
        if !path.is_dir() {
            continue;
        }
        let hint = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if path.join("game.toml").is_file() {
            out.push(PackageDir { dir: path, hint });
        } else if path.join("package/game.toml").is_file() {
            out.push(PackageDir {
                dir: path.join("package"),
                hint,
            });
        }
    }
    out.sort_by(|a, b| a.dir.cmp(&b.dir));
    Ok(out)
}

/// One package folder: its row key (package id, else the hint) and row.
fn sweep_package(
    dir: &Path,
    hint: &str,
    research: &Path,
    cases: &Path,
) -> Result<(String, GameRow), ToolError> {
    let loaded = load_package(dir).and_then(|files| package_id(&files).map(|id| (files, id)));
    let (files, id) = match loaded {
        Ok(x) => x,
        Err(e) => {
            let reason = format!("package does not load: {}", one_line(&e.to_string(), 80));
            let mut row = GameRow {
                note: Some(reason.clone()),
                ..GameRow::default()
            };
            for path in case_paths(cases, hint)? {
                row.cases.insert(stem(&path), fail(reason.clone()));
            }
            return Ok((hint.to_owned(), row));
        }
    };
    let missing_scripts = package_missing_scripts(&files);
    let mut row = GameRow {
        missing_scripts,
        ..GameRow::default()
    };
    for path in case_paths(cases, &id)? {
        row.cases.insert(stem(&path), run_one(&files, &path, research));
    }
    Ok((id, row))
}

/// The `CR1, CR2` item count (objects whose script does not exist) from one trace-mode load: the
/// same `load_report` and mode `iwbtg pkg check --trace-mode` uses, so the count is identical.
/// `Some(0)` when a clean report has no such warning; `None` when the package does not load
/// cleanly and the warning never ran.
fn package_missing_scripts(files: &iwbtg_format::PackageFiles) -> Option<usize> {
    let report = load_report(
        files,
        iwbtg_format::LoadMode::Trace {
            unmapped_kinds_inert: true,
        },
    );
    if let Some(count) = missing_script_count(&report) {
        return Some(count);
    }
    report.ok().then_some(0)
}

/// The `missing-scripts <game> <n>` lines `cargo xtask test replay` records for the status hook's
/// per-game port progress (#1425), or `""` when no package reported a count. The line shape is
/// parsed by `sweep_missing_scripts` in xtask.
pub fn progress_lines(rows: &BTreeMap<String, GameRow>) -> String {
    if !rows.values().any(|row| row.missing_scripts.is_some()) {
        return String::new();
    }
    let mut out = String::from("missing scripts per package (objects whose script does not exist):\n");
    for (id, row) in rows {
        if let Some(count) = row.missing_scripts {
            let _ = writeln!(out, "missing-scripts {id} {count}");
        }
    }
    out
}

/// The item count in the `converter request CR1, CR2:` diagnostic, if the report holds one.
fn missing_script_count(report: &LoadReport) -> Option<usize> {
    report.diagnostics.iter().find_map(|diagnostic| {
        let rest = diagnostic.message.split_once("converter request CR1, CR2:")?.1;
        item_count(rest)
    })
}

/// The `(<n> item(s))` count in a converter-request message, skipping earlier parentheses.
fn item_count(rest: &str) -> Option<usize> {
    let mut search = 0;
    while let Some(found) = rest[search..].find('(') {
        let start = search + found + 1;
        let digits: String = rest[start..].chars().take_while(char::is_ascii_digit).collect();
        if !digits.is_empty() && rest[start + digits.len()..].starts_with(" item") {
            return digits.parse().ok();
        }
        search = start;
    }
    None
}

/// Every package folder under `packages`, then under `converter`, in parallel (one thread per
/// package), plus a row for each cases folder whose package is missing.
///
/// For a package id in both trees the games row stays: a games load failure is that id's FAIL,
/// never a fallback to the converter (#1725). Both trees must be enumerable: a missing or
/// unreadable `cases` root is an error, not an empty sweep (#1016). Otherwise every baseline case
/// would look gone (and, before [`Change`] treated removals as regressions, the gate would pass
/// with no case actually run).
pub fn sweep(
    packages: &Path,
    converter: Option<&Path>,
    research: &Path,
    cases: &Path,
) -> Result<BTreeMap<String, GameRow>, ToolError> {
    let case_dirs: Vec<PathBuf> = read_dir_paths(cases)?;
    let mut dirs = package_dirs(packages)?;
    let games_len = dirs.len();
    if let Some(root) = converter {
        dirs.extend(package_dirs(root)?);
    }
    let mut rows: BTreeMap<String, GameRow> = std::thread::scope(|s| {
        let handles: Vec<_> = dirs
            .iter()
            .map(|d| s.spawn(move || sweep_package(&d.dir, &d.hint, research, cases)))
            .collect();
        let rows: Result<Vec<_>, ToolError> = handles
            .into_iter()
            .map(|h| h.join().expect("sweep thread"))
            .collect();
        rows.map(|pairs| {
            let mut map = BTreeMap::new();
            for (i, (id, row)) in pairs.into_iter().enumerate() {
                // The games ports run first and keep their row for a shared id.
                if i < games_len || !map.contains_key(&id) {
                    map.insert(id, row);
                }
            }
            map
        })
    })?;
    for p in case_dirs {
        let id = stem(&p);
        if p.is_dir() && !rows.contains_key(&id) {
            let mut row = GameRow {
                note: Some("no package with this id".into()),
                ..GameRow::default()
            };
            for path in case_paths(cases, &id)? {
                row.cases.insert(stem(&path), fail("no package with this id"));
            }
            rows.insert(id, row);
        }
    }
    Ok(rows)
}

/// The statuses of a sweep, keyed `<pkg id>/<case>`.
pub fn statuses(rows: &BTreeMap<String, GameRow>) -> Statuses {
    rows.iter()
        .flat_map(|(id, row)| {
            row.cases
                .iter()
                .map(move |(name, r)| (format!("{id}/{name}"), r.status))
        })
        .collect()
}

/// The matrix: one row per game, then one line per case that is not OK.
pub fn render(rows: &BTreeMap<String, GameRow>) -> String {
    let width = rows.keys().map(String::len).max().unwrap_or(4).max(4);
    let mut out = format!("{:<width$}  {:>4} {:>4} {:>4}\n", "game", "OK", "OPEN", "FAIL");
    for (id, row) in rows {
        let count = |s: Status| row.cases.values().filter(|r| r.status == s).count();
        if row.cases.is_empty() {
            let note = row.note.as_deref().unwrap_or("no cases");
            let _ = writeln!(out, "{id:<width$}  {:>4} {:>4} {:>4}  {note}", "-", "-", "-");
        } else {
            let _ = write!(
                out,
                "{id:<width$}  {:>4} {:>4} {:>4}",
                count(Status::Ok),
                count(Status::Open),
                count(Status::Fail)
            );
            match &row.note {
                Some(note) => {
                    let _ = writeln!(out, "  {note}");
                }
                None => out.push('\n'),
            }
        }
    }
    let mut details = String::new();
    for (id, row) in rows {
        for (name, r) in &row.cases {
            if r.status != Status::Ok {
                let _ = writeln!(details, "  {id}/{name} {}: {}", r.status.word(), r.reason);
            }
        }
    }
    if !details.is_empty() {
        out.push_str("\nnot OK:\n");
        out.push_str(&details);
    }
    out
}

/// `iwbtg trace sweep`: `Ok(false)` on a regression against the baseline.
pub fn main(
    packages: &Path,
    converter: Option<&Path>,
    research: &Path,
    cases: &Path,
    baseline: Option<&Path>,
    bless: bool,
) -> Result<bool, ToolError> {
    let rows = sweep(packages, converter, research, cases)?;
    // A sweep with a converter beside the games repo writes the port baseline (#1725); the
    // converter-only sweep keeps the fidelity baseline's header.
    let header = if converter.is_some() {
        PORT_HEADER
    } else {
        FIDELITY_HEADER
    };
    print!("{}", render(&rows));
    let progress = progress_lines(&rows);
    if !progress.is_empty() {
        print!("\n{progress}");
    }
    let now = statuses(&rows);
    let n = |s: Status| now.values().filter(|&&v| v == s).count();
    let with_cases = rows.values().filter(|r| !r.cases.is_empty()).count();
    let mut summary = format!(
        "fidelity: {} games ({with_cases} with cases), {} cases: {} OK, {} OPEN, {} FAIL",
        rows.len(),
        now.len(),
        n(Status::Ok),
        n(Status::Open),
        n(Status::Fail)
    );
    let mut ok = true;
    if let Some(path) = baseline {
        if bless {
            std::fs::write(path, format_baseline_with(header, &now))
                .map_err(|e| ToolError::Message(format!("{}: {e}", path.display())))?;
            summary.push_str("; baseline rewritten");
        } else {
            // `--baseline` is explicit: a read failure must fail the sweep, not fall back to a
            // run without a baseline (#1016).
            let text = std::fs::read_to_string(path).map_err(|e| {
                let hint = if e.kind() == std::io::ErrorKind::NotFound {
                    " (write one with --bless)"
                } else {
                    ""
                };
                ToolError::Message(format!("{}: {e}{hint}", path.display()))
            })?;
            let base =
                parse_baseline(&text).map_err(|e| ToolError::Message(format!("{}: {e}", path.display())))?;
            let changes = compare(&base, &now);
            if !changes.is_empty() {
                println!("\nchanges since the baseline:");
                for c in &changes {
                    let mark = if c.is_regression() { "  REGRESSION" } else { "" };
                    println!("  {} {} -> {}{mark}", c.key, word(c.was), word(c.now));
                }
            }
            let regressions = changes.iter().filter(|c| c.is_regression()).count();
            ok = regressions == 0;
            let _ = write!(
                summary,
                "; {} changed, {regressions} regression(s) against the baseline",
                changes.len()
            );
        }
    }
    println!("\n{summary}");
    Ok(ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch tree under the system temp dir, empty and removed first.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("iwbtg-sweep-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_missing_cases_root_is_an_error() {
        let root = scratch("missing-cases");
        let packages = root.join("packages");
        std::fs::create_dir_all(&packages).unwrap();
        let err = sweep(&packages, None, &root, &root.join("cases")).unwrap_err();
        assert!(err.to_string().contains("cases"), "{err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unreadable_cases_root_is_an_error() {
        let root = scratch("cases-root-file");
        let packages = root.join("packages");
        std::fs::create_dir_all(&packages).unwrap();
        let cases = root.join("cases");
        std::fs::write(&cases, "not a folder").unwrap();
        let err = sweep(&packages, None, &root, &cases).unwrap_err();
        assert!(err.to_string().contains("cases"), "{err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unreadable_case_folder_is_an_error() {
        let root = scratch("case-folder-file");
        let packages = root.join("packages");
        std::fs::create_dir_all(packages.join("game_a")).unwrap();
        // A `game.toml` makes it a package folder; its row still enumerates the cases folder.
        std::fs::write(packages.join("game_a/game.toml"), "not a manifest").unwrap();
        let cases = root.join("cases");
        std::fs::create_dir_all(&cases).unwrap();
        std::fs::write(cases.join("game_a"), "not a folder").unwrap();
        let err = sweep(&packages, None, &root, &cases).unwrap_err();
        assert!(err.to_string().contains("game_a"), "{err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_missing_case_folder_fails_the_gate_until_blessed() {
        let root = scratch("missing-case-folder");
        let packages = root.join("packages");
        // An empty folder is not a package, so its baseline case is gone: a regression until
        // `--bless` acknowledges the removal.
        std::fs::create_dir_all(packages.join("game_a")).unwrap();
        let cases = root.join("cases");
        std::fs::create_dir_all(&cases).unwrap();
        let baseline = root.join("baseline.txt");
        std::fs::write(&baseline, "game_a/case OK\n").unwrap();
        assert!(!main(&packages, None, &root, &cases, Some(&baseline), false).unwrap());
        // `--bless` is the deliberate acknowledgment: the case is retired, and the next run passes.
        assert!(main(&packages, None, &root, &cases, Some(&baseline), true).unwrap());
        assert!(
            !std::fs::read_to_string(&baseline)
                .unwrap()
                .contains("game_a/case")
        );
        assert!(main(&packages, None, &root, &cases, Some(&baseline), false).unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_missing_case_file_fails_the_gate() {
        let root = scratch("missing-case-file");
        let packages = root.join("packages");
        std::fs::create_dir_all(packages.join("game_a")).unwrap();
        let cases = root.join("cases");
        // The folder enumerates, it just no longer holds the baseline's case file.
        std::fs::create_dir_all(cases.join("game_a")).unwrap();
        let baseline = root.join("baseline.txt");
        std::fs::write(&baseline, "game_a/case OK\n").unwrap();
        assert!(!main(&packages, None, &root, &cases, Some(&baseline), false).unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A manifest that parses; only the folder load and `package_id` run here, not `validate`.
    fn manifest(id: &str) -> String {
        format!(
            "format = 0\nid = {id:?}\ntitle = \"Test\"\nversion = \"0.1.0\"\nrunner = \"gm80\"\n\
             physics = \"physics.toml\"\nstart_room = \"room_1\"\nmax_ticks = 100\n\
             object_order = []\n\
             [[creators]]\nname = \"Test\"\nrole = \"author\"\n\
             [source]\nurl = \"https://example.com\"\npermission = \"granted\"\n\
             [timing]\nstart = {{ trigger = \"run_start\" }}\nend = {{ trigger = \"run_end\" }}\n"
        )
    }

    /// A games root (`<id>/package`) beside a converter root: the games row wins a shared id, a
    /// child that is not a package (`_engines/`) is no row, and a converter-only id still runs.
    #[test]
    fn a_games_root_wins_and_ignores_non_packages() {
        let root = scratch("games-root");
        let games = root.join("games");
        let converter = root.join("converter");
        let cases = root.join("cases");
        std::fs::create_dir_all(&cases).unwrap();
        std::fs::create_dir_all(games.join("_engines/pack")).unwrap();
        std::fs::create_dir_all(games.join("shared/package")).unwrap();
        std::fs::write(games.join("shared/package/game.toml"), manifest("shared")).unwrap();
        std::fs::create_dir_all(converter.join("shared")).unwrap();
        // The converter's copy is broken: if it won instead, the row would not load.
        std::fs::write(converter.join("shared/game.toml"), "not a manifest").unwrap();
        std::fs::create_dir_all(converter.join("converter_only")).unwrap();
        std::fs::write(
            converter.join("converter_only/game.toml"),
            manifest("converter_only"),
        )
        .unwrap();

        let rows = sweep(&games, Some(&converter), &root, &cases).unwrap();
        assert!(rows["shared"].note.is_none(), "{:?}", rows["shared"].note);
        assert!(rows.contains_key("converter_only"));
        assert!(!rows.contains_key("_engines"));
        assert!(!rows.contains_key("pack"));

        // A games load failure is the shared id's FAIL, never a fallback to the converter copy.
        std::fs::write(games.join("shared/package/game.toml"), "not a manifest").unwrap();
        let rows = sweep(&games, Some(&converter), &root, &cases).unwrap();
        assert!(
            rows["shared"]
                .note
                .as_deref()
                .is_some_and(|note| note.contains("does not load")),
            "{:?}",
            rows["shared"].note
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unreadable_baseline_is_an_error() {
        let root = scratch("baseline-dir");
        let packages = root.join("packages");
        std::fs::create_dir_all(&packages).unwrap();
        let cases = root.join("cases");
        std::fs::create_dir_all(&cases).unwrap();
        let baseline = root.join("baseline");
        std::fs::create_dir_all(&baseline).unwrap();
        let err = main(&packages, None, &root, &cases, Some(&baseline), false).unwrap_err();
        assert!(err.to_string().contains("baseline"), "{err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_matrix_has_one_row_per_game_and_lists_what_is_not_ok() {
        let mut rows = BTreeMap::new();
        let mut a = GameRow::default();
        a.cases.insert(
            "x".into(),
            CaseResult {
                status: Status::Ok,
                reason: String::new(),
            },
        );
        a.cases.insert(
            "y".into(),
            CaseResult {
                status: Status::Open,
                reason: "needs a probe".into(),
            },
        );
        rows.insert("game_a".to_owned(), a);
        rows.insert("game_b".to_owned(), GameRow::default());
        let text = render(&rows);
        assert!(text.contains("game_a     1    1    0"), "{text}");
        assert!(text.contains("game_b     -    -    -  no cases"), "{text}");
        assert!(text.contains("game_a/y OPEN: needs a probe"), "{text}");
        assert!(!text.contains("game_a/x"), "{text}");
    }

    #[test]
    fn the_progress_lines_are_machine_readable() {
        let mut rows = BTreeMap::new();
        rows.insert(
            "game_b".to_owned(),
            GameRow {
                missing_scripts: Some(37),
                ..GameRow::default()
            },
        );
        rows.insert(
            "game_a".to_owned(),
            GameRow {
                missing_scripts: Some(0),
                ..GameRow::default()
            },
        );
        rows.insert("game_c".to_owned(), GameRow::default()); // did not load
        let text = progress_lines(&rows);
        assert!(text.starts_with("missing scripts per package"), "{text}");
        assert!(text.contains("\nmissing-scripts game_a 0\n"), "{text}");
        assert!(text.contains("\nmissing-scripts game_b 37\n"), "{text}");
        assert!(!text.contains("game_c"), "{text}");
        assert_eq!(progress_lines(&BTreeMap::new()), "");
    }

    #[test]
    fn the_missing_script_count_reads_the_converter_request_only() {
        // The request text itself carries parentheses; only `(<n> item` is the count.
        assert_eq!(
            item_count(
                "objects with a script that does not exist load inert (no events; their mask \
                 still collides) (37 items): a, b"
            ),
            Some(37)
        );
        assert_eq!(item_count("(1 item): a"), Some(1));
        assert_eq!(item_count("(no events)"), None);
        assert_eq!(item_count("(2 rooms)"), None);
    }
}
