# IWBTG Collection client

An osu!-style client for I Wanna Be The Guy fangames: Rust 1.99.1, Bevy 0.20, native and wasm.
This repo is public. Sibling checkouts: `../research` (private: behaviour specs, traces of the
original games, the converter) and `../games` (private: the ported packages).

## Rules

- `crates/sim` is deterministic and fixed-tick: no Bevy, IO, clocks, threads, `HashMap` or
  platform float math (`crates/sim/clippy.toml` enforces it). Replay and trace comparison is the
  test that counts; a sim change that moves a pinned hash needs `cargo xtask repin` and a reason.
- One game's oddity goes into package data, a script or a profile, never a shared Rust switch.
- Packages are readable text with sandboxed Rhai scripts. Input reaches the sim only as actions.
- Never commit original binaries, decompiled code or extracted assets here. The only exception:
  the credited files in `crates/client/assets/ui/`. This repo holds no game; test packages are
  flat-colour fixtures in `crates/*/tests/`. Built `.iwbz` files belong in the games repo.
- Start the client only with `--mute`. Never capture the screen: use the rendered UI tests or the
  BRP screenshot. A hook enforces both.
- GitHub issues are the work queue. Work lands through a PR from a branch; `ci-ok` must be green.

## Commands

```
cargo xtask test sim              every crate but the client (nextest), ~25 s warm
cargo xtask test ui               client tests + crates/client/uitest/*.toml scenarios, headless
cargo xtask test shots [--bless]  UI scenes rendered offscreen vs goldens -> target/uitest/index.html
cargo xtask test replay [--bless] fidelity vs the originals; needs IWBTG_RESEARCH=../research
                                  (and IWBTG_GAMES=../games for the port feel contracts)
cargo xtask test wasm             browser build in headless Chrome
cargo xtask live [client args]    dev client with Bevy Remote Protocol on :15702 (bevy_brp MCP)
cargo xtask repin | regen         re-pin sim hashes | rewrite schemas, script API docs, feel list
cargo xtask fmt [--check]         cargo fmt --all plus rustfmt on every .rs under crates/*/src
                                  (the client's module list is a macro, so cargo fmt skips them)
cargo run -p iwbtg-tools -- pkg check|fmt|pack <package>
cargo run -p iwbtg-client -- --mute ../games/<game>/<game>.iwbz
```

Pick the smallest layer that proves the change. UI work: add or extend a scenario in
`crates/client/uitest/` (format at the top of `crates/client/src/testkit/scenario.rs`).

## Layout

`crates/`: `sim` (engine), `format` (packages, `.iwbz`, replay verification, removal list,
`fuzz/`), `tools` (the `iwbtg` CLI), `client` (lib + thin bin; `src/testkit/`, `uitest/`),
`server` (+ `deploy/`, `migrations/`), `xtask`. `docs/`: `ARCHITECTURE.md`, `format/`
(reference; parts are generated), `porting.md`, `decisions/`, `design/mockups/`, `legal/`.
Each crate has a README with its entry points.

## Gotchas

- Do not change the build fingerprint (`RUSTFLAGS`, `CARGO_PROFILE_*`, `CARGO_TARGET_DIR`,
  `--config`): every dependency rebuilds, about 5 min. Run cargo in the foreground.
- The debug sim is 5-7x slower than release; a performance number names its build.
- `BuiltinState` variant order is hashed: append only. Never hand-merge hash pins or generated
  schemas; take either side and run `repin` / `regen`.
- Tests read some docs: `docs/format/**` and `docs/decisions/0001-*`. Move them with their tests.
- New client module: its own `Registration` plus one line in the `lib.rs` module list.
- Rhai `&&`/`||` short-circuit, GML does not: port scripts use `&`/`|` around RNG or state calls.
- `render_fix.rs` patches Bevy's sprite shader for DX12 (#727). Web audio: `try_seek` deadlocks
  WebAudio, so a drifting web tune restarts its voice instead of seeking (#1650).
  `wasm-bindgen` CLI = the Cargo.lock version.
- Git Bash: pass `cygpath -m` paths. PowerShell .NET calls: absolute paths only.

## Navigating the code

`codegraph explore "<question>"` (or the `codegraph_explore` MCP tool) returns the relevant
symbols and call paths in one call. Prefer it to wide greps. rust-analyzer reports errors after
each edit.

## Owner

The owner plays and tests; they do not write code. A hand-off gives exact commands, what to look
for, and what broken looks like. Claude may make technical and product decisions; earlier
decisions are open to change unless an ADR in `docs/decisions/` is marked owner-fixed.
