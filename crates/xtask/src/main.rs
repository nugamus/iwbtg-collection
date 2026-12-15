//! `cargo xtask <command>`: the project's test layers and generated-file upkeep.
//!
//! - `test sim`: every crate except the client (no Bevy), with cargo-nextest.
//! - `test replay [--bless]`: fidelity against the originals. Needs `IWBTG_RESEARCH` (the
//!   research checkout) and fails when it is missing. Runs the trace sweep over the converter
//!   packages, the feel contracts (public set, then the port set from `IWBTG_GAMES` and the
//!   converter output) and the sim/tools tests that read research traces.
//! - `fidelity [--bless]`: the trace cases on the hand-worked games-repo ports, with the
//!   converter output covering ids that have no port (#1725). Needs `IWBTG_RESEARCH` (and its
//!   `build/packages`) and `IWBTG_GAMES`; compares with `crates/tools/port-fidelity-baseline.txt`.
//! - `test ui`: the client crate's tests, headless (no window, no renderer).
//! - `test shots [--bless]`: every UI scene rendered offscreen in one process and compared with
//!   its golden (`crates/client/src/testkit/shots.rs`); writes `target/uitest/index.html`.
//!   `UITEST_ONLY=<id part>` limits the scenes, `UITEST_LANE` picks the golden lane.
//! - `test wasm`: the browser build (release wasm + wasm-bindgen) loaded in headless Chrome; the
//!   page must log the same gameplay hash as the native pack.
//! - `test all`: sim, ui, then replay when `IWBTG_RESEARCH` is set (it says so when it is not).
//! - `live [client args]`: builds the client with the `dev` feature and runs it muted with the Bevy
//!   Remote Protocol on 127.0.0.1:15702, for agents to drive through `bevy_brp_mcp`.
//! - `repin`: after a deliberate change to hashed sim state, re-pins the hash vectors, the
//!   determinism `FINAL_HASH` and the golden corpus, then runs them again.
//! - `regen`: rewrites the generated files (feel contract list, format schemas, script API docs).
//! - `fmt [--check]`: `cargo fmt --all` plus rustfmt on every `.rs` under `crates/*/src`, which
//!   `cargo fmt` skips because `client_modules!` declares those modules from inside a macro.
//!
//! Standard library only; it shells out to cargo and git.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const FIDELITY_BASELINE: &str = "crates/tools/fidelity-baseline.txt";
/// The trace cases on the games-repo ports (#1725).
const PORT_FIDELITY_BASELINE: &str = "crates/tools/port-fidelity-baseline.txt";
/// Public feel contracts; the sim test compiles in the list in `FEEL_CONTRACTS_FILE`.
const FEEL_PUBLIC: &str = "crates/sim/tests/feel";
const FEEL_CONTRACTS_FILE: &str = "crates/sim/tests/feel/contracts.rs";
/// Feel contracts that need a ported or converted package.
const FEEL_PORT: &str = "crates/tools/feel";
const FEEL_BASELINE: &str = "crates/tools/feel-baseline.txt";
const DETERMINISM: &str = "crates/sim/tests/determinism.rs";
const HASH_VECTORS: &str = "crates/sim/tests/hash_vectors.rs";

const USAGE: &str = "usage: cargo xtask <test <sim|replay [--bless]|ui|shots [--bless]|wasm|all> | fidelity [--bless] | live [client args] | repin | regen | fmt [--check]>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = workspace_root();
    let bless = args.iter().any(|a| a == "--bless");
    let check = args.iter().any(|a| a == "--check");
    let result = match (args.first().map(String::as_str), args.get(1).map(String::as_str)) {
        (Some("test"), Some("sim")) => test_sim(&root),
        (Some("test"), Some("replay")) => test_replay(&root, bless),
        (Some("test"), Some("ui")) => test_ui(&root),
        (Some("test"), Some("shots")) => test_shots(&root, bless),
        (Some("test"), Some("wasm")) => test_wasm(&root),
        (Some("test"), Some("all")) => test_all(&root),
        (Some("fidelity"), _) => fidelity(&root, bless),
        (Some("live"), _) => live(&root, &args[1..]),
        (Some("repin"), _) => repin(&root),
        (Some("regen"), _) => regen(&root),
        (Some("fmt"), _) => fmt_all(&root, check),
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root")
}

