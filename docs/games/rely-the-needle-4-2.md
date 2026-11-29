---
id: rely-the-needle-4-2
game_id: 322
order: 1
name: "I Wanna Rely The Needle 4.2"
slug: rely-the-needle-4-2
source: https://delicious-fruit.com/game/19483
engine: gm8
status: converted
objects_total: 39
objects_specced: 33
objects_scripted: 6
traces_passing: 4
traces_total: 4
---

# I Wanna Rely The Needle 4.2 (`rely-the-needle-4-2`)

Port target: games repo issue #1. The package is `games/rely_the_needle/`; the behaviour spec is
`research/specs/games/rely-the-needle-4-2/CLONE_SPEC.md` (games#45). Progress front-matter is read
by `progress/generate.py`.

The original is a 12-screen needle with a save-slot menu and a four-difficulty select before the
first screen, then an ending room. The boot chain is `init` (rInit) → `title` (rTitle) → `menu`
(rMenu, which holds the save-slot select) → `select_stage` (rSelectStage, the difficulty select)
→ `room_1`. `start_room` stays `title` so Classic opens the game as made; Time Attack overrides
the start with `[stripped].start`.

## Open

Questions only the user can answer. Each carries the default the lead took from the original's
data; a `revisit` default is cheap to change, and the Time Attack (games#47) and Classic
(games#48) work proceeds on it. Answers go to games#1.

- **Q: What does Time Attack cut, and where does a ranked run start?**
  Context: `menu` holds `@menu_select` (the engine template's save-slot select, research#306)
  and `select_stage` is the difficulty select (109 instances, five `@warp_start` touches with
  `dif` 0–4). A `dif` 0–3 touch sets the difficulty, deletes the save and zeroes the slot's
  counters, then warps to `room_1` (`difficulty_warp`, A1-066); `dif` 4 is Load Game. `room_1`'s
  `kid_start` is at (32, 544).
  Options: (a) ranked start in `room_1` at its `kid_start`, with `title`, `menu` and
  `select_stage` cut and their globals set in `[stripped].start`; (b) keep the game's title and
  menus in Time Attack; (c) start in `select_stage`.
  Default (revisit): (a). `[stripped].start = { room = "room_1", globals = { difficulty = <map>,
  savenum = 0 } }`; the boot room stays (`@init` and `@world_2`, which sets room speed 50,
  A1-090), and the three menu rooms are left out of the chain. The ranked timer starts on the
  first input (`docs/product.md`).

- **Q: Where does the ranked run end?**
  Context: the play chain is `room_1` … `room_12`, each ending in an `@warp_2` to the next room;
  `room_12` warps to `room_13`, the ending room (the original's read-me calls the game 12
  screens). `room_13` holds `@obj_1` (sprite `creator`, 631×107 at (400, 512)), `@obj_2`
  (sprite `tfp`, 478×172 at (400, 128)), 21 blocks and a `kid_start` at (320, 384). The clear is
  the Step/math on those two objects and is not specced yet (games#45; research#306).
  Options: (a) map the room_13 clear moment to `game_clear` and end the run at that tick
  (`end = { trigger = "run_end" }`); (b) end on entering `room_13` (`enter_room`) if #45 shows
  the room is presentation only.
  Default (revisit): (a). #47 maps `game_clear` only once #45 names the object and tick; if #45
  cannot isolate a clear moment, fall back to (b). The ending shown after the clear is not timed.

- **Q: Which difficulties and categories become maps?**
  Context: the difficulty select offers four new-game touches, `Medium` (`dif` 0), `Hard` (1),
  `Very Hard` (2) and `Impossible` (3), plus `LoadGame` (4). The engine reads the difficulty in
  two places: save points destroy themselves above difficulty 1, so only Medium and Hard have
  saves (A1-062, `save.min_difficulty_removed`), and the kid's bow (created by the kid, not
  placed) survives only on Medium (A1-089). There are no items, bosses or alternate endings, so
  there is no 100%/True Ending category.
  Options: (a) four maps, `medium`, `hard`, `very_hard` and `impossible`, one board each, as the
  original offers (Medium/Hard differ only by the cosmetic bow; Very Hard/Impossible play the
  same); (b) two maps by checkpoint rule, `with_saves` (Medium and Hard) and `no_saves` (Very
  Hard and Impossible); (c) one map at Medium.
  Default (revisit): (a) — the product makes each built-in difficulty a map. `LoadGame` is not a
  map: it is Classic's Continue. Map names use the original's names, with the leading spaces in
  the original's `"  Hard"` normalized away.

- **Q: How are cutscenes and dialogue handled?**
  Context: no room on the play path has text, signs or dialogue; no placed object uses the four
  `timelinemiku*` timelines (they are not converted). The only non-play sequence is the room_13
  ending (`@obj_1`/`@obj_2`).
  Options: (a) no `[stripped.cutscenes]` or `[stripped.dialogues]`; the ending is outside the
  timed run because the run ends at the clear; (b) freeze the timer while the ending plays;
  (c) time the ending.
  Default (revisit): (a). If #45 finds a text or credits wait inside the ending and the user
  wants it skippable, it becomes a cutscene or dialogue region then.

- **Q: Which items are secrets?**
  Context: the package places no collectible. `@delicious_fruit` (the cherry killer) has zero
  instances; there are no item flags, boss flags or alternate exits, and the 12 screens are
  pure needle.
  Options: (a) none; (b) keep anything #45 finds hidden on the route (secrets stay in the game,
  `docs/product.md`).
  Default (revisit): (a) none: nothing is cut and nothing counts as a secret.

- **Q: Which mods apply?**
  Context: the game has no items, bosses, alternate routes or game-specific hook; a mod would
  only change the client's presentation or practice tools.
  Options: (a) the standard client set only (SD/FL/NB ranked; HB/SS/SL/FA practice); (b) a
  game-specific mod.
  Default (revisit): (a).

- **Q: How is the run split into stages?**
  Context: the original is 12 screens (`room_1` … `room_12`) and the ending room (`room_13`);
  every play room has a `kid_start` and an `@warp_2` to the next room, and most have two or
  three save points (the ending room has one).
  Options: (a) one split per room entered: `enter_room` for `room_2` … `room_12` plus
  `room_13` as the "Ending" split (12 stages); (b) one split per group of screens; (c) no splits.
  Default (revisit): (a), so the route line gets 12 named blocks.

- **Q: Do saves and checkpoints work inside a ranked run?**
  Context: the original's saves are touch-saves (S or Z on a save point; 26 placed) and exist
  only on Medium and Hard; a new game deletes the save and zeroes the slot's counters
  (`difficulty_warp`, A1-066), the kid's Create writes the first save at its spawn when none
  exists (A1-019), and R reloads the save (A1-067–A1-070). Time Attack's contract already says
  Retry from save, quick-retry and auto-retry work.
  Options: (a) every ranked run starts a new game on a dedicated slot the save-slot menu does
  not use (default `savenum = 0`), saves work inside the run, and the slot is discarded when the
  run ends; (b) no saves in ranked (R always restarts the run); (c) one persistent slot shared
  with Classic.
  Default (revisit): (a): it keeps the original's checkpoints (and their absence on Very Hard
  and Impossible) without leaking progress between runs. Classic keeps its own slots and the
  shelf only reads them.

- **Q: Which of the original's global keys stay game input?**
  Context: the original binds R = reload the save, Q = suicide, P = the "Paused" message,
  F2 = full restart to the title, and Esc/Alt+F4 = quit (A1-014, A1-071). The collection makes
  Esc/Start the client pause and keeps the game's own P-key pause as game input
  (`docs/product.md`, Pause).
  Options: (a) keep R, Q and P as game input and make Esc, F2 and F4 client keys (pause,
  quit/Back to the shelf); (b) also keep F2 as a game key in Classic.
  Default (revisit): (a).
