# Architecture

IWBTG Collection plays I Wanna Be The Guy fangames, re-made as text packages, on one
deterministic engine: native (Windows, Linux) and in the browser (wasm). This file is the map;
the code and its module docs are the reference.

## Crates

| Crate | What | Depends on |
|---|---|---|
| `sim` | The deterministic engine: world, tick pipeline, collision, kid, built-ins, Rhai script host, replays, traces | `rhai`, `libm`, `blake3`, `postcard` |
| `format` | Package model: load, validate, hash, `.iwbz`, `game.toml`/`physics.toml`/rooms/objects, schemas, replay verification (`verify`), the signed removal list (`removal`, feature) | `sim` |
| `tools` | The `iwbtg` CLI for agents, CI and porters | `sim`, `format` |
| `client` | The Bevy 0.20 app (lib + thin bin): shell, run screens, HUD, settings, audio, replays, updater, web build | `sim`, `format` |
| `server` | axum + SQLite: accounts, catalog downloads, replay intake, admin queue, removal list | `sim`, `format` |
| `xtask` | `cargo xtask`: test layers, `live`, `repin`, `regen` | std only |

The sim knows nothing about Bevy, files, clocks or threads. The client renders the sim's state and
feeds it input; the server and the CLI run the same sim headless.

## Simulation (`crates/sim`)

**Purity.** Fixed tick, single thread, `f64` through `num::Real` with GameMaker rounding, software
transcendental math (`num::math` on `libm`), `BTreeMap` only. `crates/sim/clippy.toml` bans
platform float math, clocks, IO, threads, `HashMap`, the default Rhai engine and more; production
code may not panic. `crates/sim/deny.toml` keeps entropy, clock and GPU crates out of the
dependency graph.

**State.** `World` holds all mutable state (instances in an id-sorted store, globals, RNG streams,
views, saves, sound model, particles, timing). `GameDef` is the immutable definition the format
crate builds from a package. `Sim::step(InputFrame)` advances one tick through the row pipeline in
`tick.rs` (alarms, keyboard, step, motion, collision, boundary, animation, draw, room changes),
which mirrors the GM8 runner's event order.

**Hash.** `hash::state_hash` serializes a `HashView` of the world (postcard into BLAKE3). The view
destructures `World` completely, so a new field must be hashed or named as not hashed. Pinned
hashes: `tests/determinism.rs` (`FINAL_HASH`), `tests/hash_vectors.rs`, the golden corpus
(`tests/golden/expected.txt`) and the per-`SIM_VERSION` pins. `cargo xtask repin` rewrites them
after a deliberate change. CI checks that Windows, Linux and both wasm targets print identical
golden reports.

**Areas.** `collide/` (masks, bbox, queries, bounce, broadphase grid), `kid/` (the player: actions
chosen by `physics.toml`, collisions, death), `builtins/` (about 50 object kinds: blocks, spikes,
saves, warps, traps, platforms, water...), `script/` (sandboxed Rhai: op budget, static validator,
the API, generated docs in `docs/format/script-api.md`), `room.rs` (room transactions, game start,
restart), `events.rs` (event dispatch, depth order), `motion.rs`, `path.rs`, `timeline.rs`,
`particles.rs`, `rng.rs` (Delphi LCG plus named streams), `save.rs`, `replay.rs` (`.iwbr`),
`trace.rs`/`probe.rs` (the research trace format and sampling), `rules/` (runner switches for
behaviour the specs leave open). Script host details: `docs/format/script-host.md`.

**Per-game behaviour.** A game's quirks belong in its package: `physics.toml` profile knobs,
built-in parameters, or scripts (ADR 0004). Several built-ins still carry one-game modes in shared
Rust; they are tracked as issues, and new work must not add more.

## Packages (`crates/format`, `docs/format/`)

