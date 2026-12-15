//! Trace setup actions, behind the `trace-setup` feature (docs/ARCHITECTURE.md,
//! docs/ARCHITECTURE.md, docs/ARCHITECTURE.md).
//!
//! A fixed vocabulary that replaces the recorder's `--gml` assignments, `--x` and `--y`.
//! Applying one sets `World::setup_applied`, which is hashed, so a run that used setup can never
//! match a clean verification. The server refuses to start when this feature is on.
//!
//! Setup assigns, [`SetupAction::Destroy`] destroys instances (running their Destroy event, like
//! GML `instance_destroy`) and [`SetupAction::Create`] spawns one (running its Create, like GML
//! `instance_create`); it reads no file. A value a setter rejects (non-finite, N15) or a field
//! setup cannot write is a [`SimError`], and the caller halts the run there.

use std::sync::Arc;

use crate::def::{GameDef, Params, RoomId, SpriteId, VarId};
use crate::error::SimError;
use crate::kid::api::{self as kid_api, KidSetValue};
use crate::num::{self, Real};
use crate::probe::{
    EngineVar, FieldRef, FixedColumn, ImageField, ProbeTarget, SaveField, first_of_target, nth_of_target,
};
use crate::room;
use crate::rules::RunnerRules;
use crate::save::SaveSlot;
use crate::script::{PreparedScripts, ScriptRuntime};
use crate::sim::{Sim, SimOptions};
use crate::world::{Ctx, Flow, InstId, Instance, SpawnInit, Value, World};

/// One setup action.
#[derive(Clone, PartialEq, Debug)]
pub enum SetupAction {
    /// Set a field of an instance (the kid, the first of a kind, a named instance).
    SetField {
        /// Whose field.
        target: ProbeTarget,
        /// Which field.
        field: FieldRef,
        /// The value.
        value: Value,
    },
    /// Set a global.
    SetGlobal {
        /// The global.
        var: VarId,
        /// The value.
        value: Value,
    },
    /// Set run-wide engine state the original keeps in a global (`global.time`,
    /// `global.death`): one of [`SETTABLE_ENGINE_VARS`] (#688).
    SetEngine {
        /// The engine variable.
        var: EngineVar,
        /// The value.
        value: Value,
    },
    /// Set a save slot field (creates the slot if missing).
    SetSave {
        /// The field.
        field: SaveField,
        /// The value.
        value: Value,
    },
    /// Destroy every active instance of `target` whose position is inside `rect`, a recorder
    /// `--gml` `with(obj){if(x<520 && y<260){instance_destroy()}}` (#640).
    Destroy {
        /// Which instances (a kind, or a class for a GM parent and its children).
        target: crate::collide::Target,
        /// `[left, top, right, bottom]`: `left <= x < right` and `top <= y < bottom`. A bound
        /// may be infinite.
        rect: [Real; 4],
    },
    /// Create an instance of a kind at a position, a recorder `--gml` `instance_create(x, y,
    /// obj)` (#1359). The params pick the kind the same way a script spawn and the loader do
    /// ([`crate::script::inst::derived_spawn_kind`]): water with `variant = 2` gets the kind
    /// whose classes include `water2`.
    Create {
        /// The kind name's `KindId`.
        kind: crate::def::KindId,
        /// The x.
        x: Real,
        /// The y.
        y: Real,
        /// Instance params (a variant selector, flags) applied before Create.
        params: Params,
    },
}

impl Sim {
    /// Applies one setup action and sets `World::setup_applied`.
    ///
    /// `SetField` writes through the instance's setters (`Motion`, `Image`), so a non-finite
    /// value is `SimError::NonFinite`; alarms store `num::alarm_from_real` of the value (R3b) and
    /// `visible`/`solid` take `num::gm_bool` of it. `ProbeTarget::Row` names no instance here and
    /// is an error, as is a target with no instance (setup never creates one) and a field setup
    /// cannot write (`id`, `room`, a kid field `kid::api::set_field` has no setter for). Kid flags
    /// (`tjump`, `djump`, `onPlatform`) take `num::gm_bool` of the value; `curJumps` takes a whole
    /// number 0 to 255. `SetSave` on a missing slot first creates one with every field zero
    /// (facing 1, room 0).
    ///
    /// `Destroy` runs GML `instance_destroy` on each instance it picks, in id order, so their
    /// Destroy events run now; the world transaction then removes them (at once under
    /// `standard`, at the end-of-tick sweep under `gm8`, #1174). A Destroy event that halts the
    /// sim or changes the room is an error.
    ///
    /// `Create` runs GML `instance_create`: the kind is picked from the name and params like a
    /// script spawn's, and its Create runs now.
    pub fn apply_setup(&mut self, s: &SetupAction) -> Result<(), SimError> {
        self.world.setup_applied = true;
        match s {
            SetupAction::Destroy { target, rect } => self.destroy_in_rect(*target, *rect),
            SetupAction::Create { kind, x, y, params } => self.create_kind(*kind, *x, *y, params),
            _ => apply(&self.def, &self.rules, &mut self.world, s),
        }
    }

