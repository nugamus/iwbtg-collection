//! Kid actions in the script API (#1536): `player_jump`, `player_vjump` and `player_shoot` run
//! the profile's `jump`, `release` and `shoot` actions on the kid. Part of the conformance
//! module, so it runs on every CI target.

use iwbtg_sim::SimError;
use iwbtg_sim::def::physics::{BoundaryModel, GroundAlso};
use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{
    Builtin, ClassMask, EngineKind, GameDef, KindDef, KindId, PhysicsProfile, RoomDef, ScriptDef, ScriptId,
};
use iwbtg_sim::events::EventKind;
use iwbtg_sim::input::{Action, InputFrame};
use iwbtg_sim::kid::actions::common::CommonAction;
use iwbtg_sim::kid::{self, KidAction};
use iwbtg_sim::num::Real;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::rules::sound::SoundModel;
use iwbtg_sim::script::validate::validate;
use iwbtg_sim::script::{ScriptHost, ScriptRuntime};
use iwbtg_sim::world::{Ctx, InstId, KindState, SimStatus, SpawnInit, World};

const SCRIPT: &str = r#"
fn user(n) {
    if n == 0 { player_jump(); }
    else if n == 1 { player_vjump(); }
    else if n == 2 { player_shoot(); }
}
"#;

fn r(v: f64) -> Real {
    Real::new(v)
}

/// A1's numbers and a Create that copies them in; no Step list, so the script's calls are the
/// only movement. The platform flag stands in for ground, so the jump needs no geometry.
fn profile() -> PhysicsProfile {
    let mut p = iwbtg_sim::kid::presets::defaults(iwbtg_sim::def::KidFamily::A1);
    p.events.create = vec![KidAction::Common(CommonAction::CreateDefaults)];
    p.events.room_start = Vec::new();
    p.events.step = Vec::new();
    p.events.end_step = Vec::new();
    p.events.keys = Vec::new();
    p.events.alarms = Vec::new();
    p.events.collisions = Vec::new();
    p.events.boundary = BoundaryModel::None;
    p.jump.ground_also = vec![GroundAlso::PlatformFlag];
    p
}

struct Game {
    def: GameDef,
    rules: RunnerRules,
    scripts: ScriptRuntime,
    w: World,
    kid: InstId,
    holder: InstId,
    bullet: KindId,
}

fn game() -> Game {
    let p = profile();
    let mut b = GameDefBuilder::new("player1536");
    let idle = b.sprite_rect((11, 21), (5, 12));
    let mut k = KindDef::new("kid", Builtin::Kid);
    k.sprite = Some(idle);
    k.classes = ClassMask::KID;
    let kid_kind = b.kind(k);
    let mut bullet = KindDef::new("kid_bullet", Builtin::KidBullet);
    bullet.sprite = Some(idle);
    bullet.classes = ClassMask::KID_BULLET;
    let bullet_kind = b.kind(bullet);
    let holder = b.kind(KindDef::new("holder", Builtin::Block));
    let room = b.room(RoomDef::new("room", 320, 240));
    b.start_room(room);
    b.engine_kind(EngineKind::KidBullet, bullet_kind);
    b.physics(p.clone());
    let mut def = b.build().expect("def");
    def.kinds[kid_kind.index().expect("kid index")].events = kid::event_set(&p);
    def.scripts.push(ScriptDef {
        name: "scripts/player.rhai".into(),
        source: SCRIPT.into(),
    });
    def.kinds[holder.index().expect("holder index")].script = Some(ScriptId(0));
    let issues = validate(&def);
    assert!(
        issues.is_empty(),
        "the validator accepts the player API: {issues:?}"
    );
    let rules = RunnerRules::default();
    let scripts = ScriptRuntime::new(&def, &rules).expect("scripts compile");
    let mut w = World::new(def.start_room, 7);
    let (kid, holder) = {
        let mut ctx = Ctx {
            def: &def,
            rules: &rules,
            w: &mut w,
            scripts: &scripts,
            sound_model: Some(SoundModel::Stub),
        };
        let kid = ctx
            .spawn(kid_kind, r(100.0), r(100.0), SpawnInit::default())
            .expect("kid spawns");
        let holder = ctx
            .spawn(holder, r(100.0), r(100.0), SpawnInit::default())
            .expect("holder spawns");
        (kid, holder)
    };
    Game {
        def,
        rules,
        scripts,
        w,
        kid,
        holder,
        bullet: bullet_kind,
    }
}

impl Game {
    /// Runs `user(n)` on the holder with `frame` as this tick's input.
    fn user(&mut self, n: u8, frame: InputFrame) -> Result<(), String> {
        self.w.input.latch(frame);
        let mut ctx = Ctx {
            def: &self.def,
            rules: &self.rules,
            w: &mut self.w,
            scripts: &self.scripts,
            sound_model: Some(SoundModel::Stub),
        };
        let holder = self.holder;
        self.scripts
            .on_event(&mut ctx, holder, &EventKind::User(n))
            .map(|_| ())
            .map_err(|e| e.message)
    }

