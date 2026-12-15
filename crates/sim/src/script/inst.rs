//! The instance API of the script engine (architecture "Script API").
//!
//! A script sees an instance as an [`Inst`] handle. Instance ids are never reused, so a handle
//! to a destroyed instance stays safe: reads and writes through it are script errors, and
//! `exists(handle)` says whether it is still alive. Built-in fields are properties (`this.x`,
//! `this.hspeed`, ...); the package's custom variables (`GameDef::var_names`) are reached
//! through the same syntax (`this.hp`), by the string indexer.
//!
//! Every number a script reads is a FLOAT. Setters and arguments accept an integer literal too
//! and convert it, so `this.x = 5` works.

use std::rc::Rc;

use rhai::{Array, Dynamic, Engine, ImmutableString, Map};

use super::api::runtime_error;
use super::array::{dynamic_to_value, value_to_dynamic};
use super::budget::cost;
use super::docs::Docs;
use super::host::Shared;
use crate::alarm;
use crate::collide::bounce::{Against, move_bounce, move_bounce_target};
use crate::def::class::{kind_classes, kind_params, picks_other_kind};
use crate::def::physics::FlipKind;
use crate::def::script::ValueModel;
use crate::def::{ClassMask, GroupId, KindId, ParamValue, Params, RoomId, SpriteId, TimelineId};
use crate::error::SimError;
use crate::kid::{self, KidState, api::KillCause};
use crate::num::Real;
use crate::output::OutputEvent;
use crate::room::RoomRequest;
use crate::script::ScriptOutput;
use crate::timeline;
use crate::world::{InstId, Instance, KindState, SpawnInit, World};

type Res<T> = Result<T, Box<rhai::EvalAltResult>>;

/// A script's handle to an instance.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Inst(pub InstId);

/// A number argument: an integer or a float.
#[allow(clippy::cast_precision_loss, reason = "script integers are small")]
pub(super) fn num(d: &Dynamic, what: &str) -> Res<f64> {
    if let Ok(f) = d.as_float() {
        Ok(f)
    } else if let Ok(i) = d.as_int() {
        Ok(i as f64)
    } else {
        Err(runtime_error(format!(
            "{what}: expected a number, got {}",
            d.type_name()
        )))
    }
}

fn sim_err(e: SimError) -> Box<rhai::EvalAltResult> {
    runtime_error(e.to_string())
}

fn gone(i: Inst) -> Box<rhai::EvalAltResult> {
    runtime_error(format!("instance {} no longer exists", i.0.0))
}

pub(super) fn live(w: &World, i: Inst) -> Res<&Instance> {
    w.get(i.0).filter(|x| x.alive).ok_or_else(|| gone(i))
}

pub(super) fn live_mut(w: &mut World, i: Inst) -> Res<&mut Instance> {
    w.get_mut(i.0).filter(|x| x.alive).ok_or_else(|| gone(i))
}

type Get = fn(&Instance) -> Real;
type Set = fn(&mut Instance, Real) -> Result<(), SimError>;

fn real_prop(engine: &mut Engine, s: &Rc<Shared>, name: &'static str, get: Get, set: Option<Set>) {
    {
        let s = Rc::clone(s);
        engine.register_get(name, move |i: &mut Inst| -> Res<f64> {
            let i = *i;
            s.with_world(|w, _| live(w, i).map(|x| get(x).get()))?
        });
    }
    if let Some(set) = set {
        let s = Rc::clone(s);
        engine.register_set(name, move |i: &mut Inst, v: Dynamic| -> Res<()> {
            let v = Real::new(num(&v, name)?);
            let i = *i;
            s.with_world(|w, _| live_mut(w, i).and_then(|x| set(x, v).map_err(sim_err)))?
        });
    }
}

/// A parameter as a script value, mapped as `Ctx::spawn` maps it to the custom variable it stores
/// (a flag is 1.0/0.0, a resource id its index, a list its first value), so `param("x")` and
/// `this.x` agree.
fn param_dynamic(v: &ParamValue) -> Dynamic {
    match v {
        ParamValue::Real(r) => Dynamic::from_float(r.get()),
        ParamValue::Bool(b) => Dynamic::from_float(if *b { 1.0 } else { 0.0 }),
        ParamValue::Str(s) => Dynamic::from(ImmutableString::from(s.as_str())),
        ParamValue::Room(id) => Dynamic::from_float(f64::from(id.0)),
        ParamValue::Kind(id) => Dynamic::from_float(f64::from(id.0)),
        ParamValue::Sound(id) => Dynamic::from_float(f64::from(id.0)),
        ParamValue::Particles(id) => Dynamic::from_float(f64::from(id.0)),
        // GML has no list value: a list reads as its first value, as a single value would.
        ParamValue::List(l) => l.first().map_or(Dynamic::from_float(0.0), param_dynamic),
    }
}

/// The effective parameter `name` of instance `i`: the value the instance was created with (a
/// room-file override, creation-code value or spawn map is stored as the custom variable at
/// spawn), else the kind's object-file default. The same resolution the built-ins get: a room
/// value overrides the object default. A name the instance has no parameter for is an error.
fn read_param(s: &Rc<Shared>, i: Inst, name: &str) -> Res<Dynamic> {
    s.with_world(|w, host| {
        let x = live(w, i)?;
        let kd = host
            .def
            .kind(x.kind)
            .ok_or_else(|| runtime_error(format!("instance {} has unknown kind", i.0.0)))?;
        let stored = host.def.var_names.get(name).and_then(|id| x.vars.get(id));
        match (stored, kd.params.0.get(name)) {
            (Some(v), _) => value_to_dynamic(s, Some(v), host.script_rules, &format!("param `{name}`")),
            (None, Some(v)) => Ok(param_dynamic(v)),
            (None, None) => Err(runtime_error(format!(
                "param `{name}` is not set on instance {}",
                i.0.0
            ))),
        }
    })?
}

fn param_from(name: &str, d: &Dynamic) -> Res<ParamValue> {
    if let Ok(b) = d.as_bool() {
        return Ok(ParamValue::Bool(b));
    }
    if let Ok(f) = num(d, name) {
        return Ok(ParamValue::Real(Real::new(f)));
    }
    if let Some(s) = d.clone().try_cast::<ImmutableString>() {
        return Ok(ParamValue::Str(s.to_string()));
    }
    Err(runtime_error(format!(
        "spawn: property `{name}` must be a number, bool or string"
    )))
}

/// A sprite a script names: a package sprite id string, or `()` for no sprite (#1724). An
/// unknown name or another type is a script error.
fn sprite_value(def: &crate::def::GameDef, d: &Dynamic) -> Res<Option<SpriteId>> {
    if d.is_unit() {
        return Ok(None);
    }
    let name = d
        .clone()
        .try_cast::<ImmutableString>()
        .ok_or_else(|| runtime_error("sprite_index: expected a sprite id string or `()`"))?;
    def.sprite_by_name(&name)
        .map(Some)
        .ok_or_else(|| runtime_error(format!("unknown sprite `{name}`")))
}

fn alarm_index(n: &Dynamic) -> Res<u8> {
    let f = num(n, "alarm")?;
    let i = Real::new(f);
    if !(0.0..12.0).contains(&f) || !i.is_finite() {
        return Err(runtime_error(format!("alarm[{f}] does not exist (0-11)")));
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked above"
    )]
    Ok(f as u8)
}

fn kind_id(host: &super::host::Host, name: &str) -> Res<KindId> {
    host.kinds
        .get(name)
        .copied()
        .ok_or_else(|| runtime_error(format!("unknown kind `{name}`")))
}

/// What an instance query selects: a kind's **kind group** (the kind and every kind the loader
/// derived from it) or a room-file **group** tag (`GameDef::groups`).
#[derive(Clone, Copy)]
enum Selector {
    Kind(KindId),
    Group(GroupId),
}

/// Resolves an `instances`/`count`/`nearest` name: a kind first, then a room-file group tag, so
/// a name that is both selects the kind (group tags are per-room data).
fn selector(host: &super::host::Host, name: &str) -> Res<Selector> {
    if let Some(k) = host.kinds.get(name) {
        return Ok(Selector::Kind(*k));
    }
    host.def
        .groups
        .iter()
        .position(|g| g == name)
        .and_then(|i| u32::try_from(i).ok())
        .map(|i| Selector::Group(GroupId(i)))
        .ok_or_else(|| runtime_error(format!("unknown kind or group `{name}`")))
}

/// The live instances `select` picks, in the GM instance-list order (#1079, R21): depth largest
/// first, then the order the instances entered the room, then id.
///
/// The **kind group** is the kind itself and every kind the loader derived from it
/// (`GameDef::kind_covers`: a `[defaults.<kind>]` variant or a placed instance whose params
/// picked another class or event set), as a GM object index covers its children (#694). The
/// **room-file group** is every instance whose room file gives it that `group = "..."` tag. It
/// is defined here once, so `instances`, `count` and `nearest` select the same set (#1388).
/// Destroyed and deactivated instances are not members (R22; `dead_in_queries` is the gm8
/// opt-in, which no package uses).
fn group_members<'a>(
    w: &'a World,
    def: &crate::def::GameDef,
    select: Selector,
    dead_in_queries: bool,
) -> Vec<&'a Instance> {
    let mut found: Vec<&Instance> = w
        .instances()
        .iter()
        .filter(|x| {
            World::visible_instance(x, dead_in_queries)
                && match select {
                    Selector::Kind(kind) => def.kind_covers(kind, x.kind),
                    Selector::Group(group) => x.group == Some(group),
                }
        })
        .collect();
    found.sort_by_key(|x| w.list_key(x));
    found
}

/// The room-file name of `inst`, or `None` when it has none.
fn room_name<'a>(def: &'a crate::def::GameDef, inst: &Instance) -> Option<&'a str> {
    inst.name
        .and_then(|n| n.index())
        .and_then(|n| def.names.get(n))
        .map(String::as_str)
}

/// The stored instances a `count`, `nearest` or `find` call scans, as budget units (one per
/// instance; `budget::COSTS`).
fn scan_cost(s: &Shared, w: &World, what: &str) -> Res<()> {
    let scanned = u64::try_from(w.instances().len()).unwrap_or(u64::MAX);
    s.charge(cost(what).1.saturating_mul(scanned))
}

