//! `param(name)` / `this.param(name)` in the script API (#1389): a script reads an instance's
//! parameters from the object file and the room file, with the built-ins' resolution (a room
//! value overrides the object default). Part of the conformance module, so it runs on every CI
//! target.

use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{Builtin, KindDef, ParamValue, RoomDef, RoomId, ScriptDef, ScriptId, VarId};
use iwbtg_sim::events::EventKind;
use iwbtg_sim::num::Real;
use iwbtg_sim::room::{EngineHost, StartPoint};
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::rules::sound::SoundModel;
use iwbtg_sim::script::validate::{Severity, validate};
use iwbtg_sim::script::{ScriptHost, ScriptRuntime};
use iwbtg_sim::test_support::start_game_with;
use iwbtg_sim::world::{Ctx, InstId, SpawnInit, Value, World};

const RES: VarId = VarId(0);
const MODE_SEEN: VarId = VarId(1);
const SPEED: VarId = VarId(2);
const MODE: VarId = VarId(3);

const SCRIPT: &str = r#"
fn create() {
    // The bare form reads `this`; the method form is the same value.
    this.res = param("speed");
    this.mode_seen = this.param("mode");
}
fn user(n) {
    let n = to_int(n);
    if n == 0 { this.res = this.param("speed"); }
    else if n == 1 { this.res = param("speed"); }
    else if n == 2 { let name = "speed"; this.res = param(name); }
    else if n == 3 { let name = "nope"; this.res = param(name); }
}
"#;

struct Game {
    def: iwbtg_sim::def::GameDef,
    rules: RunnerRules,
    scripts: ScriptRuntime,
    w: World,
    kind: iwbtg_sim::def::KindId,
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

    fn ids(&self) -> Vec<InstId> {
        let kind = self.kind;
        self.w
            .instances()
            .iter()
            .filter(|i| i.kind == kind)
            .map(|i| i.id)
            .collect()
    }

    fn res(&self, id: InstId) -> f64 {
        match self.w.get(id).expect("holder").vars.get(&RES) {
            Some(Value::Real(r)) => r.get(),
            other => panic!("no res: {other:?}"),
        }
    }

    fn mode_seen(&self, id: InstId) -> String {
        match self.w.get(id).expect("holder").vars.get(&MODE_SEEN) {
            Some(Value::Str(s)) => s.clone(),
            other => panic!("no mode_seen: {other:?}"),
        }
    }

    fn user(&mut self, me: InstId, n: u8) -> Result<(), String> {
        let mut ctx = self.ctx();
        let scripts = ctx.scripts;
        scripts
            .on_event(&mut ctx, me, &EventKind::User(n))
            .map(|_| ())
            .map_err(|e| e.message)
    }
}

/// A game whose `holder` object sets the params `speed = 3.0` and `mode = "object"`, with one
/// room placement overriding `speed = 7.0` and a second placement that keeps the default.
fn game() -> Game {
    let mut b = GameDefBuilder::new("param1389");
    let room = b.room(RoomDef::new("room", 320, 240));
    let mut holder = KindDef::new("holder", Builtin::Scripted);
    holder
        .params
        .0
        .insert("speed".into(), ParamValue::Real(Real::new(3.0)));
    holder
        .params
        .0
        .insert("mode".into(), ParamValue::Str("object".into()));
    let kind = b.kind(holder);
    // A second kind with its own param, never attached to the script (#1643).
    let mut other = KindDef::new("other", Builtin::Scripted);
    other
        .params
        .0
        .insert("hp".into(), ParamValue::Real(Real::new(5.0)));
    b.kind(other);
    b.start_room(room);
    // File order: the room-file override first, the object default second.
    b.place(room, kind, 10.0, 20.0)
        .expect("place override")
        .params
        .0
        .insert("speed".into(), ParamValue::Real(Real::new(7.0)));
    b.place(room, kind, 30.0, 40.0).expect("place default");
    let mut def = b.build().expect("def");
    def.scripts.push(ScriptDef {
        name: "scripts/param.rhai".into(),
        source: SCRIPT.into(),
    });
    // The loader interns every object and placement param; the script's own variables are
    // declared too (docs/ARCHITECTURE.md, "Variable ids").
    for (name, id) in [
        ("speed", SPEED),
        ("mode", MODE),
        ("res", RES),
        ("mode_seen", MODE_SEEN),
    ] {
        def.var_names.insert(name.into(), id);
    }
    def.kinds[kind.0 as usize].script = Some(ScriptId(0));
    let issues = validate(&def);
    assert!(issues.is_empty(), "the validator accepts param: {issues:?}");
    let rules = RunnerRules::default();
    let scripts = ScriptRuntime::new(&def, &rules).expect("scripts compile");
    Game {
        def,
        rules,
        scripts,
        w: World::new(RoomId(0), 7),
        kind,
    }
}

/// #1389: the room-file value overrides the object-file default for the instance that sets it,
/// and the other instance keeps the object default. `create` reads both with the bare form and
/// the method form.
#[test]
fn a_room_override_wins_over_the_object_default() {
    let mut g = game();
    {
        let mut ctx = g.ctx();
        start_game_with(
            &mut ctx,
            &StartPoint::Room {
                room: RoomId(0),
                difficulty: 0,
            },
            &mut EngineHost,
        )
        .expect("start the room");
    }
    let ids = g.ids();
    assert_eq!(ids.len(), 2, "both placements were created");
    assert_eq!(g.res(ids[0]), 7.0, "the room-file override");
    assert_eq!(g.res(ids[1]), 3.0, "the object-file default");
    assert_eq!(g.mode_seen(ids[0]), "object");
    assert_eq!(g.mode_seen(ids[1]), "object");
}

