//! Bounce in the script API (#1535): `i.move_bounce_solid(precise)`, `i.move_bounce_all(precise)`
//! and `i.move_bounce(target, precise)`. Each script call is tied to `collide::bounce` on the same
//! world, and the target form to the two GML forms on the targets they name.

use iwbtg_sim::collide::{Target, move_bounce_all, move_bounce_solid, move_bounce_target};
use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{
    Builtin, ClassMask, GameDef, KindDef, KindId, RoomDef, RoomId, ScriptDef, ScriptId, VarId,
};
use iwbtg_sim::events::EventKind;
use iwbtg_sim::num::Real;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::rules::sound::SoundModel;
use iwbtg_sim::script::validate::validate;
use iwbtg_sim::script::{ScriptHost, ScriptRuntime};
use iwbtg_sim::world::{Ctx, InstId, SpawnInit, Value, World};

/// User event 0/1 call the fixed forms, 2 the target form; the resulting speeds are stored.
const SCRIPT: &str = r#"
fn user(n) {
    let p = gm_gt(this.p, 0.0);
    let n = to_int(n);
    if n == 0 { this.move_bounce_solid(p); }
    else if n == 1 { this.move_bounce_all(p); }
    else { this.move_bounce(this.tgt, p); }
    this.h = this.hspeed;
    this.v = this.vspeed;
}
"#;

const TGT: VarId = VarId(0);
const P: VarId = VarId(1);
const H: VarId = VarId(2);
const V: VarId = VarId(3);

struct Game {
    def: GameDef,
    rules: RunnerRules,
    scripts: ScriptRuntime,
    w: World,
}

impl Game {
    fn ctx(&mut self) -> Ctx<'_> {
        Ctx {
            def: &self.def,
            rules: &self.rules,
            w: &mut self.w,
            scripts: &self.scripts,
            sound_model: Some(SoundModel::Stub),
        }
    }

    fn spawn(&mut self, kind: KindId, x: f64, y: f64) -> InstId {
        let (x, y) = (Real::new(x), Real::new(y));
        self.ctx().spawn(kind, x, y, SpawnInit::default()).expect("spawn")
    }

    fn kind(&self, name: &str) -> KindId {
        let i = self.def.kinds.iter().position(|k| k.name == name).expect(name);
        KindId(u32::try_from(i).expect("kind index"))
    }

    /// Puts the probe at (`x`, `y`) with `speed` in `direction`.
    fn place(&mut self, me: InstId, x: f64, y: f64, speed: f64, direction: f64) {
        let inst = self.w.get_mut(me).expect("probe");
        inst.m.set_x(Real::new(x)).expect("x");
        inst.m.set_y(Real::new(y)).expect("y");
        inst.m.set_speed(Real::new(speed)).expect("speed");
        inst.m.set_direction(Real::new(direction)).expect("direction");
    }

    fn motion(&self, me: InstId) -> (f64, f64) {
        let m = &self.w.get(me).expect("probe").m;
        (m.hspeed().get(), m.vspeed().get())
    }

    /// Runs the script event and returns the speeds it left.
    fn scripted(&mut self, me: InstId, n: u8, target: Option<&Value>, precise: bool) -> (f64, f64) {
        {
            let inst = self.w.get_mut(me).expect("probe");
            if let Some(t) = target {
                inst.vars.insert(TGT, t.clone());
            }
            let p = if precise { 1.0 } else { 0.0 };
            inst.vars.insert(P, Value::Real(Real::new(p)));
        }
        self.scripts.begin_tick();
        let scripts = self.scripts.clone();
        let mut ctx = self.ctx();
        scripts
            .on_event(&mut ctx, me, &EventKind::User(n))
            .expect("the bounce call runs");
        let inst = self.w.get(me).expect("probe");
        let h = match inst.vars.get(&H) {
            Some(Value::Real(r)) => r.get(),
            other => panic!("h is {other:?}"),
        };
        let v = match inst.vars.get(&V) {
            Some(Value::Real(r)) => r.get(),
            other => panic!("v is {other:?}"),
        };
        (h, v)
    }

    /// Runs the built-in bounce form and returns the speeds it left.
    fn builtin(&mut self, me: InstId, form: Form, precise: bool) -> (f64, f64) {
        {
            let mut ctx = self.ctx();
            match form {
                Form::Solid => move_bounce_solid(&mut ctx, me, precise),
                Form::All => move_bounce_all(&mut ctx, me, precise),
                Form::Target(t) => move_bounce_target(&mut ctx, me, precise, t),
            }
            .expect("bounce");
        }
        self.motion(me)
    }
}

#[derive(Clone, Copy, Debug)]
enum Form {
    Solid,
    All,
    Target(Target),
}

fn str_val(s: &str) -> Value {
    Value::Str(s.to_owned())
}

