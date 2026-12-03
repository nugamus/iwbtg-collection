# iwbtg-tools (`iwbtg` CLI)

Packages, traces, feel contracts, replays and determinism reports from the command line:
`cargo run -p iwbtg-tools -- <command>`; `--help` on each command documents it.

- `src/main.rs`: the command tree. `trace_cmd.rs`/`case.rs`/`import.rs`/`sweep_cmd.rs`: research
  trace cases (`cases/`, baseline `fidelity-baseline.txt`). `feel_cmd.rs`: feel contracts (`feel/`,
  baseline `feel-baseline.txt`). `replay_cmd.rs`, `pack_cmd.rs`, `publish_cmd.rs`,
  `removals_cmd.rs`, `profile_cmd.rs`, `script_cmd.rs`. `dev-mode` prints the resolved developer
  mode and its source; the global `--dev` / `--no-dev` override the build default (off here).
- Tests: `cargo nextest run -p iwbtg-tools`; the trace tests need `IWBTG_RESEARCH`
  (`cargo xtask test replay`).