    fn vspeed(&self) -> f64 {
        self.w.get(self.kid).expect("kid").m.vspeed().get()
    }

    fn kid_state(&self) -> &iwbtg_sim::kid::KidState {
        match &self.w.get(self.kid).expect("kid").state {
            KindState::Kid(s) => s,
            _ => unreachable!("kid"),
        }
    }

    fn bullets(&self) -> usize {
        self.w
            .instances()
            .iter()
            .filter(|i| i.kind == self.bullet)
            .count()
    }

    fn set_vspeed(&mut self, v: f64) {
        self.w
            .get_mut(self.kid)
            .expect("kid")
            .m
            .set_vspeed(r(v))
            .expect("vspeed");
    }

    fn set_on_platform(&mut self) {
        match &mut self.w.get_mut(self.kid).expect("kid").state {
            KindState::Kid(s) => s.on_platform = true,
            _ => unreachable!("kid"),
        }
    }
}

fn press(action: Action) -> InputFrame {
    InputFrame {
        held: 0,
        pressed: action.bit(),
        released: 0,
        ..InputFrame::EMPTY
    }
}

fn release(action: Action) -> InputFrame {
    InputFrame {
        held: 0,
        pressed: 0,
        released: action.bit(),
        ..InputFrame::EMPTY
    }
}

fn approx(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

/// #1536: `player_jump` runs the profile's `jump` action, which is gated on the Jump press like
/// the event list's own `jump`.
#[test]
fn player_jump_runs_the_jump_action_on_the_kid() {
    let mut g = game();
    g.set_on_platform();
    g.user(0, InputFrame::EMPTY).expect("no press");
    approx(g.vspeed(), 0.0);
    g.user(0, press(Action::Jump)).expect("press");
    approx(g.vspeed(), -8.5);
    assert!(g.kid_state().djump, "the ground jump sets djump");
}

/// #1536: an air jump (`djump` set, no ground) is `jump[1]` and clears `djump`, the same action
/// the event list's `jump` runs.
#[test]
fn player_jump_air_jump_is_jump_one_and_clears_djump() {
    let mut g = game();
    assert!(g.kid_state().djump, "Create defaults give djump");
    g.user(0, press(Action::Jump)).expect("press");
    approx(g.vspeed(), -7.0);
    assert!(!g.kid_state().djump, "the air jump clears djump");
}

/// #1536: `player_vjump` runs the `release` action, which cuts the kid's upward speed.
#[test]
fn player_vjump_cuts_the_kids_upward_speed() {
    let mut g = game();
    g.set_vspeed(-8.0);
    g.user(1, release(Action::Jump)).expect("release");
    approx(g.vspeed(), -8.0 * 0.45);
}

/// #1536: `player_vjump` without a Jump release this tick changes nothing (the action's guard
/// is the same one the event list uses).
#[test]
fn player_vjump_without_a_release_changes_nothing() {
    let mut g = game();
    g.set_vspeed(-8.0);
    g.user(1, InputFrame::EMPTY).expect("no release");
    approx(g.vspeed(), -8.0);
}

/// #1536: `player_shoot` runs the `shoot` action, which spawns the kid bullet with the profile's
/// speed, in the kid's facing direction, and stops at `bullet.max` (4).
#[test]
fn player_shoot_spawns_the_kid_bullet() {
    let mut g = game();
    g.user(2, press(Action::Shoot)).expect("press");
    let bullets: Vec<_> = g.w.instances().iter().filter(|i| i.kind == g.bullet).collect();
    assert_eq!(bullets.len(), 1, "one bullet");
    approx(bullets[0].m.hspeed().get(), 16.0);
    for _ in 0..5 {
        g.user(2, press(Action::Shoot)).expect("press");
    }
    assert_eq!(g.bullets(), 4, "no more than bullet.max");
}

/// #1536: a halt from the action is reported as a script error, as `instance_change` does.
#[test]
fn a_halted_player_action_is_a_script_error() {
    let mut g = game();
    g.w.status = SimStatus::Halted(SimError::invariant("test halt"));
    let e = g.user(2, press(Action::Shoot)).expect_err("halt");
    assert!(e.contains("halted"), "{e}");
}

/// #1536: each call is a no-op when there is no kid, rather than an error.
#[test]
fn the_player_actions_do_nothing_without_a_kid() {
    let mut g = game();
    g.w.remove(g.kid);
    g.user(0, press(Action::Jump)).expect("no kid");
    g.user(1, release(Action::Jump)).expect("no kid");
    g.user(2, press(Action::Shoot)).expect("no kid");
    assert_eq!(g.bullets(), 0, "no bullet without a kid");
}
