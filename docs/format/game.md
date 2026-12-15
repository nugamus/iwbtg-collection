# Manifest: `game.toml`

Part of [format v0](v0.md); format 1 changes are in [v1](v1.md). Game-page metadata and who owns each field (package, catalog, server, deviation log) is [game-metadata.md](game-metadata.md); the fields it marks proposed are not part of format 1 yet.

```toml
#:schema ../../client/docs/format/schema/v1/game.schema.json
format = 1                       # format major version (integer)
id = "rely_the_needle"
previous_ids = ["old_id"]        # optional; ids this package was published under before a rename (#1187)
title = "I Wanna Rely The Needle"
version = "1.0.0"                # version of our port (semver)
source_version = "4.2"           # version of the original we ported
engine_pack = "yuuutu"           # engine pack in games/_engines/, optional
ruleset = "gm8@0"                # ruleset and built-in revision (decision 0005); format 0 wrote engine_rev = 0
runner = "gm80"                  # gm80 | gm81 | gms: the original's runner, provenance (GMS keeps the GM8 defaults until research#179)
physics = "physics.toml"
start_room = "title"
tick_rate = 50                   # default room speed; rooms may override
max_ticks = 1_080_000            # the server rejects longer replays (6 hours at 50)
object_order = [                 # event and collision order; every kind used must be listed
  "kid", "block", { kind = "spike", dir = "up" }, { kind = "spike", dir = "down" },
  "save", "warp", "platform", "trigger", "@boss1",
]
room_order = ["title", "room_1", "room_2"]   # optional; GM room order for room_goto_next/previous
tags = ["needle", "trap"]        # optional; 1 to 3 core genre tags (game-metadata.md, Core tags)

[compat]                         # decision 0005; required from format 1
profile = "gm8/a1@1"             # the package's family bundle; format 0 may leave it out (inferred from the physics preset)

[[compat.deviation]]             # one declared deviation from the ruleset's closed catalogue
id = "save.position"
value = "xy_base100_bytes"
why = "the original stores the position in bytes"
impact = "F1"
evidence = "trace:rely/room-1"
issue = 1234

[engine]                         # optional; engine settings
new_game_room = "room_1"         # where a new game starts; default start_room (with a warning)
boot = ["@world"]                # persistent kinds created before the first room; default the world kind
uninit_reads_zero = true         # GM "treat uninitialized variables as 0"; default true
float_model = "f64"              # runner number model; only f64 so far
first_runtime_id = 105106        # GM8 id of the first instance created at run time; optional (see Rooms, gm_id)
roles = { kid_bullet = "@bullet", bow = "none" }   # which kind the sim spawns for an engine role
reset_globals_on_room_change = ["trigger", "trigger_ready"]   # package globals a room change clears (see Room-change globals)

[engine.restart]                 # the retry key (R)
kind = "room_goto_saved"         # game_restart_via_boot | room_goto_saved | showdown_load | recreate_in_place
trigger = "step_pressed"         # key_press_event | step_held | step_pressed | step_pressed_unless_paused
excluded_roles = ["title", "menu"]
# a death-only save that adds no death (wanna saveDeathTime): death_on_restart = "nothing" with kid_steps.save_death_time = true
# death_on_restart = "nothing" | "save_counters" | "save_counters_per_kid"   # per kid: one death for each live kid, none with no kid (showdown)
kid_steps = { add_time = 2, save_death_time = true, clear_frozen = true }   # kid-side steps, all off by default: add_time (ticks added to the play timer first), save_death_time, clear_frozen (frozen and frozen2, globals and every kid), release_death_sound (B: stop the death sound, restore the music volume and destroy the `death_sound` object before the retry), reset_jump_values (showdown; the new kid's jump values, speeds and jump flags), clear_triggers (showdown; the trigger arrays and `global.triggered` after the load)

[engine.reset]                   # the reset key (F2)
kind = "game_reset"              # delete_temp_and_restart | game_reset
trigger = "key_press_event"

[defaults.spike]                 # default sprite, mask, visibility and depth of a bare built-in, per variant
sprite = "spike_up"
# visible = false                # GM `visible`; absent keeps the built-in's (true). An instance key overrides it
# depth = -50                    # GM `depth`; absent keeps the built-in's (0). An instance key overrides it
variants = [{ dir = "down", sprite = "spike_down" }]

[[creators]]
name = "<creator>"
role = "author"                  # author | co-author | music | art | tester | other

[source]
url = "https://delicious-fruit.com/game/19483"
permission = "community-assumed" # granted | community-assumed | pending | revoked
permission_date = 2026-10-24     # when the status was last set
permission_note = ""             # where the permission came from, or why it is pending
release_date = 2013-07-14        # the original's release, for the asset origin credit

[budget]
ops_per_tick = 1_000_000         # script budget units per tick; hard cap 2_000_000

[timing]
start = { trigger = "run_start" }
end = { trigger = "run_end" }
require_stages = true           # ranked: every stage must fire before `end`
required = [                    # ranked: unordered content, each reached once before `end`
  { trigger = "enter_room", room = "boss1" },
  { trigger = "global", name = "bossitem", index = 1 },
]
stages = [
  { id = "stage1", name = "Stage 1", trigger = "stage1_clear" },
  { id = "boss", name = "Boss", trigger = "boss1_dead" },
]

[[maps]]                         # optional; see Maps
id = "medium"
name = "Medium"
difficulty = "Medium"            # the original's built-in difficulty, as the game names it

[[maps]]
id = "hard_any"
name = "Hard Any%"
difficulty = "Hard"
category = "Any%"
end = { trigger = "enter_room", room = "ending" }   # timing keys left out come from [timing]
stripped_start = { globals = { difficulty = 2 } }   # optional; overrides [stripped].start key by key

[stripped]                       # optional; ranked (stripped) mode, see Stripped mode
start = { room = "stage1_01", globals = { difficulty = 1 } }   # where a ranked run starts
cutscenes = [                    # the ranked timer is frozen while one holds
  { id = "boss_intro", kind = "@boss_intro" },
  { id = "ending", room = "ending" },
]
dialogues = [                    # text that waits for a press: frozen, and advances on its own
  { id = "shopkeeper", kind = "@textbox", advance = "shoot", timeout_ticks = 150 },
]

[stripped.cut]                   # what stripped mode leaves out
rooms = [
  { room = "intro", to = "stage1_01" },
]
kinds = ["@tutorial_sign"]
instances = [
  { room = "stage1_01", name = "save_hint" },
]

[save]                           # optional; the package globals the save file persists (#1775)
globals = ["flag1", "item1", "boss1"]   # see Save globals

[tricks]                         # keys: research/specs/tricks.md, Format keys
distance_vines = "on"            # on | off | required (off only on a switch)

[[third_party]]
path = "music/stage1.ogg"
what = "Stage 1 music"
owner = "<rights holder>"
license = "unknown"              # SPDX id, or "unknown"
status = "to-clear"              # cleared | to-clear | excluded-from-public

[music.stage1]                   # optional per-track settings; may move to music/<id>.toml
volume = 1.0

[[changelog]]                    # optional; the port's history, newest first (game-metadata.md)
version = "1.0.0"                # the package version it describes; the first entry is `version`
date = 2026-11-20                # a date without a time
notes = "First release."         # one line of display text

[previews]                       # optional; one PNG per stage (game-metadata.md, Stage previews)
"medium/stage1" = "art/previews/medium_stage1.png"   # key is <map>/<stage>

[preview]                        # optional; the music clip on the game page
track = "stage1"                 # a music id of the package, or engine:<pack>/<id>
start_seconds = 42               # where the clip starts, 0 to 3600

[key_art]                        # optional; see Key art
image = "art/key.png"            # the game's art, 1920 x 1080 recommended
maps = { hard = "art/key_hard.png" }   # optional per-map override, keyed by map id

[controls]                       # optional; what the game's extra actions do
extra1 = "Teleport"              # extra1 to extra4: a label for each one the game uses
```

