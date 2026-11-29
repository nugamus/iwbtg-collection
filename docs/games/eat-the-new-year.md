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

## Open

Decisions only the user can make. Each carries the default the lead builds on. `revisit` marks a
default that is cheap to undo (data, display text, a cut) and stays open until the user answers;
an item without it would change boards or content once it ships. The engine facts come from the
Machinary variant spec (`research/specs/engines/gm8/kid/yuutu-machinary.md`, `A4-2.md`) and the package census (#50);
the ending and the menu flow are confirmed by the clean-room spec in #52.

- **Q:** What does Time Attack cut? Context: the original's 9 rooms are boot `init` (rInit), title
  `titleroom`, the difficulty/player select `selectroom`, the play rooms `room_1`–`room_4`, and two
  small rooms `room_5`/`room_6`. The select screen is a **platforming lane course**, not a row of
  doors: 155 `@block_11` build a start platform and four lower lanes, `@selepla_start` creates the
  `@selectplayer` kid clone, and the lane the kid's x is in when his box leaves the room sets
  `global.difficulty` to 0–3, deletes the old save and goes to `room_1` (ENT-011, ENT-012; A4-100).
  There is no file select: the save is the fixed `save0` (A4-099). Options: (a) cut title and
  select only, (b) also cut the boot room, (c) also cut `room_5`/`room_6`. **Default (`revisit`):**
  start directly in `room_1`; cut `init`, `titleroom` and `selectroom` — `[stripped.cut] rooms`
  maps `titleroom` and `selectroom` to `room_1`, and the UI kinds `@titleobje`, `@selectplayer`,
  `@selepla_start`, `@selectcamera` are cut. Everything else stays: all four play rooms, every
  enemy, save point, secret and the bow. `room_5`/`room_6` are neither cut nor started in (see the
  last question).
- **Q:** Where does a ranked run start and end, and what are the stage splits? Context: the original
  new game is `room_1` (kid_start at 336,544). The path is `room_1` → `room_2` (the `@roomout` edge
  warp: `h` left, `m` right, A4-093) → `room_3` (only through the `item1` door `@obj_8`, ENT-017;
  the ticket chain ENT-024) → `room_4` (three `@warp_2` at y 1175) → the boss. The run ends when the
  boss's Collision with `nasubu` takes `hp` to 0 and sets `global.boss1` from 0 to 1 (ENT-057); no
  room is entered at the clear and nothing reads `global.clear` (ENT-062), so the end is
  `run_end`, raised by a `game_clear` created at the kid on that tick, never `enter_room`.
  **Default (`revisit`):** start at `room_1`'s kid_start with the globals the skipped select would
  set — `difficulty` (per map), `death = 0`, `time = 0`, `savenum = 0`, `boss1 = 0`, `item1 = 0`,
  `flag1 = 0`; end on the tick `global.boss1` goes 0→1 (`run_end`); stages when entering `room_2`,
  `room_3` and `room_4`. The `room_3` re-entry after the boss is a second entry of the same room
  and is not a stage. The timer starts on the first input, as standard.
- **Q:** How are cutscenes and dialogue handled? Context: the game has no cutscene room and no
  cutscene viewer object (machinary, the family's reference game, has `objStage01_2Viewer` and
  `objStage01_3Viewer`; this game does not), and nothing in a play room writes the kid's `frozen`
  flag except the boss's 10-tick start freeze (ENT-051) and the 440-tick osechi timeline
  (ENT-064). `@obj_8` is **not** a sign or message box: it is the `item1` door that warps to
  `room_3` (ENT-017), and no object calls `show_message`, `keyboard_wait`, `show_question` or
  `get_string` (ENT-107). `@thankyou` is created by `osetimeline` step 400 in `room_3`, after the
  boss, as the osechi's credit screen, not by the boss (ENT-066). **Confirmed:** no cutscene and
  no dialogue region, so no `[stripped.dialogues]` entry.
- **Q:** Which items are secrets? Context: the save stores `global.item1` and `global.flag1`
  besides `boss1` (A4-099). The ticket is **mandatory gameplay, not an optional secret**: shooting
  `@killer_12` (`object306`) sets `global.flag1` (ENT-022), which makes `@ticket` visible; the
  ticket sets `global.item1` (ENT-023); `@obj_8` is the door to `room_3` and needs `item1`
  (ENT-017), and nothing else sets either flag — so the chain gates the clear (ENT-024). The
  osechi set in `room_3` (seven `@osetiflg` → `@oseti` → `@ticket2`) is a session-only latch,
  `global.osetiFF` (ENT-063), **not** `flag1`. `@obj_1`/`@obj_19` destroy the bullet and set no
  flag (ENT-038), and `@delicious_fruit` is a hazard, not a collectible (ENT-037). **Confirmed:**
  `item1` is required; the only secret-like content is the osechi ending, which is after the clear
  and does not gate it. No 100% board (there is no item counter).
- **Q:** Which mods apply? **Default (`revisit`):** the standard mod set (Sudden Death, Flashlight,
  No background, Hitboxes, Save states, Slow motion, Frame advance), with no game-specific mod and
  no restriction. Nothing in the game needs one: there is no cutscene gate and no secret-room
  requirement.
- **Q:** Which difficulties and categories become maps? Context: `selectroom` sets
  `global.difficulty` to 0, 1, 2 or 3 from the kid's x (A4-100), and difficulty changes play: at 0
  every save point exists and the bow follows the kid; at 1 the `@save_point_midiam` saves are gone;
  at 2 the Hard saves too; at 3 no save points remain (A4-098). Options: one map
  (difficulty 0), or one map per difficulty, with Any% and maybe 100%. **Default (`revisit` until
  the first public board):** four maps — working ids/names `normal` (difficulty 0), `hard` (1),
  `very_hard` (2), `impossible` (3), each Any% with `stripped_start.globals.difficulty`; the first
  map, played by a plain run, is `normal` (all saves and the bow). The names are display text and
  can be renamed. No 100% map until the secrets' effect is known; propose one then.
- **Q:** What exactly ends a ranked run? Context: no `game_clear` instance is placed and
  `[timing]` is still the converter placeholder. `room_4` holds the block-built boss
  (`@boss1creblock` ×15, `@boss1vanblock` ×3), `@huzisan` (9 events, collision with `@nasubu`,
  reads and writes globals) and two `@denki`; `@h_pbar` (the health bar) is created at runtime (one
  creator in the census). `@thankyou` is the only ending-like object. **Default (`revisit`, settled
  by #52):** the run ends on the tick the `room_4` boss dies; the ending text (`@thankyou`) and any
  return to the title are after the clear and not timed. Implement it as a `game_clear` created at the boss's death so the
  end trigger is `run_end`, not a bare `run_end` with an inert object; if #52 finds a warp to an
  ending room, use `enter_room` instead. No secret is required to clear unless #52 says otherwise.
- **Q:** Are `room_5` and `room_6` part of the game? Context: both are 800×600 with a `kid_start`,
  terrain and a `@roomout` back to `room_2` (`h`/`m`), but no placed warp, `@roomout` or object
  that changes room leads into them. Apart from the `@roomout` back to `room_1`, the only room
  change in `room_2` is `@obj_8` (one target, most likely `room_3`, the room that must be reached);
  `@obj_7`'s `instance_change` could open a path at runtime if it becomes a warp. Options:
  (a) development leftovers, (b) bonus rooms behind the ticket/osechi secrets, (c) a fifth and sixth
  stage. **Default (`revisit`):** unreachable leftovers — keep them in the package and in Classic's
  rooms, but do not map them or count them in the ranked path. If the user wants them playable, add a `bonus` map once #52 finds how the
  original reaches them.
