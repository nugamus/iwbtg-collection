---
id: showdown
game_id: 345
order: 18
name: "I wanna be the Showdown"
slug: showdown
source: https://delicious-fruit.com/game/14697
engine: gm8
status: converted
objects_total: 291
objects_specced: 61
objects_scripted: 230
traces_passing: 20
traces_total: 20
---

# I wanna be the Showdown (`showdown`)

Port target: games repo issue #18. The package is `games/showdown/` (base and census #71); the
clean-room spec is games #73. Progress front-matter is read by `progress/generate.py`. `null` and
`unknown` mean **not measured yet**; filling them is tracked by
[#1367](https://github.com/nugamus/iwbtg-collection/issues/1367). Add the game's open questions and
deviation log below as work reaches it, following the [per-game page template](README.md).

## Open

Questions only the user can answer. Each carries the default the lead took from the original's
data; a `revisit` default is cheap to change (data, display text, a cut) and stays open until the
user answers, while a default that would change boards or content once it ships waits. Engine
facts come from the package and the census (#71); the clean-room spec (#73) pins them. Answers go
to games #18.

- **Q:** What does Time Attack cut? Context: the frame is boot `init` → subtitle/update check
  `sub_title` (Shift) → `title` (Jump) → save-slot `menu` (slots 1–3) → difficulty/load
  `select_stage` (five `@warp_start` doors with `dif` 0 Medium, 1 Hard, 2 Very Hard, 3 Impossible
  and 4 Load) → `stage01`. `sub_title` holds `@update_check_button`, the game's only mouse handler,
  which `execute_shell`s a website URL. A new game deletes `saveN`, zeroes the slot's
  death/time/stage, and warps to `stage01`. The in-game HUD is `@time_set` (with
  `@room_endyou_mode` in the results room); it draws stage/time/death and the difficulty icon,
  increments `global.time[savenum]` once per second, and hides itself in `room_49` and
  `room_end`.
  Options: (a) cut the five menu rooms, the update-check button and the game HUD; start in
  `stage01` with the map's globals; (b) keep the title/menus/select; (c) cut only the title.
  **Default (`revisit`):** (a). Cut `init`, `sub_title`, `title`, `menu`, `select_stage` (mapped to
  `stage01`) and the UI kinds placed only there (`@title_button`, `@menu_select`,
  `@update_check_button`, `@init_settei`, `@warp_start`); the ranked start
  creates the boot/world state and enters `stage01` (`docs/format/game.md`, Stripped mode). Cut the
  game HUD kinds in Time Attack: the client's HUD replaces them. `room_end` is not cut — it is the
  end. All 49 play rooms stay.

- **Q:** Where does a ranked run start and end? Context: a new game warps to `stage01`; its
  `kid_start` is at (224, 480) and its creation code sets `global.stage[savenum] = 1`. `room_1`
  through `room_49` set stage 2 through 50, each with one kid_start and a single exit warp to the
  next room; `room_end` sets stage 51, which the save-slot menu draws as `END`. `global.stage`,
  `global.death` and `global.time` are arrays indexed by `global.savenum` (slots 1–3) and the menu
  reads them per slot; they are progress display, not routing — no script reads `stage` to choose a
  room. Options: (a) start at `stage01`'s kid_start, end on entering `room_end`; (b) start at
  `room_1`; (c) end at the final boss's death.
  **Default (`revisit`):** (a). `[stripped].start = { room = "stage01", globals = { difficulty =
  <map>, savenum = 0 } }`; `end = { trigger = "enter_room", room = "room_end" }`. `savenum = 0`
  is a slot the menu never uses (1–3). The `stage` array stays as progress display only; the
  ranked chain is the linear room chain.

- **Q:** How is the 50-stage route split into stages? Context: the original numbers stage 1
  (`stage01`) through stage 50 (`room_49`), with the menu drawing 51 as `END` (`room_end`). Each
  stage room has its own kid_start and one exit warp; `room_24` is the mid-game boss and `room_49`
  the final boss. Options: (a) one split per stage entered (`room_1` … `room_49`, with `stage01`
  the start and `room_end` the end); (b) splits only at the two bosses and every tenth stage; (c)
  no splits. **Default (`revisit`):** (a), named `Stage 02` … `Stage 50`, so the route line has 50
  blocks like the original's HUD.

- **Q:** How are cutscenes and dialogue handled? Context: no room on the play path has text, signs
  or dialogue; nothing calls `show_message`, and `draw_text` appears only in the HUDs, the menus
  and the results screen (`object903`). The only non-play sequences are the boot/subtitle/title/
  menu/select (cut) and the results `room_end`. The death overlay (`GAMEOVER`/`GAMEOVERNURI`) is a
  visual effect, not a timed scene. The mid-boss whiteout (`object906`) and final-boss whiteout
  (`object916`) are room transitions. Options: (a) no cutscene or dialogue regions; (b) freeze the
  timer during the whiteouts; (c) time the results screen. **Default (`revisit`):** (a). The
  whiteouts count as run time: the original's `@time_set` keeps counting in `room_49` until
  `room_end` destroys it.

- **Q:** Which items are secrets? Context: the save stores `global.item[1..8]` and
  `global.bossitem[1..8]`, but no object writes `global.item`; only two boss flags are written —
  `bossitem[1]` by the `room_24` boss (`obj889`) and `bossitem[2]` by the `room_49` boss
  (`obj908`). The menu's boss-icon drawing is commented out. There is no collectible, no hidden
  room and no alternate exit. Options: (a) no secrets; (b) treat the two boss items as secrets;
  (c) add a 100% category. **Default (`revisit`):** (a) none: the boss items are automatic
  progress markers, not collectibles, and there is no 100% board.

- **Q:** Which mods apply? Context: nothing in the game needs a game-specific mod; the client's
  standard set fits (SD/FL/NB ranked, HB/SS/SL/FA practice). The game's own toggles are game input,
  not mods: B toggles blood (`global.tigakieru`), M toggles music (`global.musicD`); the numeric
  music-select keys are commented out and `jumping2` is stored but never read. Options: (a)
  standard set, no game-specific mod; (b) add one. **Default (`revisit`):** (a). Sudden Death fits
  the no-checkpoint Impossible map; nothing gates on a cutscene or a secret.

- **Q:** Which difficulties and categories become maps? Context: the select doors offer dif 0
  Medium, 1 Hard, 2 Very Hard and 3 Impossible (dif 4 is Load). Difficulty changes checkpoint
  density, not layout: each stage room's creation code auto-saves at its start when `difficulty <
  N`, with N cycling 1, 2, 1, 3 (stage 2 `<1`, stage 3 `<2`, stage 4 `<1`, stage 5 `<3`, …), so
  Medium auto-saves at all 50 stages, Hard at the odd stages from 3 plus stage 50, Very Hard at
  stages 5, 9, …, 49, 50, and Impossible never. The shootable save-point kinds (`save`,
  `@save_point_medium`, `@save_point_hard`, `@save_point_imp`) are placed only in the orphan stage
  rooms (last question), not on the route. There are no items and no alternate ending, so there is no 100%/True Ending category.
  Options: (a) four maps `medium`, `hard`, `very_hard`, `impossible`, one Any% board each; (b) two
  maps `with_saves`/`no_saves`; (c) one map at Medium. **Default (`revisit` until the first public
  board):** (a), matching the product rule that each built-in difficulty is a map and the
  newyear/rely precedent. Load Game (dif 4) is Classic's Continue, not a map. Names are display
  text.

- **Q:** What exactly ends a ranked run? Context: `room_49` is the final stage. The final boss
  `obj908` (health `global.bossHP02`, 15, bar `HPber02`) on death sets `bossitem[2]`, stops the
  room's music and creates `object916`. `object916` fades in over 400 ticks (~8 s) and then
  `room_goto(room_end)`. `room_end` sets stage 51, saves, destroys `@time_set` and the player, and
  shows `object903`'s results (death, time, date). No `game_clear` instance is placed. The
  mid-game boss `room_24` does the same: `obj889` → `object906` → `room_25`. Options: (a) end on
  entering `room_end` (`enter_room`), including the 8 s whiteout the original's timer also counts;
  (b) end on the final boss's death (`run_end` via a `game_clear` created there), excluding the
  whiteout; (c) end when `object916` is created. **Default (`revisit`):** (a) `enter_room
  room_end`, so the final time matches the game's own clock; switch to (b) if the user prefers the
  boss-death tick.

- **Q:** Do saves and checkpoints work inside a ranked run? Context: the original writes `saveN`
  (room, x, y, difficulty, item/boss flags) and keeps death/time/stage per slot in `DeathTime`. R
  (a Key R event) reloads the save in any play room and adds 1 death if a player exists; the kid's
  Create writes the first save at its spawn when the file is missing; the stage rooms auto-save at
  their starts by difficulty (previous question); `loadGame`/`saveExe` re-enter the saved room at
  the saved position. Time Attack's contract already promises Retry from save, quick-retry and
  auto-retry. Options: (a) every ranked run uses a dedicated slot (`savenum = 0`, which the menu
  never uses), the original's auto-saves and R work inside the run, and the slot is discarded at
  the end; (b) no saves in ranked (R restarts the run); (c) share the Classic slots. **Default
  (`revisit`):** (a), which keeps each difficulty's checkpoints (and Impossible's absence of them)
  without leaking progress; Classic keeps slots 1–3 and the shelf only reads them. Known quirk:
  `saveDeathTime` writes only slots 1–3, so slot 0's death/time/stage live in memory for the
  session — fine for a run, not carried across an app restart.

- **Q:** Are `stage010` and `stage02`–`stage06` part of the game? Context: besides `stage01` and
  `room_1`–`room_49`, the package has `stage010`, `stage02`, `stage03`, `stage04`, `stage05` and
  `stage06`, listed between `room_end` and `stage01`. They contain real content: `stage02`,
  `stage03`, `stage04` and `stage010` have a kid_start, blocks and `@save_point_hard`; `stage05` is
  a full spike/water/moving-platform section with four `save` (the built-in save point); `stage06`
  is a DQ01 puzzle (`dq01_player`, `dq01_warp` and the `dq01hidari`/`migi`/`sita`/`ue` walls; the
  paint and enemies are created at runtime). But nothing reaches them: no `warp` target, no
  `room_goto` and no creation code names them, and the route is `stage01` → `room_1` → … →
  `room_49`. The DQ01 puzzle is also broken:
  `dq01_player`'s Step calls `room_goto(rStage999)` and `dq01_warp` calls `room_goto(rStage07)`,
  neither room exists (research#274). Options: (a) unreachable leftovers: keep them in Classic
  (they load if entered) but not in the ranked chain or maps; (b) bonus rooms; (c) part of the
  intended 50 stages. **Default (`revisit`):** (a). Keep them in the package for Classic and
  fidelity; do not map them; #73 records the DQ01 puzzle as unreachable until research#274 is
  resolved.

- **Q:** Which original keys stay game input, and which game-specific systems must the port keep?
  Context: the controls file defaults jump = Shift, shoot = Z, left/right/up/down = arrows, R =
  reload save, P = the game's own pause message (`show_menu`); B toggles blood, M toggles music;
  Esc quits, F2 restarts the whole game to the title, Alt+F4 quits; the numeric music-select keys
  are commented out; there is no skip key. Game-specific systems on the route: the `room_24`
  mid-boss (touch the `obj799` trigger, which creates the `player_gradhiusu` form, the `obj889`
  boss, a parallax background and the `HPber01` bar) and the `room_49` final boss (`obj908` +
  `HPber02`); taru (barrel) sections in `room_33` and `room_38` (`taru_zyou`,
  `taru_zyou_ugoku`, `taru_mawaruyou`); the kid's other forms (`player_dekai`,
  `player_gradhiusu`, `taru_dami_player`, `dami_player_kid`). `@time_set` is the HUD described
  above. The only mouse handler is `@update_check_button` in `sub_title`, which `execute_shell`s a
  website URL. Options: (a) keep R, P, B and M as game input; make Esc, F2 and Alt+F4 client keys
  (pause/quit) as the product says; keep the bosses, taru and forms as gameplay; keep
  `@time_set` in Classic and replace it with the client HUD in Time Attack; never launch a
  browser from the update button; (b) also keep F2 as a game key in Classic; (c) let the update
  button open the site. **Default (`revisit`):** (a). P stays the game's own pause (product: game
  input, part of the run) and the client pause is Esc/Start; the update-check button is not a game
  mechanic and its URL launch is not reproduced.

## Answered

_None yet._