    /// [`SetupAction::Create`].
    fn create_kind(
        &mut self,
        kind: crate::def::KindId,
        x: Real,
        y: Real,
        params: &Params,
    ) -> Result<(), SimError> {
        let name = self.def.kind(kind).map_or("?", |k| k.name.as_str());
        let kind = crate::script::inst::derived_spawn_kind(&self.def, name, kind, params)
            .map_err(|e| SimError::unsupported(format!("setup create: {e}")))?;
        let init = SpawnInit {
            params: params.clone(),
            ..SpawnInit::default()
        };
        let mut ctx = Ctx {
            def: &self.def,
            rules: &self.rules,
            w: &mut self.world,
            scripts: &self.scripts,
            sound_model: self.options.sound_model,
        };
        ctx.spawn(kind, x, y, init)?;
        Ok(())
    }

    /// [`SetupAction::Destroy`].
    fn destroy_in_rect(&mut self, target: crate::collide::Target, rect: [Real; 4]) -> Result<(), SimError> {
        let [left, top, right, bottom] = rect.map(Real::get);
        let ids: Vec<InstId> = self
            .world
            .iter_visible()
            .filter(|i| {
                let (x, y) = (i.m.x().get(), i.m.y().get());
                target.matches(&self.def, i) && left <= x && x < right && top <= y && y < bottom
            })
            .map(|i| i.id)
            .collect();
        let mut ctx = Ctx {
            def: &self.def,
            rules: &self.rules,
            w: &mut self.world,
            scripts: &self.scripts,
            sound_model: self.options.sound_model,
        };
        for id in ids {
            match ctx.destroy(id) {
                Flow::Continue => {}
                Flow::AbortTick => {
                    return Err(SimError::unsupported(
                        "setup destroy: a Destroy event changed the room",
                    ));
                }
                Flow::Halt => {
                    return Err(match &ctx.w.status {
                        crate::world::SimStatus::Halted(e) => e.clone(),
                        _ => SimError::invariant("setup destroy: halted without an error"),
                    });
                }
            }
        }
        Ok(())
    }

    /// Like [`Sim::new`], but applies `pre_entry` to the world after the rules, the script host
    /// and the empty world exist and before `room::start_game` creates the boot instances and
    /// enters the first room: the recorder's `--gml` code that ran before its `--room` jump
    /// (docs/ARCHITECTURE.md). Only globals and the save slot exist at that point, so a
    /// `SetField` here fails with "no instance".
    ///
    /// The steps are the ones `Sim::new` documents (rules from the game's runner and engine_rev,
    /// the prepared script artifact (`ScriptRuntime::new_run`), `World::new` in the start room
    /// with the seed, a `Ctx` carrying `options.sound_model`, `room::start_game`); a run built here
    /// and one built by `Sim::new` with no setup must stay identical apart from `setup_applied`.
    pub fn new_with_setup(
        def: Arc<GameDef>,
        options: SimOptions,
        pre_entry: &[SetupAction],
    ) -> Result<Sim, SimError> {
        let rules = RunnerRules::for_runner(def.runner, def.engine_rev)?;
        // The same prepared-script path as `Sim::new` (#1093): the artifact is built once here and
        // the run builds only its own engine, so a trace setup does not deep-clone the definition.
        let prepared = PreparedScripts::new(&def, &rules)?;
        let scripts = ScriptRuntime::new_run(Arc::clone(&def), &rules, &prepared)?;
        let first_room = match &options.start {
            room::StartPoint::NewGame { .. } => def.new_game_room,
            room::StartPoint::Room { room, .. } => *room,
            room::StartPoint::RoomWithSave { room, .. } => *room,
            // The checkpoint's stable room name, resolved before the world exists so it is in
            // the saved room from the start (as `room::start_game` enters it).
            room::StartPoint::FromSave(checkpoint) => room::checkpoint_slot(&def, checkpoint)?.room,
        };
        let mut world = World::new(first_room, options.seed);
        world.next_id = World::first_runtime_id(&def);
        for s in pre_entry {
            world.setup_applied = true;
            apply(&def, &rules, &mut world, s)?;
        }
        {
            let mut ctx = Ctx {
                def: &def,
                rules: &rules,
                w: &mut world,
                scripts: &scripts,
                sound_model: options.sound_model,
            };
            room::start_game(&mut ctx, &options.start)?;
        }
        Ok(Sim {
            def,
            rules,
            world,
            options,
            scripts,
            rows_done: false,
        })
    }
}

