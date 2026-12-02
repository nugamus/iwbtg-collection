---
name: test
description: Choose and run the right test layer for a change in the IWBTG client (sim, replay, ui, shots, wasm), read its output and fix what it reports. Use before opening a PR or when asked to test or verify.
---

# Testing the client

Run the smallest layer that proves the change, then the layer CI runs for it.

| Change touches | Run | CI |
|---|---|---|
| `crates/sim`, `format`, `tools`, `server` | `cargo xtask test sim` | `core` job |
| sim behaviour a port relies on | also `cargo xtask test replay` (needs `IWBTG_RESEARCH=../research`) | local only |
| `crates/client` logic or a screen | `cargo xtask test ui` | `client` job |
| how a screen looks | `cargo xtask test shots` (bless first on an unchanged tree for a local baseline) | nightly, linux goldens |
| web build, audio, storage | `cargo xtask test wasm` | main push |

- One test: `cargo nextest run -p <crate> <name>`; a scenario: `cargo test -p iwbtg-client --lib testkit::scenario`.
- Output is one `FAIL ...` line per failure. Fix the cause; never loosen a tolerance or bless to get green.
- A pinned hash failure after a deliberate sim change: `cargo xtask repin`, then say why in the PR.
- `test replay` regressions name `<game>/<case>`; `--bless` only with a reason in the PR.
- Shots: open `target/uitest/index.html`; diffs are red on grey in `target/uitest/diff/`.
- Never start the client unmuted or capture the screen (a hook blocks both).
