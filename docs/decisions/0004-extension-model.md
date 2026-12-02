# 0004: Mechanics go in the lowest tier that can express them

Status: open.

| Tier | What | Written by | Ships as |
|---|---|---|---|
| Data | parameters, presets, `physics.toml` profiles, rooms, timelines, paths, particles | porter | package |
| Scripts | Rhai objects (optionally on a native `base`), shared script library, kid script slots | porter | package |
| Built-ins | `crates/sim/src/builtins/`, documented in `docs/format/builtins/` | maintainer | client release |
| Runner rules | `RunnerRules`, `engine_rev` branches: the GM8 runner's semantics | maintainer | client release |

- Packages are never code; a "custom engine" is a profile plus scripts and assets.
- **Promotion:** a behaviour becomes a shared built-in only when three ports need it, it needs
  native speed, engine state or per-tick fidelity, its parameters name no game, and it comes with a
  trace or golden test that changes no existing game.
- **A one-game quirk never becomes shared Rust.** It is data or a script. Exception: kid physics
  and collision resolution, as a documented action or parameter with a trace.
- Existing one-game modes inside shared built-ins move to scripts or profiles over time; no new
  ones are added.
- Kid script slots: a profile may run a script function at a fixed place in any kid event list;
  `[script] vars` declares the kid variables scripts may use (`docs/format/physics.md`).