/// Runs a command in the workspace root, echoing it; Err when it fails.
fn run(root: &Path, program: &str, args: &[&str], env: &[(&str, &str)]) -> Result<(), String> {
    println!(
        "$ {}{program} {}",
        env.iter().map(|(k, v)| format!("{k}={v} ")).collect::<String>(),
        args.join(" ")
    );
    let status = Command::new(program)
        .args(args)
        .envs(env.iter().copied())
        .current_dir(root)
        .status()
        .map_err(|e| format!("{program}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{program} {}` failed", args.join(" ")))
    }
}

/// Runs a command and returns its stdout and stderr together, whatever its exit status.
fn output(root: &Path, program: &str, args: &[&str], env: &[(&str, &str)]) -> Result<(bool, String), String> {
    let out = Command::new(program)
        .args(args)
        .envs(env.iter().copied())
        .current_dir(root)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok((out.status.success(), text))
}

/// `cargo fmt --all`, plus rustfmt over every `.rs` under `crates/*/src`: the client declares its
/// modules inside `client_modules!`, so `cargo fmt` never sees them and skips those files (#1972).
fn fmt_all(root: &Path, check: bool) -> Result<(), String> {
    let mut cargo = vec!["fmt", "--all"];
    if check {
        cargo.extend(["--", "--check"]);
    }
    run(root, "cargo", &cargo, &[])?;
    let (ok, text) = output(
        root,
        "git",
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "crates/*/src/*.rs",
        ],
        &[],
    )?;
    if !ok {
        return Err(format!("git ls-files failed:\n{text}"));
    }
    let mut bad = 0;
    for file in text.split('\0').filter(|f| !f.is_empty()) {
        let mut args = vec!["--edition", "2024", "--config", "skip_children=true"];
        if check {
            args.push("--check");
        }
        args.push(file);
        let (ok, text) = output(root, "rustfmt", &args, &[])?;
        if !ok {
            if !check {
                return Err(format!("rustfmt {file} failed:\n{text}"));
            }
            eprint!("{text}");
            bad += 1;
        }
    }
    if bad == 0 {
        Ok(())
    } else {
        Err(format!(
            "rustfmt: {bad} file(s) need formatting; run `cargo xtask fmt`"
        ))
    }
}

fn nextest(root: &Path, scope: &[&str]) -> Result<(), String> {
    let mut args = vec!["nextest", "run", "--locked", "--no-fail-fast"];
    args.extend_from_slice(scope);
    run(root, "cargo", &args, &[]).map_err(|e| {
        format!("{e} (cargo-nextest missing? `cargo binstall cargo-nextest` or `cargo install cargo-nextest --locked`)")
    })
}

fn test_sim(root: &Path) -> Result<(), String> {
    nextest(root, &["--workspace", "--exclude", "iwbtg-client"])
}

fn test_ui(root: &Path) -> Result<(), String> {
    nextest(root, &["-p", "iwbtg-client"])
}

fn test_all(root: &Path) -> Result<(), String> {
    test_sim(root)?;
    test_ui(root)?;
    if std::env::var_os("IWBTG_RESEARCH").is_some() {
        test_replay(root, false)
    } else {
        println!("test all: replay layer NOT run (IWBTG_RESEARCH is unset); fidelity is unchecked");
        Ok(())
    }
}

fn test_shots(root: &Path, bless: bool) -> Result<(), String> {
    let env: &[(&str, &str)] = if bless { &[("UITEST_BLESS", "1")] } else { &[] };
    run(
        root,
        "cargo",
        &[
            "test",
            "-p",
            "iwbtg-client",
            "--lib",
            "--locked",
            "testkit::shots",
            "--",
            "--ignored",
            "--nocapture",
        ],
        env,
    )
}

/// The wasm-bindgen CLI must equal the `wasm-bindgen` crate version in Cargo.lock.
fn wasm_bindgen_matches_lock(root: &Path) -> Result<(), String> {
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).map_err(|e| format!("Cargo.lock: {e}"))?;
    let want = lock
        .split("[[package]]")
        .find(|p| {
            p.contains(
                "
name = \"wasm-bindgen\"
",
            )
        })
        .and_then(|p| p.lines().find_map(|l| l.strip_prefix("version = \"")))
        .map(|v| v.trim_end_matches('"').to_owned())
        .ok_or("wasm-bindgen is not in Cargo.lock")?;
    let (_, have) = output(root, "wasm-bindgen", &["--version"], &[])?;
    if have.split_whitespace().nth(1) == Some(want.as_str()) {
        Ok(())
    } else {
        Err(format!(
            "wasm-bindgen CLI is `{}`, Cargo.lock wants {want}: cargo install wasm-bindgen-cli --version {want} --locked",
            have.trim()
        ))
    }
}

