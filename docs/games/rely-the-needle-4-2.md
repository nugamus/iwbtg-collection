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
  Dated default: 2026-11-29 (`revisit` if the user disagrees).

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
  Dated default: 2026-11-29 (`revisit` if the user disagrees).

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
  Dated default: 2026-11-29 (`revisit` if the user disagrees).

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
  Dated default: 2026-11-29 (`revisit` if the user disagrees).

- **Q: Which items are secrets?**
  Context: the package places no collectible. `@delicious_fruit` (the cherry killer) has zero
  instances; there are no item flags, boss flags or alternate exits, and the 12 screens are
  pure needle.
  Options: (a) none; (b) keep anything #45 finds hidden on the route (secrets stay in the game,
  `docs/product.md`).
  Default (revisit): (a) none: nothing is cut and nothing counts as a secret.
  Dated default: 2026-11-29.

- **Q: Which mods apply?**
  Context: the game has no items, bosses, alternate routes or game-specific hook; a mod would
  only change the client's presentation or practice tools.
  Options: (a) the standard client set only (SD/FL/NB ranked; HB/SS/SL/FA practice); (b) a
  game-specific mod.
  Default (revisit): (a).
  Dated default: 2026-11-29.

- **Q: How is the run split into stages?**
  Context: the original is 12 screens (`room_1` … `room_12`) and the ending room (`room_13`);
  every play room has a `kid_start` and an `@warp_2` to the next room, and most have two or
  three save points (the ending room has one).
  Options: (a) one split per room entered: `enter_room` for `room_2` … `room_12` plus
  `room_13` as the "Ending" split (12 stages); (b) one split per group of screens; (c) no splits.
  Default (revisit): (a), so the route line gets 12 named blocks.
  Dated default: 2026-11-29.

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
  Dated default: 2026-11-29 (`revisit` if the user disagrees).

- **Q: Which of the original's global keys stay game input?**
  Context: the original binds R = reload the save, Q = suicide, P = the "Paused" message,
  F2 = full restart to the title, and Esc/Alt+F4 = quit (A1-014, A1-071). The collection makes
  Esc/Start the client pause and keeps the game's own P-key pause as game input
  (`docs/product.md`, Pause).
  Options: (a) keep R, Q and P as game input and make Esc, F2 and F4 client keys (pause,
  quit/Back to the shelf); (b) also keep F2 as a game key in Classic.
  Default (revisit): (a).
  Dated default: 2026-11-29.

## Deviation log

Tiers are the fidelity/feel tiers (`docs/plans/fidelity-tiers.md`). Each entry names its feel
contract when one exists and the evidence behind the choice.

### Kept quirks

- **R respawns at the save file's byte-rounded position, so the Kid falls from the quantized
  height** — Tier F1. Contract `lifecycle/rely_the_needle_save_restart` (a save at 544.3 reloads at
  544 and the Kid falls from there). Evidence: `a1-save-and-restart`, `trick-respawn-valign`, spec
  A1-102. Kept 2026-11-29. Players use the quarter-pixel offset to read where a checkpoint lands;
  the contract allows only what the screen cannot show.
- **Death removes only the Kid; nothing respawns him until R** — Tier F1. Contract
  `lifecycle/rely_the_needle_death_and_respawn`. Evidence: `a1-suicide-restart`, spec A1-061. Kept
  2026-11-29. Hazards, music and the world keep running; the player presses R.
- **The play timer's first second is tick 31, then one every 50 ticks** — Tier F3 (the ranked
  timer counts ticks; the in-game `time` is only the window caption and the save's time bytes).
  Contract: none — `lifecycle/rely_the_needle_reset_f2` pins what a reset clears, not the cadence;
  the cadence is pinned by `t-alarm-2` and spec A1-011/A1-105. Kept 2026-11-29. The Kid's Create
  reads the room file's speed 30 before the world sets 50.
