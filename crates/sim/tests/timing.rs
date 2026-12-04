//! Timing triggers at tick row 16 (docs/ARCHITECTURE.md).
//!
//! Hand-built worlds with probe kinds that change rooms; `run_end` is raised by hand, the way
//! `game_clear` raises it. Sound is stubbed (`sound::tick` is WP10's stub), nothing else is.

use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{Builtin, GameDef, KindDef, RoomDef, RoomId, VarId};
use iwbtg_sim::events::{ProbeAct, ProbeOn, ProbeState, ProbeStep, probe_event_set};
use iwbtg_sim::input::InputFrame;
use iwbtg_sim::num::Real;
use iwbtg_sim::room::RoomRequest;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::rules::sound::SoundModel;
use iwbtg_sim::script::ScriptRuntime;
use iwbtg_sim::stripped::PlayMode;
use iwbtg_sim::test_support::tick::{self, Hooks};
use iwbtg_sim::timing::{self, Requirement, Split, StageDef, TimingDef, TimingTrigger};
use iwbtg_sim::world::{Ctx, KindState, SpawnInit, Value, World};

const HOOKS: Hooks = Hooks {
    sound_tick: |_| {},
    ..Hooks::ENGINE
};

struct Fx {
    def: GameDef,
    rules: RunnerRules,
    scripts: ScriptRuntime,
    w: World,
}

/// Four rooms. The probe goes to room 1 at tick 10, room 2 at tick 20, room 3 at tick 30 (the
/// `Goto` is requested at the end of the tick whose world tick is that value).
fn fx(timing: TimingDef, route: &[(u64, u32)]) -> Fx {
    let mut b = GameDefBuilder::new("wp8b");
    for i in 0..4 {
        b.room(RoomDef::new(format!("room_{i}"), 320, 240));
    }
    let mut k = KindDef::new("walker", Builtin::Probe);
    k.events = probe_event_set();
    k.persistent = true;
    let walker = b.kind(k);
    let mut def = b.build().expect("def");
    def.timing = timing;
    let mut fx = Fx {
        def,
        rules: RunnerRules::default(),
        scripts: ScriptRuntime::default(),
        w: World::new(RoomId(0), 1),
    };
    let mut s = ProbeState::new("W", None);
    for &(at, room) in route {
        s.steps.push(
            ProbeStep::on(
                ProbeOn::EndStep,
                ProbeAct::RequestRoom(RoomRequest::Goto(RoomId(room))),
            )
            .at(at),
        );
    }
    let mut c = fx.ctx();
    let init = SpawnInit {
        run_create: false,
        ..SpawnInit::default()
    };
    let id = c
        .spawn(walker, Real::new(0.0), Real::new(0.0), init)
        .expect("spawn");
    c.w.get_mut(id).expect("walker").state = KindState::Probe(s);
    fx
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

    /// Runs `n` ticks and returns every split, in order.
    fn run(&mut self, n: u64) -> Vec<Split> {
        let mut all = Vec::new();
        for _ in 0..n {
            let mut c = self.ctx();
            all.extend(tick::run_tick_with(&mut c, InputFrame::default(), &HOOKS).expect("tick"));
        }
        all
    }

    /// The map's required content not reached so far, as the sim reports it.
    fn missing(&self) -> Vec<String> {
        if self.w.mode != PlayMode::Stripped {
            return Vec::new();
        }
        self.def.map_timing(self.w.map).missing(&self.def, &self.w.timing)
    }
}

fn split(index: u16, tick: u64) -> Split {
    Split { index, tick }
}

fn enter(room: u32) -> TimingTrigger {
    TimingTrigger::EnterRoom(RoomId(room))
}

fn stage(id: &str, trigger: TimingTrigger) -> StageDef {
    StageDef {
        id: id.to_owned(),
        trigger,
    }
}

fn timing(start: TimingTrigger, end: TimingTrigger, stages: Vec<StageDef>) -> TimingDef {
    TimingDef {
        start,
        end,
        stages,
        ..TimingDef::default()
    }
}

