# 0001: Rhai is the package script language

Status: **owner-fixed** (the owner reopened the question and confirmed Rhai on 2026-11-02).

Scripts are the escape hatch for what data and built-ins cannot express: bosses, avoidance
patterns, special traps, menus. The language must expose only our API (no files, network, clock
or entropy), run under a step budget, give bit-identical results on Windows, Linux and wasm, stop
the game cleanly on any error, build inside `crates/sim` without Bevy, and be easy for agents to
read and write.

**Decision.** Rhai `=1.27.0` with `only_i64`, `no_time`, `no_module`, `no_custom_syntax`,
`no_closure`. The engine is built with `Engine::new_raw` and our own registered API (the default
engine's math package is platform libm and is banned in the sim). Every script call runs under an
operation budget; the static validator (`crates/sim/src/script/validate.rs`) rejects unknown
functions and state-changing calls in pure contexts at load time. Integer `/` returns a float,
as in GML.

**Consequences.** Package scripts are `.rhai` text, hashed into `gameplay_hash`. The API reference
is generated: `docs/format/script-api.md` and `iws.d.rhai` (`cargo xtask regen`). Porting GML:
Rhai `&&`/`||` short-circuit and GML does not, so ports use `&`/`|` around calls with effects.

```rhai
fn step() {
    if this.alarm0 <= 0 {
        instance_create(this.x, this.y, "bullet");
        this.alarm0 = 30;
    }
}
```