- **The warp destroys the Kid, so every room entry spawns a fresh Kid at the next room's start** —
  Tier F2 (visible: the Kid vanishes at the warp and reappears). Contract: none — every contract
  starts at a `kid_start`; the behaviour is the original's `roomChanger` with no `warpX`/`warpY`.
  Evidence: spec A1-087, RTN-029, ROOM-076. Kept 2026-11-29. It resets the air jump and the fade-in
  alpha at each screen, which players use.
- **A save writes the spot only; speed, `djump` and facing are not saved** — Tier F3 (the respawn
  starts with the Create defaults, which is what the player expects). Contract
  `lifecycle/rely_the_needle_save_restart` asserts the restored position and the Create-default
  `vspeed` 0. Evidence: spec A1-064. Kept 2026-11-29.
- **The bow exists only on Medium and removes itself above difficulty 0** — Tier F2 (visible: the
  bow behind the Kid). Contract: none — only Medium is a map (the difficulties question), so the
  other difficulties are not reachable new games. Evidence: spec A1-089, RTN-009, RTN-058. Kept
  2026-11-29.
- **The title's slot snapshot is taken once, when the title room loads, and never refreshed** —
  Tier F2 (visible in Classic). Contract: none — Classic's menus are games#48 and Time Attack cuts
  them. Evidence: RTN-017, RTN-023, RTN-061. Kept 2026-11-29.

### Fixed bugs

