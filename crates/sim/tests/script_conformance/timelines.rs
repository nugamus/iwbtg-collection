//! `start_timeline` / `stop_timeline` in the script API (#1386): a script starts a package
//! timeline on an instance, and its moments run in the row-3 timeline phase of `timeline.rs`,
//! the same clock a kind's `timeline` key and the trigger action use. Part of the conformance
//! module, so it runs on every CI target.

use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{
    Builtin, GameDef, KindDef, RoomDef, RoomId, ScriptDef, ScriptId, TimelineDef, TimelineId, VarId,
};
use iwbtg_sim::events::EventKind;
use iwbtg_sim::input::InputFrame;
use iwbtg_sim::num::Real;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::rules::sound::SoundModel;
use iwbtg_sim::script::validate::validate;
use iwbtg_sim::script::{ScriptHost, ScriptRuntime};
use iwbtg_sim::test_support::tick;
use iwbtg_sim::world::{Ctx, InstId, SpawnInit, Value, World};

const M0_TICK: VarId = VarId(0);
const M2_TICK: VarId = VarId(1);
/// What a read test stores: the four properties as numbers.
const READ_POSITION: VarId = VarId(2);
const READ_SPEED: VarId = VarId(3);
const READ_RUNNING: VarId = VarId(4);
const READ_LOOP: VarId = VarId(5);

const SCRIPT: &str = r#"
fn create() {
    this.m0_tick = -1.0;
    this.m2_tick = -1.0;
}
fn user(n) {
    let n = to_int(n);
    if n == 0 { this.start_timeline("tl"); }
    else if n == 1 { stop_timeline(this); }
    else if n == 2 { let name = "tl"; start_timeline(this, name); }
    else if n == 3 { let name = "nope"; start_timeline(this, name); }
    // #1671: the four properties read as numbers.
    else if n == 4 {
        this.read_position = this.timeline_position;
        this.read_speed = this.timeline_speed;
        this.read_running = if this.timeline_running { 1.0 } else { 0.0 };
        this.read_loop = if this.timeline_loop { 1.0 } else { 0.0 };
    }
    else if n == 5 { this.timeline_position = 1.0; }
    else if n == 6 { this.timeline_speed = 3.0; }
    else if n == 7 { this.timeline_loop = true; }
    else if n == 8 { this.timeline_running = false; }
    else if n == 9 { this.timeline_running = true; }
    else if n == 10 { this.timeline_position = 1e308 * 10.0; }
    else if n == 11 { this.timeline_speed = 1e308 * 10.0; }
}
fn moment_m0() { this.m0_tick = tick(); }
fn moment_m2() { this.m2_tick = tick(); }
"#;

struct Game {
    def: GameDef,
    rules: RunnerRules,
    scripts: ScriptRuntime,
    w: World,
    scripted: iwbtg_sim::def::KindId,
    builtin: iwbtg_sim::def::KindId,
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

    fn spawn(&mut self, kind: iwbtg_sim::def::KindId) -> InstId {
        self.ctx()
            .spawn(kind, Real::new(10.0), Real::new(20.0), SpawnInit::default())
            .expect("spawn")
    }

    fn user(&mut self, me: InstId, n: u8) -> Result<(), String> {
        let mut ctx = self.ctx();
        let scripts = ctx.scripts;
        scripts
            .on_event(&mut ctx, me, &EventKind::User(n))
            .map(|_| ())
            .map_err(|e| e.message)
    }

    fn tick(&mut self) {
        let mut ctx = self.ctx();
        tick::run_tick(&mut ctx, InputFrame::default()).expect("tick");
    }

    fn var(&self, me: InstId, id: VarId) -> f64 {
        match self.w.get(me).expect("holder").vars.get(&id) {
            Some(Value::Real(r)) => r.get(),
            other => panic!("no var: {other:?}"),
        }
    }

    /// The four timeline properties as the read case stored them.
    fn reads(&self, me: InstId) -> [f64; 4] {
        [READ_POSITION, READ_SPEED, READ_RUNNING, READ_LOOP].map(|id| self.var(me, id))
    }
}