/// The kind a spawn of `name` with `params` creates, chosen as the loader chooses a placed
/// instance's. First the `[defaults.<kind>]` variant the params match (`spike` with
/// `dir: "down"` takes `spike[dir=down]` and its sprite and mask, `GameDef::variant_kind`, #701).
/// Then classes and events (#694, #853): they come from the kind, as a GM instance's come from
/// its object, so when the params that pick them (`def::class::kind_params`: water `variant`,
/// vine `side`, killer `destroy_outside_room`, ...) pick other classes or another event set than
/// that kind's, the spawn takes the kind the loader derived from it with those values for a
/// placed instance (#659). Without one the spawn is an error: a kind is never made at run time.
///
/// Shared by a script's `instance_create` and a trace setup's `create` (#1359), so both pick the
/// same kind: water with `variant = 2` gets the kind whose classes include `water2`.
pub(crate) fn derived_spawn_kind(
    def: &crate::def::GameDef,
    name: &str,
    kind: KindId,
    params: &Params,
) -> Result<KindId, String> {
    let k = def.variant_kind(kind, params);
    let Some(kd) = def.kind(k) else {
        return Ok(k);
    };
    let picked: Vec<(&str, &ParamValue)> = kind_params(kd.base)
        .into_iter()
        .filter_map(|key| params.0.get(key).map(|v| (key, v)))
        .collect();
    if picked.is_empty() {
        return Ok(k);
    }
    let mut merged = kd.params.clone();
    for (key, v) in &picked {
        merged.0.insert((*key).to_owned(), (*v).clone());
    }
    // The loader's test (`class_kind`): the merged params' classes and event set against the
    // kind's, with the kind's extra (`counts_as`) classes, which are the kind's classes the params
    // do not give.
    let own = kind_classes(kd.base, &kd.params, ClassMask::NONE);
    let extra = ClassMask(kd.classes.0 & !own.0);
    if !picks_other_kind(kd, &merged, extra) {
        return Ok(k);
    }
    let derived = def
        .kinds
        .iter()
        .zip(0u32..)
        .find(|(d, i)| d.params == merged && def.kind_covers(k, KindId(*i)));
    if let Some((_, i)) = derived {
        return Ok(KindId(i));
    }
    let shown = picked
        .iter()
        .map(|(key, v)| format!("{key} = {}", show_param(v)))
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!(
        "`{name}` with {shown} picks other classes or events than the kind's, and no kind derived from `{name}` has them (classes and events come from the kind; place such an instance in a room or give the package an object with these params)"
    ))
}

/// A script spawn's kind: [`derived_spawn_kind`] after resolving the name.
fn spawn_kind(host: &super::host::Host, name: &str, params: &Params) -> Res<KindId> {
    let kind = kind_id(host, name)?;
    derived_spawn_kind(&host.def, name, kind, params)
        .map_err(|e| runtime_error(format!("instance_create: {e}")))
}

fn show_param(v: &ParamValue) -> String {
    match v {
        ParamValue::Real(r) => r.get().to_string(),
        ParamValue::Bool(b) => b.to_string(),
        ParamValue::Str(s) => format!("\"{s}\""),
        other => format!("{other:?}"),
    }
}

/// The kid fields a script may read but not write (decision 0004). They have a getter and no
/// setter, so a write reaches the custom-variable indexer; this list keeps it a clear error
/// rather than a silently stored variable with a field's name. `yflag` and `flipped` change only
/// through the gravity knobs, so the mask and gravity cannot disagree.
const READ_ONLY_KID_FIELDS: &[&str] = &[
    "ladderud",
    "ladderjump",
    "yflag",
    "flipped",
    "facing",
    "jump",
    "jump2",
    "jump3",
    "on_slope_last",
    "walk_h",
    "onVineL",
    "onVineR",
];

