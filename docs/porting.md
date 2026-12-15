# Porting a game

A port rebuilds one fangame in the package format, so the client plays it on its own engine
without running the original. This page is for whoever does that work. Agents also have the
`port-game` skill in the games repository, which holds the exact commands.

## What a port is

- **Faithful to the original.** The research repository's specs (`games/<slug>/spec.md`) and
  recorded traces (`traces/<slug>/`) are the reference. A difference a player can feel (position,
  death, timing, RNG on a played path, input response) is a bug. A deliberate deviation is written
  in the game's `PORT.md`.
- **Rebuilt, not wrapped.** The client never runs the original. Similar objects become one
  built-in with parameters; only behaviour the built-ins cannot express becomes a script.
- **The game's quirks stay in its package**: data, the physics profile or scripts, never shared
  engine code ([ADR 0004](decisions/0004-extension-model.md)). A mechanic that three or more games
  share is a candidate for a new built-in (open a client issue).

## Two modes

- **Classic is the whole original as made.** The game's own boot, title, file or save select,
  difficulty select, menus, every room (reachable or not), ending and credits, run by the game's
  own objects in the sim. Saves load and write as in the original. Nothing is cut.
- **Time Attack cuts only what comes before gameplay.** It skips the title and the select
  screens, starts in the first play room with the globals those screens would set, starts the
  timer on the first input and ends at the map's `end` trigger. It never touches saves. It keeps
  everything the original allows during play: secrets, items, shortcuts and detours that only
  waste time. It disables only what ends a run without finishing it or makes its timing unclear;
  a warp back to an earlier stage is disabled unless it leads only to the stage the run goes to
  next. Every port audits its warps first: `PORT.md` lists each warp, teleport, `room_goto`, hub
  exit and warp key with where it leads, when it is available and how Time Attack handles it, so
  no route skips a boss or required content. In a hub game the map's end requires every area. Each difficulty is its own map (board). A long linear game splits every ~10 stages plus
  each boss; other games split per area.

A port is not done until Classic boots the original's own title and plays through to its
ending. If the client cannot yet do something a menu needs, open a client issue and keep the
port open. Never cut the menu or call the port finished.

## Repositories

| Repository | Visibility | Holds |
|---|---|---|
| `iwbtg-collection` (this one) | Public | Client, format, CLI, server, docs. No originals and no game packages; the only game art is the credited UI fruit in `crates/client/assets/ui/`. |
| `iwbtg-collection-games` | Private | One folder per game: `<game>/package/` (source), `<game>/<game>.iwbz` (built, committed), `<game>/PORT.md`. |
| `iwbtg-collection-research` | Private | Specs, traces, the converter and the download gate. The ignored `archive/`, `extracted/` and `db/` hold the originals. |

## Permission and credit

- **Pick the version.** Record the source URL, the creators and the permission status when the
  port opens.
- **Permission is a package field.** `[source].permission` is `granted`, `community-assumed`,
  `pending` or `revoked`, with `permission_date` and `permission_note`. A `revoked` package is
  never loaded, built or served ([game.toml](format/game.md)).
- **Credit the people.** Every `[[creators]]` entry names a person and a role (`author`,
  `co-author`, `music`, `art`, `tester`, `other`).
- **Credit every third-party file.** `[[third_party]]` once per file that is not the creator's or
  ours: `path`, `what`, `owner`, `license` (SPDX id or `unknown`), `status` (`cleared`,
  `to-clear`, `excluded-from-public`). `CREDITS.md` is the human-readable view.
- **Removal on request.** A removed game is deleted from the games repository and added to the
  signed removal list in the same change.

## Package layout

The field rules are in [format v0](format/v0.md); the shape is:

```
<game>/package/
  game.toml                  manifest: source, permission, creators, third_party, maps, start
  physics.toml               the Kid's physics profile
  objects/<id>.toml          presets of built-ins plus scripted objects
  scripts/<id>.rhai          only for behaviour the built-ins cannot express
  rooms/<room>.toml          instances of one room (plus optional .tiles.toml)
  sprites/ backgrounds/ sounds/ music/ fonts/ timelines/ paths/ particles/
  CREDITS.md
  tests/                     never shipped or hashed: replays/, inputs/, trace-map.toml
```

Ids are lowercase snake_case. A package object is `@id`, a built-in is bare (`spike`). An unknown
id is a load error with file, line and column.

## Steps

`iwbtg` means `cargo run -q --release -p iwbtg-tools --` in this checkout.