fn game() -> Game {
    let mut b = GameDefBuilder::new("timelines1386");
    let room = b.room(RoomDef::new("room", 320, 240));
    // The same script runs on both: one starts the timeline itself, the other gets it from its
    // kind's `timeline` key, which `Ctx::spawn` starts through `timeline::start_with_def`.
    let scripted = b.kind(KindDef::new("scripted", Builtin::Scripted));
    let mut with_timeline = KindDef::new("builtin", Builtin::Scripted);
    with_timeline.timeline = Some(TimelineId(0));
    let builtin = b.kind(with_timeline);
    b.start_room(room);
    let mut def = b.build().expect("def");
    def.timelines.push(TimelineDef {
        name: "tl".into(),
        moments: vec![0, 2],
        calls: vec!["m0".into(), "m2".into()],
        looping: false,
    });
    def.scripts.push(ScriptDef {
        name: "scripts/timelines.rhai".into(),
        source: SCRIPT.into(),
    });
    def.kinds[scripted.0 as usize].script = Some(ScriptId(0));
    def.kinds[builtin.0 as usize].script = Some(ScriptId(0));
    def.var_names.insert("m0_tick".into(), M0_TICK);
    def.var_names.insert("m2_tick".into(), M2_TICK);
    def.var_names.insert("read_position".into(), READ_POSITION);
    def.var_names.insert("read_speed".into(), READ_SPEED);
    def.var_names.insert("read_running".into(), READ_RUNNING);
    def.var_names.insert("read_loop".into(), READ_LOOP);
    let issues = validate(&def);
    assert!(
        issues.is_empty(),
        "the validator accepts the timeline API: {issues:?}"
    );
    let rules = RunnerRules::default();
    let scripts = ScriptRuntime::new(&def, &rules).expect("scripts compile");
    Game {
        def,
        rules,
        scripts,
        w: World::new(RoomId(0), 11),
        scripted,
        builtin,
    }
}

/// #1386: a timeline a script starts runs its moments on the same ticks as one started by the
/// kind's `timeline` key (both go through `timeline::start_with_def` and `timeline::advance`).
/// Moment 0 lands on the first row-3 advance; moment 2 two ticks later.
#[test]
fn a_script_started_timeline_uses_the_builtin_clock() {
    let mut g = game();
    let builtin = g.spawn(g.builtin);
    let scripted = g.spawn(g.scripted);
    // Start at tick 0, as the kind default did for `builtin` during spawn.
    g.user(scripted, 0).expect("start_timeline");
    for _ in 0..3 {
        g.tick();
    }
    assert_eq!(g.var(builtin, M0_TICK), 0.0);
    assert_eq!(g.var(scripted, M0_TICK), 0.0);
    assert_eq!(g.var(builtin, M2_TICK), 2.0);
    assert_eq!(g.var(scripted, M2_TICK), 2.0);
}

/// #1386: the free form resolves a non-literal name at run time and starts the same run.
#[test]
fn a_non_literal_timeline_name_starts_the_run() {
    let mut g = game();
    let me = g.spawn(g.scripted);
    g.user(me, 2).expect("start_timeline with a variable");
    g.tick();
    assert_eq!(g.var(me, M0_TICK), 0.0);
}

/// #1386: `stop_timeline` stops the advance and keeps the position; the later moment never runs.
#[test]
fn stop_timeline_halts_the_run() {
    let mut g = game();
    let me = g.spawn(g.scripted);
    g.user(me, 0).expect("start_timeline");
    g.tick();
    assert_eq!(g.var(me, M0_TICK), 0.0);
    g.user(me, 1).expect("stop_timeline");
    for _ in 0..3 {
        g.tick();
    }
    assert_eq!(g.var(me, M0_TICK), 0.0, "the run did not restart");
    assert_eq!(g.var(me, M2_TICK), -1.0, "moment 2 never ran");
}

/// #1386: an unknown name that is not a literal is a script error at run time.
#[test]
fn an_unknown_non_literal_name_is_a_runtime_error() {
    let mut g = game();
    let me = g.spawn(g.scripted);
    let err = g.user(me, 3).expect_err("unknown timeline");
    assert!(err.contains("unknown timeline"), "{err}");
}

/// #1386: a literal naming no timeline is a load error.
#[test]
fn the_validator_checks_a_literal_timeline_name() {
    let mut def = game().def;
    def.scripts[0].source = "fn step() { this.start_timeline(\"nope\"); }".into();
    let issues = validate(&def);
    assert!(
        issues
            .iter()
            .any(|i| i.message.contains("unknown timeline \"nope\"")),
        "{issues:?}"
    );
}

