---
id: eat-the-lemon
game_id: 354
order: 5
name: "I wanna eat the lemon"
slug: eat-the-lemon
source: https://delicious-fruit.com/game/18603
engine: gm8
status: converted
objects_total: 129
objects_specced: 60
objects_scripted: 69
traces_passing: 2
traces_total: 4
---

# I wanna eat the lemon (`eat-the-lemon`)

Port target: games repo issue #5 (sub-issues #57–#63); the package is `games/eat_the_lemon/`,
and the behaviour spec will live in `research/specs/games/eat-the-lemon/CLONE_SPEC.md` (#59).
Progress front-matter is read by `progress/generate.py`. `null` and `unknown` mean
**not measured yet**; filling them is tracked by
[#1367](https://github.com/nugamus/iwbtg-collection/issues/1367). Add the game's open questions
and deviation log below as work reaches it, following the [per-game page template](README.md).

## Open

Questions only the user can answer. Each carries a default taken from the original's data in the
package; `revisit` marks a default that is cheap to change, so the lane continues on it until
the user answers. The deviation log is below (games #63).

- **Q:** What does Time Attack cut, and where does its run start? **Context:** the original's
  frame is `init -> title -> menu -> select_stage -> hub`; `rOptions` exists but nothing enters
  it (ELM-011, ELM-013), so there is no options step. `select_stage` (original `rSelectStage`)
  offers only `@warp_start` with `dif = 0` "GameStart" and `dif = 4` "LoadGame", so the game has
  no difficulty select (LoadGame goes straight to the one save). GameStart warps to `hub`, the
  package's `new_game_room`, and `hub` is a playable needle room (96 instances: `@block02`,
  `@spikeup01`, a `@save_point` and a warp to `room_1`), not a lobby. **Options:** (a) cut
  `init`, `title`, `menu`, `options`, `select_stage` and `load`, each redirecting to `hub`, and
  start in `hub`; (b) cut them but start in `room_1`, treating `hub` as a prologue. **Default
  taken:** (a) — the six frame rooms are cut to `hub` with no `[stripped.cut].kinds` (their UI
  objects live only there; `options` is cut defensively though it is unreachable), and the ranked
  run starts in `hub` on a fresh game and seeds `global.difficulty = 0`, the value the GameStart
  door sets; without it the bow and the save points, which gate on difficulty, destroy themselves
  (ELM-009, ELM-086, ELM-111). The other start globals default to 0, and a ranked run is the
  original's New Game, never a Load. The unset-`roomTo` warps in `room_11`–`room_13` read
  `room_to = "init"` and are unreachable (their sealed quadrants hold no kid;
  `research/specs/engines/gm8/traces/eat-the-lemon/tr-room-16.md`), so cutting `init` onward is
  harmless. `revisit`; #59 confirms the GameStart door sets `global.difficulty = 0` (ELM-009,
  ELM-111).

- **Q:** Where does the run end, and what is the clear? **Context:** the play path ends in
  `room_15` (original `room16`, a 1600x3648 needle of `@killer_3`/`@killer_4`); its only exit is
  the lemon warp `@warp_1` (sprite `warplemon`) at (992,3072), whose `roomTo` is `roomend`.
  `roomend` is a closed 800x608 box: 84 `block`s, a `kid_start`, `@autosave` and the two ending
  fireworks `@obj_1`/`@obj_2` (a 150-count `part_type_death` burst,
  `research/specs/engines/gm8/runner/numbers-2.md`), and it has no exit. The engine's clear
  object `@objgameclear` is placed 0 times and no room or instance creation code creates it, so
  nothing on the path raises a `game_clear`. **Options:** (a) end on entering `roomend`; (b) end
  when the fireworks finish (the objects' Room End). **Default taken:** (a)
  `end = { trigger = "enter_room", room = "roomend" }`: the tick the kid arrives is the final
  tick and the fireworks play after the timer stops. `revisit`; #59 must show `@objgameclear`
  unused, and #61 maps the end from that answer.

- **Q:** How are cutscenes and dialogue handled? **Context:** nothing on the play path is
  non-interactive: no placed object on the path reads input or shows a text box, and the two
  fonts belong to the menu and select screens, not to play. The two transition rooms keep the
  player in control. `roomp1` holds `@docutitleobj` (a 28-frame title-card sprite with an Alarm
  0 step, reading no input), a `@screen_flash`, a moving platform and an `@invisible_warp` to
  `room_5`. `roomp2` holds `@lemonobj` (the lemon, with a Collision with player event that plays
  a sound, sets a global and destroys), a `@screen_flash` and a warp to `room_10`. Both rooms
  are walkable and both autosave. **Options:** (a) no cutscene regions; (b) freeze the whole
  room; (c) freeze only while the animation object exists. **Default taken:** (a) — no
  `[stripped].cutscenes` and no `[stripped].dialogues`, because the player keeps control and
  nothing waits for a press, so freezing would give free rest time; the title card and the lemon
  stay as visible parts of ranked rooms. `revisit`, and #59 must confirm neither object locks
  input or pauses the game; if one does, the default becomes (c).

- **Q:** Which items are secrets? **Context:** the engine's secret pair `@secret_item_2` /
  `@secret_item_viewer`, the boss items, and every cherry, negi and sample-boss object are
  placed 0 times; no room holds a collectible, so the game's secret count is 0. **Options:** (a)
  no secrets; (b) keep the item objects for content #59 may find created at runtime.
  **Default taken:** (a) nothing to keep or cut, and the secret viewer is dropped with the other
  unplaced template objects in #60. `revisit` if #59 finds a secret spawned by code.

- **Q:** Which mods apply? **Context:** the standard mod list; the game has no boss, avoidance,
  shoot-block puzzle or rhythm dependence — its `@objmiku`, boss samples and bullet objects are
  unplaced — and its rooms draw their tiles and foreground above the background, so No
  background keeps the playfield. **Options:** (a) the standard set unchanged; (b) exclude a mod
  for this game. **Default taken:** (a) every ranked mod (SD, FL, NB) and the practice assists,
  with no per-game exception. `revisit`.

- **Q:** Which difficulties and categories become maps? **Context:** the game has no difficulty
  select (above) and no second category: no items, no secrets and one ending. The
  other-difficulty save points (`@save_point_medium`, `@save_point_v_hard`) are unplaced
  template. **Options:** (a) one map; (b) one map per section as named categories.
  **Default taken:** (a) a single map `main`, Any%, the whole needle `hub -> roomend`, with no
  `[[maps]]`. `revisit` if the user wants named categories.

- **Q:** What are the run's sections? **Context:** three needles separated by the two transition
  rooms: `hub`–`room_4` (block platforms, `@block02` and `@spikeup01`), `room_5`–`room_9` (spike
  fields, the `@spike*02` family) and `room_10`–`room_15` (killer corridors and the lemon warp).
  **Options:** (a) three stages as above; (b) one stage with no splits. **Default taken:** (a)
  three stages fired on entering `roomp1`, `roomp2` and the end, so the route line and results
  splits have three sections. `revisit`; stage timing is in the `gameplay_hash`, so settle it
  before the first board.

Not questions, and tracked elsewhere: the restart traces `eat_the_lemon/famb-multikid-restart`
and `-b` are OPEN in `crates/tools/fidelity-baseline.txt` (the sim fixes in #670 / research#8
are closed; the cases are not re-blessed), the converter has not written the 10 paths or the 1
timeline (research#312), and the 2 fonts are not converted (converter OPEN 11). `@docobj1` (31
placed, decoration) follows a path, only the unplaced `@objmiku` uses the timeline, and the
fonts are what the menu and select screens draw their labels with — so the font gap belongs to
Classic (#62) and the [deviation log](#deviation-log) below, not to a ranked run. `template` is
the original's `rTemplate` and ships as a trace room, not a playable map (the Kaenbyou
precedent). Traces stay 2 of 4: `famb-multikid-restart-c` and `famb-timer-fps-gate` are OK, and
the two OPEN cases are the [deviation log](#deviation-log)'s Open entry.

## Deviation log

Tiers are the fidelity/feel tiers ([fidelity tiers](../plans/fidelity-tiers.md)). Each entry
names its feel contract when one exists and the evidence behind the decision. The seven feel
contracts this package ships are
`physics/eat_the_lemon_jump_envelope`, `physics/eat_the_lemon_double_jump`,
`lifecycle/eat_the_lemon_death_and_respawn`, `lifecycle/eat_the_lemon_save_restart`,
`lifecycle/eat_the_lemon_multikid_restart`, `lifecycle/eat_the_lemon_timer` and
`collision/eat_the_lemon_bullet_hazards`.

### Kept quirks

- **The run ends on entering `roomend`, not at a clear object** — Tier F2 (the ranked end
  trigger; nothing visible beyond the ending). Contract: none — the end is package data
  (`[timing].end` and `[[maps]].end`), and no feel contract drives a run to the ending. Evidence:
  ELM-031..ELM-041, ELM-112; `@objgameclear` is placed 0 times and nothing creates it, so a
  `game_clear` would be a fabrication. Kept 2026-11-29. The tick the Kid arrives is the final
  tick and the fireworks play after the timer stops.
- **The ending fireworks run as scripts after the timer stops** — Tier F3 (only in `roomend`,
  after the end tick). Contract: none — particles in a room no contract runs. Evidence:
  ELM-035..ELM-037, ELM-077, ELM-103, research#185. Kept 2026-11-29. The converter's
  `particle_system` preset refuses the random-life-with-death shape, so `@obj_1`/`@obj_2` stay
  as `scripts/` files that build their own system, types and a 150-count death burst.
- **The `@screen_flash` in `roomp1`/`roomp2` draws nothing** — Tier F3 (invisible). Contract:
  none — a draw-only object. Evidence: research#314, ELM-044, ELM-045, ELM-102. Kept 2026-11-29.
  The original indexes out-of-range `view_wview[800]`/`view_hview[608]`, so the rectangle has zero
  area; the client drops `@screen_flash` under CR3 and the visible result matches (no flash).
- **The lemon's bow skin (`global.xxx`) is cosmetic and is lost on a load or F2** — Tier F2
  (visible: the bow's art). Contract: none — it cannot affect a run. Evidence: ELM-043,
  ELM-051, ELM-086. Kept 2026-11-29. The lemon is not a door and sets no progress flag, so the
  flag survives room changes and R in one session but not a save reload.

### Fixed bugs

- **The title did nothing on Jump** — Tier F1 (Classic flow). Contract:
  `lifecycle/eat_the_lemon_title_advance`. `titleButton` was an inert decor placeholder, so the
  title art could not advance and Classic could not be entered through its own flow (user report,
  client#1830). `title_button` is now a scripted kind whose Step goes to `menu` on a Jump press
  (ELM-005); the title room is cut in Time Attack, so a ranked run is unchanged. The script reads
  the action through the new `input.pressed("jump")` API (client#1185). Decided 2026-11-29.
- **The Kid start marker drew over the Kid at every spawn** — Tier F2 (visible). Contract: none —
  a conversion bug fixed against the original, whose `playerStart` is invisible (B-103). The
  built-in `kid_start` defaults to visible, so `sprplayerstart` (the green "START" and a Kid
  figure) drew at every start; every `kid_start` instance now sets `visible = false` (19 rooms).
  Evidence: B-103, and the same fix in the merged `kaenbyou` and `rely_the_needle` ports. Fixed
  2026-11-29. This is a package-data change, so it moves the `gameplay_hash`; the user's playtest
  confirms the marker is gone. Filed the converter gap that emits it as a triage issue.

### Known differences

- **Classic's title, menu, select and options screens are placeholders** — Tier F2 (visible in
  Classic). Contract: none — Classic's menus are games#62. Evidence: ELM-005..ELM-011, ELM-100,
  research#318, #62. Decided 2026-11-29. The title art and the spinning lemon draw, and the title's
  Jump goes to the menu (ELM-005); the menu labels, slot cursor and door text use substituted
  fonts; the ranked run cuts all four rooms.
- **The `font24`/`font12` glyphs and the `objButton`/`warpText` creation-code overrides are not
  converted** — Tier F3 for a ranked run (it draws none of them), Tier F2 in Classic. Contract:
  none — Classic (#62). Evidence: ELM-100, ELM-101, research#305, research#318. Decided
  2026-11-29.
- **The 10 paths and 1 timeline are not converted; `@docobj1`'s drift is a script** — Tier F3
  (decoration drawn behind the playfield). Contract: none. Evidence: ELM-098, ELM-099,
  research#312. Decided 2026-11-29. Only `docpath1` matters on the play path (31 placed
  `@docobj1` at depth 10000000); the other nine paths and the timeline belong to unplaced
  objects.
- **The unset-`roomTo` warps in `room_11`–`room_13` read `init`** — Tier F3 (unreachable).
  Contract: none. Evidence: ELM-022, ELM-133, `tr-room-16.md`. Decided 2026-11-29. Their sealed
  quadrants hold no Kid, and `[stripped.cut]` sends `init` to `hub` regardless.
- **The converter's `image_speed` legacy alias on the nine placed killers** — Tier F3
  (invisible). Contract: none — the alias is inert for this family. Evidence: #1269; `pkg check
  --trace-mode` prints 8 warnings (the four `@killer_*` and the four `@spike*02`). Decided
  2026-11-29. The warning is expected and not a regression until #1269 moves the alias to
  `animus`.

### Open

- **The multi-kid restart's R-while-alive case** — Impact F1. Contract needed: the R-while-live
  case; the shipped `lifecycle/eat_the_lemon_multikid_restart` proves only the recorded
  R-after-death case (`famb-multikid-restart-c`, OK). Evidence needed: the real GM 8 runner
  (research#153). The fidelity cases `eat_the_lemon/famb-multikid-restart` and `-b` are OPEN in
  `crates/tools/fidelity-baseline.txt` (#670 / research#8): the recorder gives 1 Kid when R hits
  live placed Kids, the sim gives 3. Opened 2026-11-29. Settled by #670's sim fix and a re-bless
  of the two cases; until then the OPEN cases stay as they are and Ranked waits.
- **`objScreenFlash`'s out-of-range view indices** — Impact F3. Contract needed: none
  (draw-only). Evidence needed: a real GM 8 read of `view_wview[800]`/`view_hview[608]`
  (ELM-124). Opened 2026-11-29. The port omits the flash; if the real engine clamps the index
  instead of reading 0, the original's flash would be a 50-tick white fade.
- **`kidshadowobj` has no spawner in the package** — Impact F3 (a cosmetic shadow). Contract
  needed: none. Evidence needed: research#315, which decides whether the family B Kid built-in
  spawns the shadow or each port scripts it. Opened 2026-11-29.