- **The title did nothing on Jump** — Tier F1 (Classic flow). Contract:
  `lifecycle/rely_the_needle_title_advance`. `titleButton` was an inert decor placeholder, so the
  title could not advance (user report, client#1830). It is now a scripted kind whose Step goes to
  `menu` on a Jump press (RTN-016); the `transition(21,30)` fade is visual and not modelled. The
  title room is cut in Time Attack. The script reads the action through the new
  `input.pressed("jump")` API (client#1185). Decided 2026-11-29.
- **The Kid start marker drew over the Kid in every room** — Tier F2 (visible). Contract: none — a
  conversion bug fixed against the original, whose `playerStart` hides itself in Create (spec
  A1-088). The built-in `kid_start` defaults to visible, so `sprplayerstart` (the green "START"
  and a Kid figure) drew at every start. Every `kid_start` instance now sets `visible = false` (14
  rooms, `select_stage` included). Evidence: Time Attack `room_1` screenshots before and after at
  `--window 800x608`; the marker's 174 green pixels in a 16×22 box at the spawn are gone after the
  fix, the same difference as hiding only that instance in an isolated copy. Fixed 2026-11-29. It
  is the same conversion bug kaenbyou's log records.

### Known differences

- **The ranked run ends on entering `room_13`, not at a clear object** — Tier F1 (ranked outcome).
  Contract: none — the end is package data (`[timing].end = enter_room room_13`), and the room's
  two bobbing images are the scripted `@obj_1`/`@obj_2` (`scripts/ending_bob.rhai`). Evidence:
  RTN-033..RTN-040, RTN-068 (no trace enters the room; static data only). Decided 2026-11-29.
  Nothing in the game sets `global.clear`, so a `game_clear` would be a fabrication; the run ends
  on the first tick whose room is `room_13`, and the ending images play outside the timed run.
- **The original's placed `world` controller is the sim's `world` built-in** — Tier F3 (invisible
  except the window caption). Contract: none — `[engine].boot = ["world"]` and `roles.world`. The
  built-in sets room speed 50 in Room Start (A1-090) and runs R/F2, but it does not build the
  window caption (title + difficulty + `SaveData<n>` + `[Esc]:End`, RTN-006, RTN-062) and does not
  create the entry fade (see Open). Evidence: the CR3 load warning drops `@init`/`@world_2`; spec
  A1-090, RTN-006. Decided 2026-11-29. The client HUD owns the title and the timer, so the caption
  is presentation the shell replaces.
- **The save-slot menu and difficulty-select rooms are sprite-only placeholders** — Tier F2
  (visible in Classic). Contract: none — Classic's own menus are games#48; Time Attack cuts the
  three rooms (`[stripped.cut]`). Evidence: `objects/title.toml`, `title_button.toml`,
  `menu_select.toml`, `warp_start.toml`; RTN-014..RTN-032. Decided 2026-11-29. The title's Jump now
  goes to the slot menu (RTN-016, `lifecycle/rely_the_needle_title_advance`); the title logo draws
  but does not bob (`objTitle` Step, RTN-015) and the slot menu has no behaviour, so Classic is not
  a playable mode until #48.
- **Classic's menu labels fall back to a system font** — Tier F2 (visible in Classic). Contract:
  none — the extraction has no Exo glyph data (research#318, RTN-049), so the port substitutes a
  font for "Data1/2/3", "Death:", "Time:", the difficulty words, "No Data", "Clear!!" and the door
  labels. Evidence: RTN-047..RTN-049. Decided 2026-11-29. Ranked draws none of them.
- **`select_stage` ships though no play path reaches it** — Tier F3 (not on a map; Time Attack cuts
  it). Contract: none. It is the original's rSelectStage (RTN-026..RTN-032), kept so the room list
  and the `warp_start`/difficulty data stay loadable for #48; `[stripped.cut]` sends any stray
  change to `room_1`. Evidence: RTN-008, RTN-032. Decided 2026-11-29.
- **The unreachable engine objects are not placed; `damageblock` is dropped and
  `outsideroom_changer` stays as an unplaced decor placeholder** — Tier F3 (invisible: placed in
  no room and named by no live object). Contract: none. Evidence: RTN-055, RTN-056 (census
  classes unreachable/unmapped). Decided 2026-11-29.
- **F2 is a client key, not game input; R, Q and P stay game input** — Tier F2 (the key map is
  visible). Contract: none — the keys question's default; `lifecycle/rely_the_needle_reset_f2`
  pins the engine reset's scope if it is ever passed. Evidence: spec A1-014, A1-071. Decided
  2026-11-29.

### Open

- **Kid sound effects and the background music are not wired** — Impact F2 (audible). The assets
  are in the package (`sounds/*.ogg`, `music/bgm.ogg`) but `physics.toml` has no `[sounds]` roles
  and no room spawns a `music` object, so the port is silent; a probe asserting the jump sound
  passes only with `absent = true`. Contract: none yet. Evidence: RTN-043; spec A1-050, A1-046,
  A1-059. Filed as a client follow-up. Opened 2026-11-29.
- **The play-room entry fade (`objRestartBlack`) is not created** — Impact F2 (visible: the
  original fades from black at each room entry). The script exists (`scripts/restart_black.rhai`)
  and the object is written, but the `world` built-in does not create it and no room spawns it
  (RTN-041, RTN-052). Contract: none yet. Filed as a games follow-up. Opened 2026-11-29.
- **A non-retry restart stops in the engine boot room** — Impact F3 while F2 is a client key (F2
  if the client ever passes F2 to the sim). `game_restart` enters the Boot-role room `init`; the
  original's `@init` Step then goes to the title, but the built-in has no boot advance
  (`lifecycle/rely_the_needle_reset_f2` deliberately leaves the room unasserted). The boot-room
  lifecycle is client#1208. Opened 2026-11-29.
- **No trace covers the 12 screens' routes or the ending room** — Impact F1. The four trace cases
  are `stand` and `djump` on `room_1`, `num-rng-a` on `room_1`'s effect draws and `right` on the
  template room; none walks the needle or enters `room_13` (RTN-068, RTN-069). Evidence needed: a
  full-clear replay (`iwbtg replay verify` expected `verified`) and the user's playtest. Moved to
  the human batch (games#49, parent #1). Opened 2026-11-29.
- **The `room_13` entry tick rests on static data** — Impact F1. No recorder run goes
  `room_12`→`room_13` (RTN-068), so the end tick and the two images' first positions are inferred
  from the room data. Evidence needed: a `room_12`→`room_13` recorder segment. Opened 2026-11-29.