/// #1389: after create, the method form, the bare form and a non-literal name all read the same
/// effective value.
#[test]
fn every_form_reads_the_effective_param() {
    let mut g = game();
    let kind = g.kind;
    let me = g
        .ctx()
        .spawn(kind, Real::new(10.0), Real::new(20.0), SpawnInit::default())
        .expect("spawn");
    for n in 0..=2 {
        g.user(me, n).expect("read the param");
        assert_eq!(g.res(me), 3.0, "form {n}");
    }
}

/// #1389: a name the instance has no parameter for is a script error at run time (a non-literal
/// name cannot be checked at load).
#[test]
fn a_missing_param_is_a_runtime_error() {
    let mut g = game();
    let kind = g.kind;
    let me = g
        .ctx()
        .spawn(kind, Real::new(10.0), Real::new(20.0), SpawnInit::default())
        .expect("spawn");
    let err = g.user(me, 3).expect_err("a missing param must fail");
    assert!(err.contains("not set"), "{err}");
}

/// #1389, #1643: a literal naming no parameter of the object or its room placements is a load
/// error, through the bare and the `this.` form.
#[test]
fn a_missing_param_literal_is_a_load_error() {
    for src in [
        "fn step() { this.res = param(\"nope\"); }",
        "fn step() { this.res = this.param(\"nope\"); }",
    ] {
        let mut def = game().def;
        def.scripts[0].source = src.into();
        // `res` is declared, so the only error is the missing param literal.
        def.var_names.insert("res".into(), RES);
        let issues = validate(&def);
        assert!(
            issues
                .iter()
                .any(|i| i.message.contains("`nope` is not a parameter")),
            "{src}: {issues:?}"
        );
    }
}

/// #1643: a literal read through another instance is checked against that instance's kind, not
/// the calling script's kinds, in the method and the explicit form.
#[test]
fn another_kinds_param_is_checked_against_that_kind() {
    for src in [
        "fn step() { let other = instance_create(\"other\", 0.0, 0.0); this.res = other.param(\"hp\"); }",
        "fn step() { let other = instance_create(\"other\", 0.0, 0.0); this.res = param(other, \"hp\"); }",
    ] {
        let mut def = game().def;
        def.scripts[0].source = src.into();
        def.var_names.insert("res".into(), RES);
        let issues = validate(&def);
        assert!(
            !issues
                .iter()
                .any(|i| i.severity == Severity::Error && i.message.contains("hp")),
            "{src}: {issues:?}"
        );
    }
}

/// #1643: a literal that is not a param of the statically known receiver kind is still an error,
/// so the check is not simply downgraded.
#[test]
fn a_wrong_literal_on_a_known_receiver_kind_is_an_error() {
    let mut def = game().def;
    def.scripts[0].source =
        "fn step() { let other = instance_create(\"other\", 0.0, 0.0); this.res = other.param(\"speed\"); }"
            .into();
    def.var_names.insert("res".into(), RES);
    let issues = validate(&def);
    assert!(
        issues.iter().any(|i| i.severity == Severity::Error
            && i.message.contains("`speed` is not a parameter of kind \"other\"")),
        "{issues:?}"
    );
}

/// #1643: a receiver whose kind the load cannot know only warns, so a name resolved at run time
/// is never a false load error.
#[test]
fn an_unknown_receiver_kind_is_a_warning() {
    let mut def = game().def;
    // `this.other` is another instance; its kind is not known at load time.
    def.scripts[0].source = "fn step() { this.res = this.other.param(\"hp\"); }".into();
    def.var_names.insert("res".into(), RES);
    let issues = validate(&def);
    assert!(
        !issues.iter().any(|i| i.severity == Severity::Error),
        "{issues:?}"
    );
    assert!(
        issues
            .iter()
            .any(|i| i.severity == Severity::Warning && i.message.contains("checked when it runs")),
        "{issues:?}"
    );
}

/// #1644: `param` reads only values the package sets, never a built-in's documented default. A
/// `block` kind with no `solid` param, placed without one, rejects the literal at load and the
/// run-time lookup reports it as not set - the two layers give the same answer.
#[test]
fn a_builtin_default_is_not_a_param() {
    let mut b = GameDefBuilder::new("param1644");
    let room = b.room(RoomDef::new("room", 320, 240));
    let kind = b.kind(KindDef::new("block", Builtin::Block));
    b.start_room(room);
    b.place(room, kind, 10.0, 20.0).expect("place");
    let mut def = b.build().expect("def");
    def.scripts.push(ScriptDef {
        name: "scripts/param.rhai".into(),
        source: "fn create() { this.res = param(\"solid\"); }".into(),
    });
    def.var_names.insert("res".into(), RES);
    def.kinds[kind.0 as usize].script = Some(ScriptId(0));

    // The object file and the placement leave `solid` unset, so the literal is a load error even
    // though the built-in itself would default it to true.
    let issues = validate(&def);
    assert!(
        issues
            .iter()
            .any(|i| i.severity == Severity::Error && i.message.contains("`solid` is not a parameter")),
        "{issues:?}"
    );

    let rules = RunnerRules::default();
    let scripts = ScriptRuntime::new(&def, &rules).expect("scripts compile");
    let mut w = World::new(RoomId(0), 7);
    let mut ctx = Ctx {
        def: &def,
        rules: &rules,
        w: &mut w,
        scripts: &scripts,
        sound_model: Some(SoundModel::Stub),
    };
    // Spawning runs Create, so the run-time lookup gives the same answer as the load check.
    let err = ctx
        .spawn(kind, Real::new(10.0), Real::new(20.0), SpawnInit::default())
        .expect_err("the built-in default is not a param");
    let message = err.to_string();
    assert!(message.contains("not set"), "{message}");
    assert!(message.contains("solid"), "{message}");
}