/// Registers the instance API on `engine`.
#[allow(clippy::too_many_lines, reason = "one registration per script-visible name")]
pub fn register_instance_api(engine: &mut Engine, shared: &Rc<Shared>, docs: &mut Docs) {
    engine.register_type_with_name::<Inst>("Instance");
    engine.register_fn("==", |a: Inst, b: Inst| a == b);
    engine.register_fn("!=", |a: Inst, b: Inst| a != b);

    // ---- Built-in fields ----
    docs.add("x", "Horizontal position.");
    real_prop(engine, shared, "x", |i| i.m.x(), Some(|i, v| i.m.set_x(v)));
    docs.add("y", "Vertical position.");
    real_prop(engine, shared, "y", |i| i.m.y(), Some(|i, v| i.m.set_y(v)));
    docs.add(
        "hspeed",
        "Horizontal speed; setting it updates `speed` and `direction`.",
    );
    real_prop(
        engine,
        shared,
        "hspeed",
        |i| i.m.hspeed(),
        Some(|i, v| i.m.set_hspeed(v)),
    );
    docs.add(
        "vspeed",
        "Vertical speed; setting it updates `speed` and `direction`.",
    );
    real_prop(
        engine,
        shared,
        "vspeed",
        |i| i.m.vspeed(),
        Some(|i, v| i.m.set_vspeed(v)),
    );
    docs.add(
        "speed",
        "Speed along `direction`; setting it updates `hspeed` and `vspeed`.",
    );
    real_prop(
        engine,
        shared,
        "speed",
        |i| i.m.speed(),
        Some(|i, v| i.m.set_speed(v)),
    );
    docs.add(
        "direction",
        "Movement direction in degrees; setting it updates `hspeed` and `vspeed`.",
    );
    real_prop(
        engine,
        shared,
        "direction",
        |i| i.m.direction(),
        Some(|i, v| i.m.set_direction(v)),
    );
    docs.add("gravity", "Gravity added each tick.");
    real_prop(
        engine,
        shared,
        "gravity",
        |i| i.m.gravity(),
        Some(|i, v| i.m.set_gravity(v)),
    );
    docs.add("gravity_direction", "Direction of `gravity` in degrees.");
    real_prop(
        engine,
        shared,
        "gravity_direction",
        |i| i.m.gravity_direction(),
        Some(|i, v| i.m.set_gravity_direction(v)),
    );
    docs.add("friction", "Speed removed each tick.");
    real_prop(
        engine,
        shared,
        "friction",
        |i| i.m.friction(),
        Some(|i, v| i.m.set_friction(v)),
    );
    docs.add("xprevious", "`x` at the start of the tick.");
    real_prop(engine, shared, "xprevious", |i| i.m.xprevious(), None);
    docs.add("yprevious", "`y` at the start of the tick.");
    real_prop(engine, shared, "yprevious", |i| i.m.yprevious(), None);
    docs.add("xstart", "`x` where the instance was created.");
    real_prop(engine, shared, "xstart", |i| i.m.xstart(), None);
    docs.add("ystart", "`y` where the instance was created.");
    real_prop(engine, shared, "ystart", |i| i.m.ystart(), None);
    // ---- The sprite: a package id, per instance (#1724) ----
    {
        let s = Rc::clone(shared);
        docs.add(
            "sprite_index",
            "The instance's sprite as a package sprite id (`\"spr\"`), or `()` when it has none. Setting it applies GML `sprite_index =`: `image_index` resets to 0 when it is at or past the new sprite's frame count; `()` keeps the index. A string literal is checked at load; a computed value or an unknown sprite is an error when it runs.",
        );
        engine.register_get("sprite_index", move |i: &mut Inst| -> Res<Dynamic> {
            let i = *i;
            s.with_world(|w, host| {
                let x = live(w, i)?;
                Ok(x.img
                    .sprite()
                    .and_then(|id| host.def.sprite_name(id))
                    .map_or(Dynamic::UNIT, |name| Dynamic::from(ImmutableString::from(name))))
            })?
        });
        let s = Rc::clone(shared);
        engine.register_set("sprite_index", move |i: &mut Inst, v: Dynamic| -> Res<()> {
            let i = *i;
            s.with_world(|w, host| {
                let id = sprite_value(&host.def, &v)?;
                let frames = id
                    .and_then(|id| host.def.sprite(id))
                    .map_or(0, |sprite| sprite.frames);
                let x = live_mut(w, i)?;
                x.img.change_sprite(id, frames);
                Ok(())
            })?
        });
    }
    docs.add("image_index", "Current animation frame.");
    real_prop(
        engine,
        shared,
        "image_index",
        |i| i.img.index(),
        Some(|i, v| i.img.set_index(v)),
    );
    docs.add("image_speed", "Animation frames per tick.");
    real_prop(
        engine,
        shared,
        "image_speed",
        |i| i.img.speed(),
        Some(|i, v| i.img.set_speed(v)),
    );
    docs.add(
        "image_xscale",
        "Horizontal scale of the sprite; on the kid it is the facing, -1 or 1.",
    );
    real_prop(
        engine,
        shared,
        "image_xscale",
        |i| i.img.xscale(),
        Some(|i, v| {
            i.img.set_xscale(v)?;
            // Decision 0004: the kid's `facing` is derived from `image_xscale`, which is its one
            // setter. A non-negative scale faces right, as a loaded kid does.
            if let KindState::Kid(s) = &mut i.state {
                s.facing = if v.get() < 0.0 { -1 } else { 1 };
            }
            Ok(())
        }),
    );
    docs.add("image_yscale", "Vertical scale of the sprite.");
    real_prop(
        engine,
        shared,
        "image_yscale",
        |i| i.img.yscale(),
        Some(|i, v| i.img.set_yscale(v)),
    );
    docs.add("image_angle", "Sprite rotation in degrees.");
    real_prop(
        engine,
        shared,
        "image_angle",
        |i| i.img.angle(),
        Some(|i, v| i.img.set_angle(v)),
    );
    docs.add("image_alpha", "Sprite opacity, 0 to 1.");
    real_prop(
        engine,
        shared,
        "image_alpha",
        |i| i.img.alpha(),
        Some(|i, v| i.img.set_alpha(v)),
    );
    docs.add("depth", "Draw depth; a lower value draws in front.");
    real_prop(
        engine,
        shared,
        "depth",
        |i| i.depth,
        Some(|i, v| {
            if v.is_finite() {
                i.depth = v;
                Ok(())
            } else {
                Err(SimError::non_finite("depth"))
            }
        }),
    );
    {
        let s = Rc::clone(shared);
        docs.add("visible", "Whether the instance is drawn.");
        engine.register_get("visible", move |i: &mut Inst| -> Res<bool> {
            let i = *i;
            s.with_world(|w, _| live(w, i).map(|x| x.visible))?
        });
        let s = Rc::clone(shared);
        engine.register_set("visible", move |i: &mut Inst, v: bool| -> Res<()> {
            let i = *i;
            s.with_world(|w, _| live_mut(w, i).map(|x| x.visible = v))?
        });
        let s = Rc::clone(shared);
        docs.add("solid", "Whether the instance blocks movement.");
        engine.register_get("solid", move |i: &mut Inst| -> Res<bool> {
            let i = *i;
            s.with_world(|w, _| live(w, i).map(|x| x.solid))?
        });
        let s = Rc::clone(shared);
        engine.register_set("solid", move |i: &mut Inst, v: bool| -> Res<()> {
            let i = *i;
            s.with_world(|w, _| live_mut(w, i).map(|x| x.solid = v))?
        });
        let s = Rc::clone(shared);
        docs.add("id", "The instance id (never reused).");
        engine.register_get("id", move |i: &mut Inst| -> Res<f64> {
            let i = *i;
            #[allow(clippy::cast_precision_loss, reason = "ids stay far below 2^53")]
            s.with_world(|w, _| live(w, i).map(|x| x.id.0 as f64))?
        });
        let s = Rc::clone(shared);
        docs.add("kind", "The package name of the instance's kind (`@boss`).");
        engine.register_get("kind", move |i: &mut Inst| -> Res<ImmutableString> {
            let i = *i;
            s.with_world(|w, host| {
                let x = live(w, i)?;
                let kd = host
                    .def
                    .kind(x.kind)
                    .ok_or_else(|| runtime_error("instance has an unknown kind"))?;
                Ok(ImmutableString::from(kd.name.as_str()))
            })?
        });
        let s = Rc::clone(shared);
        docs.add(
            "name",
            "The instance's room-file name as a string, or `()` when the room file gives none.",
        );
        engine.register_get("name", move |i: &mut Inst| -> Res<Dynamic> {
            let i = *i;
            s.with_world(|w, host| {
                let x = live(w, i)?;
                Ok(x.name
                    .and_then(|n| n.index())
                    .and_then(|n| host.def.names.get(n))
                    .map_or(Dynamic::UNIT, |name| {
                        Dynamic::from(ImmutableString::from(name.as_str()))
                    }))
            })?
        });
        let s = Rc::clone(shared);
        docs.add(
            "group",
            "The instance's room-file group as a string, or `()` when the room file gives none.",
        );
        engine.register_get("group", move |i: &mut Inst| -> Res<Dynamic> {
            let i = *i;
            s.with_world(|w, host| {
                let x = live(w, i)?;
                Ok(x.group
                    .and_then(|g| g.index())
                    .and_then(|g| host.def.groups.get(g))
                    .map_or(Dynamic::UNIT, |group| {
                        Dynamic::from(ImmutableString::from(group.as_str()))
                    }))
            })?
        });
    }

    // ---- The package's custom variables: `this.hp` ----
    {
        let s = Rc::clone(shared);
        docs.add("index$get$", "Reads a package variable of an instance (`i.hp`; an unknown name is an error), a global (`global.difficulty`) or an element of a stored array (`this.pattern[3]`). An unset variable, global or element follows the run's script init policy (0 under `gm8` with uninitialized reads as 0, else a script error); `global.difficulty` is the engine's difficulty and always reads it. An array index is a whole number from 0 below 10,000; a fractional or negative one is a script error (OPEN in the GM8 spec). Reading a variable that holds an array copies it.");
        engine.register_indexer_get(move |i: &mut Inst, name: ImmutableString| -> Res<Dynamic> {
            let i = *i;
            s.with_world(|w, host| {
                let id = host
                    .def
                    .var_names
                    .get(name.as_str())
                    .ok_or_else(|| runtime_error(format!("unknown variable `{name}`")))?;
                let x = live(w, i)?;
                value_to_dynamic(
                    &s,
                    x.vars.get(id),
                    host.script_rules,
                    &format!("variable `{name}`"),
                )
            })?
        });
        let s = Rc::clone(shared);
        docs.add("index$set$", "Writes a package variable of an instance (`i.hp = 5`; the name must be declared in the package), a global (`global.flags = [0.0, 0.0]`, created on first write; `global.difficulty` sets the engine's difficulty and must be a whole number from 0 to 255) or an element of a stored array (`this.pattern[3] = 9.0`; past the end grows the array, the skipped elements unset; at most 10,000). `gm8` stores a bool as 1.0/0.0 and a bare write to a variable holding an array writes element 0 (contract `script/global-array-bare-write`); `standard` refuses a bool until the typed value model stores one and replaces the value.");
        engine.register_indexer_set(
            move |i: &mut Inst, name: ImmutableString, v: Dynamic| -> Res<()> {
                let i = *i;
                s.with_world(|w, host| {
                    if READ_ONLY_KID_FIELDS.contains(&name.as_str()) {
                        return Err(runtime_error(format!("`{name}` is a read-only kid field")));
                    }
                    let value = dynamic_to_value(&s, &v, host.script_rules, &name)?;
                    let id = *host
                        .def
                        .var_names
                        .get(name.as_str())
                        .ok_or_else(|| runtime_error(format!("unknown variable `{name}`")))?;
                    let vars = &mut live_mut(w, i)?.vars;
                    match host.script_rules.values {
                        // GM8: the bare name is element 0, so an array keeps its other
                        // elements (#1133, contract `script/global-array-bare-write`).
                        ValueModel::Gm8 => crate::world::assign_bare(vars, id, value),
                        // The standard model replaces the value, as assignment does elsewhere.
                        ValueModel::Typed => {
                            vars.insert(id, value);
                        }
                    }
                    Ok(())
                })?
            },
        );
    }

    // ---- Parameters: `param(name)` and `this.param(name)` ----
    {
        docs.add(
            "param",
            "Reads one of the instance's parameters (`param(\"mode\")` or `this.param(\"mode\")`), from the object file, the room placement or the `instance_create` map. The value is the effective one, resolved as the built-ins resolve it: a room-file value overrides the object-file default. It reads only values the package sets: a built-in's documented default (such as `block.solid` or `trap.endx`) is not returned, so a param left unset is not a parameter. A name that is not set on the instance is an error; a string literal is checked at load.",
        );
        let s = Rc::clone(shared);
        engine.register_fn(
            "param",
            move |i: &mut Inst, name: ImmutableString| -> Res<Dynamic> {
                let i = *i;
                read_param(&s, i, &name)
            },
        );
        // The bare form reads the instance of the call running now (`this`), as `script_execute`
        // keeps it (`host::Inner::execute`).
        let s = Rc::clone(shared);
        engine.register_fn("param", move |name: ImmutableString| -> Res<Dynamic> {
            let i = s
                .this_inst
                .get()
                .ok_or_else(|| runtime_error("param is only available inside a script call"))?;
            read_param(&s, Inst(i), &name)
        });
    }

    // ---- Alarms ----
    {
        let s = Rc::clone(shared);
        docs.add("set_alarm", "`i.set_alarm(n, steps)` sets alarm `n` (0 to 11) to `steps` ticks, rounded as GM does; -1 means not running; a non-finite value or another `n` is an error.");
        engine.register_fn(
            "set_alarm",
            move |i: &mut Inst, n: Dynamic, steps: Dynamic| -> Res<()> {
                let (i, n, steps) = (*i, alarm_index(&n)?, Real::new(num(&steps, "set_alarm")?));
                s.with_world(|w, _| {
                    let x = live_mut(w, i)?;
                    alarm::set(x, n, steps, &s.num).map_err(sim_err)
                })?
            },
        );
        let s = Rc::clone(shared);
        docs.add(
            "get_alarm",
            "`i.get_alarm(n)` is the ticks left on alarm `n`, or -1 when it is not running.",
        );
        engine.register_fn("get_alarm", move |i: &mut Inst, n: Dynamic| -> Res<f64> {
            let (i, n) = (*i, alarm_index(&n)?);
            s.with_world(|w, _| {
                let x = live(w, i)?;
                Ok(x.alarms.get(usize::from(n)).map_or(-1.0, |a| a.get()))
            })?
        });
    }

    // ---- Instances ----
    {
        let s = Rc::clone(shared);
        docs.add(
            "exists",
            "Whether the instance handle still refers to a live instance.",
        );
        engine.register_fn("exists", move |i: Inst| -> bool {
            s.with_world(|w, _| w.exists(i.0)).unwrap_or(false)
        });
        let s = Rc::clone(shared);
        docs.add(
            "destroy",
            "Destroys an instance now; its Destroy event runs first.",
        );
        engine.register_fn("destroy", move |i: Inst| -> Res<()> {
            let flow = s.with_ctx(|ctx| ctx.destroy(i.0))?;
            if flow.is_halt() {
                return Err(runtime_error("the sim halted while destroying an instance"));
            }
            Ok(())
        });
        let s = Rc::clone(shared);
        docs.add(
            "instance_change",
            "`i.instance_change(kind, run_events)` changes the instance to another kind in place: it keeps its id, position, motion, alarms and variables, and takes the new kind's rank, classes and built-in state. With `run_events` the old kind's Destroy runs first and the new kind's Create last. The `TickRules::change_kind` properties decide which kind fields (sprite, mask, solid, visible, depth, persistent) are taken. A literal kind is checked at load; a kind without a rank halts the sim.",
        );
        engine.register_fn(
            "instance_change",
            move |i: Inst, kind: ImmutableString, run_events: bool| -> Res<()> {
                let k = s.with_world(|_, host| kind_id(host, kind.as_str()))??;
                let flow = s.with_ctx(|ctx| ctx.change_kind(i.0, k, run_events))?;
                if flow.is_halt() {
                    return Err(runtime_error("the sim halted while changing an instance's kind"));
                }
                Ok(())
            },
        );
        for (name, against, doc) in [
            (
                "move_bounce_solid",
                Against::Solid,
                "`i.move_bounce_solid(precise)`: GML `move_bounce_solid`, the Bounce action against solid instances. Changes only `hspeed` and `vspeed`, never the position; the tick's motion then moves by the new speed. Not precise negates `hspeed` when (`x + hspeed`, `y`) is blocked, `vspeed` when (`x`, `y + vspeed`) is, both when only the diagonal is; precise picks a new direction (a multiple of 10) from 36 samples at radius `speed`.",
            ),
            (
                "move_bounce_all",
                Against::All,
                "`i.move_bounce_all(precise)`: as `move_bounce_solid`, against every instance (`place_empty`).",
            ),
        ] {
            let s = Rc::clone(shared);
            docs.add(name, doc);
            engine.register_fn(name, move |i: &mut Inst, precise: bool| -> Res<()> {
                let i = *i;
                s.with_ctx(|ctx| move_bounce(ctx, i.0, precise, against))?
                    .map_err(sim_err)
            });
        }
        let s = Rc::clone(shared);
        docs.add(
            "move_bounce",
            "`i.move_bounce(target, precise)`: the Bounce action against a collision target: a role (`\"block\"`, `\"killer\"`), `\"all\"`, a kind (with the kinds derived from it) or an instance, as `place_meeting` takes. A sample point is blocked when the instance's mask there meets the target, so `\"all\"` is `move_bounce_all`; `move_bounce_solid` tests the solid flag instead. As the other two, only `hspeed` and `vspeed` change, never the position, and a literal target is checked at load.",
        );
        engine.register_fn(
            "move_bounce",
            move |i: &mut Inst, tgt: Dynamic, precise: bool| -> Res<()> {
                let t = s.with_world(|_, host| super::collide::target(host, &tgt, "move_bounce"))??;
                let i = *i;
                s.with_ctx(|ctx| move_bounce_target(ctx, i.0, precise, t))?
                    .map_err(sim_err)
            },
        );
        let s = Rc::clone(shared);
        docs.add("instance_create", "Creates an instance of a kind at (`x`, `y`) and runs its Create event; an optional map sets its parameters and its `sprite_index` (a sprite id string, or `()`, applied before Create; a string literal is checked at load, and an unknown sprite is an error when it runs). Params that match a `[defaults.<kind>]` variant (`spike` with `dir: \"down\"`) take the variant's kind, with its sprite and mask, as a placed instance does. Params that pick a class or an event set (water `variant`, vine `side`, killer `bounce`, ...) take the kind the loader derived with those values; an error when there is none. Returns the handle.");
        engine.register_fn(
            "instance_create",
            move |kind: ImmutableString, x: Dynamic, y: Dynamic| -> Res<Inst> {
                let (x, y) = (Real::new(num(&x, "spawn")?), Real::new(num(&y, "spawn")?));
                spawn(&s, &kind, x, y, Params::default(), None)
            },
        );
        let s = Rc::clone(shared);
        engine.register_fn(
            "instance_create",
            move |kind: ImmutableString, x: Dynamic, y: Dynamic, props: Map| -> Res<Inst> {
                let (x, y) = (Real::new(num(&x, "spawn")?), Real::new(num(&y, "spawn")?));
                let mut params = Params::default();
                let mut sprite = None;
                for (k, v) in &props {
                    // `sprite_index` is a built-in (#1724), not a kind parameter: take it out
                    // before the params reach the variant and class match.
                    if k == "sprite_index" {
                        sprite = Some(s.with_world(|_, host| sprite_value(&host.def, v))??);
                        continue;
                    }
                    params.0.insert(k.to_string(), param_from(k, v)?);
                }
                spawn(&s, &kind, x, y, params, sprite)
            },
        );
        let s = Rc::clone(shared);
        docs.add(
            "instances",
            "The live instances of a kind and of the kinds the loader derived from it (`water[variant=2]` is a `water`, as a GM object covers its children) — the kind's group — or, for a name that is no kind but a room-file group tag (`group = \"trap1\"`), every live instance the room file tags with it. A kind name wins over a group tag of the same name. An array in the GM instance-list order (depth largest first, then room entry, then id; #1079), a snapshot at call time. `count` and `nearest` select the same set.",
        );
        engine.register_fn("instances", move |what: ImmutableString| -> Res<Array> {
            s.with_world(|w, host| {
                let sel = selector(host, &what)?;
                let found = group_members(w, &host.def, sel, host.rules.tick.dead_in_queries);
                s.charge(cost("instances").1.saturating_mul(found.len() as u64))?;
                Ok(found.into_iter().map(|x| Dynamic::from(Inst(x.id))).collect())
            })?
        });
        let s = Rc::clone(shared);
        docs.add(
            "count",
            "`count(kind_or_group)` is the number of live instances in the kind's group (the kind and the kinds the loader derived from it: `count(\"water\")` counts every `water` and `water[variant=2]`), or of a room-file group tag (`group = \"trap1\"`), as `instances(...).len()`. A kind name wins over a group tag of the same name. Destroyed and deactivated instances do not count (R22). Costs one budget unit per stored instance scanned.",
        );
        engine.register_fn("count", move |what: ImmutableString| -> Res<f64> {
            s.with_world(|w, host| {
                let sel = selector(host, &what)?;
                let found = group_members(w, &host.def, sel, host.rules.tick.dead_in_queries);
                scan_cost(&s, w, "count")?;
                #[allow(clippy::cast_precision_loss, reason = "instance counts stay far below 2^53")]
                Ok(found.len() as f64)
            })?
        });
        let s = Rc::clone(shared);
        docs.add(
            "nearest",
            "`nearest(kind_or_group, x, y)` is the live instance selected by the kind's group or a room-file group tag (`group = \"trap1\"`) — as `instances(...)` selects it — closest to the point (`x`, `y`) by straight-line distance between the point and the instance's position, or `()` when the set is empty. The position is the instance's `x` and `y` as reals, not its bounding box, and it is not rounded. A kind name wins over a group tag of the same name; a tie goes to the first in the GM instance list (depth, then room entry, then id; R21). No research claim states GM8's `instance_nearest` metric, so this is the client's standard model (#1780); a port that finds the original picking differently records the difference in its `PORT.md` deviation log. Costs one budget unit per stored instance scanned.",
        );
        engine.register_fn(
            "nearest",
            move |what: ImmutableString, x: Dynamic, y: Dynamic| -> Res<Dynamic> {
                let (x, y) = (num(&x, "nearest")?, num(&y, "nearest")?);
                if !x.is_finite() || !y.is_finite() {
                    return Err(runtime_error("nearest: `x` and `y` must be finite"));
                }
                s.with_world(|w, host| {
                    let sel = selector(host, &what)?;
                    let found = group_members(w, &host.def, sel, host.rules.tick.dead_in_queries);
                    scan_cost(&s, w, "nearest")?;
                    let mut best: Option<(f64, InstId)> = None;
                    for inst in found {
                        let (dx, dy) = (inst.m.x().get() - x, inst.m.y().get() - y);
                        let d = dx * dx + dy * dy;
                        if best.is_none_or(|(bd, _)| d < bd) {
                            best = Some((d, inst.id));
                        }
                    }
                    Ok(best.map_or(Dynamic::UNIT, |(_, id)| Dynamic::from(Inst(id))))
                })?
            },
        );
        let s = Rc::clone(shared);
        docs.add(
            "furthest",
            "`furthest(kind_or_group, x, y)` is GML's `instance_furthest`, which the census counts in its `nearest` family (research#172): it selects as `nearest` does — the same group, straight-line distance to the instance's real position, and first-in-the-instance-list tie (R21) — but the live instance farthest from the point (`x`, `y`), or `()` when the set is empty. Machinary's boss 2 uses it to target the farthest rocket launcher. Costs one budget unit per stored instance scanned.",
        );
        engine.register_fn(
            "furthest",
            move |what: ImmutableString, x: Dynamic, y: Dynamic| -> Res<Dynamic> {
                let (x, y) = (num(&x, "furthest")?, num(&y, "furthest")?);
                if !x.is_finite() || !y.is_finite() {
                    return Err(runtime_error("furthest: `x` and `y` must be finite"));
                }
                s.with_world(|w, host| {
                    let sel = selector(host, &what)?;
                    let found = group_members(w, &host.def, sel, host.rules.tick.dead_in_queries);
                    scan_cost(&s, w, "furthest")?;
                    let mut best: Option<(f64, InstId)> = None;
                    for inst in found {
                        let (dx, dy) = (inst.m.x().get() - x, inst.m.y().get() - y);
                        let d = dx * dx + dy * dy;
                        if best.is_none_or(|(bd, _)| d > bd) {
                            best = Some((d, inst.id));
                        }
                    }
                    Ok(best.map_or(Dynamic::UNIT, |(_, id)| Dynamic::from(Inst(id))))
                })?
            },
        );
        let s = Rc::clone(shared);
        docs.add(
            "find",
            "`find(name)` is the live instance whose room-file `name` is that string, or `()` when the current room has none (the name is read, not checked at load: it belongs to a room). When several instances share the name, the first in the GM instance list (depth, then room entry, then id; R21). Costs one budget unit per stored instance scanned.",
        );
        engine.register_fn("find", move |name: ImmutableString| -> Res<Dynamic> {
            s.with_world(|w, host| {
                let dead = host.rules.tick.dead_in_queries;
                let mut best: Option<((u64, u64, InstId), InstId)> = None;
                for inst in w.instances() {
                    if !World::visible_instance(inst, dead) {
                        continue;
                    }
                    if room_name(&host.def, inst) == Some(name.as_str()) {
                        let key = w.list_key(inst);
                        if best.is_none_or(|(bk, _)| key < bk) {
                            best = Some((key, inst.id));
                        }
                    }
                }
                scan_cost(&s, w, "find")?;
                Ok(best.map_or(Dynamic::UNIT, |(_, id)| Dynamic::from(Inst(id))))
            })?
        });
        let s = Rc::clone(shared);
        docs.add("kid", "The kid's instance, or `()` when there is none.");
        engine.register_fn("kid", move || -> Res<Dynamic> {
            s.with_world(|w, host| {
                Ok(w.first_of(ClassMask::KID, &host_tick(host))
                    .map_or(Dynamic::UNIT, |id| Dynamic::from(Inst(id))))
            })?
        });
    }

    // ---- Effects ----
    {
        let s = Rc::clone(shared);
        docs.add(
            "emit",
            "The client plays the package sound with exactly this name once, at full volume (its \
             sidecar `volume` is ignored), with no loop and no music sync; a name no sound has is \
             silent. At most 64 bytes.",
        );
        engine.register_fn("emit", move |name: ImmutableString| -> Res<()> {
            if name.len() > 64 {
                return Err(runtime_error("emit: names are at most 64 bytes"));
            }
            s.with_world(|w, _| {
                w.output.push(OutputEvent::Script(ScriptOutput::Emit {
                    name: name.to_string(),
                }));
            })
        });
        register_audio(engine, shared, docs);
        register_draw(engine, shared, docs);
        register_rooms(engine, shared, docs);
        register_save(engine, shared, docs);
        register_timelines(engine, shared, docs);
        let s = Rc::clone(shared);
        docs.add("kill_kid", "Kills the kid as a script death.");
        engine.register_fn("kill_kid", move || -> Res<()> {
            let r = s.with_ctx(|ctx| {
                let Some(k) = ctx.w.first_of(ClassMask::KID, &ctx.rules.tick) else {
                    return Ok(());
                };
                kid::api::kill(ctx, k, KillCause::Script).map(|_| ())
            })?;
            r.map_err(sim_err)
        });
        // The kid action scripts (#1536): the same named action a profile's event list runs.
        for (name, action, doc) in [
            (
                "player_jump",
                kid::actions::common::CommonAction::Jump,
                "Runs the profile's `jump` kid action (`playerJump`) on the kid, as its event list does.",
            ),
            (
                "player_vjump",
                kid::actions::common::CommonAction::Release,
                "Runs the profile's `release` kid action (`playerVJump`) on the kid, as its event list does.",
            ),
            (
                "player_shoot",
                kid::actions::common::CommonAction::Shoot,
                "Runs the profile's `shoot` kid action (`playerShoot`) on the kid, as its event list does.",
            ),
        ] {
            let s = Rc::clone(shared);
            docs.add(name, doc);
            engine.register_fn(name, move || -> Res<()> {
                let action = kid::KidAction::Common(action.clone());
                let flow = s
                    .with_ctx(|ctx| {
                        let Some(k) = ctx.w.first_of(ClassMask::KID, &ctx.rules.tick) else {
                            return Ok(crate::world::Flow::Continue);
                        };
                        kid::run_action(ctx, k, &action)
                    })?
                    .map_err(sim_err)?;
                if flow.is_halt() {
                    return Err(runtime_error(format!(
                        "{name}: the sim halted while running the kid action"
                    )));
                }
                Ok(())
            });
        }
    }
}

