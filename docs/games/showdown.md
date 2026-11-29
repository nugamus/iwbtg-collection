---
id: showdown
game_id: 345
order: 18
name: "I wanna be the Showdown"
slug: showdown
source: https://delicious-fruit.com/game/14697
engine: gm8
status: converted
objects_total: 283
objects_specced: 124
objects_scripted: 159
traces_passing: 20
traces_total: 20
---

# I wanna be the Showdown (`showdown`)

Port target: games repo issue #18. The package is `games/showdown/` (base and census #71; scripts
and presets #74). The clean-room spec is games #73. Progress front-matter is read by
`progress/generate.py`. `null` and `unknown` mean **not measured yet**; filling them is tracked by
[#1367](https://github.com/nugamus/iwbtg-collection/issues/1367). The package has **108 scripts**
covering 159 objects and 124 preset/built-in objects (283 in all); 20/20 trace cases pass. Status
stays `converted` until the user's playtest approves Beta. Add the game's open questions and
deviation log below as work reaches it, following the [per-game page template](README.md).

## Open

Questions only the user can answer. Each carries the default the lead took from the original's
data; a `revisit` default is cheap to change (data, display text, a cut) and stays open until the
user answers, while a default that would change boards or content once it ships waits. Engine
facts come from the package and the census (#71); the clean-room spec (#73) pins them. Answers go
to games #18.

- **Q:** What does Time Attack cut? Context: the frame is boot `init` → subtitle/update check
  `sub_title` (Shift) → `title` (Jump) → save-slot `menu` (slots 1–3) → difficulty/load
  `select_stage` (five `@warp_start` doors, all at x 584: `dif` 0 Medium at y 400, 1 Hard at 304,
  2 Very Hard at 208, 3 Impossible at 112 and 4 Load at 480, with the `playerStart` at (224,480))
  → `stage01`. `sub_title` holds `@update_check_button`, the game's only mouse handler,
  which `execute_shell`s a website URL. A new game deletes `saveN`, zeroes the slot's
  death/time/stage, and warps to `stage01`. The in-game HUD is `@time_set` (with
  `@room_endyou_mode` in the results room): in play rooms it adds 1 to `global.time[savenum]`
  once a second (alarm 0 re-armed for the room speed) and draws `Stage`/`Time`/`Death` at
  (250,560)/(360,560)/(499,560) in `font5` (colour `565656`, zero-padded) plus the difficulty
  icon at (32,32); it hides itself in `room_49` (drawing `??`) and `room_end`.
  Options: (a) cut the five menu rooms, the update-check button and the game HUD; start in
  `stage01` with the map's globals; (b) keep the title/menus/select; (c) cut only the title.
  **Default (`revisit`, set 2026-11-29):** (a). Cut `init`, `sub_title`, `title`, `menu`, `select_stage` (mapped to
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
  **Default (`revisit`, set 2026-11-29):** (a). `[stripped].start = { room = "stage01", globals = { difficulty =
  <map>, savenum = 0 } }`; `end = { trigger = "enter_room", room = "room_end" }`. `savenum = 0`
  is a slot the menu never uses (1–3). The `stage` array stays as progress display only; the
  ranked chain is the linear room chain.

- **Q:** How is the 50-stage route split into stages? Context: the original numbers stage 1
  (`stage01`) through stage 50 (`room_49`), with the menu drawing 51 as `END` (`room_end`). Each
  stage room has its own kid_start and one exit warp; `room_24` is the mid-game boss and `room_49`
  the final boss. Options: (a) one split per stage entered (`room_1` … `room_49`, with `stage01`
  the start and `room_end` the end); (b) splits only at the two bosses and every tenth stage; (c)
  no splits. **Default (`revisit`, set 2026-11-29):** (a), named `Stage 02` … `Stage 50`, so the route line has 50
  blocks like the original's HUD.

- **Q:** How are cutscenes and dialogue handled? Context: no room on the play path has text, signs
  or dialogue; nothing calls `show_message`, and `draw_text` appears only in the HUDs, the menus
  and the results screen (`object903`). The only non-play sequences are the boot/subtitle/title/
  menu/select (cut) and the results `room_end`. The death overlay (`GAMEOVER`/`GAMEOVERNURI`) is a
  visual effect, not a timed scene. The mid-boss whiteout (`object906`) and final-boss whiteout
  (`object916`) are room transitions. Options: (a) no cutscene or dialogue regions; (b) freeze the
  timer during the whiteouts; (c) time the results screen. **Default (`revisit`, set 2026-11-29):** (a). The
  whiteouts count as run time: the original's `@time_set` keeps counting in `room_49` until
  `room_end` destroys it.

- **Q:** Which items are secrets? Context: the save stores `global.item[1..8]` and
  `global.bossitem[1..8]`, but no object writes `global.item`; only two boss flags are written —
  `bossitem[1]` by the `room_24` boss (`obj889`) and `bossitem[2]` by the `room_49` boss
  (`obj908`). The menu's boss-icon drawing is commented out. There is no collectible, no hidden
  room and no alternate exit. Options: (a) no secrets; (b) treat the two boss items as secrets;
  (c) add a 100% category. **Default (`revisit`, set 2026-11-29):** (a) none: the boss items are automatic
  progress markers, not collectibles, and there is no 100% board.

- **Q:** Which mods apply? Context: nothing in the game needs a game-specific mod; the client's
  standard set fits (SD/FL/NB ranked, HB/SS/SL/FA practice). The game's own toggles are game input,
  not mods: B toggles blood (`global.tigakieru`), M toggles music (`global.musicD`); the numeric
  music-select keys are commented out and `jumping2` is stored but never read. Options: (a)
  standard set, no game-specific mod; (b) add one. **Default (`revisit`, set 2026-11-29):** (a). Sudden Death fits
  the no-checkpoint Impossible map; nothing gates on a cutscene or a secret.

- **Q:** Which difficulties and categories become maps? Context: the select doors offer dif 0
  Medium, 1 Hard, 2 Very Hard and 3 Impossible (dif 4 is Load). Difficulty changes checkpoint
  density, not layout: each stage room's creation code auto-saves at its start when
  `difficulty < N`, with N cycling 1, 2, 1, 3 (stage 2 `<1`, stage 3 `<2`, stage 4 `<1`,
  stage 5 `<3`, …), and `stage01` and `room_49` both `<3`. So Medium (0) auto-saves at every
  stage, Hard (1) wherever N > 1 (stage01, then the stages whose N is 2 or 3 — stage 3, 5, 7, …
  — and stage 50), Very Hard (2) only where N is 3 (stage01, stage 5, 9, …, 49 and stage 50),
  and Impossible (3) never. The shootable save-point kinds (`save`, `@save_point_medium`,
  `@save_point_hard`, `@save_point_imp`) are placed only in the orphan stage
  rooms (last question), not on the route. There are no items and no alternate ending, so there is no 100%/True Ending category.
  Options: (a) four maps `medium`, `hard`, `very_hard`, `impossible`, one Any% board each; (b) two
  maps `with_saves`/`no_saves`; (c) one map at Medium. **Default (`revisit`, set 2026-11-29,
  until the first public board):** (a), matching the product rule that each built-in difficulty is a map and the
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
  whiteout; (c) end when `object916` is created. **Default (`revisit`, set 2026-11-29):** (a) `enter_room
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
  (`revisit`, set 2026-11-29):** (a), which keeps each difficulty's checkpoints (and Impossible's absence of them)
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
  intended 50 stages. **Default (`revisit`, set 2026-11-29):** (a). Keep them in the package for Classic and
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
  button open the site. **Default (`revisit`, set 2026-11-29):** (a). P stays the game's own pause (product: game
  input, part of the run) and the client pause is Esc/Start; the update-check button is not a game
  mechanic and its URL launch is not reproduced.

## Answered

_None yet._

## Deviation log

Entries from the script/preset pass (games#74) and the proof pass (games#77). The census-family
scripts are in `games/showdown/scripts/`, each citing its `SHO-`/`A3-` claim. Where a claim defers
values the spec does not record, the script header says "standard model".

### Kept quirks

- **The trigger bus is a package global array** (`global.trigger`/`reiza`/`idou`), created on
  first use by the scripts that read it, because the original's boot makes it before any room and
  the format has no global-init hook. Tier F3. Contract: none — pinned by the 20/20 trace run.
  Evidence: SHO-069, A3-056. Decided 2026-11-29.

### Fixed bugs

- **The title did nothing on Jump** — Tier F1 (Classic flow). Contract:
  `lifecycle/showdown_title_advance`. `titleButton` was an inert decor placeholder, so the title
  could not advance (user report, client#1830). It is now a scripted kind whose Step goes to
  `menu` on a Jump press (SHO-004); the title room is cut in Time Attack. The script reads the
  action through the new `input.pressed("jump")` API (client#1185). Decided 2026-11-29.
- **DQ01 warp soft-lock** — `dq01_player` calls `room_goto(rStage999)` and `DQ01Warp`
  `room_goto(rStage07)`, and neither room exists (SHO-096, research#274). `dq01_warp` targets
  `room_end` instead, so entering the orphan puzzle cannot soft-lock. Tier F3 (unreachable in
  play). Contract: none. Evidence: SHO-096. Decided 2026-11-29.
- **Final-boss spawn freeze** — the final boss `object908` Alarm 9 sets `player.frozen = true`
  (SHO-041). A3 reads `frozen` as a countdown and clears it on the same Step (A3-017), but the sim
  models it as a flag (`docs/format/builtins/kid.md`), so the Kid stayed frozen forever and the
  `room_49` boss could never be shot. `scripts/final_boss.rhai` now clears the flag on Alarm 10
  two ticks later, so the Kid is blocked for exactly the one tick the original blocks him. Tier
  F1. Contract: `lifecycle/showdown_boss_whiteout_clear` (asserts the tick-1 freeze and that a
  Shoot press afterwards creates a bullet). Evidence: SHO-041, A3-017, client#1796. Decided
  2026-11-29.
- **Room 14's exit (the ranked route break)** — the original exit is a push-block chain, not a
  placed warp: `warpIdouBlock` at (576,480) creates `warpBikkuri` at (224,-300) when a
  `pushBlock` touches it, and the falling warp (vspeed 0.5) sends the Kid to `room_15` on touch
  (SHO-090, SHO-085; games#93, research `d4f62c4`). The port now scripts that chain and keeps the
  push-block requirement; `warpBikkuri` warps with the literal `room_goto("room_15")` that
  SHO-009's `roomTo = room015` gives, not `room_goto_next`. `room_24`'s exit was already the
  mid-boss whiteout's `room_goto(room_25)` (SHO-039), and `room_41`'s `TikakuWarp` already
  carries `roomTo = "room_42"`. `pkg check`'s 10 reach warnings are gone, so the timing chain
  reaches `room_49` and `room_end`. Tier F1 (route). Contract: `physics/showdown_push_block`
  (the push and its stop). Evidence: SHO-009/SHO-024 (updated), SHO-090, SHO-085, games#93.
  Decided 2026-11-29. **Script complete, route Open:** the push follows SHO-085/A3-188 (2 px on
  support, airborne touches push; gravity 1 with the fall capped at 4), and `push_block` now
  counts as `@push_block` so `warpIdouBlock`'s collision fires (the missing class was why the
  script never ran). The lower block still stops at (480,480) beside the solid
  (512,448)/(512,480) pillar (the base `block` is solid; SHO-085), so the exit is reachable
  only by the upper-block puzzle (Open below); games#97.

### Known differences

- **Music track per `playMusic00N`** — the spec records that `playMusic001`–`004` play a guarded
  track (SHO-027, SHO-066) but not which of `bgm0`–`bgm4` each plays; the port maps 001→`bgm1`,
  002→`bgm2`, 003→`bgm3`, 004→`bgm4` as a standard default. Tier F2 (audible). Contract needed:
  an audio check. Evidence needed: the track ids (research#340). Decided 2026-11-29.
  `mode = "every_step_if_not_playing"` and `respects_music_off` are real `music` params
  (`crates/sim/src/builtins/music.rs`, #1391), so the guard itself is not a difference.
- **`@time_set` HUD is not reproduced** — the in-game HUD adds to `global.time[savenum]` and
  draws Stage/Time/Death only in play rooms (SHO-016, SHO-017, SHO-053), but the script API has no
  room getter, so a package script cannot tell a play room from a menu room. `@time_set` loads
  inert; Time Attack uses the client HUD and Classic shows no game HUD. Tier F2 (visible in
  Classic). Contract: none yet (the client HUD is the F2 check in Time Attack; Classic has the
  difference). Evidence: SHO-016, SHO-017. Decided 2026-11-29. The missing API is client#1789
  (parent #776).
- **Player forms are inert** — `player_dekai`, `player_gradhiusu` and `dami_player_kid` need
  input, host file and save/load calls the script API does not expose (client#776) and
  `player_gradhiusu` also a timeline (research#312). They load as `decor`; the `room_24` mid-boss
  trigger therefore keeps the kid controllable instead of replacing him (SHO-039's player destroy
  is not reproduced), so the boss room cannot soft-lock. Tier F1 in the mid-boss and barrel
  sections. Contract: none yet, blocked on client#776 (recorded in Open below). Evidence: SHO-039,
  SHO-087. Decided 2026-11-29.
- **Blocked census families load as inert presets** — the census families the port cannot script
  (the 12 UI objects, the 51 unreachable variants and the families whose events the spec records
  only coarsely) keep their converter kind as a `base = "preset"`/`base = "decor"` object with no
  `script =`, instead of a raw `script =` line pointing at a missing `.rhai`. That keeps every
  placed instance resolving and the package loadable (`pkg check` 0 errors), at the cost of those
  kinds doing nothing. Tier F3 — none is placed on the route or traced. Contract: none — pinned by
  `pkg check` and the 20/20 trace run. The six path launcher kinds (`@object665_path` …
  `@object775_path`) are no longer inert: they follow their captured paths (Open below).
  Evidence: games#74, SHO-063, SHO-092. Decided 2026-11-29.
- **The bosses are not fightable in normal play** — the final boss `object908` is placed at
  (556,308) above a shelf the Kid cannot reach from `room_49`'s floor, and the mid-boss
  `object889` is created at (432,-200); their movement and attack alarms are not in the spec
  (SHO-124, research#340) and the port's scripts leave `step()` empty. The HP, death, whiteout and
  results chain is implemented and pinned by `lifecycle/showdown_boss_whiteout_clear`, which
  reaches the boss from a save-point scaffold. Tier F1 (a ranked run cannot finish until the boss
  patterns land; the route itself is whole now). Contract: `lifecycle/showdown_boss_whiteout_clear`
  (the scaffold start; the reachability itself is Open below). Evidence: SHO-041, SHO-124,
  research#340. Decided 2026-11-29.
- **The remaining `pkg check` warning (1)** — the smooth path `ringo_p01` is loaded but no mover
  follows it, and the sim does not follow smooth paths yet (M8). It is a warning, not a structural
  or script error. Tier F3. Contract: none — pinned by `pkg check`. Evidence: `pkg check`,
  research#312. Decided 2026-11-29. The 10 `room_15`…`room_24` reach warnings are gone with the
  `room_14` exit fix (Fixed bugs above); the 6 `launch = "path"` alias warnings were a client
  false positive, fixed in #1795.
- **Orphan stage rooms stay for Classic only** — `stage010` and `stage02`–`stage06` are listed
  after `room_end`, are entered by nothing, and are kept in the package (Classic can load them)
  but are not on the ranked chain or in any map. `stage06`'s DQ01 puzzle is broken (SHO-096).
  Tier F3 (unreachable). Contract: none. Evidence: SHO-093–SHO-100, games#88, research#274.
  Decided 2026-11-29.
- **Unplaced decoration and effect families** — `mitame01`, `mitameUmu01`, `onParts`/`offParts`,
  `harasu01`, `obj_29`/`obj_30`/`obj_25`, `obj_35`/`obj_36`/`obj_41`, `obj_5`, `obj_6`,
  `obj_8`, `obj_14`, `umuuuuuuuu`, `gurahaikei2`, `gameover2`/`GAMEOVERboss`,
  `GAMEOVERNURI`/`GAMEOVERNURIboss` are standard-model alarm lifetimes that remove themselves
  (SHO-060, SHO-092). Tier F3 — none is placed on the route; pinned by the 20/20 trace run.
  Decided 2026-11-29.
- **Switchable blocks 778/782/783 and 674** — standard model plays the block-change sound and
  removes itself on the kid's touch (SHO-080, SHO-081). Tier F3. Pinned by the 20/20 trace run
  (they are off the traced rooms). Decided 2026-11-29.

### Open

Each Open entry below is a family implemented to the claim plus the captured params and a
standard default; the numbers the claim defers are the blocker (research#340). No entry claims
fidelity. All opened 2026-11-29.

- **Moving killers and hazards (F1, movement timing)** — object880–883
  (`moving_hazard_bullet`, SHO-068), object804/805 (SHO-073), `ugokuRingo` (SHO-070),
  `UgokasuHari*` (SHO-082), `aiuewao` (SHO-065 family), and the killers object893/774/879/890/
  921/922. Standard model: travel by the captured speeds where the room carries them, otherwise
  stand still and reverse on touch. Contract needed. Evidence: research#340.
- **Alarm spawners (F1, room difficulty)** — object852, object833, object831, object832,
  object718/723, object772, object787–790 and object835 (SHO-071, SHO-076, SHO-084, SHO-089).
  Standard model: the spawner arms its alarm and removes itself; the enemy kind it creates is not
  in the spec, so no enemy is created. Contract needed. Evidence: research#340.
- **Switch blocks 704–707 (F2)** — while the trigger flag is set the block is gone (SHO-074).
  Standard model; the exact flag index and timing are deferred. Contract needed. Evidence:
  research#340.
- **Speed zones `speed3`/`speedup01` (F1, kid speed)** — set the kid's `maxSpeed` while he
  touches it (SHO-078). Standard model; the speed value is deferred. Contract needed. Evidence:
  research#340.
- **Barrel sections (F1)** — `TaruZyou`, `TaruZyouUgoku`, `TaruMawaruyou`, `TaruDamiPlayer`
  (SHO-087). Standard model: move/roll by a standard speed; the original's Key Z event cannot be
  scripted (client#776). Contract needed. Evidence: research#340 + client#776.
- **Scripted moving platforms (F1)** — `movingPlatform2`, `movingPlatformCollision`/`2` (SHO-088)
  move by the captured `sokudo` and mark the kid carried (standard model). The engine's built-in
  `movingPlatform` is contracted (`physics/showdown_moving_platform`, from a3-t15-a/t-mot-08-a);
  the scripted variants' full motion is still Open. Contract needed for the variants. Evidence:
  research#340.
- **Proximity warp radius and fade (F1/F2)** — `TikakuWarp` (SHO-067) warps to `roomTo` within
  32 px and fades its alpha with the distance (Create alpha 0). The radius and the exact ramp are
  Inferred, so the port uses a 32 px radius and a linear fade (standard model); room_41's exit
  works. Contract needed for the exact radius/ramp. Evidence: research#340, SHO-067.
- **Warp targets without a captured `roomTo` (F1, route)** — `warpIdou`, `warpIdouC` and
  `sawattarakieruWarp` use `room_goto_next` (SHO-090); `warpBikkuri` now has the literal
  `room_goto("room_15")` from SHO-009. Contract needed. Evidence: research#340.
- **Boss attack patterns and HP numbers (F1)** — `object889` (SHO-040) and `object908` (SHO-041,
  SHO-043): `bossHP02 = 15` is the client page's value; `bossHP01 = 10` is a standard model, as is
  the 20/30-tick hit cooldown, and the movement/attack alarms are not in the spec. The
  death/whiteout/results chain is contracted (`lifecycle/showdown_boss_whiteout_clear`); the
  patterns and reachability are not. Contract needed. Evidence: research#340, SHO-124.
- **Block pushers and sliding blocks (F1/F2)** — `BlockHidari`/`BlockMigi` (SHO-072),
  `blockKieru01`/`blockKieruUe` (SHO-075). Standard model with the claim's −4 push and reverse
  rules; the line-probe edge and speeds are deferred (research#53). Contract needed. Evidence:
  research#340, research#53.
- **Room 14's exit: the upper-block puzzle (F1, route)** — the physics is spec-faithful
  (SHO-085/A3-188: 2 px on support, airborne touches push, gravity 1 with the fall capped at 4)
  and the chain is scripted: `push_block` counts as `@push_block` so `warpIdouBlock`'s collision
  fires, and `warpBikkuri` is the literal `room_15`. The exit is not playable via the lower
  (384,480) block: the solid (512,448)/(512,480) pillar splits the lower corridor (SHO-085,
  corrected in research PR #367), so that block stops at (480,480), which
  `physics/showdown_push_block` pins. The remaining route is the upper block (320,128), a puzzle
  TAS left to the user's full-clear batch:
  1. The block sits on the y=160 platform, and the Kid cannot stand left of it at that level, so
     the first leg needs airborne pushes: jump from the row6 platform (y=192, x≈300) and touch
     its left side; each contact moves it 2 px right.
  2. At the y=160 gap (x=416) it falls to the y=384 platform, landing near (416,352).
  3. Push it left off that platform's edge at x=416 so it lands at x≈414, leaving standing room
     on col12; then stand at col12 and push it right along y=384.
  4. Push it off column 17 (x≈576) into the column-18 shaft; it falls onto the `warpIdouBlock`
     at (576,480), which creates `warpBikkuri`, and the fall carries the Kid to `room_15`.
  Evidence: SHO-085, SHO-009, A3-188, COL-044; games#97 (open). Opened 2026-11-29.
- **Room gateway runtime proof (F1, route)** — static reach is proven by `pkg check`; the runtime
  half is partial. `lifecycle/showdown_midboss_trigger` (new) starts `room_24` from a save
  scaffold on the trigger and asserts that the trigger removes itself and creates `@obj_22`,
  `@player_gradhiusu`, `@gurahaikei`, `@killer_45` and `@h_pber01` on the next tick (SHO-025,
  SHO-039). The whiteout into `room_25` is not reachable yet: `mid_boss` creates `@obj_33` only
  when the boss dies, and the fight needs the `playerGradhiusu` form (client#776) and the boss's
  attack alarms (research#340); the whiteout's 200-tick `room_goto("room_25")` is the same
  script-Step mechanism as the final-boss whiteout contracted by
  `lifecycle/showdown_boss_whiteout_clear` (object916 -> `room_end`). `room_14`'s push is
  contracted (`physics/showdown_push_block`) and its script chain is complete (the `@push_block`
  class fix), but the exit route is the upper-block puzzle, unplayed (Open above). It waits on
  games#97. Evidence: SHO-009, SHO-025, SHO-039, SHO-040, SHO-085; client#776, research#340.
  Opened 2026-11-29.
- **Jump blocks (F2)** — `JumpBlockS`/`JumpBlockD` (SHO-079) are destroyed on the kid's touch.
  Contract needed. Evidence: research#340.
- **`hari_dossun` (F1)** — placed 13× on the route (`room_37`, `room_38`) with 41 lines of events
  and no spec claim; loads as a static `killer` preset. Evidence needed: a claim from the
  extraction (research#323, research#340).
- **Timeline and DQ01 path (F2)** — the 31 path movers are now wired: the six `@object*_path`
  trap presets follow their `paths/` entries at the captured `path_speed` with
  `path_end = "restart"`, pinned by `physics/showdown_path_mover` (SHO-101, SHO-104, SHO-129).
  What remains unconverted is the `timelinetuki_sakuzyo` timeline (still a `decor`) and
  `@dq01_player`'s `path_position` in the orphan room (research#312, research#336). Contract
  needed: none for the movers; evidence needed: research#312/#336 for the two remaining items.
