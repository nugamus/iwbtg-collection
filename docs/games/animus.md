---
id: animus
game_id: 335
order: 15
name: "I wanna be the Animus"
slug: animus
source: https://delicious-fruit.com/game/10550
engine: gm8
status: ported
objects_total: 359
objects_specced: 75
objects_scripted: 284
traces_passing: 1
traces_total: 2
---

# I wanna be the Animus (`animus`)

Port target: games repo issues #64–#70 (parent
[#15](https://github.com/nugamus/iwbtg-collection-games/issues/15)). The package is
`games/animus/`; the clean-room behaviour spec lands in
`research/specs/games/animus/CLONE_SPEC.md` (#66). Progress front-matter is read by
`progress/generate.py`; `null` and `unknown` mean **not measured yet** (#1367).

Every placed instance resolves to a built-in, a preset or one of **15 hand-written scripts**
(plus the A2 built-ins and presets). Strict `pkg check` is clean (99 F3 load warnings, all
format-0 legacy param aliases) and `pkg pack` writes 1141 files. Trace: `tr-mech-04` OK and
`a-ad-nudge` OK, so 2 of 2 (the trace key map and case were fixed: client#1791, client#1813,
research#356). The six
feel contracts in `crates/tools/feel/` are green. Status is `ported`, not Beta: the package PR
stays open until the user's playtest.

## Open

Decisions only the user can make. Each carries the default the lead builds on. `revisit` marks a
default that is cheap to undo (data, display text, a cut) and stays open until the user answers;
an item without it would change boards or content once it ships. The engine facts come from the
family A2 spec (`research/specs/engines/gm8/kid/yuutu-aslant.md`), the engine menu template
(`research/specs/engines/gm8/menus.md`) and the package census (#64); the clear and the menu flow
are confirmed by the clean-room spec in #66 and its follow-up (research#341).

- **Q:** What does Time Attack cut? Context: the game has 32 rooms. Four are the frame: the boot
  room `init` (`@init` hands over to the next room, `@world_2` is the controller), the title
  `title` (one `@title_button`), the slot chooser `menu` (one `@menu_select`; three save slots,
  Jump goes on to `select_stage`), and the difficulty/load chooser `select_stage` (five
  `@warp_start` doors — `dif` 0 "Medium" at (624,80), 4 "LoadGame" at (144,80), 1 `"  Hard"`
  (two leading spaces) at (144,368), 3 "Impossible" at (384,368), 2 "VeryHard" at (624,368); the
  room's `playerStart` at (384,96) spawns the kid at (401,119) — plus 176 `@miniblock` and 12
  `block` forming the room frame). The other 28 rooms are play rooms; 22 of them are the one
  reachable route (Q2). No room on the route is a cutscene or a dialogue scene, and none is
  optional. Options: (a) cut the three menu rooms only, (b) also cut the boot room, (c) also cut
  the unreachable sample rooms (Q10). **Default (`revisit`):** a ranked run starts directly in
  `stage01`; `[stripped.cut] rooms` maps `title`, `menu` and `select_stage` to `stage01`, and the
  UI kinds placed only there (`@menu_select`, `@warp_start`, `@miniblock`) are left out by the
  room cuts; `@title_button` is a Classic-only scripted kind now (ANI-004). The boot room is not a cut: the engine boot creates the `world` controller and
  enters the start room. Everything else stays — all 22 route rooms and every enemy, save point,
  water tile, vine and the boss item.
- **Q:** Where does a ranked run start and end, and what are the stage splits? Context: a new game
  is one of the four `@warp_start` doors: it sets `global.difficulty` to the door's `dif`, deletes
  the chosen slot's save, zeroes that slot's death and time counters, and requests `rStage01` =
  `stage01` (kid_start at 128,544). `@title_button`'s Create resets `global.clear`, `global.music`
  and the eight `global.boss[]` flags to 0, and the game treats unset variables as 0, so
  `difficulty` is the only global a ranked start has to set. The level is one chain of 22 rooms
  with no branch and no optional area before the clear: `stage01` → `room_15` → `room_16` →
  `room_17` → `room_13` → `room_14` → `room_6` → `room_7` → `room_8` →
  `room_9` → `room_10` → `room_1` → `room_2` → `room_3` → `room_4` → `room_5` → `room_11` →
  `room_12` → `room_18` → `room_19` → `room60b` → `ed`. `room60b` has no warp of its own: its boss
  item (visible once the fall object `@ochimus` is gone) sets `global.boss[1]` and creates a warp
  to `ed`, so the item is required. `ed`'s kid_start (1744,480) is on the `@objgameclear`
  (1744,480), so a run entering `ed` clears on its first tick there. The music marks seven areas —
  `stage01` (op), `room_15`–`room_17` (s05), `room_13`–`room_14` (s04), `room_6`–`room_10` (s02),
  `room_1`–`room_5` (s01), `room_11`–`room_12` (s03), `room_18`–`room60b` (s06) — and `ed`'s seven
  warps land on `stage01`, `room_16`, `room_13`, `room_6`, `room_1`, `room_11` and `room_18`, the
  same seven areas (the `room_16` door lands just past the `room_15` fall). **Default
  (`revisit`):** start at `stage01`'s kid_start with `stripped_start.globals = { difficulty =
  <map> }` (every other global the skipped menus would set is already 0); end on the `run_end` the
  `ed` clear raises (Q7); splits when entering `room_15`, `room_13`, `room_6`, `room_1`, `room_11`
  and `room_18` (six splits; the seven areas are these six plus the start in `stage01`), named
  `area_1`–`area_7` ("Area 1"…) until the user names them. The timer starts on the first input, as
  standard.
- **Q:** How are cutscenes and dialogue handled? Context: nothing on the route is a cutscene and
  nothing freezes the kid for a scene. The only text is `@kanban_ed` in `ed` at (1632,480): while a
  kid overlaps it and Up is pressed it opens a modal message, "Press W key to return to this map";
  the `sign` built-in models exactly this object (`mode = "on_up_press"`, and it names ANI's
  `kanbanED` in its doc). Text drawn by the menu rooms is cut with them, and `@objmiku`'s countdown
  text is in an unreachable sample room (Q10). The `ed` helper `@edfrozen` does run: its Create
  arms Alarm 0 for 1 tick (set the kid's frozen flag) and Alarm 1 for 30 ticks (clear it), so
  entering `ed` freezes the kid for 30 ticks (freeze on the first tick in `ed`, unfreeze on tick
  30). It sits off the spawn and the
  clear fires in the entry tick's collision phase, so in a ranked run the freeze is post-clear
  (ANI-038/039). **Default (`revisit`):** no `[stripped] cutscenes` and
  no `dialogues`; `@kanban_ed` becomes the `sign` built-in in both modes and shows the client's
  standard 150-tick text box when read. It sits past the clear cell, so it is not on the ranked
  path.
- **Q:** Which items are secrets? Context: the save stores eight boss flags and eight item flags,
  and the engine has `boss_item`, `secret_item` and `item_viewer` built-ins. Placed in the game are
  two `@bossitem1`: one in `room60b` on the route (its collision sets `global.boss[1]` and creates
  the warp to `ed`, so it is progression, not an optional secret) and one in `roommiku` (an
  unreachable sample, Q10). No `@secretitem1`–`@secretitem8`, `@itemview*` or `@bossitemview*` is
  placed in any room; the two `@bossblock1` instances are in `roommiku`. The bow (`@bow_2`, the
  package's `bow` role) is the cosmetic ribbon: it destroys itself unless the difficulty is 0, and
  shooting is not gated by it — the shoot action always fires up to four bullets. Apart from the
  two `@bossitem1` instances (both `boss[1]`), no placed object sets a boss or item flag.
  **Default (`revisit`):** nothing is a secret; the route's only collectible is the required boss
  item (`boss_index = 1`, watched object `@ochimus`); the bow is decoration; the eight boss and
  eight item slots stay in the save model for Classic fidelity. Secrets stay in both modes
  (product default) and none gates the clear; there is no 100% category (Q6).
- **Q:** Which mods apply? Context: nothing in the game reads a mod-like switch. The only switch is
  `global.music`, the Ctrl+M background-music toggle saved in the slot, and it is audio only. Much
  of the scenery is an object rather than a room background (`@haikeikotei_op` in `stage01`,
  `@haikeikotei1`, `3`, `4` and `6` along the route, `@haikeikotei_ed` in `ed`), so No background
  leaves those visible; it replaces the room's background layers and colour, not objects.
  **Default (`revisit`):** the standard mod set (Sudden Death, Flashlight, No background, Hitboxes,
  Save states, Slow motion, Frame advance), with no game-specific mod and no restriction.
- **Q:** Which difficulties and categories become maps? Context: `select_stage` has four new-game
  doors — Medium (`dif` 0), Hard (1), VeryHard (2) and Impossible (3) — and a LoadGame door (4).
  Difficulty is not cosmetic: the 65 save points on the route (76 in the package) come in three
  bands — the base save exists unless the difficulty is above 2, `savePointHard` unless above 1,
  `savePointMedium` unless above 0 — so Hard, VeryHard and Impossible each remove checkpoints, and
  the bow survives only on Medium. The geometry is identical on all four. The save file stores the
  difficulty and the room caption shows it. The route has no optional area or collectible other
  than the required boss item, so a 100% category would equal Any%; the game's speedrun.com board
  (linked from its delicious-fruit page) lists one category, Any% (checked 2026-11-29). Options:
  (a) one map per difficulty with one Any% each, (b) one map at a fixed difficulty, (c) four maps
  plus a 100% category. **Default (`revisit` until the first public board opens):** (a) four maps —
  ids `medium`, `hard`, `very_hard`, `impossible`, display names as the doors spell them
  ("Medium", "Hard", "VeryHard", "Impossible") — each with `difficulty` set and
  `stripped_start.globals.difficulty` 0–3; `category` is left out (Any%). The first map a plain run
  plays is `medium`, the door with every save point and the bow; the names and order are display
  text and can change. LoadGame is not a map.
- **Q:** What exactly ends a ranked run? Context: `@objgameclear` is placed in `ed` (1744,480, on
  the kid_start cell) and in `roomend` (96,480, on that room's kid_start cell; `roomend` is
  reachable only from the unreachable sample rooms). Both of its collisions (with player and with
  player2) set `global.clear = 1` and call the save routine, which writes the room, the kid's
  position, the difficulty, the gravity flag, the eight boss flags, the clear flag, the eight item
  flags and the music flag. The game does not change room or stop on the clear; the file select
  draws "Clear!!" for a cleared slot. A run reaches `ed` through the `room60b` item's warp and the
  kid spawns on the clear, so the clear normally fires on the first tick in `ed`. Nothing else ends
  a run: there is no timer or boss gate on the route. **Default (`revisit`, settled by #66):** the
  map's `end` is `{ trigger = "run_end" }`; `@objgameclear` becomes the `game_clear` built-in with
  `save_with_position = true` (the original's save stores the room and position), raising
  `run_end` on the touching kid. `roomend`'s copy is used only by a sample map, if one is ever
  added (Q10). Quitting is the client's Quit, not a game event.
- **Q:** What happens to the game's own hard-coded keys? Context: `world` binds W to warp to
  `roomED` from any play room once `global.boss[1]` is set **and `global.death = 0`**, destroying
  the kid so `ed`'s kid_start spawns it on the clear; the `ed` sign tells the player about it. It also binds Esc to end the
  game (the room caption says `[Esc]:end`), F2 to restart, Alt+F4 to end, and Ctrl+M to toggle
  background music (saved in the slot). The client owns Esc (pause) and F2 (engine reset). W can
  only be used after `boss[1]`, which is set in `room60b` immediately before the warp to `ed`, so
  it cannot shorten a ranked run; after a clear it is a way back to the end room. **Default
  (`revisit`):** keep W in both modes as the game's own extra action `extra3` (labelled in
  `[controls]`; the warp itself needs a script-side key read, client#776) and keep Ctrl+M as an
  audio-only game action saved
  with the slot; the client's Esc pause wins in both modes (the original's quit becomes Quit / Back
  to the shelf in the pause menu), and F2 keeps the engine reset meaning (`[engine.reset]`). No
  game key is rebound.
- **Q:** Do ranked runs read or write the game's save files? Context: the game keeps three slot
  files and a separate death/time file. Every death adds to the current slot's counter and
  rewrites the death/time file; every save point and the clear write the slot; R loads it and
  restarts the room (except in `room_17`, which has `no_restart`). Classic needs all of this: its
  file select draws each slot's deaths, time, boss icons and "Clear!!", and Play opens that screen.
  A ranked run has no file select and uses the client's retry. **Default (`revisit`):** Time
  Attack never reads or writes the game's save files — its save points and R work on the sim's own
  state, so a run is deterministic and a ranked clear cannot overwrite a Classic slot; Classic
  reads and writes the files as the original does, in the package's data area, and the client's
  shelf reads them only for progress.
- **Q:** Are the engine's sample rooms part of the game? Context: six rooms are off the route:
  nothing enters `stage02`, `roomboss`, `megaman01` or `sampleroom01`, and the only entrances to
  `roommiku` and `roomend` are from those rooms — `stage02` (the gravity flip, `@obj_ue` ×10 and
  `@obj_sita` ×10) → `roommiku` (an avoidance with `@objmiku` and a 1:25 timer) → `roomend` (a
  second clear); `roomboss` (`@bosstest` + `@boss_hp`) → `roomend`; `megaman01` (the engine's
  Mega Man sample, 947 instances); and `sampleroom01` (a warp back to `stage01`). No placed warp,
  `select_stage` door, script or object names any of them as a destination, so all six are
  unreachable: `roommiku` and `roomend` are entered only from rooms that nothing enters (ANI-026).
  They are the family A2
  engine's sample rooms; the gravity flip, the boss HP bar and the avoidance timer appear only in
  them, and the reachable game is the 22-room chain (Q2). Options: (a) leave them unreachable as in
  the original and add no maps, (b) add them as a bonus map so the content is playable, (c) cut
  them from the package. **Default (`revisit`):** (a) keep them in the package and in Classic's
  room table but not on the ranked path and not as maps — they are the engine's demos, not the
  author's level. If the user wants them playable, add a `samples` map once #66 checks the
  avoidance and boss scripts.

## Deviation log

Every entry names its feel-impact tier, the feel contract it is pinned by (or why none applies),
its evidence (spec claim, trace, or package file) and the date. Tiers: F1 changes what a skilled
player can do; F2 is visible or audible; F3 no player can observe.

### Kept quirks

- **The ranked clear is the `ed` `@objgameclear`, mapped to `game_clear` with
  `save_with_position`** — Tier F1. Contract `lifecycle/animus_clear` (the entry tick sets
  `clear`, saves `ed` at 1761,503 and freezes the Kid for 30 ticks). Evidence: ANI-036, ANI-114,
  ANI-038/145. Kept 2026-11-29. `ed`'s kid_start is on the clear cell, so a run entering `ed`
  clears on its first tick; `roomend`'s copy is dropped as sample-only (ANI-037).
- **The A/D nudge is active at the end of the movement step** — Tier F1. Contract
  `physics/animus_ad_nudge` (D +1, Right+D +4, the jump tick still +1, A airborne nothing).
  Evidence: ANI-137, `a-ad-nudge`, A2-101/110/177. Kept 2026-11-29. The A2 preset leaves it out
  because the other Aslant games lack it; `physics.toml`'s `[events] step` adds `ad_nudge`, as
  `docs/format/examples/kotaro-physics.toml` prescribes, and `[controls]` labels A/D as extra1/2.
- **The route boss is 30 hits with a ~60-tick immune window after each** — Tier F1. Contract
  `collision/animus_boss_gate` (hp 30 → 29, flash 1 for the window, the bar follows hp/30, the
  item stays hidden). Evidence: ANI-047/142. Kept 2026-11-29. `flashobject(10, 6)` is six 10-tick
  toggles, i.e. ~60 ticks; the script uses a single 60-tick timer.
- **A save writes the Kid's spot; R reloads it; a death counts once** — Tier F1. Contracts
  `lifecycle/animus_save_restart` (x 97 saved from 97.0, reload falls from 567) and
  `lifecycle/animus_death_and_respawn` (death 1, GAMEOVER hidden 30 ticks then visible, R
  reloads). Evidence: ANI-092/095/098, A2-083/084/091. Kept 2026-11-29.
- **Four maps, one per difficulty door, with identical geometry** — Tier F1 (ranked config).
  Contract: none — it is `[[maps]]` data, not a sim rule. Evidence: ANI-012/111, the `select_stage`
  doors. Kept 2026-11-29. Only the save bands (`min_difficulty_removed`) and Medium's bow differ.
- **The six sample rooms stay in the package but unreachable** — Tier F3 (not on a map).
  Contract: none — no route enters them. Evidence: ANI-090/119. Kept 2026-11-29. `roommiku` and
  `roomend` are entered only from rooms that nothing enters (ANI-026).

### Fixed bugs

- **The title did nothing on Jump** — Tier F1 (Classic flow). Contract:
  `lifecycle/animus_title_advance`. The port had dropped `@title_button` with the other menu
  objects, so the title could not advance (user report, client#1830). It is back as a scripted
  kind placed at (160, 448) from `A/Rooms/rTitle.xml`; its Step goes to `menu` on a Jump press
  when `global.lite = 0` and zeroes `global.death` (ANI-004). The title room is cut in Time
  Attack. Its Create's slot cache (the `saveExe` pass over the three slots and the same-room
  restart) is still the Classic slot menu's job (#48). The script reads the action through the
  new `input.pressed("jump")` API (client#1185). Decided 2026-11-29.
- **`ochimus` could not run: `this.hp` and `this.flash` were undeclared script variables** —
  Tier F1 (room60b crashed on Create, so the route's last room could not be played). Contract
  `collision/animus_boss_gate`. The object now declares `params = { hp = 30, flash = 0 }`
  (`docs/format/script-api.md`: a script variable must be declared in the package). Evidence:
  before, `feel run` reported `scripts/ochimus.rhai: unknown variable hp ... Create, tick 0`;
  after, the room runs and the HP bar follows. Found in the #67 package and fixed 2026-11-29.
- **The boss flash was 10 ticks; `flashobject(10, 6)` is six toggles, so ~60** — Tier F1 (the
  damage rate). Contract `collision/animus_boss_gate` (hp stays 29 through tick 100 and flash
  clears by tick 120). Evidence: ANI-142. Fixed 2026-11-29.
- **`room_15` and `room_16` ran at walking speed; both force a 3 px/tick run** — Tier F1 (ranked
  times differ). Contract `physics/animus_autorun` (room_15: +3 px a tick with no input and with
  left held; input is unread). The rooms now declare `autorun = 3` and the standard `walk` writes
  it every Step (client#1792). Evidence: ANI-138, A2-101, A2-139. Fixed 2026-11-29.
- **The `a-ad-nudge` trace case was OPEN; it now compares** — Tier F3 (proof, not gameplay). The
  trace key map carries the A/D actions again (client#1791, client#1813) and the case is
  re-imported from the recorder (research#356), so `trace check` is 2 OK / 0 OPEN. Contract
  `physics/animus_ad_nudge` still covers the mechanic. Fixed 2026-11-29.

### Known differences

- **99 format-0 legacy param-alias warnings at load** — Tier F3 (load message, no behaviour).
  Contract: none — `pkg check` output. Evidence: `pkg check` (99 warnings, e.g. `trg`/`v`/`h` on
  the 172 trap movers renamed to `trigger_id`/`vspeed`/`hspeed`). Decided 2026-11-29. The aliases
  move in #1267 at a format major.
- **Classic's menu text falls back to a system font** — Tier F2 (visible in Classic). Contract:
  none — the extraction has no glyph data (research#318). Evidence: ANI-103. Decided 2026-11-29.
  Ranked cuts the title/slot/difficulty screens.
- **The four `object_order` interleave conflicts are unresolved** — Tier F3 (only where two merged
  kinds' events interact in one tick; no trace shows one on the route). Contract: none.
  Evidence: ANI-099/107, `game.toml` OPEN 13. Decided 2026-11-29.
- **Room files say speed 30/60 but the world controller forces 50** — Tier F3 (the tick rate is
  the engine's 50). Contract: none. Evidence: ANI-014/106, `world` built-in. Decided 2026-11-29.

### Open

- **`bossreda` (ochimus's orbiting parts) is not animated** — Tier F1 (the boss's parts follow
  the 3-point closed `bossreda` path). Contract: none — the boss's attacks are untraced
  (ANI-128), so `ochimus` is passive. The 32 route movers (395 placed) now follow their `move *`
  paths at 1 px/tick: `physics/animus_path_mover` asserts a `down_down06` mover over a full
  64-tick lap, from ANI-076's object→path table and the converted paths (research#346). Evidence:
  ANI-076/140/142, ANI-128, research#346. Open 2026-11-29 (boss parts only).
- **W is unwired and `mugenjump`'s key read is approximated** — Tier F1 (the game's own shortcut
  and the infinite-double-jump zone). Contracts: none — the script API lacks a key read, so W
  cannot be bound; `mugenjump` uses the nearest behaviour. Evidence: ANI-050/065, client#776.
  Open 2026-11-29. The W condition (`boss[1]` set **and** `death = 0`) is recorded in
  `[controls]` and the page.
- **The music twin is inert** — Tier F2 (audio: the nine `playMusic` instances that pass
  `sound_stop_all` or a conditional track). Contract: none — the guard is a converter gap.
  Evidence: ANI-100, research#329, client#939. Open 2026-11-29.
- **The route's untraced families keep their static approximation** — Tier F1/F2 (fall/rise
  trigger timings, `block02`'s 60-tick block, the `chin` sets, the `cyusin` orbit, the
  `haikeikotei` parallax). Contracts: none — no recorder run covers them. Evidence: ANI-128,
  games#92. Open 2026-11-29. The scripts follow the event files; a trace would settle feel.
- **The boss's attack alarms and `bossreda` path parts are not spawned; the flash does not blink**
  — Tier F1/F2 (the boss is passive and does not visibly flash). Contract: none beyond
  `collision/animus_boss_gate`'s HP window. Evidence: ANI-140/142/128. Filed client#1793. Open
  2026-11-29.
- **Classic's LoadGame door (`dif = 4`) is not wired** — Tier F1/F2 (Classic Continue). Contract:
  none — Classic's menus are games#48 and the door needs the save read path. Evidence: ANI-143,
  games#69. Open 2026-11-29.