#[test]
fn run_start_fires_once_on_the_first_tick() {
    let mut f = fx(TimingDef::default(), &[]);
    assert_eq!(f.run(50), vec![split(0, 1)]);
}

#[test]
fn stages_fire_in_order_when_their_rooms_are_entered() {
    let t = timing(
        TimingTrigger::RunStart,
        TimingTrigger::RunEnd,
        vec![stage("a", enter(1)), stage("b", enter(2))],
    );
    let mut f = fx(t, &[(10, 1), (20, 2), (30, 3)]);
    let got = f.run(40);
    // The request at world tick 10 ends that tick; the room is entered in it, and row 16 sees the
    // new room with tick 11.
    assert_eq!(got, vec![split(0, 1), split(1, 11), split(2, 21)]);
}

#[test]
fn a_stage_is_not_reached_out_of_order() {
    let t = timing(
        TimingTrigger::RunStart,
        TimingTrigger::RunEnd,
        vec![stage("a", enter(1)), stage("b", enter(2))],
    );
    // Room 2 before room 1: stage 2 waits for stage 1, and fires when room 2 is looked at after
    // room 1 was entered (the level condition holds the tick room 1 is left for 2 only if the
    // kid is in 2 at that time).
    let mut f = fx(t, &[(10, 2), (20, 1), (30, 2)]);
    let got = f.run(40);
    assert_eq!(got, vec![split(0, 1), split(1, 21), split(2, 31)]);
}

#[test]
fn run_end_fires_once_and_then_nothing_fires() {
    let t = timing(
        TimingTrigger::RunStart,
        TimingTrigger::RunEnd,
        vec![stage("a", enter(1))],
    );
    let mut f = fx(t, &[(10, 1)]);
    f.run(15);
    timing::raise_run_end(&mut f.w);
    assert_eq!(f.run(1), vec![split(2, 16)], "end after one stage has index 2");
    timing::raise_run_end(&mut f.w);
    assert_eq!(f.run(5), vec![], "the run is over");
}

#[test]
fn a_raise_only_counts_in_its_own_tick() {
    let mut f = fx(TimingDef::default(), &[]);
    // Raised, then a tick with row 16: the end fires in that tick, not a later one.
    f.run(3);
    timing::raise_run_end(&mut f.w);
    assert_eq!(f.run(1), vec![split(1, 4)]);
}

#[test]
fn nothing_fires_before_the_start_trigger() {
    let t = timing(enter(1), TimingTrigger::RunEnd, vec![]);
    let mut f = fx(t, &[(10, 1)]);
    f.run(5);
    timing::raise_run_end(&mut f.w);
    assert_eq!(f.run(1), vec![], "run_end before the start is dropped");
    assert_eq!(f.run(10), vec![split(0, 11)]);
    timing::raise_run_end(&mut f.w);
    assert_eq!(f.run(1), vec![split(1, 17)]);
}

#[test]
fn several_triggers_can_fire_in_one_tick() {
    let t = timing(
        TimingTrigger::RunStart,
        TimingTrigger::RunEnd,
        vec![stage("a", enter(0)), stage("b", TimingTrigger::RunStart)],
    );
    let mut f = fx(t, &[]);
    assert_eq!(f.run(1), vec![split(0, 1), split(1, 1), split(2, 1)]);
}

#[test]
fn timing_state_is_part_of_the_state_hash() {
    let mut a = fx(TimingDef::default(), &[]);
    let mut b = fx(TimingDef::default(), &[]);
    a.run(5);
    b.run(5);
    assert_eq!(
        iwbtg_sim::hash::state_hash(&a.w),
        iwbtg_sim::hash::state_hash(&b.w)
    );
    timing::raise_run_end(&mut b.w);
    assert_ne!(
        iwbtg_sim::hash::state_hash(&a.w),
        iwbtg_sim::hash::state_hash(&b.w)
    );
}