fn test_wasm(root: &Path) -> Result<(), String> {
    wasm_bindgen_matches_lock(root)?;
    run(
        root,
        "cargo",
        &[
            "build",
            "-p",
            "iwbtg-client",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
            "--locked",
        ],
        &[],
    )?;
    run(
        root,
        "wasm-bindgen",
        &[
            "--target",
            "web",
            "--no-typescript",
            "--out-dir",
            "crates/client/web/pkg",
            "target/wasm32-unknown-unknown/release/iwbtg-client.wasm",
        ],
        &[],
    )?;
    let python = if cfg!(windows) { "python" } else { "python3" };
    run(
        root,
        python,
        &[
            "-I",
            "crates/client/web/smoke.py",
            "--web-dir",
            "crates/client/web",
            "--package-dir",
            "crates/client/tests/fixtures/clear.pkg",
        ],
        &[],
    )
}

/// Runs the developer client in the foreground, always muted; stop it with Ctrl+C.
fn live(root: &Path, client_args: &[String]) -> Result<(), String> {
    run(
        root,
        "cargo",
        &["build", "-p", "iwbtg-client", "--features", "dev"],
        &[],
    )?;
    let mut args: Vec<&str> = vec!["--mute"];
    args.extend(client_args.iter().map(String::as_str).filter(|a| *a != "--mute"));
    println!("live: BRP on http://127.0.0.1:15702 (bevy_brp_mcp connects there)");
    run(root, "target/debug/iwbtg-client", &args, &[])
}

