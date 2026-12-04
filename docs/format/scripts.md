# Scripts: `scripts/<id>.rhai`

Part of [format v0](v0.md).

Scripts are Rhai under the IWS profile ([0001](../decisions/0001-script-language.md)). One file per scripted object (or shared by several objects of one game). Only `fn` and `const` items at top level. A `const` whose value is a literal (a number, a string, `true` or `false`, a number with a minus sign) is visible inside every function below it, as if the literal were written there; a const whose value is an expression works at the top level only, a const must be declared above the function that uses it, and its name cannot be reused for a variable or a parameter. The API is in [architecture](../ARCHITECTURE.md); the generated reference will be `docs/format/script-api.md`.

```rhai
// scripts/boss1.rhai
const SHOT_EVERY = 25;

fn create() {
    this.hp = 20.0;
    this.set_alarm(0, 50);
}

fn alarm(n) {
    if n == 0 {
        for i in 0..12 {
            instance_create("@orb", this.x, this.y, #{ speed: 4.0, direction: i * 30.0 });
        }
        this.set_alarm(0, SHOT_EVERY);
    }
}

fn collide(other) {
    if other.kind == "kid_bullet" {
        this.hp -= 1.0;
        destroy(other);
        if gm_le(this.hp, 0.0) {
            emit("boss1_dead");
            destroy(this);
        }
    }
}
```

`emit(name)` is the client's cue: it plays the package sound whose name is exactly `name` once, at full volume (the sidecar `volume` is ignored), with no loop and no music sync; a name with no such sound is silent ([Sounds and music](sounds.md)).

`draw(d)` is a valid event function (client only): inside it, `d.text("Hi", #{ x: 10.0, y: 20.0, align: "center" })` draws text and `d.sprite("bossicon1", #{ x: 10.0, y: 20.0 })` draws a package sprite (see [Draws](../ARCHITECTURE.md)). `x` is the alignment point, as `draw_set_halign`: `align` is `"left"` (the default), `"center"` or `"right"`. The example does not use it.

Globals are the game's run-wide variables: `global.hp = 20.0` writes, `global.hp` reads, and `global_set(name, v)`/`global_get(name)` are the same write and read. A name the package does not declare is created on first write, and an unset one follows the game's `[engine] uninit_reads_zero`. A global can hold an array (`global.flags = [0.0, 0.0]`, `global.flags[3]`, `push`/`pop`; [semantics](../ARCHITECTURE.md)). Two names are the engine's: `global.triggered` is the `trigger` built-in's last triggered name, and `global.difficulty` is the run's difficulty. A write to `global.difficulty` must be a whole number from 0 to 255 — the rule a ranked start's `difficulty` and a room's `set_global` use — and it sets the value the bow, save points and difficulty-dependent rows read, so a Classic game's own menu can choose the difficulty in a script (#1742). Reads of `global.difficulty` return that value, whatever set it: the start point, a save load, a warp or a menu. `global.savenum` is the save slot (1 to 3; the unset 0 names slot 1, the one save before the three-slot select): a script's write is what `save_exists`, `load_game`, `delete_save`, `save_info` and the next save point act on (#100).

Input is read: `input.held("jump")`, `input.pressed("jump")` and `input.released("jump")` read the tick's action frame ([the input contract](script-host.md#script-api-first-version)). The name is an action name (`left`, `right`, `up`, `down`, `jump`, `shoot`, `restart`, `suicide`, `skip`, `accept`, `back`, `menu`, `pause`, `mute`, `reset`, `extra1`..`extra4`; case-insensitive); an unknown literal is a load error that lists them. A script cannot set an action bit.

The raw inputs are readable too (#1954): `input.mouse_x()` and `input.mouse_y()` are the cursor in the same room pixels as `this.x`/`this.y`, `input.mouse_held(button)`, `input.mouse_pressed(button)` and `input.mouse_released(button)` take `"left"` or `"right"` (GML's `mouse_x`, `mouse_check_button*`), `input.last_key()` is the virtual-key code of the last key pressed this tick (GML `keyboard_lastkey`, 0 when none), and `input.any_key_pressed()` is GML's `keyboard_check_pressed(vk_anykey)`, true for a key bound to an action or not. This is what an original's own controls screen needs.

The one input a script writes is a key binding (#1954): `input.binding(action)` reads the virtual-key code bound to an action (the engine default, e.g. Shift for `jump`, until a script binds one) and `input.bind(action, key)` sets it, 0 clearing it. From the next tick on, the action's `held`/`pressed`/`released` come from the raw key of that code, replacing the keys the player's client binding gave it; actions a script never binds keep the client map. Persisting the key across a restart is the package's job: keep it in a saved global (`[save] globals`) and call `input.bind` with it when the game boots.

Limits: at most 256 KB per script file.
