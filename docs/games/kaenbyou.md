---
id: kaenbyou
game_id: 17724
order: 4
name: "I wanna be the Kaenbyou"
slug: kaenbyou
source: https://delicious-fruit.com/game/17724
engine: gm8
status: ported
objects_total: 59
objects_specced: 21
objects_scripted: 21
traces_passing: 56
traces_total: 59
---

# I wanna be the Kaenbyou (`kaenbyou`)

Port target: games repo issue #4. The package is `games/kaenbyou/`; behaviour specs are in
`research/specs/games/kaenbyou/CLONE_SPEC.md`. Progress front-matter is read by
`progress/generate.py`.

## Open

Decisions the lead made from the original's data, to revisit only if the user disagrees:

- **Q:** Where does a ranked run start and end? **Default taken:** start in `room_1` (the
  original's `global.first_stage`, what the difficulty menu warps to) and end at the
  `game_clear` in `room_11` (`run_end`). Room 11 is the original's clear room: the kid spawns on
  the clear trigger, and the same room also holds a warp to the empty `room_12`.
- **Q:** What does stripped mode cut? **Default taken:** nothing beyond the menus the collection's
  shell replaces; the original has no cutscene rooms on the main path.
- **Q:** Is the boss hub part of the game? **Default taken:** it is unreachable in the original
  (nothing warps into `rHub`); the port keeps it as a second map, `Boss hub`, so the content is
  playable. The main map is the needle.
- **Q:** Which difficulty does the port expose? **Default taken:** one map. The menu's
  Medium/Hard/Very Hard/Impossible choice only sets `global.difficulty`, which this game never
  reads in gameplay (it is stored in the save), so splitting boards would be cosmetic.

## Deviation log

### Kept quirks

- **Save points save `xprevious`/`yprevious`, not the drawn position** — Tier F3. Contract: none
  — pinned by the `saved_position = "xy_previous"` model the converter wrote from
  `sprSave`/`kid/B.md` Saving; trace `kaenbyou/famb-save-restart-a` (converter base). Kept
  2026-11-29. Players rely on the retry point being the pre-touch position.
- **Family B restart (`R`) keeps the timer +2 and the death count** — Tier F3. Contract: none —
  `[engine.restart] kid_steps` mirrors `world` Key R; trace `kaenbyou/famb-save-restart-b`. Kept
  2026-11-29.

### Fixed bugs

- **None.** No conversion bug was fixed against the original's behaviour; the fixes below are
  engine-composition choices, logged as known differences.

### Known differences

- **The original's title, file-select, options and difficulty menus are omitted** — Tier F2
  (visible). Contract: none yet — the collection's shell is the entry point; a Play original
  menu flow is client issue #100. Evidence: the dropped rooms are `rTitle`, `rMenu`, `rOptions`,
  `rSelectStage`, `rLoad` and `rInit`. Decided 2026-11-29. The player starts in the first needle
  room; the options menu's key remapping is the client's controls panel.
- **The boss's attack sprites are drawn by a child decor kind the boss moves** — Tier F3
  (invisible difference in outcome: same sprite, position, scale, depth and animation frame).
  Contract: none — the script API has no sprite switch (`docs/format/script-api.md`, Instance
  properties). Evidence: screenshot `boss_sample`; the original sets `sprite_index` per attack.
  Decided 2026-11-29.
- **The boss path is a polyline through the original's points, not smoothed** — Tier F2
  (visible motion). Contract: none yet — the sim refuses smooth paths
  (`docs/format/paths.md`; `path.rs` `Unsupported`). Evidence: `p_boss1` is `smooth=true`;
  the port writes `smooth = false`. Decided 2026-11-29. The path keeps the same points, speed
  and end action, so the fight geometry is close.
- **The health bar and screen flash are sprite parts, not `draw_rectangle`** — Tier F3. Contract:
  none — the same rectangle, colours, alpha ramp and outline are composed from three sprites
  (`@hp_bar_green`, `@hp_bar_red`, `@hp_bar_frame`) and one white flash sprite. Evidence:
  screenshot `boss_sample`; the original's `drawLife` and `objScreenFlash` Draw events. Decided
  2026-11-29.
- **Screen shake uses one strength (4 px) on both axes** — Tier F3. Contract: none — `shake(300,
  4)`; the original shakes x by 4 and y by 2. Evidence: `objBossSample` Alarm 10 `screenShake(300,
  4, 2)`. Decided 2026-11-29.
- **The boss's hit flash toggles only its drawn body; the gray base sprite under it can show
  for two frames** — Tier F3. Contract: none. Evidence: screenshot; the original toggles the one
  sprite. Decided 2026-11-29.
- **`god_mode` is not modelled** — Tier F3. Contract: none — it only suppresses death for
  testing (`killPlayer` step 1); no normal run sets it. Evidence: research#56. Decided
  2026-11-29.
- **The intro skip (Key S) is not available** — Tier F3. Contract: none — the script API has no
  key event; the intro plays in full (~4 s). Evidence: `objBossSample` Key S pressed. Decided
  2026-11-29.
- **Unused engine objects are not shipped** — Tier F3. Contract: none. `blockFall`,
  `blockConveyor*`, `miniblock`, `slipblock`, `freeBlock*`, `slope2/4`, the options/menu objects
  and the empty `rTemplate` room are neither placed nor created in the game (`blockFall`/
  `blockConveyor*` etc. are the family's template objects). Evidence: research census,
  `specs/census/unmapped-objects.toml` class `unreachable`/`ui`. Decided 2026-11-29.
- **The pathFree-style movers use the `trap` built-in's path launch (a one-tick alarm before
  the path starts), not a same-Step `path_start`** — Tier F3/F2 to be measured. Contract: none
  yet — the engine's `trap` path timing is OPEN (research#49). Evidence: `builtins/trap.md`,
  OPEN "the path start tick". Decided 2026-11-29.

### Open

- **Ranked and Beta proof** — Impact F?. Contract needed: a full-clear replay
  (`iwbtg replay verify`) and a human playtest. Evidence needed: user session. Opened
  2026-11-29. Moved to games#4 (human steps 2.5/3.2/3.3).
- **Human-recorded segments on the original** — Impact F?. Evidence needed: recorder
  segments for the boss fights and the avoidance (the 56/59 trace cases exercise the kid physics
  and built-ins on the converter base, not the scripted bosses). Opened 2026-11-29. Moved to
  games#4.
- **The hand-worked package is not in the fidelity sweep** — Impact F?. The sweep runs the
  converter base. Evidence needed: point `IWBTG_GAMES` at the games checkout and add
  `crates/tools/cases/kaenbyou/*` where the renamed kinds matter. Opened 2026-11-29. Moved to
  games#4.
- **`objmiku`'s timeline speed is folded into tick positions** — Impact F?. The original advances
  its timeline 0.28 a tick; `timelines/tl_miku.toml` places each moment at `step / 0.28` rounded.
  Evidence needed: an avoidance trace with the timeline positions. Opened 2026-11-29.
