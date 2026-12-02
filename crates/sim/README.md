# iwbtg-sim

The deterministic engine. No Bevy, IO, clocks or threads (`clippy.toml`, `deny.toml`).

- Entry: `Sim::new` / `Sim::step(InputFrame)` / `state_hash` (`src/sim.rs`), the tick pipeline
  (`src/tick.rs`), all mutable state in `World` (`src/world/`), the definition in `GameDef`
  (`src/def/`).
- Areas: `collide/`, `kid/`, `builtins/`, `script/` (Rhai host and API), `room.rs`, `events.rs`,
  `num/` (GM rounding, software math), `rng.rs`, `save.rs`, `replay.rs`, `trace.rs`.
- Tests: `cargo xtask test sim` (or `cargo nextest run -p iwbtg-sim`). Integration tests share one
  `it` binary (`tests/it.rs`); `determinism`, `golden_corpus`, `feel` and `script_prep` are their
  own. After a deliberate hashed-state change: `cargo xtask repin`.
- Used by: format, tools, client, server.