/// A folder named by an environment variable (plus `sub`), as a plain absolute path; `None`
/// when the variable is unset. A set variable that does not resolve is an error, not a skip.
fn env_dir(var: &str, sub: Option<&str>) -> Result<Option<String>, String> {
    let Some(base) = std::env::var_os(var).map(PathBuf::from) else {
        return Ok(None);
    };
    let dir = sub.map_or_else(|| base.clone(), |s| base.join(s));
    let dir = dir
        .canonicalize()
        .map_err(|e| format!("{var} {}: {e}", dir.display()))?;
    let dir = dir.to_string_lossy().into_owned();
    // Windows `canonicalize` returns a verbatim (`\\?\`) path; the plain form reads better.
    Ok(Some(dir.strip_prefix(r"\\?\").unwrap_or(&dir).to_owned()))
}

/// The replay layer: trace sweep, feel contracts, then the trace-reading tests. Every step runs;
/// the first failure is reported at the end.
fn test_replay(root: &Path, bless: bool) -> Result<(), String> {
    let research = env_dir("IWBTG_RESEARCH", None)?.ok_or(
        "test replay needs IWBTG_RESEARCH (the research checkout, e.g. ../research); without it nothing checks fidelity",
    )?;
    let converter = env_dir("IWBTG_RESEARCH", Some("build/packages"))?;
    // Without the ported packages the port contracts run on raw converter output and fail.
    let games = env_dir("IWBTG_GAMES", None)?.ok_or(
        "test replay needs IWBTG_GAMES (the games checkout, e.g. ../games) for the port feel contracts",
    )?;
    if write_feel_contracts(root)? {
        println!("regenerated {FEEL_CONTRACTS_FILE}");
    }
    run(
        root,
        "cargo",
        &["build", "-q", "-p", "iwbtg-tools", "--bin", "iwbtg"],
        &[],
    )?;
    let mut failures = Vec::new();

    let mut sweep = vec![
        "trace",
        "sweep",
        "--cases",
        "crates/tools/cases",
        "--baseline",
        FIDELITY_BASELINE,
        "--research",
    ];
    sweep.push(&research);
    if bless {
        sweep.push("--bless");
    }
    if iwbtg(root, &sweep)? != 0 {
        failures.push(format!("trace sweep: a case got worse than {FIDELITY_BASELINE}"));
    }

    if iwbtg(root, &["feel", "sweep", "--contracts", FEEL_PUBLIC])? != 0 {
        failures.push("feel: a public contract failed".into());
    }
    let mut port = vec![
        "feel",
        "sweep",
        "--contracts",
        FEEL_PORT,
        "--baseline",
        FEEL_BASELINE,
    ];
    port.extend(["--packages", games.as_str()]);
    if let Some(converter) = &converter {
        port.extend(["--converter-packages", converter.as_str()]);
    }
    if bless {
        port.push("--bless");
    }
    if iwbtg(root, &port)? != 0 {
        failures.push(format!(
            "feel: a port contract failed or regressed against {FEEL_BASELINE}"
        ));
    }

    // Every committed full-clear replay must still reach the same place on this build
    // (`replay recheck`: same end tick, tick count and ranked time, whatever version recorded it).
    for replay in committed_replays(Path::new(&games))? {
        let pkg = replay
            .ancestors()
            .find(|p| p.file_name().is_some_and(|n| n == "package"))
            .ok_or_else(|| format!("{}: not under a package folder", replay.display()))?;
        let (pkg, replay) = (pkg.display().to_string(), replay.display().to_string());
        if iwbtg(root, &["replay", "recheck", &pkg, &replay])? != 0 {
            failures.push(format!("replay recheck: {replay} no longer reaches its clear"));
        }
    }

    // The sim and tools tests that read `$IWBTG_RESEARCH/traces` (they skip when it is unset).
    if nextest(
        root,
        &["-p", "iwbtg-sim", "-p", "iwbtg-tools", "-E", "test(/trace/)"],
    )
    .is_err()
    {
        failures.push("trace tests failed".into());
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; "))
    }
}

/// The port fidelity layer: the trace cases on the games-repo ports, with the converter output
/// covering package ids that have no port (#1725).
fn fidelity(root: &Path, bless: bool) -> Result<(), String> {
    let research = env_dir("IWBTG_RESEARCH", None)?.ok_or(
        "fidelity needs IWBTG_RESEARCH (the research checkout, e.g. ../research) for the traces and the converter packages",
    )?;
    let converter = env_dir("IWBTG_RESEARCH", Some("build/packages"))?.expect("research is set");
    let games = env_dir("IWBTG_GAMES", None)?
        .ok_or("fidelity needs IWBTG_GAMES (the games checkout, e.g. ../games) for the ports")?;
    run(
        root,
        "cargo",
        &["build", "-q", "-p", "iwbtg-tools", "--bin", "iwbtg"],
        &[],
    )?;
    let mut args = vec![
        "trace",
        "sweep",
        "--packages",
        &games,
        "--converter-packages",
        &converter,
        "--cases",
        "crates/tools/cases",
        "--baseline",
        PORT_FIDELITY_BASELINE,
        "--research",
        &research,
    ];
    if bless {
        args.push("--bless");
    }
    if iwbtg(root, &args)? != 0 {
        return Err(format!(
            "fidelity: a case got worse than {PORT_FIDELITY_BASELINE}"
        ));
    }
    Ok(())
}

/// One `iwbtg` CLI run; returns its exit code (0 OK, 1 failure or regression). A tool error
/// (exit 2) or a panic stops the layer.
/// `<games>/<game>/package/tests/replays/*.iwbr`, sorted.
fn committed_replays(games: &Path) -> Result<Vec<PathBuf>, String> {
    let read = |d: &Path| std::fs::read_dir(d).map_err(|e| format!("{}: {e}", d.display()));
    let mut out = Vec::new();
    for game in read(games)? {
        let dir = game
            .map_err(|e| e.to_string())?
            .path()
            .join("package/tests/replays");
        if !dir.is_dir() {
            continue;
        }
        for f in read(&dir)? {
            let f = f.map_err(|e| e.to_string())?.path();
            if f.extension().is_some_and(|e| e == "iwbr") {
                out.push(f);
            }
        }
    }
    out.sort();
    Ok(out)
}

fn iwbtg(root: &Path, args: &[&str]) -> Result<i32, String> {
    let exe = root.join("target/debug/iwbtg");
    println!("$ iwbtg {}", args.join(" "));
    let code = Command::new(&exe)
        .args(args)
        .current_dir(root)
        .status()
        .map_err(|e| format!("{}: {e}", exe.display()))?
        .code();
    match code {
        Some(c @ (0 | 1)) => Ok(c),
        other => Err(format!(
            "`iwbtg {}` could not run (exit {other:?})",
            args.join(" ")
        )),
    }
}

/// The first 64-character lowercase hex word in `s`.
fn first_hash(s: &str) -> Option<&str> {
    let b = s.as_bytes();
    (0..b.len().saturating_sub(63)).find_map(|i| {
        let w = &s[i..i + 64];
        let edge = |j: usize| j >= b.len() || !b[j].is_ascii_hexdigit();
        (w.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            && (i == 0 || edge(i - 1))
            && edge(i + 64))
        .then_some(w)
    })
}

/// The `left:` value of a failed `assert_eq!` in test output.
fn left_value(text: &str) -> Option<&str> {
    text.lines().find_map(|l| l.trim_start().strip_prefix("left:"))
}

fn repin(root: &Path) -> Result<(), String> {
    let (ok, text) = output(
        root,
        "cargo",
        &["test", "-p", "iwbtg-sim", "--test", "determinism"],
        &[],
    )?;
    if !ok {
        let got = left_value(&text)
            .and_then(first_hash)
            .ok_or_else(|| format!("determinism failed without a new hash:\n{text}"))?;
        replace_const(&root.join(DETERMINISM), "const FINAL_HASH: &str = \"", got)?;
        println!("FINAL_HASH -> {got}");
    }
    let (ok, text) = output(
        root,
        "cargo",
        &["test", "-p", "iwbtg-sim", "--test", "it", "hash_vectors::"],
        &[],
    )?;
    if !ok {
        let left =
            left_value(&text).ok_or_else(|| format!("hash_vectors failed without a new value:\n{text}"))?;
        let path = root.join(HASH_VECTORS);
        let mut src = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        for entry in left.split("\", \"") {
            let entry = entry.trim_matches(|c| c == '[' || c == ']' || c == '"' || c == ' ');
            let Some((name, hash)) = entry.split_once(": ") else {
                continue;
            };
            let key = format!("\"{name}\",\n        \"");
            let at = src
                .find(&key)
                .ok_or_else(|| format!("vector {name} not found in {HASH_VECTORS}"))?
                + key.len();
            src.replace_range(at..at + 64, hash);
            println!("hash vector {name} -> {hash}");
        }
        std::fs::write(&path, src).map_err(|e| e.to_string())?;
        println!(
            "The state hash encoding changed: bump HASH_LAYOUT only if the encoding (not just the data) changed."
        );
    }
    // The golden corpus rewrites its own expected file.
    run(
        root,
        "cargo",
        &["test", "-p", "iwbtg-sim", "--test", "golden_corpus"],
        &[("UPDATE_GOLDEN", "1")],
    )?;
    run(
        root,
        "cargo",
        &[
            "test",
            "-p",
            "iwbtg-sim",
            "--test",
            "determinism",
            "--test",
            "golden_corpus",
        ],
        &[],
    )?;
    run(
        root,
        "cargo",
        &["test", "-p", "iwbtg-sim", "--test", "it", "hash_vectors::"],
        &[],
    )?;
    // After the freeze point, record the pins under SIM_VERSION; fails when a pin changed without
    // a SIM_VERSION bump. Inert before the freeze.
    run(
        root,
        "cargo",
        &["test", "-p", "iwbtg-sim", "--test", "it", "sim_version_bump::"],
        &[("UPDATE_SIM_PINS", "1")],
    )
    .map_err(|e| format!("{e}: a pinned hash changed after the freeze point; bump SIM_VERSION and repin"))?;
    println!("Re-pinned. Review `git diff` and say in the PR why the hashes changed.");
    Ok(())
}

fn replace_const(path: &Path, prefix: &str, value: &str) -> Result<(), String> {
    let mut src = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let at = src
        .find(prefix)
        .ok_or_else(|| format!("{prefix} not found in {}", path.display()))?
        + prefix.len();
    src.replace_range(at..at + 64, value);
    std::fs::write(path, src).map_err(|e| e.to_string())
}

fn regen(root: &Path) -> Result<(), String> {
    if write_feel_contracts(root)? {
        println!("regen: wrote {FEEL_CONTRACTS_FILE}");
    }
    // Write the schemas with the writer test alone, then check the whole file against them: in
    // one run the other tests could read the old schema files while the writer replaces them.
    run(
        root,
        "cargo",
        &[
            "test",
            "-p",
            "iwbtg-format",
            "--test",
            "schemas",
            "--",
            "--exact",
            "schema_files_are_not_stale",
        ],
        &[("UPDATE_SCHEMAS", "1")],
    )?;
    run(
        root,
        "cargo",
        &["test", "-p", "iwbtg-format", "--test", "schemas"],
        &[],
    )?;
    run(
        root,
        "cargo",
        &["run", "-q", "-p", "iwbtg-tools", "--", "script", "api-docs"],
        &[],
    )?;
    let (_, status) = output(
        root,
        "git",
        &["status", "--short", "docs/format", FEEL_CONTRACTS_FILE],
        &[],
    )?;
    println!(
        "{}",
        if status.trim().is_empty() {
            "generated files were already up to date"
        } else {
            status.trim_end()
        }
    );
    Ok(())
}

/// Every `*.toml` below the public feel folder, as `(id, include path)` sorted by id. The include
/// path is relative to `contracts.rs`, which sits in the same folder.
fn feel_contract_entries(root: &Path) -> Result<Vec<(String, String)>, String> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
        let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries {
            let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
            if path.is_dir() {
                walk(&path, out)?;
            } else if path.extension().is_some_and(|e| e == "toml") {
                out.push(path);
            }
        }
        Ok(())
    }
    let dir = root.join(FEEL_PUBLIC);
    let mut paths = Vec::new();
    walk(&dir, &mut paths)?;
    let mut entries: Vec<(String, String)> = paths
        .iter()
        .map(|path| {
            let rel = path.strip_prefix(&dir).unwrap_or(path);
            let include = rel.to_string_lossy().replace('\\', "/");
            let id = rel.with_extension("").to_string_lossy().replace('\\', "/");
            (id, include)
        })
        .collect();
    entries.sort();
    Ok(entries)
}

/// The generated `contracts.rs`: a sorted `CONTRACTS` list of `(id, include_str!)` entries, so a
/// target without a filesystem (wasm) runs exactly the folder's contracts.
fn feel_contracts_text(entries: &[(String, String)]) -> String {
    let mut out = String::from(
        "// @generated by `cargo xtask regen` from every `*.toml` below `crates/sim/tests/feel/`.\n\
         // Do not edit: add a contract file and run `cargo xtask regen`.\n\
         pub const CONTRACTS: &[(&str, &str)] = &[\n",
    );
    for (id, include) in entries {
        let _ = writeln!(out, "    ({id:?}, include_str!({include:?})),");
    }
    out.push_str("];\n");
    out
}

/// Rewrites `contracts.rs` when the folder changed; `Ok(true)` when it wrote.
fn write_feel_contracts(root: &Path) -> Result<bool, String> {
    let text = feel_contracts_text(&feel_contract_entries(root)?);
    let path = root.join(FEEL_CONTRACTS_FILE);
    if std::fs::read_to_string(&path).is_ok_and(|current| current == text) {
        return Ok(false);
    }
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_hash_finds_a_whole_hex_word() {
        let h = "a".repeat(64);
        assert_eq!(first_hash(&format!("left: \"{h}\"")), Some(h.as_str()));
        assert_eq!(
            first_hash(&"a".repeat(65)),
            None,
            "a longer hex run is not a hash"
        );
        assert_eq!(first_hash(&"A".repeat(64)), None, "uppercase is not a pin");
    }

    #[test]
    fn left_value_reads_assert_output() {
        assert_eq!(left_value("x\n  left: \"1\"\n right: \"2\""), Some(" \"1\""));
    }

    /// The public repo never tracks original game binaries, extraction output or built packages
    /// (test fixtures and fuzz seeds under `crates/` excepted).
    #[test]
    fn no_original_binaries_are_tracked() {
        let Ok(out) = Command::new("git")
            .arg("ls-files")
            .current_dir(workspace_root())
            .output()
        else {
            return;
        };
        let banned = [
            ".exe", ".dll", ".gmk", ".gm81", ".gm6", ".gmd", ".win", ".zip", ".7z", ".rar", ".msi",
        ];
        let files = String::from_utf8_lossy(&out.stdout);
        let bad: Vec<&str> = files
            .lines()
            .filter(|path| {
                let p = path.to_ascii_lowercase();
                banned.iter().any(|e| p.ends_with(e))
                    || p.split('/').any(|part| part == "extracted" || part == "archive")
                    || (p.ends_with(".iwbz") && !p.starts_with("crates/"))
            })
            .collect();
        assert!(
            bad.is_empty(),
            "original or built game files are tracked: {bad:?}"
        );
    }

    #[test]
    fn contracts_text_is_sorted_include_list() {
        let text = feel_contracts_text(&[("a/b".into(), "a/b.toml".into())]);
        assert!(text.contains("(\"a/b\", include_str!(\"a/b.toml\")),"), "{text}");
    }
}