1. **Download and clear the original** (research): `uv run iwc download --games <id>`, then
   `uv run iwc vt`. The original only runs through `tools/iwc/gate.py` after a clean VirusTotal
   result. Then `uv run iwc engines` and `uv run iwc extract --games <id>`.
2. **Convert** (research): `uv run iwc convert --game <slug>` writes `build/packages/<slug>/` and
   `build/reports/<slug>.md`. Copy the package to `games/<game>/package/` and commit it
   untouched, so later diffs show the hand work. The converter writes no `[collider]` tables;
   run `iwbtg pkg collider bake <game>/package` after the copy to bake them from the sprite art
   (`--check` reports a missing or stale table).
3. **Fix gaps at the source first.** A gap many games share is a converter fix or a new built-in.
   File it instead of hand-patching every package.
4. **Fill the rest**: objects as built-in presets, unique behaviour as scripts
   ([scripts](format/scripts.md), [script API](format/script-api.md)). Port the menus, selects and
   ending for Classic too. Run `iwbtg pkg check <game>/package` after each script. Wire the audio
   as part of this step: name the package's sound ids in `physics.toml` `[sounds]` for the roles
   the original plays (`jump`, `double_jump`, `shoot`, `vine_kick`, `death`; leave `death` out on
   the Kaenbyou engine, whose delayed death sound is separate), and place the `music` built-in in
   every room that loops a track (`track`, `mode = "every_step_if_not_playing"`; `SoundState`
   survives a room change, so one track plays across rooms and restarts only after it stops).
5. **Prove it against the original.** Recordings of the original (the owner plays short pieces in
   the research recorder) become trace cases in `crates/tools/cases/<game>/` and feel contracts in
   `crates/tools/feel/`. `IWBTG_RESEARCH=../research IWBTG_GAMES=../games cargo xtask test replay`
   must stay green, and `IWBTG_RESEARCH=../research IWBTG_GAMES=../games cargo xtask fidelity`
   runs those cases on the port itself. Fix the sim, the package or the converter, never the
   trace. A recorder column the port does not store is named under `[unprobed]` with the reason,
   never dropped silently: the animus `a-ad-nudge` trace records the player's `running` flag, and
   the port picks the run sprite from the action and speed and models a forced run as the room's
   `autorun`, so there is no kid field to probe (#1812).
6. **Record a full clear** in our port (the owner or a tester). `iwbtg replay verify
   <game>/package <replay>` must print `verified`.
7. **Playtest.** The owner plays both modes. Every difference they see is fixed or written in
   `PORT.md`.
8. **Pack and commit**: `iwbtg pkg pack <game>/package -o <game>/<game>.iwbz`, in the same commit
   as the source change.
9. **Tag the assets.** Run `iwbtg assets index <games dir>` to refresh `assets-index.toml`, then
   give every entry the vocabulary tags that describe it ([asset tags](format/assets.md#tags)),
   rerun the command (it keeps `tags`) and commit both. A tag missing from
   `crates/tools/asset-tags.txt` is added there first ([CLI](ARCHITECTURE.md#cli-iwbtg)).

## Text and translation

Only text a player must read is translated: signs, dialogue, menus and quiz questions. Titles,
subtitles, map names, sound names and credits stay as authored. The original text always ships in
the package, so a game plays with no pack.

1. **Extract** the strings the sim emits into `text/en.toml`: every `sign` `text` param, every
   literal passed to a script's `d.text(...)`, and the text boxes of #103 once it lands. Each
   `source` must equal the emitted string byte for byte; the lookup is exact, so a string built at
   run time cannot be translated.
2. **Machine translate** each entry and write a `context` saying where it appears and what it
   means. That context is for the translator and is never shown.
3. **Review** placeholders, line length and whether the text fits its box. Proper nouns, titles
   and subtitles stay untranslated.
4. **Check**: `iwbtg pkg check <game>/package` rejects a duplicate `source`, an empty value and a
   malformed pack with file, line and column.
5. **After an original-text edit**, a stale entry no longer matches its source and falls back to
   the original, so rerun the extractor and refresh the pack. A pack edit moves `content_hash`
   only; `gameplay_hash` and the boards do not change.

The file shape and rules are in [language packs](format/text.md).

## Pull requests

- **Package PR** (games repository): the real output of `pkg check` and `pkg pack` (both hashes),
  the trace and feel results, the verified clear, the `PORT.md` deviations and the playtest
  steps. It waits for the owner's playtest.
- **Client PR** (this repository): only when the port needs a client, format, sim or converter
  change. Keep it separate from the package PR.

## Where to ask

Open an issue: the games repository for package work, this repository for the client, format, sim
or CLI. Report security problems privately (`.github/SECURITY.md`).
