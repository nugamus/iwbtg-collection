# `game_over`

The GAMEOVER display, created by the kid's death. Source: `crates/sim/src/builtins/game_over.rs`.

| Param | Type | Default | Meaning |
|---|---|---|---|
| `offset_x`, `offset_y` | real | 400, 304 | Offset from view 0 (rely 400, 304; POR 480, 270; A2 and B 400, 300). |
| `view_relative` | bool | true | Create places it at view 0 plus the offset. |
| `delay` | real | 0 | Hidden for this many ticks (A2 and B: 30), shown by Alarm 0. |
| `fade_in` | real | 0 | Create sets the image alpha to 0 and each Step adds this up to 1 (rely and rain: 0.01). 0 shows the text at full alpha at once. |
| `overlay` | bool | false | Each Step adds 0.015 to a full-view black rectangle's alpha, up to 0.6 (`game_over::overlay_alpha`; rely). |
| `bob` | bool | false | Each Step moves the instance to `ystart + 32 * sin(phase)`, then adds pi/100 to `phase` (rely). |

The fades and the bob run in Step, as the originals' `Step` events do. The client draws the
overlay rectangle at the GAMEOVER's depth, just under its text, when `overlay_alpha` is above 0.
