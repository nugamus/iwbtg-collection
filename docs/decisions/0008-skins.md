# 0008: Skins

Status: open. The owner fixed the ranked rule on 2026-12-03 (#82); it is marked **owner** below.

- **owner** Skins play in every mode, ranked included. A skin is cosmetic: it never changes the
  hitbox, the sim, `gameplay_hash` or a stored replay. A replay stores no skin.
- A skin replaces a game's **sprite images**, by sprite id. It supplies pixels only: the game's
  sprite sidecars stay authoritative for the frame grid, origin and collision masks, and a
  replacement whose grid does not fit is refused. UI, backgrounds, tilesets, audio and scripts
  are out of scope for the first version.
- A skin names one package (`game = "<package id>"`) and applies only while that package is
  loaded, and only to its own sprite ids (not bundled engine sprites). A game update that drops a
  sprite or changes its grid skips that replacement with a warning; the rest of the skin still
  applies.
- **The overlay happens after load, in the client's decoded images.** The skin never enters
  `PackageFiles`, `GameDef` or the sim. That is what makes the ranked rule hold by construction
  rather than by a check.
- **Container `.iwsk`**: a zip of `skin.toml` (`format`, `id`, `name`, `author`, `game`),
  `sprites/<id>.png` and optional `CREDITS.md`, read and written by the `.iwbz` code with the same
  limits and path checks but a skin entry list. `iwbtg skin check|pack|unpack`; the format is
  `docs/format/skins.md`.
- **Creator lock**: `skins_allowed = bool` in `game.toml`, default `true`, a cosmetic key outside
  `gameplay_hash`. `false` refuses every skin for that game in the client and in `iwbtg skin
  check`. It is additive before the format freeze ([v1](../format/v1.md#the-freeze-point)) and is
  not a security boundary: a third-party client can always draw what it likes.
- **Local storage and pick**: `<data>/skins/<id>.iwsk` beside `library/`; the settings hold one
  skin id per game with Off as the default, and game select's options sheet lists the compatible
  skins. The browser uses its own store.
- **Hosting**: the home server publishes `skins.json` beside `catalog.json` and the files as
  `files/<sha256>.iwsk`, content-addressed and cached like games. Publishing is
  `iwbtg skin publish`; upload and moderation stay with community uploads (#86, #799, #800), and a
  skin leaves the index when its entry is removed. The signed removal list covers games (#68);
  extending it to skins is part of moderation.
- Skins are separate from packages: never inside an `.iwbz`, never in `[[third_party]]`, never
  uploaded with a game.

The split: #2049 (format), #2050 (client), #2051 (server).
