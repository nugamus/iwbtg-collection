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
the user answers. The deviation log follows in games #63.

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
Classic (#62) and the deviation log (#63), not to a ranked run. `template` is the original's
`rTemplate` and ships as a trace room, not a playable map (the Kaenbyou precedent).