/// The engine variables a [`SetupAction::SetEngine`] can write: the counters and flags of
/// [`crate::run_globals::RunGlobals`] other than the difficulty, which is the start point's, and
/// `god_mode`, a trace setup flag of `KidGlobals`.
pub const SETTABLE_ENGINE_VARS: [EngineVar; 5] = [
    EngineVar::Death,
    EngineVar::Time,
    EngineVar::Savenum,
    EngineVar::Clear,
    EngineVar::GodMode,
];

/// Applies one action to a world.
fn apply(def: &GameDef, rules: &RunnerRules, w: &mut World, s: &SetupAction) -> Result<(), SimError> {
    match s {
        SetupAction::SetField { target, field, value } => {
            let id = target_instance(def, rules, w, target)?;
            let inst = w
                .get_mut(id)
                .ok_or_else(|| SimError::invariant(format!("setup target {} not stored", id.0)))?;
            set_field(inst, field, value, rules)
        }
        SetupAction::SetGlobal { var, value } => {
            // A global gets its own value: an array is copied (GML 8 rule).
            w.globals.insert(*var, value.assigned());
            Ok(())
        }
        SetupAction::SetEngine { var, value } => set_engine(rules, w, *var, value),
        SetupAction::SetSave { field, value } => set_save(def, w, *field, value),
        SetupAction::Destroy { .. } => Err(SimError::unsupported(
            "setup destroy before room entry: there are no instances yet",
        )),
        SetupAction::Create { .. } => Err(SimError::unsupported(
            "setup create before room entry: the room has not started yet",
        )),
    }
}

/// Writes one engine variable: a whole number in range for the counters (`time` and `death` are
/// `u32`, `savenum` is `u8`), `num::gm_bool` of the value for `clear`.
fn set_engine(rules: &RunnerRules, w: &mut World, var: EngineVar, value: &Value) -> Result<(), SimError> {
    let run = &mut w.engine.run;
    match var {
        EngineVar::Death => run.deaths = int_as::<u32>(value, "global.death")?,
        EngineVar::Time => run.time = int_as::<u32>(value, "global.time")?,
        EngineVar::Savenum => run.slot = int_as::<u8>(value, "global.savenum")?,
        EngineVar::Clear => run.clear = num::gm_bool(real(value, "global.clear")?, &rules.num),
        EngineVar::GodMode => {
            w.engine.kid.god_mode = num::gm_bool(real(value, "global.god_mode")?, &rules.num);
        }
        other => {
            return Err(SimError::unsupported(format!(
                "setup cannot write engine variable {other:?}"
            )));
        }
    }
    Ok(())
}

/// The instance a `SetField` writes.
fn target_instance(
    def: &GameDef,
    rules: &RunnerRules,
    w: &World,
    t: &ProbeTarget,
) -> Result<InstId, SimError> {
    let found = match t {
        ProbeTarget::Row => {
            return Err(SimError::unsupported("setup target `Row` names no instance"));
        }
        ProbeTarget::Kid => w.kid(&rules.tick),
        ProbeTarget::First(crate::collide::Target::Class(c)) => w.first_of(*c, &rules.tick),
        ProbeTarget::First(t) => first_of_target(def, w, &rules.tick, *t),
        ProbeTarget::Named(n) => w
            .iter_alive()
            .find(|i| i.active && i.name == Some(*n))
            .map(|i| i.id),
        ProbeTarget::Nth(t, n) => nth_of_target(def, w, &rules.tick, *t, *n),
    };
    found
        .ok_or_else(|| SimError::unsupported(format!("setup target {t:?}: no instance (setup creates none)")))
}

/// A real from a setup value.
fn real(v: &Value, what: &str) -> Result<Real, SimError> {
    match v {
        Value::Real(r) if r.is_finite() => Ok(*r),
        Value::Real(_) => Err(SimError::non_finite(what)),
        other => Err(SimError::unsupported(format!(
            "setup {what}: expects a real, got {other:?}"
        ))),
    }
}

