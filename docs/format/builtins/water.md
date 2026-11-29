# `water`

Collision with either kid (one event per kid). In this order: `fall_cap`, then `refresh`, then `air_jump`. Source: `crates/sim/src/builtins/water.rs`.

| Param | Type | Default | Meaning |
|---|---|---|---|
| `variant` | 1, 2, 3 | 1 | Picks the class `water1`, `water2` or `water3` (the loader, `objects.rs`). On a placed instance, a variant other than its kind's gives it a derived kind (`water[variant=2]`, objects.md, Params that pick a class or an event set). |
| `fall_cap` | real | 2 | A downward speed above the cap is set to it. For the flipped kid "down" is up (speed times gravity sign). -1 is no cap (LR tipDJump, RBF object945). |
| `refresh` | `none`, `on_touch` | `none` | `on_touch` refreshes the air jump (`kid::api::refresh_air_jump`). |
| `air_jump` | `none`, `press_if_no_djump`, `djump_ignoring_flag` | `none` | `press_if_no_djump`: Jump pressed this tick and no double jump left sets `vspeed` to minus the jump speed (LR tipWater, SHO mizu01, ANI mugenjump). `djump_ignoring_flag`: the same jump whether or not `djump` is set, then `djump` is cleared (JUN objwater2). |
| `cur_jumps` | 0 to 3 | none | Sets the kid's Kaenbyou engine jump counter on touch (kaenbyou objWater2: 2). Format-0 legacy alias (`kaenbyou`), moves in [#1268](https://github.com/nugamus/iwbtg-collection/issues/1268). |
| `release_same_tick` | bool | false | When Jump was released this tick, runs the kid's variable-jump release now (`kid::api::run_jump_release`; WAN water, ANI mugenjump, RBF object945). |
| `air_jump_speed` | `fixed_7`, `kid_jump2` | `fixed_7` | The air jump speed: 7, or the kid's second jump speed. |
| `area_left`, `area_right`, `area_top`, `area_bottom` | real | none | NY water: all four, or none. The water has no collision event; each Step, every kid whose origin is strictly inside (`left < x < right`, `top < y < bottom`) gets the same effects. Format-0 legacy alias (`eat-the-new-year`), moves in [#1268](https://github.com/nugamus/iwbtg-collection/issues/1268). |
| `angle_step` | real | 0 | Added to `image_angle` every Step, with no wrap (showdown hidariSuityuu02 `1`, migiSuityuu02 `-1`). A non-zero value gives the kind a Step event; the turn comes before the `area` test. Their Create `image_angle = 1` is written as the instance's `angle = 1`, not a param. Format-0 legacy alias (`showdown`), moves in [#1268](https://github.com/nugamus/iwbtg-collection/issues/1268). |
| `destroy_outside_room` | bool | false | Outside Room destroys the instance (showdown mizu01: its run-time copies from object879 and object924 drift out of the room). |
| `ground_jump` | bool | false | Accepted. The full jump from 1 px above the water is the kid's: it tests the class (`water1` allows it, `water2` and `water3` do not), set by the loader. |

OPEN, not done:
- A water turned off the quarter turns can't collide yet: the sim refuses a mask at an angle that is not a multiple of 90 (C3; research#16, #630), so a spinning water with a sprite stops the run the first time its mask is placed. showdown room044 needs it.
- NY's `area` edge handling is untested in the recorder (kid-a4-water stayed inside).
- The double-jump sound is the client's.