A package is a folder of text: `game.toml` (metadata, start, maps, saves), `physics.toml` (the kid
profile), `rooms/*.toml`, `objects/*.toml`, `scripts/*.rhai`, `sprites/`, `backgrounds/`,
`sounds/`, `music/`, `art/`, and `tests/` (replays and proofs, never shipped). `.iwbz` is the
zipped form (`format::iwbz`). Loading is pure (`PackageFiles` in memory to `GameDef` plus
diagnostics); the same code runs native, in wasm and on the server. Two hashes: `gameplay_hash`
(boards key on it) and `content_hash` (downloads). Reference: `docs/format/README.md`; the schemas
in `docs/format/schema/` are generated (`cargo xtask regen`).

## Client (`crates/client`)

**Start.** `lib.rs` lists the feature modules once; each module owns its CLI flags and its Bevy
plugin through a `Registration` (`registration.rs`). `view::run` builds the app: Bevy
`DefaultPlugins`, `render_fix` (DX12 sprite shader patch; MSAA off on every camera), then every
module's plugin. `cargo run -p iwbtg-client -- --mute <package or .iwbz>`; with no argument it
opens the main menu on the folder beside the executable.

Developer mode is one value resolved once at start (#1204): `--dev` / `--no-dev` first, then
`[developer] enabled` in the settings file, then the `dev` feature (`cargo xtask live`). Only
that value gates the F3 overlay and the Bevy Remote Protocol; there is no executable-path,
file-name or working-folder check, so a copied or renamed build behaves the same. `--overlay`
still forces the F3 panel for one run.

**Screens.** `AppScreen` state: `Select` (game select, Time Attack's or Classic's by `ui::mode::Mode`), `Menu`,
`Browse` (the catalog, m5 C15, #50), `Run`; `RunScreen` sub-state: `Loading`, `Playing`,
`Paused`, `Results`, `Session`, `Error`.
Settings, the mod and practice sheets, the updater dialog, the first-launch notice and the replay
viewer are overlays.

**Running the sim.** `view.rs` keeps the `Sim` as a non-Send resource and steps it in
`FixedUpdate` at the room speed. `input.rs` turns keys, pads and the mouse into one `InputFrame`
per tick; the frame also carries the raw keys and the mouse, which a package's own menus read
(#1954), while client keys such as quick retry set no action. `bindings.rs` maps the actions.
Each visible
instance is a Bevy sprite placed from the sim; sprites are decoded from the package in memory (no
`AssetServer`). Frames can blend between the last two ticks when `[display] interpolate` (or
`--interpolate` for one run) is on; it is off by default because the originals draw every step, and
it changes the picture only, never the sim. Runs are recorded as `.iwbr` replays.
`livesplit.rs` (`--livesplit`, off by default, `--livesplit-addr`) auto-splits a run into
LiveSplit's TCP server: the `[timing]` start sends `starttimer`, each stage and the clear send
`split`, and a new attempt sends `reset`; a worker thread does the socket I/O.

**Ghost.** `ghost/` re-simulates a stored replay beside the live run (m5 I1/D9, #64) and draws its
kid white at 45%, with a short trail, a name tag, an edge tag when it is in another room, and a
card in the left HUD column (`hud/ghost_card.rs`). The ghost `Sim` is `!Send` like the live one,
built from the run's already-prepared scripts, and steps after `view::tick` until its
`world().tick` reaches the live tick; a retry resets it to tick 0. It is drawn only: its output is
never drained into audio, stats, the HUD or the recorder, so the run stays ranked. *Your PB*
reads the board's first run (`stats::Book`) from the data area; *Board #1* reads the cached online
replay (`source::cache_name`) and needs the online module (#59; Off on the web).

**Results heatmap.** `results/room.rs` draws one picture per room the heatmap shows: the room
colour, background layers, tiles and its visible instances, through a camera of its own. The
instances come from `view::RoomStills`, each room as it was after its first tick in the run
(#757), so the ones its creation code or an object's Create/Room Start spawned are in it; a room
with no snapshot (the `results.*` preview sample) falls back to the instances its file places. A
snapshot is a render-only read of the sim's world; it does not touch the run or its replay.

**UI kit.** `ui/`: tokens, bundled fonts (no system fonts), the sheared-shape and backdrop
shaders, and widgets on Bevy's headless widgets and `bevy_input_focus` (ADR 0003). The approved
mockups are `docs/design/mockups/m5/`; m4 covers what m5 does not redraw.

**Bug reports.** The script error card's **Report to the porter** (`report/`, native only) opens a
confirmation over the frozen game and, on **Send**, posts the note, the last 256 KiB of
`logs/client.log` and the newest replay to `POST /reports`. `logging.rs` appends the client's log
records to `logs/client.log` in the data area, rotating to `client.log.1` at 1 MiB; the replay is
flushed first, because a halted run would otherwise be written only on a retry or exit. The server
base URL is `IWBTG_SERVER`, else `http://127.0.0.1:8080`.

**Storage.** `storage.rs`: config and data files natively, `localStorage` on the web. Settings,
saves (the template's three numbered slots per game), stats, replays, collections and imported
packages each have their own file.

A signed-in library client keeps a Classic save on the account through
`GET`/`PUT`/`DELETE /saves/{package_id}`: it pulls before the game's own menu reads
`saves/<game id>.save`, and syncs on leaving the run. `saves/sync.json` records the SHA-256 the
two sides shared at the last sync; a conflict uploads the local save and keeps the remote bytes at
`saves/<id>.save.conflict`, never overwriting the local save. The client half waits on its
sign-in (#59); the routes are in the server today (#61).

**Catalog and downloads.** `catalog.rs` reads `GET /catalog.json` from `--catalog <URL>` (and
keeps the last read under the data store's `catalog/` for an offline start). Browse lists every
entry; its button downloads the package into `library/<id>.iwbz` one at a time, resuming a
`library/<id>.iwbz.part` with a `Range` request, checking the finished file's SHA-256 against
`content_hash`, and renaming it into place only then. A bad hash deletes the part and installs
nothing. A newer catalog `version` offers Update and replaces the installed file; the browser
shell keeps packages in Cache Storage (`catalog-files/`) and hands them to
`package::from_iwbz_bytes`, with its UI hookup left to #1127. The signed removal list beside the
catalog (`GET /removals.json`) is verified with the client's embedded public key before any
library copy is deleted; until the production key ships, the client embeds none and fails closed
(404, 503, a bad signature or being offline deletes nothing).

The settings file is written once per edit, never per frame: a change updates memory
(`settings::set_memory`), and the file is written when a slider is released, after 250 ms without a
change, on close and on exit (`settings::flush`). `settings::update` writes at once for keys and
flags outside the settings screen (F9/F11, Ctrl+UI scale, the pause menu's Options). A release-build
profile of the change frame, headless, Windows 11, 2026-12-03 (idle frame 0.8 ms; `cargo test
--release -p iwbtg-client --lib profile_settings_changes -- --ignored --nocapture`): Display +1 ms,
Ratio +0.6, Window size +1.5 plus the whole-UI relayout the resize forces on the next frame (+40 to
+60), Frame limit +1, Integer scale +0.5, Backdrop blur +0.6, UI scale +0.5 in the overlay and +6 to
+9 for the HUD's panel rebuild, volumes +0.2 outside a run. The window mode and size calls reach
the OS, and the blur reaches the GPU, after this frame; the walk over playing voices that the
volumes do in a run is not in these numbers.

**Web.** `web.rs` fetches a `.iwbz` named in the page URL and runs the same app;
`crates/client/web/` holds the page, the size budget check and the headless smoke test.

## Server (`crates/server`)

axum + SQLite (WAL, migrations in `crates/server/migrations/`). Routes: accounts (username and
password; the native client signs in with `POST /auth/login` or the device-code flow and keeps
the refresh token in the OS keyring; Argon2id, sessions with sign-out and expiry cleanup, CSRF,
rate limits, password reset by mail), Google and Discord sign-in for the website only
(`GET /auth/oidc/{provider}`, its `.../callback`, `.../name` and `.../password`; authorization
code + PKCE, `state` and `nonce`; a first sign-in picks a player name and may set a client
password; absent client credentials answer 404), `GET /catalog.json` and
`GET /files/<sha256>` (packages from `IWBTG_CATALOG_DIR`, written by `iwbtg pkg publish`),
`POST /submissions` (replay intake into a verify queue), `GET /replays/{id}`,
`GET`/`PUT`/`DELETE /saves/{package_id}` (cloud saves for Classic: one opaque save per account
and package, 64 KiB cap, 404 for a package the account has none for, an idempotent delete),
`GET /u/{username}` (a public, read-only Time Attack profile: name, join date, games and maps
cleared, each board's PB and deaths; deleted accounts are 404), `GET /removals.json`, creator
claims (`GET`/`POST /games/{id}/claim`, `GET /creator`, and the approved claimant's
`POST /creator/{id}` page edit, `.../approve-version` and `.../takedown`; a moderator decides on
the admin listener and `/catalog.json` overlays `description` and `reuse_locked` without writing
the catalog file), the public `GET /privacy` page, the signed-in `GET /account`,
`GET /account/export` (a JSON attachment, `Cache-Control: no-store`, the caller's account,
identities, sessions and run metadata but no replay bytes, password hash or session token) and
`POST /account/delete` (CSRF-protected soft delete), a Tailnet-only admin queue with TOTP, and the ranked reads
`GET /boards/{package_id}/{map_id}` (`sort=time|deaths`, one board per mod set and gameplay
hash, the current one or a legacy one) and `GET /boards/{package_id}/{map_id}/versions`. `POST /reports` takes an anonymous in-client bug
report (JSON: the player's note, the last 256 KiB of the client log and the newest replay, both
lowercase hex; 4 MiB body cap, 5 per address per hour), stores them in `reports` and opens one
public issue in `nugamus/iwbtg-collection` with the `triage` label through `IWBTG_GITHUB_TOKEN`
(fine-grained, Issues read/write only, in `/srv/iwbtg/server.env`). The attachments stay on the
server; GitHub failing answers `502` and keeps the row, a missing token answers `503` and stores
nothing. A submitted replay is verified
by `iwbtg-server verify` children (at most two at once, cleared environment, rlimits, timeout),
never in the server process. A password needs 15 characters, or 8-14 when it is not in the
committed breach list; 15 or more skips the check. A ranked online run's RNG seed comes from the
server, not the client: the server issues it signed, single-use and bound to the account, the map
and the time. A run carrying the client's own seed (an offline run) is held pending for review
instead of ranking at once, and seed reuse is flagged only within one player's runs (#164, #790).
Deletion sets `accounts.deleted_at`, clears the email address and removes the account's sessions,
admin sessions, password, identities and reset rows; the account row and its runs stay, so the
username remains reserved (nobody can pose as the former player), the boards keep the submitted
runs and their replays, and the freed address can register again (migration `0005`).
Deployment: `crates/server/deploy/` (Docker, compose,
Cloudflare Tunnel). Not built yet: server-issued ranked seeds; the client's other networking
beyond the updater and bug reports.

### Removal list

A creator asks for a takedown through `GET /takedown`, which states the process and, when the
deployment sets `IWBTG_TAKEDOWN_CONTACT`, shows it as a `mailto:` link (without the variable the
link is left out; the address never enters this repository). `removals.json` at the repository
root is the one unsigned source, in `UnsignedList`'s shape (`version`, `key_id`, `generated_at`,
`removals`). The owner signs it with `iwbtg removals sign --key <600 key file> --in <unsigned>
--out <catalog-dir>/removals.json`; the client embeds the matching public key and the signing key
never reaches the server. The server serves the published bytes unchanged at
`GET /removals.json` (404 no list, 503 a broken publish), drops listed ids from
`GET /catalog.json`, and answers 404 for a `/files/<hash>` whose catalog entry belongs to a listed
id. `iwbtg pkg publish` refuses a listed id and writes nothing, and the release and nightly zips
leave listed packages out. A client verifies the list with `format::removal::verify` (and the
key id it embeds) before deleting `library/<id>.iwbz`; a bad signature, an unknown `key_id`, a
404, a 503 or being offline deletes nothing and keeps the last verified list. Saves and replays
are never touched.

### Port lifecycle

Every game has at most one server-owned status, `beta`, `ranked` or `loved`
(`port_status` in `/catalog.json`). It is never package data: `iwbtg pkg publish` writes only the
package half, and the server joins its half (status and the `fidelity` proof: `state`,
`trace_cases`, `verified_clears`, `checked_at`) into the answer by game `id` at request time. The
file on disk is never written, so a republish cannot erase them, and a game with no row has
neither field (absent is unknown). A moderator sets the status on the admin listener
(`POST /status/{package_id}`, TOTP-gated); the account and time are recorded with it.

When a catalog package declares an engine revision above the game's last SAFE revision, a
startup scan re-runs every stored verified run of that game against the new revision. The
simulation runs in an `iwbtg-server upgrade` child (the same isolation as replay verification)
and stores one `upgrade_verdicts` row: `safe` (at least one verified run, all reproduced) marks
the revision tested, `not-safe` records every differing run and field, `unproven` means there is
no verified run, and `failed` (a child that crashed or timed out) retries on the next scan. Only
SAFE advances the game's revision; a NOT SAFE report is listed in the admin queue and mailed to
the admin accounts until creator claims (#74). The trigger is inert while only `engine_rev` 0
exists. Board carry-over is #930; the rest of the server half of the catalog is #1632.

## CLI (`iwbtg`)

`pkg check|fmt|collider bake|preview|upgrade|pack|publish`, `trace run|diff|check|sweep|import`, `feel run|sweep`,
`replay run|verify|recheck|dump`, `profile` (script cost per tick), `determinism report`,
`script api-docs`, `assets index` (the content-hash asset index and its tags,
[docs/format/assets.md](format/assets.md#tags)), `removals sign`, `dev-mode` (the resolved
developer mode and its source; the same `--dev` / `--no-dev` flags). `iwbtg <command> --help`
documents each.

## Testing

| Layer | Command | What it proves |
|---|---|---|
| 1 sim | `cargo xtask test sim` | units, properties, determinism, golden corpus, script conformance (every crate but the client) |
| 2 replay | `cargo xtask test replay`, `cargo xtask fidelity` | recorded inputs through the sim match traces of the original games (`$IWBTG_RESEARCH/traces`) and the feel contracts hold, and every committed full-clear replay in `$IWBTG_GAMES` still reaches its clear on the same tick (`replay recheck`); fails loudly without the research checkout. `fidelity` runs the same trace cases on the hand-worked `$IWBTG_GAMES` ports, with the converter output covering ids that have no port (`crates/tools/port-fidelity-baseline.txt`) |
| 3 ui | `cargo xtask test ui` | the client's tests and the `crates/client/uitest/*.toml` scenarios on real screens, headless |
| 4 shots | `cargo xtask test shots` | every UI scene rendered offscreen in one process and compared with goldens (`linux` lane nightly on lavapipe) |
| 5 live | `cargo xtask live` | a client built with the `dev` feature (developer mode on by default; `--no-dev` turns it off) with the Bevy Remote Protocol on :15702 for agents (`bevy_brp` MCP) |
| 6 wasm | `cargo xtask test wasm` | the browser build loads in headless Chrome and reproduces the native gameplay hash |

CI (`.github/workflows/ci.yml`): PRs run layers 1 and 3 on Linux plus the sim dependency bans;
cross-target determinism, Windows, wasm and the web build run on main and on PRs that touch the
sim, the format or the toolchain. Nightly: release builds and layer 4. Weekly: fuzzing
(`crates/format/fuzz`: the `.iwbz` and replay parsers).

## Repositories

- `client` (this one, public): code, the format reference, test fixtures. No game.
- `research` (private): specs of the originals, traces, the converter, the download and
  VirusTotal gate. Original games run only through its gate.
- `games` (private): the ported packages, each as source plus a committed `.iwbz`.