/// Kinds: a scripted probe, a solid `wall` (class `block`), and a non-solid `gem` with no class.
/// The wall sits under (100, 476) and the gem under (100, 164), so the sweep finds blockers for
/// every target; (300, 300) is open.
fn game() -> (Game, InstId, InstId, InstId) {
    let mut b = GameDefBuilder::new("bounce1535");
    let room = b.room(RoomDef::new("room", 320, 240));
    let spr = b.sprite_rect((32, 32), (0, 0));
    let mut probe = KindDef::new("probe", Builtin::Block);
    probe.sprite = Some(spr);
    probe.script = Some(ScriptId(0));
    let probe_kind = b.kind(probe);
    let mut wall = KindDef::new("wall", Builtin::Block);
    wall.sprite = Some(spr);
    wall.solid = true;
    wall.classes = ClassMask::BLOCK;
    let wall_kind = b.kind(wall);
    let mut gem = KindDef::new("gem", Builtin::Block);
    gem.sprite = Some(spr);
    let gem_kind = b.kind(gem);
    b.start_room(room);
    let mut def = b.build().expect("def");
    def.scripts.push(ScriptDef {
        name: "scripts/bounce.rhai".into(),
        source: SCRIPT.into(),
    });
    for (n, v) in [("tgt", TGT), ("p", P), ("h", H), ("v", V)] {
        def.var_names.insert(n.into(), v);
    }
    let issues = validate(&def);
    assert!(
        issues.is_empty(),
        "the validator accepts the bounce calls: {issues:?}"
    );
    let rules = RunnerRules::default();
    let scripts = ScriptRuntime::new(&def, &rules).expect("scripts compile");
    let mut g = Game {
        def,
        rules,
        scripts,
        w: World::new(RoomId(0), 7),
    };
    let me = g.spawn(probe_kind, 100.0, 476.0);
    let wall = g.spawn(wall_kind, 96.0, 512.0);
    let gem = g.spawn(gem_kind, 96.0, 200.0);
    (g, me, wall, gem)
}

/// The probe positions and the speeds and directions every form is checked on.
fn samples() -> Vec<(f64, f64, f64, f64)> {
    let mut out = Vec::new();
    for (x, y) in [(100.0, 476.0), (100.0, 164.0), (300.0, 300.0)] {
        for speed in [1.5, 5.0, 8.0] {
            for direction in (0..360).step_by(5) {
                #[allow(clippy::cast_precision_loss, reason = "a fixed sample table")]
                out.push((x, y, speed, f64::from(direction)));
            }
        }
    }
    out
}

fn target_forms(g: &Game, wall: InstId, gem: InstId) -> [(&'static str, Value, Form); 6] {
    [
        ("all", str_val("all"), Form::Target(Target::Any)),
        (
            "block",
            str_val("block"),
            Form::Target(Target::Class(ClassMask::BLOCK)),
        ),
        (
            "wall",
            str_val("wall"),
            Form::Target(Target::KindTree(g.kind("wall"))),
        ),
        (
            "gem",
            str_val("gem"),
            Form::Target(Target::KindTree(g.kind("gem"))),
        ),
        ("instance", Value::Inst(wall), Form::Target(Target::Inst(wall))),
        ("gem instance", Value::Inst(gem), Form::Target(Target::Inst(gem))),
    ]
}

/// #1535: the target form is `place_meeting` at each sample, so `"all"` matches
/// `move_bounce_all`, `"block"` matches the solids `move_bounce_solid` bounces off, and a kind or
/// an instance narrows the blockers. Every sample leaves the script call and the built-in with
/// the same speeds.
#[test]
fn script_bounce_matches_the_builtin() {
    let (mut g, me, wall, gem) = game();
    let target_forms = target_forms(&g, wall, gem);
    for (x, y, speed, direction) in samples() {
        for precise in [false, true] {
            for (n, form) in [(0u8, Form::Solid), (1, Form::All)] {
                g.place(me, x, y, speed, direction);
                let want = g.builtin(me, form, precise);
                g.place(me, x, y, speed, direction);
                let got = g.scripted(me, n, None, precise);
                assert_eq!(
                    (got.0.to_bits(), got.1.to_bits()),
                    (want.0.to_bits(), want.1.to_bits()),
                    "{form:?} precise={precise} at ({x}, {y}) speed {speed} dir {direction}"
                );
            }
            for (name, value, form) in &target_forms {
                g.place(me, x, y, speed, direction);
                let want = g.builtin(me, *form, precise);
                g.place(me, x, y, speed, direction);
                let got = g.scripted(me, 2, Some(value), precise);
                assert_eq!(
                    (got.0.to_bits(), got.1.to_bits()),
                    (want.0.to_bits(), want.1.to_bits()),
                    "move_bounce({name}) precise={precise} at ({x}, {y}) speed {speed} dir {direction}"
                );
            }
        }
    }
}

/// #1535: the sweep is not vacuous: each form really flips a speed somewhere.
#[test]
fn the_sweep_bounces_off_every_target() {
    let (mut g, me, wall, gem) = game();
    let forms = target_forms(&g, wall, gem);
    for (name, _, form) in forms {
        let changed = samples().into_iter().any(|(x, y, speed, direction)| {
            g.place(me, x, y, speed, direction);
            let before = g.motion(me);
            let after = g.builtin(me, form, true);
            after != before
        });
        assert!(changed, "{name}: no sample bounced");
    }
}

/// #1535: a target that is not a role, `"all"`, a kind or an instance is a script error.
#[test]
fn a_bad_target_is_a_script_error() {
    let (mut g, me, _, _) = game();
    g.def.scripts[0].source = "fn user(n) { this.move_bounce(3.0, false); }".into();
    let scripts = ScriptRuntime::new(&g.def, &g.rules).expect("compiles");
    g.scripts = scripts.clone();
    let mut ctx = g.ctx();
    let err = scripts
        .on_event(&mut ctx, me, &EventKind::User(2))
        .expect_err("a number is not a target");
    assert!(err.message.contains("the target must be"), "{}", err.message);
}

/// #1535: a literal target is checked by the validator.
#[test]
fn the_validator_checks_a_literal_bounce_target() {
    let (mut g, _, _, _) = game();
    g.def.scripts[0].source = "fn user(n) { this.move_bounce(\"nope\", false); }".into();
    let issues = validate(&g.def);
    assert!(issues.iter().any(|i| i.message.contains("nope")), "{issues:?}");
}
