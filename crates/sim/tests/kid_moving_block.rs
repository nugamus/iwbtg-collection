//! WP5c.4d (#301), #314: poronkusema's `moving_block_por` collision run (kid/yuutu.md
//! "Collision with movingBlock") on a hand-built world. The block is 64 x 64 at (200, 200) with
//! y and vspeed 0 unless a case says otherwise; the kid mask is 11 x 21 with origin (5, 12).

use iwbtg_sim::builtins::moving_platform::{Carry, Marker, MovingPlatformState};
use iwbtg_sim::builtins::state::BuiltinState;
use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{Builtin, ClassMask, GameDef, KidFamily, KindDef, KindId, PhysicsProfile, RoomDef};
use iwbtg_sim::kid::actions::common::CommonAction;
use iwbtg_sim::kid::collisions::moving_block::MovingBlockRun;
use iwbtg_sim::kid::{self, KidAction, KidCollisionRun, KidState, presets};
use iwbtg_sim::num::Real;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::rules::sound::SoundModel;
use iwbtg_sim::script::ScriptRuntime;
use iwbtg_sim::world::{Ctx, InstId, KindState, SpawnInit, World};

fn r(v: f64) -> Real {
    Real::new(v)
}

fn game() -> (GameDef, KindId, KindId) {
    let mut b = GameDefBuilder::new("wp5c-mb");
    let mask = b.sprite_rect((11, 21), (5, 12));
    let big = b.sprite_rect((64, 64), (0, 0));
    let mut k = KindDef::new("kid", Builtin::Kid);
    k.sprite = Some(mask);
    k.classes = ClassMask::KID;
    let kid = b.kind(k);
    let mut m = KindDef::new("mb", Builtin::Inert);
    m.sprite = Some(big);
    m.classes = ClassMask::MOVING_BLOCK;
    let mb = b.kind(m);
    let room = b.room(RoomDef::new("r", 800, 608));
    b.start_room(room);
    let p: PhysicsProfile = presets::defaults(KidFamily::A1);
    b.physics(p);
    (b.build().expect("game builds"), kid, mb)
}

/// One collision run. The kid is created at `kid_previous_y` and then moved to `kid_y`, so its
/// `yprevious` is `kid_previous_y`. The block's `yprevious` is `block_previous_y` and its `y` is
/// 200. `block_yspeed` puts the block's kind behind a `MovingPlatform` state carrying that
/// hand-applied speed (no state means a plain instance, which reads 0).
#[derive(Clone, Copy)]
struct Case {
    kid_previous_y: f64,
    kid_y: f64,
    kid_x: f64,
    kid_vspeed: f64,
    block_previous_y: f64,
    block_vspeed: f64,
    block_yspeed: Option<f64>,
}

/// The block starts at its own y (200) in every case that does not say it moved.
impl Default for Case {
    fn default() -> Self {
        Case {
            kid_previous_y: 0.0,
            kid_y: 0.0,
            kid_x: 0.0,
            kid_vspeed: 0.0,
            block_previous_y: 200.0,
            block_vspeed: 0.0,
            block_yspeed: None,
        }
    }
}

fn run(case: Case) -> (f64, f64, f64, bool, bool) {
    let (def, kidk, mbk) = game();
    let rules = RunnerRules::for_runner(def.runner, def.engine_rev).expect("rules");
    let mut w = World::new(def.start_room, 1);
    let scripts = ScriptRuntime::default();
    let mut ctx = Ctx {
        def: &def,
        rules: &rules,
        w: &mut w,
        scripts: &scripts,
        sound_model: Some(SoundModel::Stub),
    };
    let kid: InstId = ctx
        .spawn(kidk, r(case.kid_x), r(case.kid_previous_y), SpawnInit::default())
        .unwrap();
    kid::run_action(&mut ctx, kid, &KidAction::Common(CommonAction::CreateDefaults)).unwrap();
    {
        let m = &mut ctx.w.get_mut(kid).unwrap().m;
        m.set_y(r(case.kid_y)).unwrap();
        m.set_vspeed(r(case.kid_vspeed)).unwrap();
    }
    if let KindState::Kid(s) = &mut ctx.w.get_mut(kid).unwrap().state {
        let s: &mut KidState = s;
        s.djump = false;
    }
    let mb = ctx.spawn(mbk, r(200.0), r(200.0), SpawnInit::default()).unwrap();
    {
        let inst = ctx.w.get_mut(mb).unwrap();
        inst.m.set_yprevious(r(case.block_previous_y)).unwrap();
        inst.m.set_vspeed(r(case.block_vspeed)).unwrap();
        if let Some(yspeed) = case.block_yspeed {
            inst.state = KindState::Builtin(BuiltinState::MovingPlatform(MovingPlatformState {
                carry: Carry::Yuuutu,
                bounce: true,
                marker: Marker::Both,
                start: (Real::ZERO, Real::ZERO),
                waiting: false,
                yspeed: r(yspeed),
            }));
        }
    }
    kid::run_collision(
        &mut ctx,
        kid,
        mb,
        &KidCollisionRun::MovingBlock(MovingBlockRun::MovingBlockPor),
    )
    .unwrap();
    let i = ctx.w.get(kid).unwrap();
    let (x, y, vs) = (i.m.x().get(), i.m.y().get(), i.m.vspeed().get());
    let (on, dj) = match &i.state {
        KindState::Kid(s) => (s.on_platform, s.djump),
        _ => unreachable!(),
    };
    (x, y, vs, on, dj)
}