// ---- The kid's fields (decision 0004) ----

fn not_a_kid(i: Inst) -> Box<rhai::EvalAltResult> {
    runtime_error(format!("instance {} is not a kid", i.0.0))
}

fn kid_state(w: &World, i: Inst) -> Res<&KidState> {
    match &live(w, i)?.state {
        KindState::Kid(s) => Ok(s),
        _ => Err(not_a_kid(i)),
    }
}

fn kid_state_mut(w: &mut World, i: Inst) -> Res<&mut KidState> {
    match &mut live_mut(w, i)?.state {
        KindState::Kid(s) => Ok(s),
        _ => Err(not_a_kid(i)),
    }
}

/// A kid field that reads as a number. Without `set` it is read only: the custom-variable
/// indexer refuses a write (`READ_ONLY_KID_FIELDS`).
fn kid_real_prop(
    engine: &mut Engine,
    s: &Rc<Shared>,
    docs: &mut Docs,
    name: &'static str,
    doc: &'static str,
    get: fn(&KidState) -> Real,
    set: Option<fn(&mut KidState, Real)>,
) {
    if set.is_some() {
        docs.add(name, doc);
    } else {
        docs.add_read_only(name, doc);
    }
    {
        let s = Rc::clone(s);
        engine.register_get(name, move |i: &mut Inst| -> Res<f64> {
            let i = *i;
            s.with_world(|w, _| kid_state(w, i).map(|k| get(k).get()))?
        });
    }
    // No setter for a read-only field: the guard in `index$set$` refuses the write.
    if let Some(set) = set {
        let s = Rc::clone(s);
        engine.register_set(name, move |i: &mut Inst, v: Dynamic| -> Res<()> {
            let v = Real::new(num(&v, name)?);
            let i = *i;
            s.with_world(|w, _| kid_state_mut(w, i).map(|k| set(k, v)))?
        });
    }
}

