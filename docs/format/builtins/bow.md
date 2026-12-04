# `bow`

The Medium-mode ribbon, persistent and cosmetic. The bare built-in is persistent by default (ROOM-017); an object file may still set `persistent = false`. It copies the first kid's position, scales and alpha (`kid::api::bow_snapshot`) in its `follow` phase; the 1-tick lag the traces show comes from dispatch order. With no kid the originals read the player's fields as 0, so the bow goes to (0, 0) at zero scales and alpha and stays invisible until the next kid; `no_kid = "keep"` (xia, machinary) keeps its last copy instead. Source: `crates/sim/src/builtins/bow.rs`.

| Param | Type | Default | Meaning |
|---|---|---|---|
| `follow` | `step`, `begin_step`, `end_step` | `step` | Copy phase (wanna and A3: `begin_step`; eat-the-lemon, xia: `end_step`). |
| `medium_only` | bool | true | Destroyed unless the difficulty is 0. |
| `destroy_in_select` | bool | true | Destroyed in a Select-role room. |
| `no_kid` | `zero`, `keep` | `zero` | With no kid: go to (0, 0) at zero scales and alpha, or keep the last copy (xia, machinary). |

The destroy check runs in Begin Step, Step and End Step (A3 does; the other games only name Step). OPEN: the flipped kid's `y + 1` (xia) and the lemon sprite swap.