/// An integer from a setup value: a finite real with no fraction.
fn int(v: &Value, what: &str) -> Result<i64, SimError> {
    let r = real(v, what)?;
    let i = num::round::to_int_trunc(r).map_err(|e| SimError::from_num(what, e))?;
    #[allow(
        clippy::cast_precision_loss,
        reason = "exactness is checked by comparing the bits"
    )]
    let back = Real::new(i as f64);
    // `+ 0.0` turns -0 into +0, which is the integer 0.
    if back.to_bits() != Real::new(r.get() + 0.0).to_bits() {
        return Err(SimError::unsupported(format!(
            "setup {what}: {} is not an integer",
            r.get()
        )));
    }
    Ok(i)
}

/// An integer that fits `T`.
fn int_as<T: TryFrom<i64>>(v: &Value, what: &str) -> Result<T, SimError> {
    let i = int(v, what)?;
    T::try_from(i).map_err(|_| SimError::unsupported(format!("setup {what}: {i} is out of range")))
}

/// Writes one field of an instance.
fn set_field(
    inst: &mut Instance,
    field: &FieldRef,
    value: &Value,
    rules: &RunnerRules,
) -> Result<(), SimError> {
    match field {
        FieldRef::Fixed(c) => {
            let what = c.name();
            match c {
                FixedColumn::X => inst.m.set_x(real(value, what)?),
                FixedColumn::Y => inst.m.set_y(real(value, what)?),
                FixedColumn::Xprevious => inst.m.set_xprevious(real(value, what)?),
                FixedColumn::Yprevious => inst.m.set_yprevious(real(value, what)?),
                FixedColumn::Hspeed => inst.m.set_hspeed(real(value, what)?),
                FixedColumn::Vspeed => inst.m.set_vspeed(real(value, what)?),
                FixedColumn::Speed => inst.m.set_speed(real(value, what)?),
                FixedColumn::Direction => inst.m.set_direction(real(value, what)?),
                FixedColumn::Gravity => inst.m.set_gravity(real(value, what)?),
                FixedColumn::GravityDirection => inst.m.set_gravity_direction(real(value, what)?),
                FixedColumn::Friction => inst.m.set_friction(real(value, what)?),
                FixedColumn::ImageIndex => inst.img.set_index(real(value, what)?),
                FixedColumn::SpriteIndex => {
                    let i: i64 = int(value, what)?;
                    let sprite = if i < 0 {
                        None
                    } else {
                        Some(SpriteId(int_as::<u32>(value, what)?))
                    };
                    inst.img.set_sprite(sprite);
                    Ok(())
                }
                FixedColumn::Frame
                | FixedColumn::Room
                | FixedColumn::Object
                | FixedColumn::Id
                | FixedColumn::SpriteName => {
                    Err(SimError::unsupported(format!("setup cannot write `{what}`")))
                }
            }
        }
        FieldRef::Alarm(n) => {
            let what = format!("alarm[{n}]");
            let v = real(value, &what)?;
            let slot = inst
                .alarms
                .get_mut(usize::from(*n))
                .ok_or_else(|| SimError::unsupported(format!("setup {what}: no such alarm")))?;
            *slot = num::alarm_from_real(v, &rules.num);
            Ok(())
        }
        FieldRef::Image(f) => match f {
            ImageField::Speed => inst.img.set_speed(real(value, "image_speed")?),
            ImageField::Xscale => inst.img.set_xscale(real(value, "image_xscale")?),
            ImageField::Yscale => inst.img.set_yscale(real(value, "image_yscale")?),
            ImageField::Angle => inst.img.set_angle(real(value, "image_angle")?),
            ImageField::Alpha => inst.img.set_alpha(real(value, "image_alpha")?),
            ImageField::Visible => {
                inst.visible = num::gm_bool(real(value, "visible")?, &rules.num);
                Ok(())
            }
            ImageField::Solid => {
                inst.solid = num::gm_bool(real(value, "solid")?, &rules.num);
                Ok(())
            }
            ImageField::Depth => {
                inst.depth = real(value, "depth")?;
                Ok(())
            }
        },
        FieldRef::Var(v) => {
            if let Value::Real(r) = value
                && !r.is_finite()
            {
                return Err(SimError::non_finite("custom variable"));
            }
            // A variable gets its own value: an array is copied (GML 8 rule).
            inst.vars.insert(*v, value.assigned());
            Ok(())
        }
        FieldRef::Kid(f) => {
            let what = f.name.as_str();
            let v = if what == "curJumps" {
                KidSetValue::Count(int_as::<u8>(value, what)?)
            } else {
                KidSetValue::Flag(num::gm_bool(real(value, what)?, &rules.num))
            };
            kid_api::set_field(inst, f, v)
        }
        // Read-only in GML (CLONE_SPEC, "bbox_left/right/top/bottom are read-only").
        FieldRef::Bbox(e) => Err(SimError::unsupported(format!(
            "setup cannot write `{}`: it is read-only",
            e.name()
        ))),
        // `image_number`, `sprite_width` and `sprite_height` are read-only in GML; writing
        // `mask_index` (a GM sprite to one of our masks) is not supported.
        FieldRef::Sprite(f) => Err(SimError::unsupported(format!(
            "setup cannot write `{}`",
            f.name()
        ))),
    }
}