/// #1937: a ranked run that reaches `end` through a shortcut is not a clear. The end split
/// still fires (the run is over), but every unreached stage is reported; Classic ignores
/// `require_stages`.
#[test]
fn a_shortcut_to_end_without_a_stage_is_not_a_clear() {
    let mut t = timing(
        TimingTrigger::RunStart,
        TimingTrigger::RunEnd,
        vec![stage("stage-a", enter(1)), stage("stage-b", enter(2))],
    );
    t.require_stages = true;
    // The route goes straight to room 3 and raises `run_end`; rooms 1 and 2 are never entered.
    let mut f = fx(t.clone(), &[(10, 3)]);
    f.w.mode = PlayMode::Stripped;
    let mut splits = f.run(15);
    timing::raise_run_end(&mut f.w);
    splits.extend(f.run(1));
    assert_eq!(
        splits,
        vec![split(0, 1), split(3, 16)],
        "the end split fires; it has index 0 + two stages + one"
    );
    assert!(f.w.timing.ended);
    assert_eq!(f.missing(), ["stage-a", "stage-b"], "what the shortcut skipped");

    // Play original keeps the old rule: `end` is a clear with stages unreached.
    let mut classic = fx(t, &[(10, 3)]);
    let mut splits = classic.run(15);
    timing::raise_run_end(&mut classic.w);
    splits.extend(classic.run(1));
    assert_eq!(splits, vec![split(0, 1), split(3, 16)]);
    assert!(classic.missing().is_empty());
}

/// #1937: a hub map lists its areas unordered. Each requirement split keeps its declaration
/// index but is recorded in the order the run reached it, so both area orders clear and their
/// splits read differently.
#[test]
fn a_hub_map_records_requirement_splits_in_the_order_reached() {
    let mut t = timing(TimingTrigger::RunStart, TimingTrigger::RunEnd, vec![]);
    t.required = vec![
        Requirement::EnterRoom(RoomId(1)),
        Requirement::EnterRoom(RoomId(2)),
    ];

    // Area 1, then area 2.
    let mut f = fx(t.clone(), &[(10, 1), (20, 2)]);
    f.w.mode = PlayMode::Stripped;
    let mut splits = f.run(25);
    timing::raise_run_end(&mut f.w);
    splits.extend(f.run(1));
    assert_eq!(
        splits,
        vec![split(0, 1), split(1, 11), split(2, 21), split(3, 26)]
    );
    assert!(f.missing().is_empty(), "every area was reached");

    // Area 2, then area 1: the splits come in reached order, not declaration order.
    let mut g = fx(t, &[(10, 2), (20, 1)]);
    g.w.mode = PlayMode::Stripped;
    let mut splits = g.run(25);
    timing::raise_run_end(&mut g.w);
    splits.extend(g.run(1));
    assert_eq!(
        splits,
        vec![split(0, 1), split(2, 11), split(1, 21), split(3, 26)]
    );
    assert!(g.missing().is_empty());
}

/// #1937: a `global` requirement fires when the named global (or its indexed element) is set.
#[test]
fn a_global_requirement_fires_when_the_global_is_set() {
    let mut t = timing(TimingTrigger::RunStart, TimingTrigger::RunEnd, vec![]);
    t.required = vec![Requirement::Global {
        name: "bossitem".to_owned(),
        index: Some(1),
    }];
    let mut f = fx(t, &[]);
    f.w.mode = PlayMode::Stripped;
    let id = VarId(0);
    f.def.var_names.insert("bossitem".to_owned(), id);
    f.run(5);
    assert_eq!(f.missing(), ["bossitem[1]"]);

    f.w.globals
        .insert(id, Value::Array(vec![Value::None, Value::Real(Real::ONE)]));
    assert_eq!(f.run(1), vec![split(1, 6)], "the requirement split");
    assert!(f.missing().is_empty());
    // It fires once; a later tick records nothing.
    assert_eq!(f.run(1), vec![]);
}
