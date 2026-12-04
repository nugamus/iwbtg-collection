# `sign`

A sign that raises a text box (JUN, LT, ANI, FT, XIA). Source: `crates/sim/src/builtins/sign.rs`.

| Param | Type | Default | Meaning |
|---|---|---|---|
| `text` | text | required | The message. |
| `mode` | `on_up_press`, `while_overlapping` | `on_up_press` | `on_up_press`: each Step, Up pressed this tick while the sign overlaps a kid (FT object796, ANI kanbanED). `while_overlapping`: every tick a kid touches it (KID-C objSign). |
| `textbox_ticks` | whole number, 1 or more | 150 | Sim ticks the client keeps the box up after the last tick that raised it (3 s at 50 Hz). |

The sim emits `BuiltinOutput::TextBox { text, ticks }` on every tick the sign speaks; showing, wrapping and closing the box is the client's. Nothing reads it back. The client latches the text into a box that stays up for `ticks` sim ticks after the last tick that raised it. The original's box is a modal `show_message`, and no spec or trace yet says how it closes or how long it stays, so the duration is package data rather than client code: `textbox_ticks` defaults to 150 and a game sets its own when its spec or trace can say (#459).

**Loading.** Every param loads on an object file or a placed instance (`text` is free text). Tests in `crates/sim/tests/builtins_sign.rs`.
