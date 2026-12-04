# `blood`

One blood drop. Source: `crates/sim/src/builtins/blood.rs`.

- **Create** draws from the gameplay RNG in the recorded order (Confirmed (recorder), rely `num-rng-b.csv`): the frame `choose(0, 1, 2)`, then the gravity `0.1 + random(0.2)` (`-0.1 + random(-0.2)` when `flipped`). `image_speed` is 0.
- The emitter sets direction and speed after Create.
- **Outside Room** destroys it unless `outside_room_destroys` is false (eat-the-new-year, machinary: their drops are never destroyed).
- **Collision with a class in `stops_on`** (with the block's `blood_sticks` on): the drop moves to contact and its speed and gravity become 0 (kid/yuutu-showdown.md). The originals differ per game (#1956): most stop on block; animus and its family also on fake blocks (`niseblock`, `niseblock2`); showdown also on `blockKieru01`/`blockKieruUe` (fake blocks); `go-the-spook-house` stops on block, and its platforms inherit that event, so they stop too. A platform carries the block class, and a moving platform a package marks with `counts_as = ["moving_block"]` carries that too; where the original gives the child its own (empty) event that suppresses the parent stop (`clear-the-easy-miku-2`, `animus`, `slimetrap`, ...), listing the parent without the child adds a no-op handler instead. rely, poronkusema and get-the-rainbow-feather have no stopping event: `stops_on = []`. OPEN: the contact rule at fractional positions.

| Param | Type | Default | Meaning |
|---|---|---|---|
| `flipped` | bool | false | Negative gravity. The emitter passes it on. |
| `stops_on` | list of class names | `["block"]` | The collision classes a drop stops on: `block`, `platform`, `fake_block`, `moving_block`, ... Empty stops on nothing. |
| `sticks` | bool | true | Old one-class form, still read: false is `stops_on = []`, true is the default `["block"]`. Ignored when `stops_on` is given. |
| `outside_room_destroys` | bool | true | Outside Room destroys the drop. False for eat-the-new-year and machinary. |