/// Writes one save slot field, creating an all-zero slot first when none exists.
fn set_save(def: &GameDef, w: &mut World, field: SaveField, value: &Value) -> Result<(), SimError> {
    if field == SaveField::Exists {
        if int(value, "save.exists")? == 0 {
            w.set_save(None)?;
        } else if w.save().is_none() {
            w.set_save(Some(empty_slot()))?;
        }
        return Ok(());
    }
    if w.save().is_none() {
        w.set_save(Some(empty_slot()))?;
    }
    #[allow(clippy::expect_used, reason = "the slot was just created")]
    let slot = w.save_mut().expect("the slot was just created");
    match field {
        SaveField::Exists => {}
        SaveField::Room => {
            let r = RoomId(int_as::<u32>(value, "save.room")?);
            if def.room(r).is_none() {
                return Err(SimError::unsupported(format!("setup save.room: no room {}", r.0)));
            }
            slot.room = r;
        }
        SaveField::X => slot.x = real(value, "save.x")?,
        SaveField::Y => slot.y = real(value, "save.y")?,
        SaveField::Flipped => slot.flipped = int(value, "save.flipped")? != 0,
        SaveField::Facing => slot.facing = int_as::<i8>(value, "save.facing")?,
        SaveField::Difficulty => slot.difficulty = int_as::<u8>(value, "save.difficulty")?,
        SaveField::Deaths => slot.deaths = int_as::<u32>(value, "save.deaths")?,
        SaveField::Time => slot.time = int_as::<u32>(value, "save.time")?,
        SaveField::Bosses => slot.bosses = int_as::<u16>(value, "save.bosses")?,
        SaveField::Items => slot.items = int_as::<u16>(value, "save.items")?,
        SaveField::Clear => slot.clear = int(value, "save.clear")? != 0,
        // The save object's stable key names the placed instance that wrote the slot (#1153);
        // setup cannot invent one.
        SaveField::Point => {
            return Err(SimError::unsupported("setup cannot write `save.point`"));
        }
    }
    Ok(())
}