#[test]
fn ride_from_above_takes_the_block_speed_and_sets_the_flags() {
    // Last step 10 above the block top (y 200), now 2 below the line, falling at 3 against 1.
    let (x, y, vs, on, dj) = run(Case {
        kid_previous_y: 190.0,
        kid_y: 201.0,
        kid_x: 230.0,
        kid_vspeed: 3.0,
        block_vspeed: 1.0,
        ..Default::default()
    });
    assert_eq!((x, y, vs), (230.0, 191.0, 1.0));
    assert!(on && dj);
}

#[test]
fn ride_reads_the_blocks_previous_y() {
    // The block moved up 10 (y 200, yprevious 210). The event's test, yprevious <= 210 - 8,
    // accepts the kid at 195; the old other.y - yprevious >= 8 (200 - 195 < 8) did not.
    let (_, y, vs, on, dj) = run(Case {
        kid_previous_y: 195.0,
        kid_y: 196.0,
        kid_x: 230.0,
        kid_vspeed: 3.0,
        block_previous_y: 210.0,
        ..Default::default()
    });
    assert_eq!((y, vs), (191.0, 0.0));
    assert!(on && dj);
}

#[test]
fn ride_compares_vspeed_with_the_blocks_yspeed_not_its_vspeed() {
    // Kid falls at 2, block `vspeed` 5 but hand-applied `yspeed` 1: 2 - 1 >= 0 rides although
    // the old `vspeed > other.vspeed` (2 > 5) did not. The kid takes the block's vspeed.
    let (_, y, vs, on, dj) = run(Case {
        kid_previous_y: 190.0,
        kid_y: 201.0,
        kid_x: 230.0,
        kid_vspeed: 2.0,
        block_vspeed: 5.0,
        block_yspeed: Some(1.0),
        ..Default::default()
    });
    assert_eq!((y, vs), (191.0, 5.0));
    assert!(on && dj);
}

#[test]
fn bump_from_below_puts_the_kid_under_the_block() {
    // Last step 80 below the top (64 + 10 = 74 needed): y = 200 + 64 + 12; vspeed = block's if >= 0.
    let (_, y, vs, on, _) = run(Case {
        kid_previous_y: 280.0,
        kid_y: 270.0,
        kid_x: 230.0,
        kid_vspeed: -4.0,
        block_vspeed: 2.0,
        ..Default::default()
    });
    assert_eq!((y, vs), (276.0, 2.0));
    assert!(!on);
    let (_, _, vs, _, _) = run(Case {
        kid_previous_y: 280.0,
        kid_y: 270.0,
        kid_x: 230.0,
        kid_vspeed: -4.0,
        block_vspeed: -2.0,
        ..Default::default()
    });
    assert_eq!(vs, 0.0, "a rising block gives 0");
}

#[test]
fn bump_tests_the_shifted_mask_and_the_blocks_previous_y() {
    // Block moved down 10 (yprevious 190); the event needs kid yprevious >= 190 + 64 + 10 = 264,
    // where the old kid.yprevious - block.y >= 74 needed 274. The kid rises at 4 against the
    // block's 2, so the mask at 280 - 4 - 2 overlaps the block's bottom row while the mask at
    // 280 does not.
    let (_, y, vs, _, _) = run(Case {
        kid_previous_y: 270.0,
        kid_y: 280.0,
        kid_x: 230.0,
        kid_vspeed: -4.0,
        block_previous_y: 190.0,
        block_vspeed: 2.0,
        ..Default::default()
    });
    assert_eq!((y, vs), (276.0, 2.0));
}

#[test]
fn side_push_at_the_middle_goes_left() {
    // x == c.x + width / 2 (200 + 32) is the left branch, and equality counts.
    let (x, _, _, _, _) = run(Case {
        kid_previous_y: 220.0,
        kid_y: 220.0,
        kid_x: 232.0,
        ..Default::default()
    });
    assert_eq!(x, 194.0);
}

#[test]
fn otherwise_the_kid_is_pushed_out_sideways() {
    // Beside the block, level with it: left of the middle goes to x - 6, right of it to x + width + 5.
    let left = run(Case {
        kid_previous_y: 220.0,
        kid_y: 220.0,
        kid_x: 210.0,
        ..Default::default()
    });
    assert_eq!(left.0, 194.0);
    let right = run(Case {
        kid_previous_y: 220.0,
        kid_y: 220.0,
        kid_x: 250.0,
        ..Default::default()
    });
    assert_eq!(right.0, 269.0);
}

#[test]
fn a_kid_clear_of_the_block_is_not_moved() {
    let (x, y, _, _, _) = run(Case {
        kid_previous_y: 220.0,
        kid_y: 220.0,
        kid_x: 400.0,
        ..Default::default()
    });
    assert_eq!((x, y), (400.0, 220.0));
}