/// A kid flag, written as a bool. Without `set` it is read only: the custom-variable indexer
/// refuses a write.
fn kid_flag_prop(
    engine: &mut Engine,
    s: &Rc<Shared>,
    docs: &mut Docs,
    name: &'static str,
    doc: &'static str,
    get: fn(&KidState) -> bool,
    set: Option<fn(&mut KidState, bool)>,
) {
    if set.is_some() {
        docs.add(name, doc);
    } else {
        docs.add_read_only(name, doc);
    }
    {
        let s = Rc::clone(s);
        engine.register_get(name, move |i: &mut Inst| -> Res<bool> {
            let i = *i;
            s.with_world(|w, _| kid_state(w, i).map(get))?
        });
    }
    // No setter for a read-only field: the guard in `index$set$` refuses the write.
    if let Some(set) = set {
        let s = Rc::clone(s);
        engine.register_set(name, move |i: &mut Inst, v: bool| -> Res<()> {
            let i = *i;
            s.with_world(|w, _| kid_state_mut(w, i).map(|k| set(k, v)))?
        });
    }
}

/// An integer argument for a small counter, `0` to `255`; a non-integer or out-of-range value is
/// an error (decision 0004, `curJumps`).
fn int_byte(d: &Dynamic, what: &str) -> Res<u8> {
    let n = if let Ok(i) = d.as_int() {
        i
    } else if let Ok(f) = d.as_float() {
        if f.fract() != 0.0 {
            return Err(runtime_error(format!("{what}: expected an integer, got {f}")));
        }
        #[allow(
            clippy::cast_possible_truncation,
            reason = "range-checked below; a huge value saturates and fails"
        )]
        {
            f as i64
        }
    } else {
        return Err(runtime_error(format!(
            "{what}: expected an integer, got {}",
            d.type_name()
        )));
    };
    u8::try_from(n).map_err(|_| runtime_error(format!("{what} must be 0 to 255, got {n}")))
}