/// A save slot with every field zero, facing right, in room 0.
fn empty_slot() -> SaveSlot {
    SaveSlot {
        room: RoomId(0),
        x: Real::ZERO,
        y: Real::ZERO,
        precision: Default::default(),
        point: None,
        flipped: false,
        facing: 1,
        difficulty: 0,
        deaths: 0,
        time: 0,
        bosses: 0,
        items: 0,
        clear: false,
        flags: Default::default(),
        saved_globals: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::def::testing::GameDefBuilder;
    use crate::def::{Builtin, ClassMask, KindDef, KindVariant, ParamValue, Params, RoomDef};
    use crate::room::StartPoint;
    use crate::rules::sound::SoundModel;

    fn sim() -> Sim {
        let mut b = GameDefBuilder::new("setup-test");
        b.kind(KindDef::new("block", Builtin::Block));
        b.room(RoomDef::new("room_1", 800, 608));
        b.def_mut().var_names.insert("grav".into(), VarId(0));
        let def = b.build().expect("def");
        Sim {
            def: Arc::new(def),
            rules: RunnerRules::default(),
            world: World::new(RoomId(0), 0),
            options: SimOptions {
                start: StartPoint::Room {
                    room: RoomId(0),
                    difficulty: 0,
                },
                seed: 0,
                sound_model: Some(SoundModel::Stub),
                mode: crate::stripped::PlayMode::Original,
                map: None,
            },
            scripts: ScriptRuntime::default(),
            rows_done: false,
        }
    }

    /// The trace path builds the same run as `Sim::new` when it has no setup actions: the
    /// prepared script artifact and the shared `GameDef` change nothing a run can observe (#1093).
    #[test]
    fn new_with_setup_matches_new_without_setup_actions() {
        let mut b = GameDefBuilder::new("setup-path");
        b.kind(KindDef::new("block", Builtin::Block));
        let room = b.room(RoomDef::new("room_1", 800, 608));
        b.start_room(room);
        let mut def = b.build().expect("def");
        def.scripts.push(crate::def::ScriptDef {
            name: "scripts/s.rhai".into(),
            source: "fn helper(n) { n + 1.0 }\n".into(),
        });
        let def = Arc::new(def);
        let options = SimOptions {
            start: StartPoint::NewGame { difficulty: 0 },
            seed: 3,
            sound_model: Some(SoundModel::Stub),
            mode: crate::stripped::PlayMode::Original,
            map: None,
        };
        let plain = Sim::new_or_halted(Arc::clone(&def), options.clone()).expect("plain run");
        let setup = Sim::new_with_setup(Arc::clone(&def), options.clone(), &[]).expect("setup run");
        assert_eq!(
            crate::hash::state_hash(plain.world()),
            crate::hash::state_hash(setup.world()),
            "the setup path starts the same run"
        );
        assert!(!setup.world().setup_applied);

        let acted = Sim::new_with_setup(
            Arc::clone(&def),
            options,
            &[SetupAction::SetGlobal {
                var: VarId(0),
                value: Value::Real(Real::ONE),
            }],
        )
        .expect("setup run with an action");
        assert!(acted.world().setup_applied, "the action marks the run");
        assert_eq!(
            acted.world().globals.get(&VarId(0)),
            Some(&Value::Real(Real::ONE))
        );
    }

    /// A `create` with `variant = 2` takes the derived WATER2 kind, as a placed instance and a
    /// script `instance_create` do (#1359, #701).
    #[test]
    fn create_spawns_the_kind_its_params_pick() {
        let mut b = GameDefBuilder::new("setup-create");
        let water = b.kind(KindDef::new("water", Builtin::Water));
        let mut derived = KindDef::new("water[variant=2]", Builtin::Water);
        derived.classes = ClassMask::WATER2;
        derived.params = Params(
            [("variant".to_owned(), ParamValue::Real(Real::new(2.0)))]
                .into_iter()
                .collect(),
        );
        let derived = b.kind(derived);
        b.def_mut().variants.push(KindVariant {
            kind: water,
            when: vec![("variant".to_owned(), ParamValue::Real(Real::new(2.0)))],
            variant: derived,
        });
        b.room(RoomDef::new("room_1", 800, 608));
        let def = Arc::new(b.build().expect("def"));
        let mut s = Sim {
            def,
            rules: RunnerRules::default(),
            world: World::new(RoomId(0), 0),
            options: SimOptions {
                start: StartPoint::Room {
                    room: RoomId(0),
                    difficulty: 0,
                },
                seed: 0,
                sound_model: Some(SoundModel::Stub),
                mode: crate::stripped::PlayMode::Original,
                map: None,
            },
            scripts: ScriptRuntime::default(),
            rows_done: false,
        };
        let params = Params(
            [("variant".to_owned(), ParamValue::Real(Real::new(2.0)))]
                .into_iter()
                .collect(),
        );
        s.apply_setup(&SetupAction::Create {
            kind: water,
            x: Real::new(320.0),
            y: Real::new(224.0),
            params,
        })
        .expect("create");
        assert!(s.world.setup_applied);
        assert_eq!(s.world.count_of(ClassMask::WATER2), 1, "the WATER2 kind");
        assert_eq!(
            s.world.iter_alive().filter(|i| i.kind == derived).count(),
            1,
            "the derived kind, not the bare water kind"
        );
        // Before room entry there is no room to create in: an error, not a silent no-op.
        let rules = s.rules.clone();
        let create = SetupAction::Create {
            kind: water,
            x: Real::new(1.0),
            y: Real::new(1.0),
            params: Params::default(),
        };
        assert!(apply(&s.def, &rules, &mut s.world, &create).is_err());
    }

    #[test]
    fn globals_and_save_fields_set_the_flag() {
        let mut s = sim();
        assert!(!s.world.setup_applied);
        s.apply_setup(&SetupAction::SetGlobal {
            var: VarId(0),
            value: Value::Real(Real::ONE),
        })
        .expect("global");
        assert!(s.world.setup_applied, "setup is visible to the state hash");
        assert_eq!(s.world.globals.get(&VarId(0)), Some(&Value::Real(Real::ONE)));
        s.apply_setup(&SetupAction::SetSave {
            field: SaveField::Deaths,
            value: Value::Real(Real::new(12.0)),
        })
        .expect("save");
        let slot = s.world.save().cloned().expect("slot created");
        assert_eq!((slot.deaths, slot.facing, slot.room), (12, 1, RoomId(0)));
        for (field, v) in [
            (SaveField::Deaths, 1.5),
            (SaveField::Facing, 300.0),
            (SaveField::Room, 4.0),
            (SaveField::X, f64::INFINITY),
        ] {
            assert!(
                s.apply_setup(&SetupAction::SetSave {
                    field,
                    value: Value::Real(Real::new(v)),
                })
                .is_err(),
                "{field:?} = {v}"
            );
        }
        s.apply_setup(&SetupAction::SetSave {
            field: SaveField::Exists,
            value: Value::Real(Real::ZERO),
        })
        .expect("delete");
        assert!(s.world.save().is_none());
    }

    #[test]
    fn engine_setup_writes_the_run_globals() {
        let mut s = sim();
        let set = |s: &mut Sim, var, v: f64| {
            s.apply_setup(&SetupAction::SetEngine {
                var,
                value: Value::Real(Real::new(v)),
            })
        };
        set(&mut s, EngineVar::Time, 777.0).expect("time");
        set(&mut s, EngineVar::Death, 3.0).expect("death");
        set(&mut s, EngineVar::Savenum, 2.0).expect("savenum");
        set(&mut s, EngineVar::Clear, 1.0).expect("clear");
        set(&mut s, EngineVar::GodMode, 1.0).expect("god_mode");
        assert!(s.world.setup_applied);
        let run = &s.world.engine.run;
        assert_eq!((run.time, run.deaths, run.slot, run.clear), (777, 3, 2, true));
        assert!(s.world.engine.kid.god_mode);
        assert!(SETTABLE_ENGINE_VARS.contains(&EngineVar::GodMode));
        for (var, v) in [
            (EngineVar::Time, -1.0),
            (EngineVar::Death, 0.5),
            (EngineVar::Savenum, 256.0),
            (EngineVar::Difficulty, 1.0),
            (EngineVar::Frozen, 1.0),
        ] {
            assert!(set(&mut s, var, v).is_err(), "{var:?} = {v}");
        }
        assert_eq!(s.world.engine.run.time, 777);
    }

    #[test]
    fn field_setup_needs_an_instance_and_a_writable_field() {
        let mut s = sim();
        let row = SetupAction::SetField {
            target: ProbeTarget::Row,
            field: FieldRef::Fixed(FixedColumn::X),
            value: Value::Real(Real::ONE),
        };
        assert!(matches!(s.apply_setup(&row), Err(SimError::Unsupported { .. })));
        let id = s.world.alloc_id().expect("id");
        s.world
            .insert(Instance::new(
                id,
                crate::def::KindId(0),
                0,
                Real::ZERO,
                Real::ZERO,
            ))
            .expect("insert");
        let mut inst = s.world.get(id).expect("inst").clone();
        assert!(
            set_field(
                &mut inst,
                &FieldRef::Fixed(FixedColumn::Id),
                &Value::Real(Real::ONE),
                &s.rules
            )
            .is_err()
        );
        let kid_field = FieldRef::Kid(crate::kid::api::KidField {
            name: "djump".into(),
            index: None,
        });
        assert!(set_field(&mut inst, &kid_field, &Value::Real(Real::ONE), &s.rules).is_err());
        set_field(
            &mut inst,
            &FieldRef::Image(ImageField::Depth),
            &Value::Real(Real::new(-5.0)),
            &s.rules,
        )
        .expect("depth");
        assert_eq!(inst.depth, Real::new(-5.0));
        assert!(
            set_field(
                &mut inst,
                &FieldRef::Var(VarId(0)),
                &Value::Real(Real::new(f64::NAN)),
                &s.rules
            )
            .is_err()
        );
    }

    #[test]
    fn nth_target_takes_instance_order() {
        let mut s = sim();
        let mut ids = Vec::new();
        for _ in 0..3 {
            let id = s.world.alloc_id().expect("id");
            s.world
                .insert(Instance::new(
                    id,
                    crate::def::KindId(0),
                    0,
                    Real::ZERO,
                    Real::ZERO,
                ))
                .expect("insert");
            ids.push(id);
        }
        let block = crate::collide::Target::Kind(crate::def::KindId(0));
        let set_x = |n: u32, x: f64| SetupAction::SetField {
            target: ProbeTarget::Nth(block, n),
            field: FieldRef::Fixed(FixedColumn::X),
            value: Value::Real(Real::new(x)),
        };
        s.apply_setup(&set_x(2, 60.0)).expect("third");
        s.apply_setup(&set_x(0, 52.0)).expect("first");
        let xs: Vec<f64> = ids
            .iter()
            .map(|id| s.world.get(*id).expect("inst").m.x().get())
            .collect();
        assert_eq!(xs, [52.0, 0.0, 60.0]);
        assert!(matches!(
            s.apply_setup(&set_x(3, 1.0)),
            Err(SimError::Unsupported { .. })
        ));
    }

    #[test]
    fn destroy_takes_the_instances_inside_the_rectangle() {
        let mut s = sim();
        let mut ids = Vec::new();
        for (x, y) in [(100.0, 100.0), (519.0, 259.9), (520.0, 100.0), (100.0, 260.0)] {
            let id = s.world.alloc_id().expect("id");
            s.world
                .insert(Instance::new(
                    id,
                    crate::def::KindId(0),
                    0,
                    Real::new(x),
                    Real::new(y),
                ))
                .expect("insert");
            ids.push(id);
        }
        // `with(block){if(x<520 && y<260){instance_destroy()}}`
        let destroy = SetupAction::Destroy {
            target: crate::collide::Target::Kind(crate::def::KindId(0)),
            rect: [
                Real::new(f64::NEG_INFINITY),
                Real::new(f64::NEG_INFINITY),
                Real::new(520.0),
                Real::new(260.0),
            ],
        };
        s.apply_setup(&destroy).expect("destroy");
        let alive: Vec<bool> = ids.iter().map(|id| s.world.exists(*id)).collect();
        assert_eq!(alive, [false, false, true, true]);
        assert!(s.world.setup_applied);
        // Before room entry there is nothing to destroy: an error, not a silent no-op.
        let rules = s.rules.clone();
        assert!(apply(&s.def, &rules, &mut s.world, &destroy).is_err());
    }

    #[test]
    fn kid_flags_and_count_are_writable() {
        let s = sim();
        let mut inst = Instance::new(InstId(1), crate::def::KindId(0), 0, Real::ZERO, Real::ZERO);
        inst.state = crate::world::KindState::Kid(Box::default());
        let kf = |name: &str| {
            FieldRef::Kid(kid_api::KidField {
                name: name.into(),
                index: None,
            })
        };
        let kid = |inst: &Instance| match &inst.state {
            crate::world::KindState::Kid(k) => k.clone(),
            _ => unreachable!("kid state"),
        };
        for (name, v) in [
            ("tjump", 1.0),
            ("djump", 0.6),
            ("onPlatform", 1.0),
            ("curJumps", 2.0),
        ] {
            set_field(&mut inst, &kf(name), &Value::Real(Real::new(v)), &s.rules).expect(name);
        }
        let k = kid(&inst);
        assert_eq!(
            (k.tjump, k.djump, k.on_platform, k.cur_jumps),
            (true, true, true, 2)
        );
        // GM truth (N2): 0.4 is false under either `Truth` rule, like `visible`.
        for (name, v) in [("tjump", 0.0), ("djump", 0.4), ("onPlatform", 0.0)] {
            set_field(&mut inst, &kf(name), &Value::Real(Real::new(v)), &s.rules).expect(name);
        }
        let k = kid(&inst);
        assert_eq!((k.tjump, k.djump, k.on_platform), (false, false, false));
        for (name, v) in [
            ("curJumps", 1.5),
            ("curJumps", 256.0),
            ("tjump", f64::NAN),
            ("frozen", 1.0),
        ] {
            assert!(
                set_field(&mut inst, &kf(name), &Value::Real(Real::new(v)), &s.rules).is_err(),
                "{name} = {v}"
            );
        }
        let indexed = FieldRef::Kid(kid_api::KidField {
            name: "tjump".into(),
            index: Some(1),
        });
        assert!(set_field(&mut inst, &indexed, &Value::Real(Real::ONE), &s.rules).is_err());
    }

    #[test]
    fn integers_must_be_exact() {
        assert_eq!(int(&Value::Real(Real::new(3.0)), "t"), Ok(3));
        assert_eq!(int(&Value::Real(Real::new(-0.0)), "t"), Ok(0));
        assert!(int(&Value::Real(Real::new(2.5)), "t").is_err());
        assert!(int(&Value::Str("1".into()), "t").is_err());
        assert!(int_as::<u8>(&Value::Real(Real::new(256.0)), "t").is_err());
    }
}