Field rules:

| Field | Required | Meaning |
|---|---|---|
| `format` | yes | Format major version. The client reads every version up to its own. |
| `id` | yes | Package id, snake_case. Stable forever; leaderboards key on it. |
| `previous_ids` | no | Ids this package was published under before a rename, in the order the client tries them. The client keys the save file on `id`, so it finds a save written under one of these and moves it to `id` (#1187). Not part of the `gameplay_hash`. |
| `title` | yes | Display title. |
| `version` | yes | Semver of our port. For humans. |
| `source_version` | no | Version of the original. |
| `engine_pack` | no | Engine pack id ([engine packs](engine.md)); the pack must be bundled. |
| `ruleset` | format 1: yes | `<name>@<rev>`: the ruleset and its built-in behavior revision ([architecture](../ARCHITECTURE.md), [below](#ruleset-and-compatibility-profile)). Format 0 may leave it out. |
| `engine_rev` | format 0: yes | The format-0 spelling of the built-in revision. Format 1 refuses it: the revision is in `ruleset` ([v1](v1.md)). |
| `runner` | yes | `gm80`, `gm81` or `gms` ([the runner field](#the-runner-field)). Records the original's runner for provenance: all three use the same simulation rules (research#15), and GMS keeps the GM8 defaults until research#179. A difference found later becomes a `RunnerRules` field. |
| `physics` | yes | Path to the physics profile. |
| `start_room` | yes | First room. |
| `tick_rate` | no | Default room speed, 50 if absent. |
| `max_ticks` | yes | Upper bound for a replay. |
| `object_order` | yes | Rank order of every kind placed or spawnable. An entry is a kind name or a selector `{ kind = "spike", dir = "up" }` that matches instances by their params, so originals that collapsed into one kind keep their original order (R2). A merged kind's directions are ordered with one selector each: `{ kind = "slope", shape = "rise_left" }` ranks the mirrored slope apart from plain `"slope"`, as the original's nanameblockR and nanameblockL do (COL-062). An instance takes the first matching selector of its kind, else the plain entry. The research converter emits it from the original's object order. |
| `room_order` | no | GM room order for `room_goto_next` and `room_goto_previous`. Rooms not listed follow in path order. |
| `[engine]` | no | `new_game_room`, `boot`, `uninit_reads_zero`, `float_model`, `first_runtime_id` (the GM8 instance id the first instance created at run time gets: the game file's last-instance-id + 1, above every `gm_id`; see [Rooms](rooms.md)), `roles` (engine role to kind: `world`, `kid`, `kid_flipped`, `kid_bullet`, `bow`, `blood`, `blood_emitter`, `game_over`, `playerface`, `death_sound`; `"none"` when the game never spawns one), `[engine.restart]` and `[engine.reset]` (restart and reset models, sim plan 4.3), and `reset_globals_on_room_change` (package globals a room change clears; see [Room-change globals](#room-change-globals)). |
| `[defaults.<kind>]` | no | Default `sprite`, `mask`, `visible` and `depth` of a bare built-in kind, plus `variants` tables that match param values (`dir = "down"`) and give their own `sprite` or `mask`. An instance key of the same name overrides `visible` and `depth`. |
| `[[creators]]` | yes, at least one | Name and role. |
| `[source].url` | yes | Original game page. |
| `[source].permission` | yes | `granted`, `community-assumed`, `pending` or `revoked`. A `revoked` package is never loaded, built or served. |
| `[source].permission_date`, `permission_note` | no | Audit trail. |
| `[source].release_date` | no | The original's release, a local date. Asset origin credit and the year ([game metadata](game-metadata.md#release-date)). |
| `[budget].ops_per_tick` | no | Default 1,000,000, hard cap 2,000,000 ([scripts](script-host.md#scripts)). |
| `[timing]` | yes | `start` and `end` triggers, `stages` in order (each ends at its trigger), and the ranked rules `require_stages` and unordered `required`. See [Timing triggers](#timing-triggers). |
| `[[maps]]` | no | `id`, `name`, optional `difficulty`, `category`, `version`, optional `start`, `end`, `stages`, `require_stages`, `required` that override `[timing]`, and optional `stripped_start` that overrides `[stripped].start`. See [Maps](#maps). |
| `[stripped]` | no | Ranked (stripped) mode: `start` (room and globals), `cut` (rooms, kinds, instances), `cutscenes` and `dialogues`. See [Stripped mode](#stripped-mode). |
| `[save]` | no | `globals`: the package globals the save file persists across a reload, by name. See [Save globals](#save-globals). Counts for the `gameplay_hash`. |
| `[tricks]` | no | Trick switches and labels. The keys are the table in `research/specs/tricks.md`, section Format keys (`[tricks]`): a trick id without its `trick.`, `input.` or `bug.` prefix (`restart_glitch`, `ad_align`, `drift_28_second`). Each key has a type. A `switch` key is an engine behavior the package declares `on` or `off`. An `emergent` key follows from the physics profile, kid family and objects, so `on` and `required` only label it, and `off` is an error. A key that is not in the table, and a key of type `unknown` (`shift_buffering`), is an error. A switch marked `required` needs its switch on in the physics profile: the loader checks `dual_shift`, `restart_glitch` and `sub_frame_tap`, the last two needing `[input] walk = "direct_latch"`; the switches of `ad_align` and `disable_cancels` are not in the profile yet, and `vdiet`, `coyote_time`, `jump_buffer`, `numpad_cancel`, `cactus_phantom_release`, `water_full_jump_1f`, `water1_low_check`, `restart_f2_same_frame` are never on. |
| `[key_art]` | no | `image` (the game's key art) and `maps` (per-map overrides, map id to path). See [Key art](#key-art). |
| `tags` | no | 1 to 3 core genre tags from the closed set `needle`, `avoidance`, `adventure`, `boss_rush`, `gimmick`, `trap`, `puzzle`, `medley` ([game metadata](game-metadata.md#core-tags)). Display-only. |
| `[[changelog]]` | no | The port's history, newest first: `version` (semver, unique, the first entry is the package `version`), `date` (without a time) and `notes` (one line). See [Changelog](#changelog). Display-only. |
| `[previews]` | no | One preview PNG per stage, keyed `<map>/<stage>`, following the [key art](#key-art) image rules. See [Stage previews](#stage-previews). Display-only. |
| `[preview]` | no | `track` (a music id of the package, or `engine:<pack>/<id>`) and `start_seconds` (0 to 3600): the music clip on the game page. See [Music preview](#music-preview). Display-only. |
| `[controls]` | no | A label for each generic extra action the game uses: `extra1` to `extra4`, one line of 1 to 24 characters ("Teleport", "Nudge left"). The client shows a game's labels where the player binds keys and in the HUD's input display, and shows only the extra actions a game labels. Every extra action the game reads (its physics `events.keys`, its scripts) should have one. Labels are cosmetic: they are not in the gameplay hash. |
| `[[third_party]]` | yes, one per file that is not the creator's own work or ours | `path`, `what`, `owner`, `license`, `status`. Commercial music, Kayin's sprites and engine assets all go here. |

## The runner field

`runner` records the original engine for provenance. It accepts `gm80`, `gm81` and `gms`. All three use the same simulation rules, and GMS keeps the GM8 defaults until research#179 settles its rule values; a difference found later becomes a `RunnerRules` field, never a branch in built-ins.

Format 0 predates the `gms` value, so the frozen `docs/format/schema/v0/game.schema.json` deliberately stays without it: #982 added `gms` to `RunnerSchema` and `docs/format/schema/v1/` only. A format-0 package with `runner = "gms"` loads, but an editor pointed at the v0 schema will not complete it. Do not unfreeze v0 to add the value; [v1](v1.md) records the same decision.

## Ruleset and compatibility profile

Decision [0005](../decisions/0005-standard-mechanics.md) splits a package's behavior into a **ruleset** (the engine's semantic contract), an engine-defined **compatibility profile** (a data bundle inside that ruleset plus declared deviations) and `physics.toml` (per-game tuning and event lists). Both formats read the first two as declarations only; they cannot change a run until the profile layer can apply a value (#1160).

- **`ruleset = "<name>@<rev>"`.** Required in format 1, where it replaces `engine_rev` ([v1](v1.md)). In format 0 it is optional: absent means `gm8` at the package's `engine_rev`, and a written revision must equal `engine_rev`, so `ruleset = "gm8@0"` is the explicit spelling of the absent field. The only ruleset this build implements is `gm8`; `standard@1` is not implemented yet.
- **`[compat] profile = "<ruleset>/<family>@<n>"`** (`gm8/a1@1`). Required in format 1. In format 0, absent means the bundle of the physics preset's family: `a1` to `a5`, `b` or `c`. The known bundles are revision 1. A different family, an unknown name or another revision is an error. A profile is data: it cannot add code or supply a [runner-rule](../ARCHITECTURE.md) value.
- **`[[compat.deviation]]`** declares one difference the package keeps from the ruleset. Every entry has `id`, `value`, `why`, `impact` (`F1`, `F2` or `F3`), `evidence` and `issue`; a missing or empty provenance field is an error. The ids form a **closed catalogue** in `crates/format/src/compat.rs`: `save.position`, `jump.cancel`, `jump.air`, `jump.water_air`, `fall_cap.rule`, `flip.model`, `platform.take`, `ice.model`, `input.walk`, `input.vine_keys`, `vine.model`, `gravity.reapply`, `slope.mirror_contact` and `slope.downhill`. Each selects an existing enum value and no other field. An unknown id, a value of the wrong type, or a value outside the entry's set is an error.
- **A declaration resolves to what the package already does** (both formats, until #1160's profile layer). The declared profile must name the physics preset's family, and each deviation must name the value the game's physics profile already resolves to (and no room profile may resolve it differently). Otherwise the loader errors with what the package resolves to. Because of that, `ruleset` and `[compat]` are removed before the `gameplay_hash` is computed: writing the explicit fields keeps the hash of the package without them. **The normalization stops there:** a declaration that changes behavior is a format-1 path and must enter `gameplay_hash` (user decision 2). Format 0 cannot hash one because it rejects it. Format 1 hashes `ruleset` and `[compat]` as written (they are no longer removed), so a later behavior-changing profile or deviation is a new board.
- `iwbtg pkg check` prints the resolved values (`ruleset: gm8@0`, `profile: gm8/a1@1`, `deviation: save.position=xy_base100_bytes`).
- **A save or replay checkpoint records the resolved `ruleset` and `profile` ids** (#1263), so the file names the behavior it was written under; loading one whose ids differ from the package's resolved values is refused with both named.

## Timing triggers

The triggers form one chain, evaluated at the end of every tick: `start`, then each stage in order, then the map's unordered `required` entries, then `end`.

- Vocabulary: `run_start` (true at once: the run starts on its first tick), `run_end` (true in the tick `game_clear` ends the run) and `enter_room` with `room = "<id>"` (true while the kid's world is in that room).
- A stage's `name` labels the segment its split **ends**: `{ name = "Block needle", trigger = "enter_room", room = "roomp1" }` names the stretch that entering `roomp1` finishes. The last segment, which `end` finishes, has no stage of its own; the client calls it `Stage N` (#2116). A port whose `name`s follow the original's convention of naming the room a split enters ("Stage 2" on entering `room_2`) keeps them and adds `label = "Stage 1"`: players read the `label`. `label` is display only and not part of `gameplay_hash`.
- Each trigger fires at most once. Nothing fires before `start`. A stage is looked at only after the stage before it fired, so stages never fire out of order. Several triggers can fire in one tick. `end` can fire with stages or requirements still unreached. After `end` nothing fires.
- A split is its chain index and the tick it fired at. The tick is the number of ticks run so far, so `run_start` is tick 1 and a run's time is `end - start` in ticks. Indices are 0 for the start, `1..=stages.len()` for the stages in order, `stages.len() + 1 ..= stages.len() + required.len()` for the requirements by their declaration order, and `stages.len() + required.len() + 1` for the end.
- **Required content** (#1937) is what makes `end` a clear. `require_stages = true` demands that every stage fired before `end`; a ranked run that reaches `end` with a stage unreached is not a clear. `required` lists content the run must reach in **any order**, each entry once: `{ trigger = "enter_room", room = "boss1" }` (the kid's world entered that room) or `{ trigger = "global", name = "bossitem", index = 1 }` (the package global named by `name` is set; with `index`, that element of the array must be set instead). Both only apply to a ranked (stripped) run; Play original ignores them, so Classic is unaffected. A requirement fires on the first tick its condition holds, and its split is recorded in the order reached, so a hub map's splits need not ascend by index.
- A ranked `end` that fires with required content missing is **not a clear**: the sim reports the missing ids (`Sim::missing_required`, `Sim::cleared`), and `iwbtg replay verify` reports `mismatch: required <id> not reached`, where `<id>` is a stage id or the requirement's room id or `name[index]`. The sim still records the `end` split, so a bad run's splits and time can be compared.
- `iwbtg replay run` prints the splits as `<index>@<tick>`.
- A `.iwbr` replay (stored in `replays/` or submitted) uses replay format 2: its header carries the run's mods as a bit set (Sudden Death, visual mods, practice assists; [replay format, Mods](../ARCHITECTURE.md)). Format 1 files, which had no mods field, are no longer read. None were ever stored. Under Sudden Death a run ends on the tick of its first death, so its `end` trigger can only fire in a deathless run.

## Maps

A package holds every map of its game: each built-in difficulty, each category (Any%, 100%, True Ending) and each version, like the beatmaps of an osu! set ([content](../content.md#package-file)). Game select lists the game once and expands it into its maps. Each map has its own timing chain and its own leaderboard.

- `id` is the map's snake_case id, unique within the package. Stable forever: leaderboards key on (package id, map id, `gameplay_hash`).
- `name` is shown in game select. `difficulty` names the original's built-in difficulty, `category` the run category; both are display text and optional. `version` is the original's version the map plays, default `source_version`.
- `start`, `end`, `stages`, `require_stages` and `required` work as in `[timing]` ([Timing triggers](#timing-triggers)); each key a map leaves out comes from `[timing]`. `stages = []` is a map with no splits. The stage rules hold per map: stage ids unique, no two stages on one trigger, no stage on the start trigger. A hub map lists its areas in `required` (unchecked order) instead of `stages` (checked order).
- Without `[[maps]]` the package has one map, id `main`, named after the game and timed by `[timing]`.
- The loader resolves each map's triggers like `[timing]`'s (the vocabulary, and `enter_room` rooms must exist) and returns every map's chain (`LoadReport::maps`). It warns when an `enter_room` room cannot be reached ([Validation](validation.md) step 7).
- `name`, `difficulty` and `category` are left out of the `gameplay_hash`, so renaming a map keeps its board; the timing keys count.
- `stripped_start` is the map's ranked start point (`{ room, globals }`, [Stripped mode](#stripped-mode)): how the map selects the original's difficulty or version once the menus are cut. Keys it leaves out come from `[stripped].start`; `globals` merge by name, the map's value winning. A Play original run picks the difficulty in the game's own menu, as the original does.
- **Running a map** (#505). A run plays one map (`SimOptions::map`; the loader puts every map's chain and merged ranked start in `GameDef::maps`, leaves `GameDef::timing` at its default so the chain is never duplicated after load, and every reader goes through `GameDef::map_timing`; a definition built by hand with no maps uses `timing` as the fallback). Its splits and ranked time follow that map's chain, in both play modes; a ranked (stripped) run also starts at the map's `stripped_start`. Play original still starts in the game's own menu. A run with no map given plays the first map (`main` without `[[maps]]`); a map id the package does not have stops the run before its first tick. The replay header records the map id (replay format 5), and `iwbtg replay run --map` picks it for an `.inputs` file.

## Stripped mode

Ranked (stripped) mode plays the game without its frame: no title screen, menus, file select or difficulty select ([product](../decisions/0006-product.md)). `[stripped]` says how, per package. What a given game cuts, where its ranked run starts and which parts are cutscenes is decided per game in `docs/games/<game-id>.md`, never guessed by a porter or agent. Play original ignores `[stripped]`. All of it counts for the `gameplay_hash`. Without `[stripped]` a ranked run starts in `[engine].new_game_room` and nothing is cut or frozen.

- **`start`**, the ranked start point: `room` is the room a ranked run starts in (default `[engine].new_game_room`, else `start_room`). `globals` are set before that room's creation, in place of what the skipped menus set (`difficulty`, a save slot, a version flag). Names are GML variable names; values are a number (or `{ bits }`), a string, or a boolean (true is 1), as in `set_global`. A map's `stripped_start` overrides it key by key ([Maps](#maps)). The ranked timer starts on the first input after the start ([product](../decisions/0006-product.md)); the run ends at the map's `end` trigger.
- **`[stripped.cut]`**, what is left out:
  - `rooms`: `{ room, to }`. Any room change to `room` (warp, `room_goto`, `room_goto_next`, a save load) goes to `to` instead. A `to` room cannot be cut itself, and the ranked start room cannot be cut.
  - `kinds`: placed instances of these kinds are not created when a room loads, and room `spawn` actions of them do nothing. Scripts are not affected: a script that creates a cut kind still creates it.
  - `instances`: `{ room, name }`, one placed instance by its `name` in that room.
- **`cutscenes`**: regions that freeze the ranked timer. Each has an `id` (unique among cutscenes and dialogues) and exactly one condition: `kind` (holds while any instance of that kind exists) or `room` (holds while the kid's world is in that room). Ranked time is the run's ticks outside every region. The player can always skip one: the client runs the region's ticks at once without drawing them, so the replay and the sim do not change (`Sim::in_region`, the client's skip-cutscene key, #573).
- **`dialogues`**: cutscene regions for text that waits for a press. Besides `id` and the condition they name `advance`, the action the original reads to go on (an action name: `jump`, `shoot`, `accept`, ...), and `timeout_ticks` (at least 1). While a dialogue region holds, the sim counts the ticks since the region began or since the last press of `advance`; when the count reaches `timeout_ticks`, the sim presses `advance` itself in that tick (held and pressed for one tick). The press is derived, so replays never store it, and nobody gets free rest time in a text box.
- The loader checks that every room, kind and instance name resolves, that nothing is cut twice, that region ids are unique and that the ranked start room is not cut. A start global named `difficulty` also sets the engine's difficulty (what built-ins such as the bow read), so it must be a whole number from 0 to 255. A room's `set_global` and a script's `global.difficulty = v` set it with the same rule ([rooms](rooms.md), [scripts](scripts.md)), so a Classic game's own difficulty menu updates the same value without a `difficulty_warp` (#1742).
- **In the sim** (#561). A run has a play mode, `original` or `stripped` (`SimOptions::mode`, recorded in the replay header and hashed with the world). A stripped new game creates the boot instances, sets the start's `globals` (and the engine difficulty from `difficulty`), then enters the start room. Every room entry goes through the cut rooms: a request (`room_goto`, `room_goto_next`, a warp), `game_restart`'s first room, a start point and a save load. The start is the run's map's merged start (`MapDef::start`, [Maps](#maps), #505). The client buttons are #43.
- **Regions in the sim** (#34). `stripped::begin_tick` runs at tick row 0, before the input is latched, on the world as the previous tick left it. A tick that starts with any region holding is frozen; the timer's other ticks are ranked time (`TimingState::ranked_ticks`, `Sim::ranked_ticks`, the replay trailer's `ranked_ticks`). The tick the start trigger fires in is not the timer's, the tick the end fires in is, so ranked plus frozen ticks is `end.tick - start.tick`. A dialogue's count goes up once per tick it holds, goes to 0 on a real press of `advance` (holding is no press) or when the region stops holding, and in the tick it reaches `timeout_ticks` the frame gets `advance` held and pressed and the count goes back to 0: with `timeout_ticks = 150` the first derived press is the region's 150th tick. Play original has no regions.
- **The derived press is press-only** (#574). It sets `advance` held and pressed for its one tick and adds no `released` edge on the next tick: the next tick runs exactly as the player's frame says. The reason is what the 20 games' text reads. Their text is shown by the runner's modal `show_message` box (13 pause boxes, signs, endings, RBF's quiz), which the runner's own dialog closes rather than game input, or opened by a press: signs use a "Key up pressed" event or an Up press check. No game has a Key Release event, and the only `keyboard_check_released` reads in the input survey are the kid's jump cut (research `specs/gm8/README.md`, events used by the 20 games and How the 20 games read input; `specs/mechanics.md`, builtin.sign and Client features implied). So no text box waits for a release. If a port ever adds one, `advance` gets a `released` edge then, decided in that port's issue.
- **No stripped-mode query for scripts** (decided in #561, `revisit`). Scripts behave the same in both modes; everything stripped mode changes is data in `[stripped]`, so a port's two modes cannot drift apart in code and a reviewer sees every ranked difference in `game.toml`. If a game needs a script to know (for example a menu object that also runs in play rooms), a query can be added later without breaking any package.

## Save globals

The standard checkpoint carries the room and spot, facing/flip, difficulty, the death and time counters, the boss and item words, the clear flag and the true progress flags (`Checkpoint`, [rooms](../ARCHITECTURE.md); #1384). A port whose original save stores more — a ticket, a boss stage, a version flag in its own `global.<name>` — declares those names here and keeps writing them as ordinary globals, so its scripts and every `global.*` reader stay unchanged (#1775).

```toml
[save]
globals = ["flag1", "item1", "boss1"]   # the values a save captures and a load sets again
```

- A save point (and the first-play or creation-code save) captures the **scalar** value of each declared global that is set when it writes: a number or a string. A declared name the run has not set is not captured. An instance reference and an array are not saved values (an instance id is a runtime identity a later run cannot reuse; an array is mutable state), so a declared global holding one is not captured and a load clears it; persist progress as a number, a string or a flag (#1384).
- A load sets every declared global before the room's creation code runs: a name the save carries gets its saved value, and a declared name it does not carry is cleared, like the boss and item words. Only the package's own declared names are restored, so a save cannot create or write a global the package did not declare.
- Names are GML variable names (letters, digits and `_`, not starting with a digit) and are interned at load, so their ids do not depend on write order. A name the checkpoint already carries in its own field (`difficulty`, `death`, `time`, `savenum`, `clear`) is refused, and so is a name declared twice.
- The declaration is **gameplay**: it changes what a retry-from-save and Classic's own Continue restore, so `[save]` is part of the `gameplay_hash`. A package that starts persisting a global is a new board. A package without `[save]` hashes exactly as before.
- The values live in the one global store (`World::globals`) and are hashed there; the slot's and checkpoint's copy is the persistence for a reload (checkpoint format 3; a format 2 checkpoint reads with none). See [Save globals in the sim](../ARCHITECTURE.md).

## Room-change globals

The original's `roomChanger` (and `loadGame`, which a retry calls before it asks for the saved room) clears some of the game's own `global.*` buses, so a new room's objects rebuild them from zero. A port declares those names in `[engine]`; the sim clears each one from the global store on every room change, before the new room's creation code and Create events run (#333).

```toml
[engine]
reset_globals_on_room_change = ["trigger", "trigger_ready", "reiza", "reiza_ready"]
```

- A cleared name reads as 0 until its objects set it again (the run's init policy: 0 under gm8). A name the run never set needs no clearing, and only the package's own names are cleared.
- The run's first room entry (no room left) and `game_restart`'s boot room are not room changes; `game_restart` clears every global already.
- It applies to every room change: a built-in `warp`, a script's `room_goto`, and a retry, which ends in a room request. A package that declares none is unchanged.
- Names are GML variable names and are interned at load. The declaration is **gameplay** and counts for the `gameplay_hash`.
- This list is for package globals. An engine store another mechanism clears — `[engine.restart] kid_steps.clear_triggers` clears `MechGlobals` — stays out of it.

## Key art

Key art is the picture behind every screen of the background system (game select, loading, gameplay, pause, results; [product](../decisions/0006-product.md)) and on the game's panel in the game select list. It never changes the sim, so `[key_art]` and the image files are outside the `gameplay_hash`.

- `image` and each `maps` value are paths inside the package to a PNG (the usual place is `art/`). They follow the image rules in [Assets](assets.md): at most 4096 px on a side.
- Recommended: **1920 x 1080 (16:9)**, the size the phase 6 mockups are drawn at (`docs/design/mockups/m4/`). The client scales it to cover the window, crops what does not fit, blurs it with the player's blur slider and dims it, so keep the subject near the centre and avoid small text. A picture that is not 16:9 (within 1%) or smaller than 1280 x 720 gets a warning.
- `maps` keys are map ids. A map with an entry shows that picture; every other map and the game itself show `image`. The loader rejects a key that is not a map id of the package (`main` when there is no `[[maps]]`).
- **Fallback** when there is no key art for the game or map: the background of the first ranked room. That room is the `[timing].start` room when the start trigger is `enter_room`, else `[engine].new_game_room`, else `start_room`. Its first background layer behind the instances (the `background` key, or the first `backgrounds` entry without `foreground`; image `backgrounds/<id>.png`) is used if it has one, else its `background_color`, else the client's own default backdrop. `iwbtg_format::key_art::resolve` gives the client this choice.
- `iwbtg pkg check` checks each path (inside the package, not under `tests/`, ends in `.png`, present), decodes the image, and checks its size.

## Core tags

```toml
tags = ["needle", "trap"]        # 1 to 3, from the fixed set
```

- The closed set is `needle`, `avoidance`, `adventure`, `boss_rush`, `gimmick`, `trap`, `puzzle` and `medley`. A package names one to three of them; an unknown tag is an error.
- Tags are package data, chosen by the porter. Free community tags belong to the server ([game metadata](game-metadata.md#free-tags)).
- Display-only: `tags` is outside the `gameplay_hash`.

## Changelog

```toml
[[changelog]]                    # newest first
version = "1.2.0"                # the package version this entry describes
date = 2026-11-20
notes = "Fixed the boss softlock on the Hard map."
```

- `version` is a semver, unique in the list, and the first entry is the package's current `version`. `date` is a date without a time. `notes` is one line of plain display text.
- The list covers the port's history, not the original's. Display-only, outside the `gameplay_hash`.

## Stage previews

```toml
[previews]                       # one image per stage, optional
"medium/stage1" = "art/previews/medium_stage1.png"
```

- The key is `<map id>/<stage id>`; the map is `main` when the package has no `[[maps]]`. Every key must resolve to a stage of that map.
- The value follows the [key art](#key-art) image rules: a shipped PNG, not under `tests/`, at most 4096 px a side; 16:9 recommended. A stage without a preview shows the game's key art.
- Display-only, outside the `gameplay_hash`.

## Music preview

```toml
[preview]                        # the clip on the game page
track = "stage1"                 # a music id of the package, or engine:<pack>/<id>
start_seconds = 42               # 0 to 3600
```

- `track` resolves like every music reference: `music/<id>.ogg` in the package, or `engine:<pack>/<id>` in a bundled engine pack. `start_seconds` is 0 to 3600.
- Audio only: it never touches the sim or a replay, and is outside the `gameplay_hash`.
- `iwbtg pkg preview <pkg>` lists the package's music ids; `iwbtg pkg preview <pkg> --track <id> [--start-seconds <n>]` checks and writes the table (`n` defaults to 0).
