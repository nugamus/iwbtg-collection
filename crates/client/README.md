# iwbtg-client

The Bevy 0.20 game client, native and wasm. Library plus a thin binary (`src/main.rs`).

- Entry: `src/lib.rs` (`run`, `run_web`, the module list), `view.rs` (builds the app, drives the
  sim), `shell/` (states and screens), `ui/` (tokens, components, shaders), `input.rs` and
  `bindings.rs`, `settings.rs`, `storage.rs`.
- Run: `cargo run -p iwbtg-client -- --mute crates/client/showcase.pkg`.
- Tests: `cargo xtask test ui` (headless, includes `uitest/*.toml` scenarios), `cargo xtask test
  shots` (rendered, goldens in `uitest/goldens/`), `cargo xtask test wasm`, `cargo xtask live`
  (feature `dev`: Bevy Remote Protocol). The harness is `src/testkit/`.
- `web/`: the browser page, size check and smoke test. `assets/ui/` and `showcase.pkg` hold the
  credited third-party files (see `NOTICE`).
