//! #1534: the script API `instance_change(kind, run_events)`. The instance keeps its id, position,
//! motion, alarms and variables; the new kind's rank, classes and built-in state are taken, and
//! with `run_events` the old kind's Destroy and the new kind's Create run.

use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{
    Builtin, ClassMask, GameDef, KindDef, KindId, RoomDef, RoomId, ScriptDef, ScriptId, VarId,
};
use iwbtg_sim::num::Real;
use iwbtg_sim::output::OutputEvent;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::rules::sound::SoundModel;
use iwbtg_sim::script::{ScriptOutput, ScriptRuntime};
use iwbtg_sim::world::{Ctx, InstId, SimStatus, SpawnInit, Value, World};

struct Fx {
    def: GameDef,
    rules: RunnerRules,
    scripts: ScriptRuntime,
    w: World,
}

/// Kinds: 0 `from` (script 0, solid, visible, depth 5) and 1 `to` (script 1, a killer class,
/// not solid, hidden, depth -3). The `from` script sets motion, an alarm and a variable, then
/// changes to `to` with `run_events`; its Destroy emits. The `to` script's Create emits and reads
/// the kept variable.
fn fx(run_events: bool) -> Fx {
    let mut b = GameDefBuilder::new("change");
    let room = b.room(RoomDef::new("room", 320, 240));
    let from_sprite = b.sprite_rect((16, 16), (0, 0));
    let to_sprite = b.sprite_rect((8, 8), (8, 0));
    let mut from = KindDef::new("from", Builtin::Block);
    from.script = Some(ScriptId(0));
    from.sprite = Some(from_sprite);
    from.solid = true;
    from.visible = true;
    from.depth = Real::new(5.0);
    b.kind(from);
    let mut to = KindDef::new("to", Builtin::Block);
    to.script = Some(ScriptId(1));
    to.sprite = Some(to_sprite);
    to.classes = ClassMask::KILLER;
    to.solid = false;
    to.visible = false;
    to.depth = Real::new(-3.0);
    b.kind(to);
    b.start_room(room);
    let mut def = b.build().expect("def");
    def.scripts.push(ScriptDef {
        name: "scripts/from.rhai".into(),
        source: format!(
            "fn create() {{\n\
             \x20   this.hspeed = 3.0;\n\
             \x20   this.vspeed = -2.0;\n\
             \x20   this.set_alarm(3, 9);\n\
             \x20   this.hp = 7.0;\n\
             \x20   this.instance_change(\"to\", {run_events});\n\
             }}\n\
             fn destroy() {{ emit(\"from_destroy\"); }}\n"
        ),
    });
    def.scripts.push(ScriptDef {
        name: "scripts/to.rhai".into(),
        source: "fn create() { emit(\"to_create\"); this.hp = this.hp + 1.0; }".into(),
    });
    def.var_names.insert("hp".into(), VarId(0));
    let rules = RunnerRules::default();
    let scripts = ScriptRuntime::new(&def, &rules).expect("scripts compile");
    Fx {
        def,
        rules,
        scripts,
        w: World::new(RoomId(0), 42),
    }
}

impl Fx {
    fn ctx(&mut self) -> Ctx<'_> {
        Ctx {
            def: &self.def,
            rules: &self.rules,
            w: &mut self.w,
            scripts: &self.scripts,
            sound_model: Some(SoundModel::Stub),
        }
    }

    /// Spawns a `from` instance; its Create runs `instance_change`.
    fn spawn_from(&mut self) -> InstId {
        self.ctx()
            .spawn(KindId(0), Real::new(10.0), Real::new(20.0), SpawnInit::default())
            .expect("spawn")
    }

    fn emits(&self) -> Vec<String> {
        self.w
            .output
            .iter()
            .filter_map(|e| match e {
                OutputEvent::Script(ScriptOutput::Emit { name }) => Some(name.clone()),
                _ => None,
            })
            .collect()
    }

    fn hp(&self, id: InstId) -> f64 {
        match self.w.get(id).expect("inst").vars.get(&VarId(0)) {
            Some(Value::Real(r)) => r.get(),
            other => panic!("hp is {other:?}"),
        }
    }

    fn halted(&self) -> Option<String> {
        match &self.w.status {
            SimStatus::Halted(e) => Some(e.to_string()),
            _ => None,
        }
    }
}

#[test]
fn instance_change_with_events_runs_destroy_then_create_and_keeps_the_instance() {
    let mut f = fx(true);
    let to_sprite = f.def.kinds[1].sprite;
    let id = f.spawn_from();
    assert_eq!(f.halted(), None);
    assert_eq!(f.emits(), ["from_destroy", "to_create"]);
    let i = f.w.get(id).expect("the instance keeps its id");
    assert_eq!((i.id, i.kind), (id, KindId(1)));
    assert_eq!((i.rank, i.classes), (1, ClassMask::KILLER));
    // Position, motion, alarms and variables stay.
    assert_eq!((i.m.x().get(), i.m.y().get()), (10.0, 20.0));
    assert_eq!((i.m.hspeed().get(), i.m.vspeed().get()), (3.0, -2.0));
    assert_eq!(i.alarms[3], Real::new(9.0));
    assert_eq!(f.hp(id), 8.0, "the new kind's Create reads the kept variable");
    // `TickRules::change_kind` defaults to the kind's fields.
    assert_eq!((i.solid, i.visible), (false, false));
    assert_eq!(i.depth, Real::new(-3.0));
    assert_eq!(i.img.sprite(), to_sprite);
}

#[test]
fn instance_change_without_events_changes_the_kind_alone() {
    let mut f = fx(false);
    let id = f.spawn_from();
    assert_eq!(f.halted(), None);
    assert_eq!(f.emits(), Vec::<String>::new());
    let i = f.w.get(id).expect("inst");
    assert_eq!(i.kind, KindId(1));
    assert_eq!(f.hp(id), 7.0, "no Create ran, so the variable is untouched");
    assert_eq!(i.alarms[3], Real::new(9.0));
}

#[test]
fn instance_change_to_a_kind_without_a_rank_halts_the_sim() {
    // Only `from` is in the dispatch order, so `to` has no rank (CR4).
    let mut b = GameDefBuilder::new("no-rank");
    let room = b.room(RoomDef::new("room", 320, 240));
    let mut from = KindDef::new("from", Builtin::Block);
    from.script = Some(ScriptId(0));
    let from = b.kind(from);
    b.kind(KindDef::new("to", Builtin::Block));
    b.start_room(room);
    b.order(&[from]);
    let mut def = b.build().expect("def");
    def.scripts.push(ScriptDef {
        name: "scripts/from.rhai".into(),
        source: "fn create() { this.instance_change(\"to\", false); }".into(),
    });
    let rules = RunnerRules::default();
    let scripts = ScriptRuntime::new(&def, &rules).expect("scripts compile");
    let mut f = Fx {
        def,
        rules,
        scripts,
        w: World::new(RoomId(0), 42),
    };
    // The Create that calls `instance_change` fails, so the spawn that ran it returns the error.
    let r = f
        .ctx()
        .spawn(KindId(0), Real::new(10.0), Real::new(20.0), SpawnInit::default());
    assert!(r.is_err(), "{r:?}");
    let e = f.halted().expect("halted");
    assert!(e.contains("kind to has no rank (CR4)"), "{e}");
}
