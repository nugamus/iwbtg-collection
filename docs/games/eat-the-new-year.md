---
id: eat-the-new-year
game_id: 352
order: 14
name: "I wanna eat the New Year!"
slug: eat-the-new-year
source: https://delicious-fruit.com/game/11512
engine: gm8
status: converted
objects_total: 139
objects_specced: 55
objects_scripted: 84
traces_passing: 2
traces_total: 2
---

# I wanna eat the New Year! (`eat-the-new-year`)

Port target: games repo issues #50–#56 (parent
[#14](https://github.com/nugamus/iwbtg-collection-games/issues/14)). The package is
`games/eat_the_new_year/`; the clean-room behaviour spec lands in
`research/specs/games/eat-the-new-year/CLONE_SPEC.md` (#52). Progress front-matter is read by
`progress/generate.py`; `null` and `unknown` mean **not measured yet** (#1367).

The package has 139 objects: 55 specced against a built-in and 84 written as 44 Rhai scripts
(the census's 45 similarity groups minus `@bullet_m`, dead code — ENT-079, ENT-081). `trace check`
is 2 OK of 2 (the two slope cases). The status stays `converted` (not Beta) until the human proof
(the playtest and a verified full-clear replay, #56).

## Open

Decisions only the user can make. Each carries the default the lead builds on and its date.
`revisit` marks a default that is cheap to undo (data, display text, a cut) and stays open until
the user answers; an item without it would change boards or content once it ships. The engine facts
come from the Machinary variant spec (`research/specs/engines/gm8/kid/yuutu-machinary.md`,
`yuutu-machinary-2.md`) and the package census (#50); the boot, room graph, ticket, boss, ending
and menu flow are confirmed by the clean-room spec (#52, `ENT-NNN`).

- **Q:** What does Time Attack cut? The original boots `init` (rInit) → `titleroom` → `selectroom`
  (the difficulty/player select) → `room_1` (ENT-001, ENT-002, ENT-011). **Default
  (`revisit`, taken 2026-11-29):** start directly in `room_1`; cut `init`, `titleroom` and
  `selectroom` — `[stripped.cut] rooms` maps the two menu rooms to `room_1`, `@init`/`rInit` are
  dropped and `@world_2` boots the engine (ENT-082, ENT-104). The four UI kinds `@titleobje`,
  `@selectplayer`, `@selepla_start`, `@selectcamera` stay in the package for Classic but are cut
  in ranked. Everything else stays: all four play rooms, every enemy, save point, secret and the
  bow. `room_5`/`room_6` are neither cut nor started in (see the last question).
- **Q:** Where does a ranked run start and end, and what are the stage splits? The original new
  game is `room_1` (kid_start at 336,544; ENT-015, ENT-100). The path is `room_1` → `room_2`
  (left edge; A4-093) → `room_3` (the `@obj_8` ticket door, ENT-017/024) → `room_4` (the three
  warps at y 1175, ENT-018) → the boss → `room_3` (the return warp at y 540, ENT-019) → the
  osechi. **Default (`revisit`, taken 2026-11-29):** start at `room_1`'s kid_start with the
  globals the skipped select would set (`difficulty` per map, `death = 0`, `time = 0`,
  `savenum = 0`, `boss1 = 0`, `item1 = 0`, `flag1 = 0`; ENT-101); end in `room_4` on the tick the
  boss dies (`run_end`, ENT-062); stages when entering `room_2`, `room_3` and `room_4`; the second
  `room_3` entry (after the boss) is keyed on the entry y or `boss1` (ENT-029, ENT-102). The timer
  starts on the first input, as standard.
- **Q:** How are cutscenes and dialogue handled? The game has no cutscene room, no message call
  (`show_message`, `keyboard_wait`, `show_question`, `get_string`; ENT-107), and `@obj_8` is the
  item door, not a sign (ENT-017). The only freezes are the boss's 10-tick start and the 440-tick
  osechi timeline (ENT-051, ENT-064). **Default (`revisit`, taken 2026-11-29):** no cutscene or
  dialogue regions; the ending thank-you is after the clear and outside the timer (ENT-066).
- **Q:** Which items are secrets? There are no optional secrets: `flag1` and `item1` are the
  mandatory ticket chain (shoot `object306` → the ticket → the door; ENT-022..ENT-024), `boss1`
  is the clear (ENT-057), and the osechi (`osetimeline`, `@thankyou`) is a post-clear easter egg
  (ENT-063..ENT-068). `@obj_1`/`@obj_19` set no flag (ENT-076); `@delicious_fruit` is a hazard
  (ENT-037). **Default (`revisit`, taken 2026-11-29):** no secret items and no 100% board; the
  ticket is route, not a collectible.
- **Q:** Which mods apply? **Default (`revisit`, taken 2026-11-29):** the standard mod set
  (Sudden Death, Flashlight, No background, Hitboxes, Save states, Slow motion, Frame advance),
  with no game-specific mod and no restriction.
- **Q:** Which difficulties and categories become maps? `selectroom` sets `global.difficulty` to
  0–3 from the kid's x; difficulty 0 has every save point and the bow, 1 loses the Midiam saves,
  2 the Hard saves, 3 no save points (ENT-011, ENT-073/074, ENT-105). **Default (`revisit` until
  the first public board, taken 2026-11-29):** four maps — `normal` (0), `hard` (1), `very_hard`
  (2), `impossible` (3), each Any% with `stripped_start.globals.difficulty`. The names are display
  text and can be renamed. Any% only: there is no item counter and the one collectible is route
  (ENT-103).
- **Q:** What exactly ends a ranked run? The original has no clear object. The boss's Collision
  with `nasubu` sets `global.boss1` on the tick `hp` reaches 0 (ENT-057, ENT-062); the package
  creates `@game_clear` (base `game_clear`) at the kid on that tick, so the end trigger is
  `run_end`, not `enter_room`. **Default (`revisit`, taken 2026-11-29, settled by #52):** the run
  ends on the boss's death tick; the ending text and the return to the arena are after the clear
  and not timed. No secret is required to clear.
- **Q:** Are `room_5` and `room_6` part of the game? Both have a kid_start, terrain and a
  `@roomout` back to `room_2`, but nothing warps or walks into them (ENT-021). **Default
  (`revisit`, taken 2026-11-29):** unreachable leftovers — keep them in the package and in
  Classic's rooms, but do not map them or count them in the ranked path (ENT-108).

## Deviation log

Every deliberate difference from the original, by tier (F1 feel-critical / F2 visible or audible /
F3 invisible), the feel contract that pins it (or why none applies), the evidence and the date.
No baseline was blessed by this issue; the lead owns the feel and fidelity baselines.

### Kept quirks

- **The boot chain is the engine's lifecycle, not `init` → `title` → `select`** — Tier F3 on the
  ranked path (the menus are cut, so nothing a player sees differs); Classic's own title/select
  are the package's rooms (games#55). Contract: none — no player-observable difference in ranked.
  Evidence: ENT-002, ENT-003, ENT-082; `@init`/`rInit` dropped and `[engine] boot = ["@world_2"]`
  in `game.toml`. Kept 2026-11-29.
- **The room speed is 50 from `world`'s Room Start, not the 30 in the room files** — Tier F3
  (the first timer arm only). Contract: none — the package sets `tick_rate = 50`; the room files
  keep `file_speed = 30` so Create-time ordering matches (ENT-004, ENT-099, ENT-098 OPEN 4).
  Evidence: `game.toml`, `rooms/*.toml`. Kept 2026-11-29.
- **The trigger bus is one room-global, not a per-instance `triggered`** — Tier F1 (trap timing).
  Contract: none directly (the traps are scripts); the shared channel is the original's object-name
  read. Evidence: `objects/freetrigger.toml` (`model = "global_last"`), ENT-030, ENT-088. Kept
  2026-11-29.
- **The fixed `save0` text file is the standard checkpoint** — Tier F3 for the file mechanism.
  The progression it must carry is a known difference below. Evidence: ENT-070, ENT-071. Kept
  2026-11-29.

### Fixed bugs

- **The title did nothing on Jump** — Tier F1 (Classic flow). Contract:
  `lifecycle/eat_the_new_year_title_advance`. `titleobje` was an inert decor object, so the title
  art could not advance (user report, client#1830). It now has a script whose Step waits for a
  press of the original's `global.button3` — the Jump binding — and calls `room_goto_next` into
  `selectroom` (ENT-007); the title room is cut in Time Attack. The script reads the action through
  the new `input.pressed("jump")` API (client#1185). Decided 2026-11-29.
- **Water did nothing** — Tier F1. Contract: `physics/eat_the_new_year_water`. The converted
  `@water_2` had no area rectangle and no `refresh`, so the Kid fell through at full speed and the
  double jump was never restored. Fixed in the package: `refresh = "on_touch"` on the object and
  `area_left/right/top/bottom = 0/2400/576/1216` on the `room_2` instance (A4-092, ENT-016).
  Evidence: before the fix the water contract saw `vspeed` grow past 2.4 with `djump` unchanged;
  after it, the contract passes (tick 10 `vspeed` 2.4 and `djump` 1), matching the trace
  `eat-the-new-year/kid-a4-water`. The converter gap that dropped the rectangle is research#337
  (and research#311); a re-convert must write the same params (converter request CR27). Fixed
  2026-11-29. Hashes: gameplay `ee89afb1c0ff74b59508bb47cd3eb0c274a978b03f3ca75bfdd68a26ff6cc75c`
  → `e945ff8c5448c317ef489250615f30c289cf32a04fe987ccacc05a67aa6b4a41`; content
  `7fcfb046b9ae57b04564cf098822d44b1575a5d02a768d6bcbbe309a052d0dcd`.
- **The engine sprites and the asset index were missing from the manifest** — Tier F3 (credits).
  Contract: none. Added the eight Kid/engine sprites (`player_idle/running/jump/fall`,
  `mask_player`, `bow`, `blood`, `gameover`) to `[[third_party]]`, rewrote `CREDITS.md` to match,
  and wrote the repo `assets-index.toml`. Evidence: `game.toml`, `CREDITS.md`. Fixed 2026-11-29.
- **A reload dropped the ticket/boss progression** — Tier F1 (Classic and retry). Contract:
  `checkpoint/eat_the_new_year_saved_globals`. The scripts write `global.flag1` (ENT-022),
  `global.item1` (ENT-023) and `global.boss1` (ENT-057), which the standard checkpoint alone did
  not carry; the package now declares `[save] globals = ["flag1", "item1", "boss1"]` (games#94,
  client#1775, [save globals](../../format/game.md#save-globals)), so a save point captures them
  and a load or retry-from-save restores them before `room_1`'s creation code (ENT-070, ENT-072,
  ENT-075). The declaration is gameplay: the hash moves by design, gameplay
  `e945ff8c5448c317ef489250615f30c289cf32a04fe987ccacc05a67aa6b4a41` →
  `4e5e08ebbcb89426e7f4c732297e1ef9fc4d45f615cf17dad8fd452b1bc31f46`, content
  `83dd2f4c20b31288d162da22dcff909ebb141a54ea35872f4a0584fe0e90dc5d`. Fixed 2026-11-29.

### Known differences

- **Music restarts when its room is entered** — Tier F3 (an audible loop restart). Contract: none
  — `@play_music` is the `music` built-in's `on_create`; the original plays a track only if it is
  not already playing (ENT-097, research#329). Evidence: `objects/play_music.toml`, ENT-097.
  Decided 2026-11-29.
- **The moving platforms carry no motion** — Tier F1 (platform feel). Contract:
  `physics/eat_the_new_year_platform` pins stand-on; the yuuutu carry rule cannot be exercised
  because no placed platform has a speed in the converted data (no movingPlatform creation code;
  ENT-096 does not list one, so the platforms are the static pass-through kind). Evidence: the
  contract; `rooms/room_1.toml`, `rooms/room_3.toml`. Decided 2026-11-29.
- **The difficulty-select menu and camera have no scripts yet** — Tier F2 (visible). Contract: none
  — Classic is games#55; the ranked mode cuts them. `@selectplayer`, `@selepla_start` and
  `@selectcamera` are in the package without `script =` (ENT-009..ENT-013, ENT-082). The title's
  own `@titleobje` now advances to `selectroom` on Jump (ENT-007, `lifecycle/eat_the_new_year_title_advance`).
  Evidence: `objects/`. Decided 2026-11-29.
- **The osechi timeline is restored as data** — Tier F3. Contract: none. `timelines/osetimeline.toml`
  and `paths/pathtako.toml` are in the package although the converter does not write timelines or
  paths (ENT-092..ENT-094); `@osetiflg` starts the timeline and the ending plays after the clear.
  Evidence: `timelines/osetimeline.toml`, `paths/pathtako.toml`. Decided 2026-11-29.
- **`room_5` and `room_6` ship but are unreachable** — Tier F3 (no player reaches them). Contract:
  none. Kept per ENT-021 and ENT-108. Evidence: `rooms/room_5.toml`, `rooms/room_6.toml`. Decided
  2026-11-29.
- **`@bullet_m`'s script is omitted** — Tier F3. Contract: none — its only caller (the player's
  type 1 Step) is unreachable, so it is dead code (ENT-081). This is why the package has 44 scripts
  for 45 census groups. Evidence: ENT-081. Decided 2026-11-29.

### Open

- **Boss death→clear is not driven by a feel contract** — Impact F1. Contract:
  `collision/eat_the_new_year_boss_arena` covers the start freeze, the boss and HP bar, and the
  cleared-ladder gate (`moving_platform` is 0 while the boss lives); the 30-net-hit kill is not a
  stable input scenario, so the death tick itself is not scripted. Evidence needed: the human clear
  recipe (`iwbtg replay verify` expected `verified`) and a recorder run of the boss (`TR-EAT-ROOM-3`).
  Opened 2026-11-29. Moved to games#14 (human batch).
- **The spec's trace requests have no recorded traces** — Impact F?. `TR-EAT-ROOM-1`,
  `TR-EAT-ROOM-2`, `TR-EAT-ROOM-3` and `TR-EAT-MENU-1` are proposed, not run (ENT-116), so the
  room-change tick, the door route, the boss HP-bar frame, the exit-jump window and the select
  course stay UNKNOWN (ENT-109..ENT-113). Evidence needed: recorder runs. Opened 2026-11-29.
- **The water and save-number traces are not cases yet** — Impact F?. `kid-a4-water` and
  `num-string-save-a/b` are recorded, but only the two slope cases are in
  `crates/tools/cases/eat_the_new_year/` and `fidelity-baseline.txt`. Adding the water case needs
  a lead bless of the fidelity baseline (the water feel contract runs against the package but does
  not link the trace). Opened 2026-11-29. Tracked in #1776.
- **Ranked and Beta proof** — Impact F?. The maps, start, end and cuts are in the package; the
  retry-from-save/quick-retry/auto-retry semantics, the results screen, the replay verification and
  the local board are client work (#54; #55 for Classic). Evidence needed: the user session on
  main. Opened 2026-11-29.
