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

The original is a 12-screen needle with a save-slot menu before the first screen, then an ending
room. The reachable boot chain is `init` (rInit) → `title` (rTitle) → `menu` (rMenu, which holds
the save-slot select) → `room_1`. The difficulty-select room `select_stage` (rSelectStage) exists
in the room list but is unreachable in ordinary play: nothing requests it, and the slot menu's new
game always sets `difficulty = 0` (Medium) and warps straight to `room_1` (research#324; spec
RTN-007..RTN-009). `start_room` stays `title` so Classic opens the game as made; Time Attack
overrides the start with `[stripped].start`.

## Open

Questions only the user can answer. Each carries the default the lead took from the original's
data; a `revisit` default is cheap to change, and the Time Attack (games#47) and Classic
(games#48) work proceeds on it. Answers go to games#1.

- **Q: What does Time Attack cut, and where does a ranked run start?**
  Context: `menu` holds `@menu_select` (the engine template's save-slot select, research#306);
  its Jump on an empty slot sets `difficulty = 0` and warps to `global.Game_Start_Room` (`room_1`),
  and it never starts over an occupied slot. `select_stage` is the difficulty-select room, but it
  is unreachable in ordinary play: no room, object or script requests `room_goto(rSelectStage)` or
  warps there (research#324; spec RTN-007..RTN-009). `room_1`'s `kid_start` is at (32, 544), so the
  kid spawns at (49, 567).
  Options: (a) ranked start in `room_1` at its `kid_start`, with `title`, `menu` and
  `select_stage` cut and their globals set in `[stripped].start`; (b) keep the game's title and
  menus in Time Attack; (c) start in `select_stage`.
  Default: (a), confirmed by the spec (research#324, RTN-057..RTN-059). `[stripped].start = { room
  = "room_1", globals = { difficulty = 0, savenum = 0 } }`; the boot room stays (`@init` and
  `@world_2`, which sets room speed 50, A1-090), and the three menu rooms are left out of the
  chain. `select_stage` is cut too even though no path reaches it, so a stray room change cannot
  land in the dead template room. The ranked timer starts on the first input (`docs/product.md`).

- **Q: Where does the ranked run end?**
  Context: the play chain is `room_1` … `room_12`, each ending in an `@warp_2` to the next room;
  `room_12`'s warp at (464,32) goes to `room_13` (spec RTN-034, RTN-059). `room_13` holds `@obj_1`
  (sprite `creator`, "By NineightA") and `@obj_2` (sprite `tfp`, "Thanks for playing!"), 21 blocks,
  a save point and a `kid_start`. The two objects' only behaviour is a sine bob (`y = ystart +
  32·sin(yy)`); they set no flag, play no sound and change no room, and no object anywhere in the
  game sets `global.clear` (RTN-033..RTN-037). The room is presentation only, so the run ends on
  the first tick whose room is `room_13` and at no other tick or condition (RTN-038, RTN-040).
  Options: (a) map a room_13 clear moment to `game_clear` and end at that tick; (b) end on entering
  `room_13` (`enter_room`).
  Default: (b), confirmed by the spec: `end = { trigger = "enter_room", room = "room_13" }`. A
  `game_clear` would be a fabrication (there is no original clear object). The room's save point
  and the player's continued movement after entry do not change the latched end (RTN-039,
  RTN-040). The ending shown after the clear is not timed.

- **Q: Which difficulties and categories become maps?**
  Context: the difficulty select (`select_stage`) offers four new-game touches, `Medium` (`dif` 0),
  `Hard` (1), `Very Hard` (2) and `Impossible` (3), plus `LoadGame` (4). But `select_stage` is
  unreachable in ordinary play, and the slot menu's new game always sets `difficulty = 0`, so a
  fresh game is Medium only (research#324; RTN-007..RTN-009, RTN-058). Hard, Very Hard and
  Impossible are reachable only by loading a save that already stores that difficulty, or by
  entering `select_stage` from the editor; they are not the original's new game. The engine reads
  the difficulty in two places: save points destroy themselves above difficulty 1, so only Medium
  and Hard have saves (A1-062, `save.min_difficulty_removed`), and the kid's bow survives only on
  Medium (A1-089). There are no items, bosses or alternate endings, so there is no 100%/True
  Ending category.
  Options: (a) four maps, `medium`, `hard`, `very_hard` and `impossible`, as the difficulty select
  lists (but three of them are not reachable new games); (b) two maps by checkpoint rule,
  `with_saves` and `no_saves`; (c) one Medium map.
  Default: (c), confirmed by the spec: one map, id `medium`, name "Medium", `difficulty =
  "Medium"`, `category = "Any%"`, at the only difficulty the original can start (RTN-058). A
  board for Hard, Very Hard or Impossible would be a client-set map that seeds `difficulty`
  directly, not this game's map, so none is declared. `LoadGame` is not a map: it is Classic's
  Continue. Map names use the original's names, with the leading spaces in the original's
  `"  Hard"` normalized away.

- **Q: How are cutscenes and dialogue handled?**
  Context: no room on the play path has text, signs or dialogue; no placed object uses the four
  `timelinemiku*` timelines (they are not converted). The only non-play sequence is the room_13
  ending: two sine-bobbing images ("By NineightA" and "Thanks for playing!"), with no text wait,
  sign or timeline (RTN-035, RTN-036).
  Options: (a) no `[stripped.cutscenes]` or `[stripped.dialogues]`; the ending is outside the
  timed run because the run ends on entering `room_13`; (b) freeze the timer while the ending
  plays; (c) time the ending.
  Default: (a), confirmed by the spec: the room has no wait, so neither table is declared and the
  run's end is the room entry (RTN-038).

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
  only on Medium and Hard; the slot menu never starts a game over an occupied slot (it loads it),
  so a ranked run starts on a slot the menu does not use: `savenum = 0`. The kid's Create checks
  for a `save<slot>` file: with none it zeroes `death`/`time` and writes the first save at the
  spawn, and with one it keeps the counters (RTN-010, RTN-057). A stale `save0` therefore leaves
  the previous run's counters in place and R reloads it (A1-067–A1-070), so any `save0` must be
  gone before the first play tick (RTN-057). R reloads the save; Time Attack's contract already
  says Retry from save, quick-retry and auto-retry work.
  Options: (a) every ranked run starts a new game on a dedicated slot (`savenum = 0`) with any
  `save0` deleted first, saves work inside the run, and the slot is discarded when the run ends;
  (b) no saves in ranked (R always restarts the run); (c) one persistent slot shared with Classic.
  Default: (a): it keeps the original's checkpoints (and their absence on Very Hard and
  Impossible) without leaking progress between runs. A ranked run never reads the client's save
  file and the sim's new game drops its slot, so no stale `save0` reaches the run; Classic keeps
  its own slots and the shelf only reads them.

- **Q: Which of the original's global keys stay game input?**
  Context: the original binds R = reload the save, Q = suicide, P = the "Paused" message,
  F2 = full restart to the title, and Esc/Alt+F4 = quit (A1-014, A1-071). The collection makes
  Esc/Start the client pause and keeps the game's own P-key pause as game input
  (`docs/product.md`, Pause).
  Options: (a) keep R, Q and P as game input and make Esc, F2 and F4 client keys (pause,
  quit/Back to the shelf); (b) also keep F2 as a game key in Classic.
  Default (revisit): (a).