/// The kid's own fields on an `Inst` (decision 0004, "Kid fields a script may read and write").
/// Every field lives in `KidState`, so a write is hashed and replay-visible. An instance that is
/// not a kid has none of them: reading or writing one is a script error. `yflag` and `flipped`
/// stay read-only so a script cannot leave the mask and gravity disagreeing; flip by the
/// `set_kid_gravity` knob when one exists.
#[allow(clippy::too_many_lines, reason = "one registration per field")]
pub fn register_kid_api(engine: &mut Engine, shared: &Rc<Shared>, docs: &mut Docs) {
    let s = shared;
    kid_flag_prop(
        engine,
        s,
        docs,
        "djump",
        "The double-jump flag.",
        |k| k.djump,
        Some(|k, v| k.djump = v),
    );
    kid_flag_prop(
        engine,
        s,
        docs,
        "tjump",
        "The third-jump flag.",
        |k| k.tjump,
        Some(|k, v| k.tjump = v),
    );
    kid_flag_prop(
        engine,
        s,
        docs,
        "onPlatform",
        "The kid is on a platform.",
        |k| k.on_platform,
        Some(|k, v| k.on_platform = v),
    );
    kid_flag_prop(
        engine,
        s,
        docs,
        "ladder",
        "The kid is on a ladder.",
        |k| k.ladder,
        Some(|k, v| k.ladder = v),
    );
    kid_flag_prop(
        engine,
        s,
        docs,
        "frozen",
        "Input is blocked for the kid.",
        |k| k.frozen,
        Some(|k, v| k.frozen = v),
    );
    kid_flag_prop(
        engine,
        s,
        docs,
        "frozen2",
        "The movement action is skipped.",
        |k| k.frozen2,
        Some(|k, v| k.frozen2 = v),
    );
    kid_flag_prop(
        engine,
        s,
        docs,
        "muteki",
        "Kills are ignored while set.",
        |k| k.invincible,
        Some(|k, v| k.invincible = v),
    );
    kid_flag_prop(
        engine,
        s,
        docs,
        "ladderud",
        "The kid moved on a ladder this Step.",
        |k| k.ladder_ud,
        None,
    );
    kid_flag_prop(
        engine,
        s,
        docs,
        "ladderjump",
        "The kid left a ladder by jumping this Step.",
        |k| k.ladder_jump,
        None,
    );
    kid_flag_prop(
        engine,
        s,
        docs,
        "flipped",
        "The kid is the flipped variant (read only; part of the kind).",
        |k| k.flipped,
        None,
    );
    kid_flag_prop(
        engine,
        s,
        docs,
        "on_slope_last",
        "The kid was on a slope last Step.",
        |k| k.on_slope_last,
        None,
    );
    kid_flag_prop(
        engine,
        s,
        docs,
        "onVineL",
        "A left vine is within reach (Xia engine).",
        |k| k.ext.on_vine_l,
        None,
    );
    kid_flag_prop(
        engine,
        s,
        docs,
        "onVineR",
        "A right vine is within reach (Xia engine).",
        |k| k.ext.on_vine_r,
        None,
    );
    kid_real_prop(
        engine,
        s,
        docs,
        "tempHspeed",
        "The ice carry-over speed (`tempHspeed`).",
        |k| k.temp_hspeed,
        Some(|k, v| k.temp_hspeed = v),
    );
    kid_real_prop(
        engine,
        s,
        docs,
        "maxSpeed",
        "The run speed (`maxSpeed`).",
        |k| k.run_speed,
        Some(|k, v| k.run_speed = v),
    );
    kid_real_prop(
        engine,
        s,
        docs,
        "maxVspeed",
        "The vertical speed clamp (`maxVspeed`).",
        |k| k.max_vspeed,
        Some(|k, v| k.max_vspeed = v),
    );
    kid_real_prop(
        engine,
        s,
        docs,
        "maxFallSpeed",
        "The fall-speed clamp (`maxFallSpeed`, A4).",
        |k| k.max_fall_speed,
        Some(|k, v| k.max_fall_speed = v),
    );
    kid_real_prop(
        engine,
        s,
        docs,
        "scale",
        "The layer scale (`scale`, machinary; 1 elsewhere).",
        |k| k.scale,
        Some(|k, v| k.scale = v),
    );
    kid_real_prop(
        engine,
        s,
        docs,
        "yflag",
        "The gravity side, -1 or 1 (read only; flip through the gravity knob).",
        |k| Real::new(f64::from(k.yflag)),
        None,
    );
    kid_real_prop(
        engine,
        s,
        docs,
        "facing",
        "Facing, -1 or 1 (read only; write `image_xscale`).",
        |k| Real::new(f64::from(k.facing)),
        None,
    );
    kid_real_prop(
        engine,
        s,
        docs,
        "walk_h",
        "The last `walk` direction, -1, 0 or 1.",
        |k| Real::new(f64::from(k.ext.walk_h)),
        None,
    );
    kid_real_prop(
        engine,
        s,
        docs,
        "jump",
        "The ground jump speed (read only; arrays are #997).",
        |k| k.jump_speeds.first().copied().unwrap_or(Real::ZERO),
        None,
    );
    kid_real_prop(
        engine,
        s,
        docs,
        "jump2",
        "The first air jump speed (read only).",
        |k| k.jump_speeds.get(1).copied().unwrap_or(Real::ZERO),
        None,
    );
    kid_real_prop(
        engine,
        s,
        docs,
        "jump3",
        "The second air jump speed (read only).",
        |k| k.jump_speeds.get(2).copied().unwrap_or(Real::ZERO),
        None,
    );
    docs.add(
        "curJumps",
        "The air-jump counter, 0 to 255; a non-integer or out-of-range write is an error.",
    );
    {
        let s = Rc::clone(shared);
        engine.register_get("curJumps", move |i: &mut Inst| -> Res<f64> {
            let i = *i;
            s.with_world(|w, _| kid_state(w, i).map(|k| f64::from(k.cur_jumps)))?
        });
        let s = Rc::clone(shared);
        engine.register_set("curJumps", move |i: &mut Inst, v: Dynamic| -> Res<()> {
            let n = int_byte(&v, "curJumps")?;
            let i = *i;
            s.with_world(|w, _| kid_state_mut(w, i).map(|k| k.cur_jumps = n))?
        });
    }

    // The gravity knob (#1390): put the kid on a chosen side through the game's flip model.
    let s = Rc::clone(shared);
    docs.add(
        "set_kid_gravity",
        "`set_kid_gravity(dir)` puts the kid on the `\"up\"` or `\"down\"` side through the game's flip model: `swap_object` sets the gravity global and the kid swaps object on its next Step, `yflag` reverses the kid, `grav_sign` flips its gravity. With no kid it does nothing; an unknown direction or a game with no gravity flip is an error.",
    );
    engine.register_fn("set_kid_gravity", move |dir: ImmutableString| -> Res<()> {
        let up = if dir.eq_ignore_ascii_case("up") {
            true
        } else if dir.eq_ignore_ascii_case("down") {
            false
        } else {
            return Err(runtime_error(format!(
                "set_kid_gravity: expected \"up\" or \"down\", got \"{dir}\""
            )));
        };
        let r = s.with_ctx(|ctx| {
            let Some(k) = ctx.w.kid(&ctx.rules.tick) else {
                return Ok(());
            };
            match ctx.physics().flip.model {
                // The kid's own Step swaps it once the global names the other side.
                FlipKind::SwapObject => {
                    if kid::api::flipped(ctx.w, k) != up {
                        ctx.w.engine.kid.grav = up;
                    }
                }
                FlipKind::Yflag => {
                    if ctx.w.engine.kid.b.reverse != up {
                        kid::api::player_reverse(ctx, k)?;
                    }
                }
                FlipKind::GravSign => {
                    if ctx.w.engine.kid.grav != up {
                        kid::api::flip_grav(ctx, k)?;
                    }
                }
                FlipKind::None => {
                    return Err(SimError::Script {
                        message: "set_kid_gravity: this game has no gravity flip (`flip.model = \"none\"`)"
                            .into(),
                    });
                }
            }
            Ok(())
        })?;
        r.map_err(sim_err)
    });

    // Paths (#1530): `path_start`, `path_end` and the instance's `path_*` properties.
    super::paths::register_path_api(engine, shared, docs);
    // Views (#1531): the `view_*` reads and `set_view_*` writes over `World::views`.
    super::views::register_view_api(engine, shared, docs);
    // Backgrounds (#570): the `background_*` reads and `set_background_*` writes.
    super::backgrounds::register_background_api(engine, shared, docs);
    // Strings (#1532): the GML string functions.
    super::strings::register_string_api(engine, docs);
    // `script_execute` (#1533): a package script function by literal name.
    super::execute::register_execute_api(engine, shared, docs);
}

/// `room_goto`, `room_goto_next`, `room_goto_previous` and `room_restart` (#731). Each sets the
/// world's one pending room change (`Ctx::request_room`; the last request wins) and returns:
/// the rest of the script still runs, then `events::dispatch` and the phase stop the tick as for
/// a built-in's request (CLONE_SPEC "Room change requests"). The change itself runs at tick
/// row 15 (`room::perform_change`), where next and previous resolve by room order.
fn register_rooms(engine: &mut Engine, shared: &Rc<Shared>, docs: &mut Docs) {
    let s = Rc::clone(shared);
    docs.add(
        "room",
        "The id of the current room, as the package names it (`\"stage2\"`), so a script can tell where it is running (#1789). It follows a room change at the next tick.",
    );
    engine.register_fn("room", move || -> Res<ImmutableString> {
        s.with_world(|w, host| {
            host.def
                .room(w.room)
                .map(|r| ImmutableString::from(r.name.as_str()))
                .ok_or_else(|| runtime_error(format!("room {} is not in the package", w.room.0)))
        })?
    });
    let s = Rc::clone(shared);
    docs.add(
        "room_goto",
        "Requests a change to the room with that id (`\"stage2\"`) once the current script returns; the rest of the tick does not run. An unknown room is an error.",
    );
    engine.register_fn("room_goto", move |name: ImmutableString| -> Res<()> {
        s.with_ctx(|ctx| {
            let room = room_id(ctx.def, &name)?;
            ctx.request_room(RoomRequest::Goto(room));
            Ok(())
        })?
    });
    let simple: [(&str, RoomRequest, &str); 3] = [
        (
            "room_goto_next",
            RoomRequest::Next,
            "Requests a change to the next room in `room_order` once the current script returns; from the last room the change is an error.",
        ),
        (
            "room_goto_previous",
            RoomRequest::Previous,
            "Requests a change to the previous room in `room_order` once the current script returns; from the first room the change is an error.",
        ),
        (
            "room_restart",
            RoomRequest::Restart,
            "Requests the current room again (Room End, then the room rebuilt from its file) once the current script returns.",
        ),
    ];
    for (name, req, doc) in simple {
        let s = Rc::clone(shared);
        docs.add(name, doc);
        engine.register_fn(name, move || -> Res<()> {
            s.with_ctx(|ctx| ctx.request_room(req))
        });
    }
}

/// The message a timeline property write gives when the instance has no run, mirroring
/// `paths::no_path`.
fn no_timeline(name: &str) -> String {
    format!("`{name}`: the instance runs no timeline (call start_timeline first)")
}

/// The 16 flags a save slot's bitmask packs: bit `k` is `global.boss[k]`/`global.item[k]`, the
/// index a boss/item built-in uses, as the file select reads them (MENU-020).
fn flags(mask: u16) -> Array {
    (0..16).map(|bit| Dynamic::from(mask & (1 << bit) != 0)).collect()
}

/// The game's own save from a script (#100): the slot `global.savenum` names, the snapshot a
/// file select draws for any slot, and continuing from or deleting the named one. A Classic game
/// whose start room is its own menu scripts these; Time Attack has no save.
fn register_save(engine: &mut Engine, shared: &Rc<Shared>, docs: &mut Docs) {
    let s = Rc::clone(shared);
    docs.add(
        "save_exists",
        "`save_exists()`: whether the save slot `global.savenum` names holds a save. True in \
         Classic when the client installed the game's save files or a save point has written \
         that slot; false in Time Attack, which never has a save.",
    );
    engine.register_fn("save_exists", move || -> Res<bool> {
        s.with_world(|w, _| w.save().is_some())
    });
    let s = Rc::clone(shared);
    docs.add(
        "save_info",
        "`save_info(slot)`: the save in slot 1, 2 or 3 as a map: `room` (the stable room name), \
         `difficulty`, `deaths`, `time`, `clear`, and `bosses`/`items` as arrays of 16 booleans \
         (bit `k` is `global.boss[k]`/`global.item[k]`, the index a boss/item built-in uses). An \
         empty slot gives `room` \"\", zero counters, `clear` false and sixteen falses, as the \
         original's file select reads a missing file. A menu's file select reads all three; \
         `load_game`/`delete_save` act on `global.savenum`.",
    );
    engine.register_fn("save_info", move |slot: i64| -> Res<Map> {
        let slot = u8::try_from(slot)
            .ok()
            .filter(|n| (1..=3).contains(n))
            .ok_or_else(|| runtime_error("save_info: the slot is 1, 2 or 3"))?;
        s.with_world(|w, host| {
            let save = w.saves.get(slot);
            let mut info = Map::new();
            let room = save
                .and_then(|s| host.def.room(s.room))
                .map_or_else(String::new, |r| r.name.clone());
            info.insert("room".into(), Dynamic::from(room));
            info.insert(
                "difficulty".into(),
                Dynamic::from(i64::from(save.map_or(0, |s| s.difficulty))),
            );
            info.insert(
                "deaths".into(),
                Dynamic::from(i64::from(save.map_or(0, |s| s.deaths))),
            );
            info.insert(
                "time".into(),
                Dynamic::from(i64::from(save.map_or(0, |s| s.time))),
            );
            info.insert("clear".into(), Dynamic::from(save.is_some_and(|s| s.clear)));
            info.insert(
                "bosses".into(),
                Dynamic::from(flags(save.map_or(0, |s| s.bosses))),
            );
            info.insert("items".into(), Dynamic::from(flags(save.map_or(0, |s| s.items))));
            info
        })
    });
    let s = Rc::clone(shared);
    docs.add(
        "delete_save",
        "`delete_save()`: drops the save in the slot `global.savenum` names, so a later \
         `load_game` starts a new game; a Classic client deletes that slot's file. The game's own \
         New game uses it; Time Attack never has a save.",
    );
    engine.register_fn("delete_save", move || -> Res<()> {
        s.with_world(|w, _| w.set_save(None).map_err(sim_err))?
    });
    let s = Rc::clone(shared);
    docs.add(
        "load_game",
        "`load_game()`: continues from the save in the slot `global.savenum` names, restoring \
         the saved room, position, difficulty, counters, flags and the package globals the save \
         carries. The room change happens once the script returns, as `room_goto` does; the save \
         is loaded as that room is entered, so the kid's Create runs under the saved room's \
         physics profile. An error when `save_exists()` is false.",
    );
    engine.register_fn("load_game", move || -> Res<()> {
        let r = s.with_ctx(|ctx| {
            let slot = ctx.w.save().cloned().ok_or_else(|| {
                SimError::unsupported("load_game: the run has no save (check save_exists first)")
            })?;
            // Loaded at the room transaction's Commit, so the kid is spawned in the saved room
            // and its Create runs under that room's profile.
            ctx.request_room(RoomRequest::LoadSave { room: slot.room });
            Ok(())
        })?;
        r.map_err(sim_err)
    });
}

