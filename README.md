# IWBTG Collection

[![CI](https://github.com/nugamus/iwbtg-collection/actions/workflows/ci.yml/badge.svg)](https://github.com/nugamus/iwbtg-collection/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

An osu!-style client for *I Wanna Be The Guy* fangames. Each game is re-made as a readable text
package and played on one deterministic engine, natively and in the browser, so runs can be
replayed, verified and ranked by ticks.

> **Status: pre-release.** The simulation is deterministic across Windows, Linux and wasm,
> packages load, and the client plays the ported games. Ranked online
> play, the verification server and most of the 20 v1 ports are in progress.

## Play from source

You need the Rust toolchain from `rust-toolchain.toml` (rustup installs it). On Linux, also the
Bevy system packages (`libwayland-dev libxkbcommon-dev libx11-dev libxcursor-dev libxi-dev
libxrandr-dev libudev-dev libasound2-dev`).

```
cargo run -p iwbtg-client -- --mute <game>.iwbz
```

Drop `--mute` to hear the game. With no argument the client opens its main menu.

## Develop

```
cargo xtask test sim      # every crate but the client
cargo xtask test ui       # the client, headless, with UI scenarios
cargo xtask test shots    # UI screens rendered offscreen and compared with goldens
```

`CLAUDE.md` lists every command and rule; `docs/ARCHITECTURE.md` maps the code;
`docs/format/` is the package format reference; `docs/porting.md` explains how a game is ported;
`docs/decisions/` records the choices behind it.

| Path | What |
|---|---|
| `crates/sim` | The deterministic engine (no Bevy, IO, clocks or threads) |
| `crates/format` | The package format: load, validate, hash, `.iwbz`, replay verification |
| `crates/tools` | The `iwbtg` command-line tool |
| `crates/client` | The Bevy game client (native and web) |
| `crates/server` | Accounts, downloads and replay intake |
| `crates/xtask` | `cargo xtask`: tests and generated files |

## Contributing

Issues and pull requests are welcome. Every PR needs a green `ci-ok`. To port a game, read
`docs/porting.md`. Report security problems privately (`.github/SECURITY.md`).

## License

Code: [MIT](LICENSE). Documentation in `docs/`: [CC BY 4.0](docs/legal/licenses/CC-BY-4.0.txt).
Bundled fonts: SIL Open Font License 1.1. Game content belongs to its creators; this repository
holds no game. Details: [NOTICE](NOTICE). Creators can have a game removed: the process and the
contact are published at `/takedown` on the project's download server.
