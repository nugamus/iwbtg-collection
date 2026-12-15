# iwbtg-client

The Bevy 0.20 game client, native and wasm. Library plus a thin binary (`src/main.rs`).

- Entry: `src/lib.rs` (`run`, `run_web`, the module list), `view.rs` (builds the app, drives the
  sim), `shell/` (states and screens), `pause.rs` (the pause menu; its run card's save line
  follows the run mode, `save_hint::text_for_mode`), `ui/` (tokens, components, shaders),
  `input.rs` and `bindings.rs`, `settings.rs`, `storage.rs`.
- Run: `cargo run -p iwbtg-client -- --mute <package or .iwbz>` (the ported games are in the
  private games repo; `tests/fixtures/` holds test packages).
- Ghost: `src/ghost/` re-simulates the selected stored replay (PB or cached board #1) beside the
  live run and draws it only; the card is `src/hud/ghost_card.rs`. The `hud.ghost` scene and its
  `uitest/hud-ghost*.toml` scenarios cover it.
- Tests: `cargo xtask test ui` (headless, includes `uitest/*.toml` scenarios), `cargo xtask test
  shots` (rendered, goldens in `uitest/goldens/`), `cargo xtask test wasm`, `cargo xtask live`
  (feature `dev`: Bevy Remote Protocol). The harness is `src/testkit/`.
- Developer mode is one resolved value (`--dev` / `--no-dev`, then `[developer] enabled`, then
  the `dev` feature, in `src/developer.rs`): it gates the F3 overlay and the Bevy Remote
  Protocol, with no executable-path or working-folder check (#1204).
- `web/`: the browser page, size check and smoke test. `assets/ui/` holds the credited
  third-party files (see `NOTICE`).