/// `start_timeline(i, timeline)` and `stop_timeline(i)` (#1386, census rank 25). A start is the
/// same `timeline::start_with_def` the kind's `timeline` key and the trigger action use, at
/// position 0, so a script-started timeline runs its moments on the same tick as a built-in's
/// (the row-3 clock `timeline::advance` implements).
fn register_timelines(engine: &mut Engine, shared: &Rc<Shared>, docs: &mut Docs) {
    let s = Rc::clone(shared);
    docs.add(
        "start_timeline",
        "`i.start_timeline(timeline)` starts a package timeline on `i` at position 0, replacing any running one; the timeline's `loop` flag is applied as the kind's `timeline` key and the trigger action apply it. The moments then run in the row-3 timeline phase, starting the tick after the call. An unknown timeline is an error; a literal is checked at load.",
    );
    engine.register_fn(
        "start_timeline",
        move |i: &mut Inst, name: ImmutableString| -> Res<()> {
            let i = *i;
            s.with_world(|w, host| {
                let tl = timeline_id(&host.def, &name)?;
                let inst = live_mut(w, i)?;
                timeline::start_with_def(&mut inst.timeline, &host.def, tl, Real::ZERO).map_err(sim_err)
            })?
        },
    );
    let s = Rc::clone(shared);
    docs.add(
        "stop_timeline",
        "`i.stop_timeline()` stops advancing `i`'s timeline (GM `timeline_running = false`); its position and speed stay. A no-op when no timeline runs.",
    );
    engine.register_fn("stop_timeline", move |i: &mut Inst| -> Res<()> {
        let i = *i;
        s.with_world(|w, _| {
            let inst = live_mut(w, i)?;
            if let Some(run) = inst.timeline.as_mut() {
                run.running = false;
            }
            Ok(())
        })?
    });

    // The four `TimelineRun` fields (#1671). Reads fall back to the defaults a fresh start uses;
    // writes need a run, so a port calls `start_timeline` before setting speed or loop (a start
    // keeps both from the previous run).
    docs.add(
        "timeline_position",
        "Position of the instance's timeline run (GM `timeline_position`); the next advance runs the moments in `[position, position + speed)`. Reads 0 when no timeline has run. Setting it needs a timeline run and accepts any finite number, negative included.",
    );
    real_prop(
        engine,
        shared,
        "timeline_position",
        |i| i.timeline.as_ref().map_or(Real::ZERO, |r| r.position),
        Some(|i, v| {
            if !v.is_finite() {
                return Err(SimError::non_finite("timeline_position"));
            }
            match i.timeline.as_mut() {
                Some(run) => {
                    run.position = v;
                    Ok(())
                }
                None => Err(SimError::Script {
                    message: no_timeline("timeline_position"),
                }),
            }
        }),
    );
    docs.add(
        "timeline_speed",
        "Speed the instance's timeline advances each tick (GM `timeline_speed`); the next advance adds it to `timeline_position`. Reads 1 when no timeline has run. Setting it needs a timeline run and accepts any finite number, negative included.",
    );
    real_prop(
        engine,
        shared,
        "timeline_speed",
        |i| i.timeline.as_ref().map_or(Real::ONE, |r| r.speed),
        Some(|i, v| {
            if !v.is_finite() {
                return Err(SimError::non_finite("timeline_speed"));
            }
            match i.timeline.as_mut() {
                Some(run) => {
                    run.speed = v;
                    Ok(())
                }
                None => Err(SimError::Script {
                    message: no_timeline("timeline_speed"),
                }),
            }
        }),
    );
    {
        let s = Rc::clone(shared);
        docs.add(
            "timeline_loop",
            "Whether the instance's timeline wraps to position 0 past its last moment (GM `timeline_loop`). Reads false when no timeline has run; setting it needs a timeline run.",
        );
        engine.register_get("timeline_loop", move |i: &mut Inst| -> Res<bool> {
            let i = *i;
            s.with_world(|w, _| live(w, i).map(|x| x.timeline.as_ref().is_some_and(|r| r.looping)))?
        });
        let s = Rc::clone(shared);
        engine.register_set("timeline_loop", move |i: &mut Inst, v: bool| -> Res<()> {
            let i = *i;
            s.with_world(|w, _| {
                let x = live_mut(w, i)?;
                x.timeline
                    .as_mut()
                    .ok_or_else(|| runtime_error(no_timeline("timeline_loop")))
                    .map(|r| r.looping = v)
            })?
        });
    }
    {
        let s = Rc::clone(shared);
        docs.add(
            "timeline_running",
            "Whether the instance's timeline advances (GM `timeline_running`). Reads false when no timeline has run; setting it pauses or resumes from the stored position, the state `stop_timeline` sets. Setting it needs a timeline run.",
        );
        engine.register_get("timeline_running", move |i: &mut Inst| -> Res<bool> {
            let i = *i;
            s.with_world(|w, _| live(w, i).map(|x| x.timeline.as_ref().is_some_and(|r| r.running)))?
        });
        let s = Rc::clone(shared);
        engine.register_set("timeline_running", move |i: &mut Inst, v: bool| -> Res<()> {
            let i = *i;
            s.with_world(|w, _| {
                let x = live_mut(w, i)?;
                x.timeline
                    .as_mut()
                    .ok_or_else(|| runtime_error(no_timeline("timeline_running")))
                    .map(|r| r.running = v)
            })?
        });
    }
}

/// A package timeline by name (its index in `GameDef::timelines`).
fn timeline_id(def: &crate::def::GameDef, name: &str) -> Res<TimelineId> {
    def.timelines
        .iter()
        .position(|t| t.name == name)
        .and_then(|i| u32::try_from(i).ok())
        .map(TimelineId)
        .ok_or_else(|| runtime_error(format!("unknown timeline `{name}`")))
}

/// A room of the package by id (its path stem, as room params name it).
fn room_id(def: &crate::def::GameDef, name: &str) -> Res<RoomId> {
    def.rooms
        .iter()
        .position(|r| r.name == name)
        .and_then(|i| u32::try_from(i).ok())
        .map(RoomId)
        .ok_or_else(|| runtime_error(format!("unknown room `{name}`")))
}

/// A sound or music of the package (or a bundled engine pack) by name.
fn sound_id(def: &crate::def::GameDef, name: &str) -> Res<crate::def::SoundId> {
    def.sounds
        .iter()
        .position(|d| d.name == name)
        .and_then(|i| u32::try_from(i).ok())
        .map(crate::def::SoundId)
        .ok_or_else(|| runtime_error(format!("unknown sound `{name}`")))
}

/// `play_sound`, `stop_sound`, `play_music`, `stop_music`, `stop_sounds` and `shake` (#402,
/// #1950, #1998). Sounds go through the same `sound` module as the built-ins, so MULTIMEDIA
/// rules and `sound_isplaying` agree.
fn register_audio(engine: &mut Engine, shared: &Rc<Shared>, docs: &mut Docs) {
    let s = Rc::clone(shared);
    docs.add(
        "play_sound",
        "Plays a sound of the package once; `engine:<pack>/<id>` names a bundled pack sound. An unknown name is an error.",
    );
    engine.register_fn("play_sound", move |name: ImmutableString| -> Res<()> {
        s.with_ctx(|ctx| {
            let id = sound_id(ctx.def, &name)?;
            crate::sound::play(ctx, id, false, 0).map_err(sim_err)
        })?
    });
    let s = Rc::clone(shared);
    docs.add(
        "stop_sound",
        "Stops every copy of a package sound (GML `sound_stop`), leaving its music and other sounds alone. An unknown name is an error.",
    );
    engine.register_fn("stop_sound", move |name: ImmutableString| -> Res<()> {
        s.with_ctx(|ctx| {
            let id = sound_id(ctx.def, &name)?;
            crate::sound::stop(ctx, id);
            Ok(())
        })?
    });
    let s = Rc::clone(shared);
    docs.add(
        "play_music",
        "Plays a music track of the package in a loop; another playing music track stops or blocks it by the run's MULTIMEDIA rule. The options map takes `from_tick`, a whole, non-negative track tick to start and loop from (0; a known length wraps it). An unknown name, key or value is an error.",
    );
    engine.register_fn("play_music", move |name: ImmutableString| -> Res<()> {
        s.with_ctx(|ctx| {
            let id = sound_id(ctx.def, &name)?;
            crate::sound::play(ctx, id, true, 0).map_err(sim_err)
        })?
    });
    let s = Rc::clone(shared);
    engine.register_fn("play_music", move |name: ImmutableString, opts: Map| -> Res<()> {
        let from = from_tick(&opts)?;
        s.with_ctx(|ctx| {
            let id = sound_id(ctx.def, &name)?;
            crate::sound::play(ctx, id, true, from).map_err(sim_err)
        })?
    });
    let s = Rc::clone(shared);
    docs.add("stop_music", "Stops the music track that is playing, if any.");
    engine.register_fn("stop_music", move || -> Res<()> {
        s.with_ctx(|ctx| {
            if let Some(id) = ctx.w.sound.copies.iter().find(|c| c.multimedia).map(|c| c.sound) {
                crate::sound::stop(ctx, id);
            }
        })
    });
    let s = Rc::clone(shared);
    docs.add(
        "stop_sounds",
        "Stops every sound the built-in runner is playing, music included (GML `sound_stop_all`); a DLL-adapter sound is not touched.",
    );
    engine.register_fn("stop_sounds", move || -> Res<()> {
        s.with_ctx(crate::sound::stop_all)
    });
    let s = Rc::clone(shared);
    docs.add(
        "shake",
        "Shakes the screen for `ticks` ticks with `strength` pixels (a client effect; the sim reads nothing back).",
    );
    engine.register_fn("shake", move |ticks: Dynamic, strength: Dynamic| -> Res<()> {
        let (t, st) = (num(&ticks, "shake")?, num(&strength, "shake")?);
        if !t.is_finite() || !st.is_finite() || t < 0.0 || st < 0.0 || t > 65_535.0 {
            return Err(runtime_error(
                "shake: ticks (0 to 65535) and strength must be finite and not negative",
            ));
        }
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "checked above"
        )]
        let ticks = crate::num::round(Real::new(t), &s.num).get() as u32;
        s.with_world(|w, _| {
            w.output.push(OutputEvent::Script(ScriptOutput::Shake {
                ticks,
                strength: Real::new(st),
            }));
        })
    });
}