/// #1671: reads before a start give the defaults a fresh start uses; after one tick the
/// position is 1 because moment 0 has run.
#[test]
fn timeline_properties_read_defaults_then_the_run() {
    let mut g = game();
    let me = g.spawn(g.scripted);
    g.user(me, 4).expect("read before start");
    assert_eq!(g.reads(me), [0.0, 1.0, 0.0, 0.0]);
    g.user(me, 0).expect("start_timeline");
    g.tick();
    g.user(me, 4).expect("read after a tick");
    assert_eq!(g.reads(me), [1.0, 1.0, 1.0, 0.0]);
}

/// #1671: the set position is the window the next advance runs, at the speed set with it.
#[test]
fn timeline_position_steers_the_next_advance() {
    let mut g = game();
    let me = g.spawn(g.scripted);
    g.user(me, 0).expect("start");
    g.user(me, 5).expect("position = 1");
    // [1, 2): moment 0 at 0 is behind the position, so it never runs.
    g.tick();
    assert_eq!(g.var(me, M0_TICK), -1.0);
    // [2, 3): moment 2.
    g.tick();
    assert_eq!(g.var(me, M2_TICK), 1.0);
}

/// #1671: a speed of 3 runs both moments in one advance.
#[test]
fn timeline_speed_runs_several_moments_in_one_tick() {
    let mut g = game();
    let me = g.spawn(g.scripted);
    g.user(me, 0).expect("start");
    g.user(me, 6).expect("speed = 3");
    g.tick();
    assert_eq!(g.var(me, M0_TICK), 0.0);
    assert_eq!(g.var(me, M2_TICK), 0.0);
}

/// #1671: looping wraps the position past the last moment, so moment 0 runs again.
#[test]
fn timeline_loop_wraps_to_the_start() {
    let mut g = game();
    let me = g.spawn(g.scripted);
    g.user(me, 0).expect("start");
    g.user(me, 7).expect("loop on");
    for _ in 0..4 {
        g.tick();
    }
    // Ticks 0-2 run 0 and 2 and wrap; tick 3 runs moment 0 again.
    assert_eq!(g.var(me, M0_TICK), 3.0);
    assert_eq!(g.var(me, M2_TICK), 2.0);
}

/// #1671: `timeline_running = false` freezes the position and `true` resumes from it.
#[test]
fn timeline_running_pauses_and_resumes_from_the_stored_position() {
    let mut g = game();
    let me = g.spawn(g.scripted);
    g.user(me, 0).expect("start");
    g.tick();
    g.user(me, 8).expect("pause");
    for _ in 0..3 {
        g.tick();
    }
    g.user(me, 4).expect("read while paused");
    assert_eq!(g.reads(me), [1.0, 1.0, 0.0, 0.0], "paused at position 1");
    assert_eq!(g.var(me, M2_TICK), -1.0, "moment 2 did not run");
    g.user(me, 9).expect("resume");
    g.tick();
    g.tick();
    assert_ne!(g.var(me, M2_TICK), -1.0, "moment 2 ran after the resume");
}

/// #1671: a non-finite position or speed is rejected, as `timeline::start` and `advance` do.
#[test]
fn a_non_finite_timeline_property_is_an_error() {
    let mut g = game();
    let me = g.spawn(g.scripted);
    g.user(me, 0).expect("start");
    let err = g.user(me, 10).expect_err("non-finite position");
    assert!(err.contains("timeline_position"), "{err}");
    let err = g.user(me, 11).expect_err("non-finite speed");
    assert!(err.contains("timeline_speed"), "{err}");
}

/// #1671: a write before `start_timeline` names the property and the start call.
#[test]
fn a_timeline_write_needs_a_run() {
    let mut g = game();
    let me = g.spawn(g.scripted);
    let err = g.user(me, 5).expect_err("position with no run");
    assert!(
        err.contains("timeline_position") && err.contains("start_timeline"),
        "{err}"
    );
    let err = g.user(me, 7).expect_err("loop with no run");
    assert!(
        err.contains("timeline_loop") && err.contains("start_timeline"),
        "{err}"
    );
}