/// `play_music`'s options: `from_tick`, a whole, non-negative track tick. Only that key is taken.
fn from_tick(opts: &Map) -> Res<u32> {
    if let Some(k) = opts.keys().find(|k| k.as_str() != "from_tick") {
        return Err(runtime_error(format!(
            "play_music: unknown option `{k}` (only `from_tick` is taken)"
        )));
    }
    let v = opts
        .get("from_tick")
        .ok_or_else(|| runtime_error("play_music: the options take `from_tick`"))?;
    let n = num(v, "play_music from_tick")?;
    if !n.is_finite() || n < 0.0 || n.fract() != 0.0 {
        return Err(runtime_error(format!(
            "play_music: `from_tick` must be a whole, non-negative number, got {n}"
        )));
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked non-negative and finite; the cast saturates"
    )]
    Ok(n as u32)
}

fn host_tick(host: &super::host::Host) -> crate::rules::TickRules {
    host.rules.tick.clone()
}

/// The `d` a script's `draw(d)` event gets (#1385): methods that queue draws for the client.
///
/// Drawing happens only in the Draw slot, as the engine's Draw event does, so there is no
/// `draw(map)` function for the script's own `draw` to shadow.
#[derive(Clone, Copy)]
pub(super) struct DrawHandle;

/// Queues `call` for the client this tick.
fn push_call(s: &Rc<Shared>, call: crate::draw::Draw) -> Res<()> {
    s.with_world(|w, _| {
        w.output.push(OutputEvent::Script(ScriptOutput::Draw(call)));
    })?;
    Ok(())
}

/// `draw(d)` (#1385): a per-tick draw for the client, never state.
fn register_draw(engine: &mut Engine, shared: &Rc<Shared>, docs: &mut Docs) {
    // The `d` handle of the `draw(d)` event.
    engine.register_type_with_name::<DrawHandle>("Draw");
    let s = Rc::clone(shared);
    docs.add(
        "text",
        "`d.text(text, map)` in a `draw(d)` event: queues text for this tick, for the client only. The map takes `x` and `y` (required, the alignment point in room pixels; `y` is the top of the text), `size` (1 to 512, 16), `align` (`\"left\"`, `\"center\"` or `\"right\"`, `\"left\"`; the GM `fa_left`/`fa_center`/`fa_right`), `colour` (`#rrggbb`, white) and `alpha` (0 to 1, 1). A draw is not part of the state: it is not saved, replayed or hashed, and the next tick replaces it.",
    );
    engine.register_fn(
        "text",
        move |_: &mut DrawHandle, text: ImmutableString, d: Map| -> Res<()> {
            let call = crate::draw::Draw::Text(text_draw(&text, &d)?);
            push_call(&s, call)
        },
    );
    let s = Rc::clone(shared);
    docs.add(
        "sprite",
        "`d.sprite(sprite, map)` in a `draw(d)` event: queues a package sprite for this tick, for the client only, as `draw_sprite_ext` draws it. `x` and `y` place the sprite's origin (required), `frame` is a whole number from 0 (0; `this.image_index` for the instance's own), `xscale`/`yscale` (1, negative flips), `angle` (degrees counter-clockwise, 0), `colour` (blend, `#rrggbb`, white) and `alpha` (0 to 1, 1).",
    );
    engine.register_fn(
        "sprite",
        move |_: &mut DrawHandle, sprite: ImmutableString, d: Map| -> Res<()> {
            let call = s.with_world(|_, host| sprite_draw(&host.def, &sprite, &d))??;
            push_call(&s, crate::draw::Draw::Sprite(call))
        },
    );
}

/// A required number from the `draw` map.
fn required_num(d: &Map, name: &str) -> Res<f64> {
    d.get(name)
        .ok_or_else(|| runtime_error(format!("draw: `{name}` is required")))
        .and_then(|v| num(v, "draw"))
}

/// An optional number from the `draw` map, or `default` when it is absent.
fn optional_num(d: &Map, name: &str, default: f64) -> Res<f64> {
    d.get(name).map_or(Ok(default), |v| num(v, "draw"))
}

/// The `draw` map's `alpha`, 0 to 1 (1 when absent).
fn alpha_of(d: &Map) -> Res<f64> {
    let alpha = optional_num(d, "alpha", 1.0)?;
    if !(0.0..=1.0).contains(&alpha) {
        return Err(runtime_error("draw: `alpha` is 0 to 1"));
    }
    Ok(alpha)
}

/// The `draw` map's `colour` (or `color`), `#rrggbb` (white when absent).
fn colour_of(d: &Map) -> Res<u32> {
    match d.get("colour").or_else(|| d.get("color")) {
        Some(v) => {
            let s = v
                .clone()
                .try_cast::<ImmutableString>()
                .ok_or_else(|| runtime_error("draw: `colour` is \"#rrggbb\""))?;
            let hex = s.trim_start_matches('#');
            if hex.len() != 6 {
                return Err(runtime_error("draw: `colour` is \"#rrggbb\""));
            }
            u32::from_str_radix(hex, 16).map_err(|_| runtime_error("draw: `colour` is \"#rrggbb\""))
        }
        None => Ok(0x00ff_ffff),
    }
}

/// A `draw_text` from its text and map.
fn text_draw(text: &str, d: &Map) -> Res<crate::draw::TextDraw> {
    if text.chars().count() > 256 {
        return Err(runtime_error("draw: `text` is at most 256 characters"));
    }
    let (x, y) = (required_num(d, "x")?, required_num(d, "y")?);
    if !x.is_finite() || !y.is_finite() {
        return Err(runtime_error("draw: `x` and `y` must be finite"));
    }
    let size = optional_num(d, "size", 16.0)?;
    if !(1.0..=512.0).contains(&size) {
        return Err(runtime_error("draw: `size` is 1 to 512"));
    }
    let alpha = alpha_of(d)?;
    let colour = colour_of(d)?;
    let align = align_of(d)?;
    Ok(crate::draw::TextDraw {
        text: text.to_owned(),
        x: Real::new(x),
        y: Real::new(y),
        size: Real::new(size),
        colour,
        alpha: Real::new(alpha),
        align,
    })
}

/// The `draw` map's `align`, `"left"` (the GM `fa_left` default), `"center"` or `"right"`.
fn align_of(d: &Map) -> Res<crate::draw::TextAlign> {
    use crate::draw::TextAlign;
    let Some(v) = d.get("align") else {
        return Ok(TextAlign::Left);
    };
    let s = v
        .clone()
        .try_cast::<ImmutableString>()
        .ok_or_else(|| runtime_error("draw: `align` is \"left\", \"center\" or \"right\""))?;
    match s.as_str() {
        "left" => Ok(TextAlign::Left),
        "center" => Ok(TextAlign::Centre),
        "right" => Ok(TextAlign::Right),
        _ => Err(runtime_error(
            "draw: `align` is \"left\", \"center\" or \"right\"",
        )),
    }
}

/// A `draw_sprite_ext` from its sprite id and map.
fn sprite_draw(def: &crate::def::GameDef, name: &str, d: &Map) -> Res<crate::draw::SpriteDraw> {
    let sprite = def
        .sprite_by_name(name)
        .ok_or_else(|| runtime_error(format!("draw: unknown sprite `{name}`")))?;
    let frames = def.sprite(sprite).map_or(0, |s| s.frames);
    if frames == 0 {
        return Err(runtime_error(format!("draw: sprite `{name}` has no frames")));
    }
    let (x, y) = (required_num(d, "x")?, required_num(d, "y")?);
    if !x.is_finite() || !y.is_finite() {
        return Err(runtime_error("draw: `x` and `y` must be finite"));
    }
    let frame = optional_num(d, "frame", 0.0)?;
    if !frame.is_finite() || frame < 0.0 || frame.fract() != 0.0 {
        return Err(runtime_error(
            "draw: `frame` is a whole number from 0 (pass `this.image_index` for the instance's own)",
        ));
    }
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the remainder is below 65,535, the most frames a sprite can have"
    )]
    let frame = (frame % f64::from(frames)) as u16;
    let xscale = optional_num(d, "xscale", 1.0)?;
    let yscale = optional_num(d, "yscale", 1.0)?;
    let angle = optional_num(d, "angle", 0.0)?;
    if !xscale.is_finite() || !yscale.is_finite() || !angle.is_finite() {
        return Err(runtime_error(
            "draw: `xscale`, `yscale` and `angle` must be finite",
        ));
    }
    Ok(crate::draw::SpriteDraw {
        sprite,
        frame,
        x: Real::new(x),
        y: Real::new(y),
        xscale: Real::new(xscale),
        yscale: Real::new(yscale),
        angle: Real::new(angle),
        colour: colour_of(d)?,
        alpha: Real::new(alpha_of(d)?),
    })
}

fn spawn(
    s: &Rc<Shared>,
    kind: &str,
    x: Real,
    y: Real,
    params: Params,
    sprite: Option<Option<SpriteId>>,
) -> Res<Inst> {
    s.budget.count_spawn().map_err(runtime_error)?;
    s.charge(cost("instance_create").0)?;
    let k = s.with_world(|_, host| spawn_kind(host, kind, &params))??;
    let init = SpawnInit {
        params,
        sprite,
        ..SpawnInit::default()
    };
    let id = s.with_ctx(|ctx| ctx.spawn(k, x, y, init))?;
    id.map(Inst).map_err(sim_err)
}
