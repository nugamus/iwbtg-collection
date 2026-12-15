//! WP5c.4c (#300): slope runs and actions on hand-built worlds with rectangular slopes (the logic
//! reads only overlaps, so a rectangle stands in for the precise mask). The kid's box is x-5..x+5,
//! y-12..y+8 (origin (5, 12), 11 x 21).

use iwbtg_sim::def::physics::{BlockSlopeStep, Downhill, KidCollision, MirrorContact};
use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{
    Builtin, ClassMask, GameDef, KidFamily, KindDef, KindId, PhysicsProfile, RoomDef, SpriteId,
};
use iwbtg_sim::input::{Action, InputFrame};
use iwbtg_sim::kid::actions::common::CommonAction;
use iwbtg_sim::kid::actions::slope::SlopeAction;
use iwbtg_sim::kid::collisions::slope::SlopeRun;
use iwbtg_sim::kid::{self, KidAction, KidCollisionRun, KidState, presets};
use iwbtg_sim::num::Real;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::rules::sound::SoundModel;
use iwbtg_sim::script::ScriptRuntime;
use iwbtg_sim::world::{Ctx, Flow, InstId, KindState, SpawnInit, World};

fn r(v: f64) -> Real {
    Real::new(v)
}

struct Sprites {
    idle: SpriteId,
    running: SpriteId,
    fall: SpriteId,
}

struct Kinds {
    kid: KindId,
    slope: KindId,
    mirror: KindId,
    floor: KindId,
    sprites: Sprites,
}

fn game(tweak: impl FnOnce(&mut PhysicsProfile)) -> (GameDef, Kinds) {
    let mut b = GameDefBuilder::new("wp5c-slope");
    let mask = b.sprite_rect((11, 21), (5, 12));
    let tile = b.sprite_rect((32, 32), (0, 0));
    let sprites = Sprites {
        idle: b.sprite_rect((11, 21), (5, 12)),
        running: b.sprite_rect((11, 21), (5, 12)),
        fall: b.sprite_rect((11, 21), (5, 12)),
    };
    let mut k = KindDef::new("kid", Builtin::Kid);
    k.sprite = Some(mask);
    k.classes = ClassMask::KID;
    let kid = b.kind(k);
    let solid = |name: &str, classes: ClassMask, b: &mut GameDefBuilder| {
        let mut k = KindDef::new(name, Builtin::Inert);
        k.sprite = Some(tile);
        k.classes = classes;
        k.solid = true;
        b.kind(k)
    };
    let slope = solid("slope", ClassMask::SLOPE, &mut b);
    let mirror = solid("mirror", ClassMask::SLOPE_MIRROR, &mut b);
    let floor = solid("floor", ClassMask::BLOCK, &mut b);
    // The rainbow's object_order ranks nanameblockR (the mirror) before nanameblockL (the rise),
    // whatever the instance ids (a1-slope-b, COL-062).
    b.order(&[kid, mirror, slope, floor]);
    let room = b.room(RoomDef::new("r", 800, 608));
    b.start_room(room);
    let mut p = presets::defaults(KidFamily::A1);
    p.sprites.idle = Some(sprites.idle);
    p.sprites.running = Some(sprites.running);
    p.sprites.fall = Some(sprites.fall);
    tweak(&mut p);
    b.physics(p);
    let mut def = b.build().expect("game builds");
    // The loader wires the kid's events from its profile; the pair test needs its handlers to
    // reach the collision phase.
    def.kinds[kid.index().expect("kid")].events = kid::event_set(&def.physics);
    (
        def,
        Kinds {
            kid,
            slope,
            mirror,
            floor,
            sprites,
        },
    )
}

fn with_kid<T>(tweak: impl FnOnce(&mut PhysicsProfile), f: impl FnOnce(&mut Ctx, InstId, &Kinds) -> T) -> T {
    let (def, k) = game(tweak);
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
    let kid = ctx
        .spawn(k.kid, r(100.0), r(100.0), SpawnInit::default())
        .expect("kid");
    kid::run_action(&mut ctx, kid, &KidAction::Common(CommonAction::CreateDefaults)).expect("create");
    f(&mut ctx, kid, &k)
}

fn put(ctx: &mut Ctx, kind: KindId, x: f64, y: f64) -> InstId {
    ctx.spawn(kind, r(x), r(y), SpawnInit::default()).expect("spawn")
}

fn speeds(ctx: &mut Ctx, id: InstId, hs: f64, vs: f64) {
    let m = &mut ctx.w.get_mut(id).unwrap().m;
    m.set_hspeed(r(hs)).unwrap();
    m.set_vspeed(r(vs)).unwrap();
}

fn at(ctx: &Ctx, id: InstId) -> (f64, f64, f64) {
    let m = &ctx.w.get(id).unwrap().m;
    (m.x().get(), m.y().get(), m.hspeed().get())
}

fn sprite(ctx: &Ctx, id: InstId) -> Option<SpriteId> {
    ctx.w.get(id).unwrap().img.sprite()
}

fn set_sprite(ctx: &mut Ctx, id: InstId, s: SpriteId) {
    ctx.w.get_mut(id).unwrap().img.change_sprite(Some(s), 0);
}

fn kstate<'a>(ctx: &'a mut Ctx, id: InstId) -> &'a mut KidState {
    match &mut ctx.w.get_mut(id).unwrap().state {
        KindState::Kid(s) => s,
        _ => unreachable!(),
    }
}

fn input(ctx: &mut Ctx, held: &[Action], pressed: &[Action]) {
    let bits = |l: &[Action]| l.iter().fold(0u32, |a, x| a | x.bit());
    ctx.w.input.latch(InputFrame {
        held: bits(held),
        pressed: bits(pressed),
        released: 0,
        ..InputFrame::EMPTY
    });
}

fn collide(ctx: &mut Ctx, kid: InstId, other: InstId, run: SlopeRun) {
    kid::run_collision(ctx, kid, other, &KidCollisionRun::Slope(run)).expect("run");
}

fn rainbow(p: &mut PhysicsProfile) {
    p.slope.block_step = BlockSlopeStep::FreeSpot;
    // Rainbow's physics.toml runs block_slope_step for both slope directions.
    for with in [ClassMask::SLOPE, ClassMask::SLOPE_MIRROR] {
        p.events.collisions.push(KidCollision {
            with,
            run: KidCollisionRun::Slope(SlopeRun::BlockSlopeStep),
        });
    }
}

#[test]
fn pair_order_uses_rank_not_id_at_a_peak() {
    // a1-slope-b f52-94 (COL-062): at the peak of nanameblockR and nanameblockL the kid walking
    // right contacts and does not step up. The rise slope is spawned first, so its id is lower;
    // the mirror must still run first by its lower object_order rank. Id order alone would let
    // the rise's right hit step up.
    with_kid(rainbow, |ctx, kid, k| {
        let rise = put(ctx, k.slope, 110.0, 106.0);
        let mirror = put(ctx, k.mirror, 110.0, 106.0);
        assert!(rise.0 < mirror.0, "the rise slope has the lower id");
        speeds(ctx, kid, 6.0, 0.0);
        // The Motion phase moved the kid into the peak; the collision phase puts it back at the
        // previous position before its handler runs.
        let kid_m = &mut ctx.w.get_mut(kid).unwrap().m;
        kid_m.capture_previous();
        kid_m.set_x(r(106.0)).unwrap();
        assert_eq!(iwbtg_sim::events::collision_phase(ctx), Flow::Continue);
        assert_eq!(at(ctx, kid), (104.0, 100.0, 0.0), "contact only, no step up");
    });
}

#[test]
fn free_spot_steps_up_after_the_contact_when_the_spot_is_free() {
    // A low slope (y 106) 5 px ahead: the contact stops at x 104, then 3 right and 3 up.
    with_kid(rainbow, |ctx, kid, k| {
        let s = put(ctx, k.slope, 110.0, 106.0);
        speeds(ctx, kid, 6.0, 0.0);
        collide(ctx, kid, s, SlopeRun::BlockSlopeStep);
        assert_eq!(at(ctx, kid), (107.0, 97.0, 0.0));
    });
}

#[test]
fn free_spot_does_not_step_into_a_taken_spot() {
    with_kid(rainbow, |ctx, kid, k| {
        let s = put(ctx, k.slope, 110.0, 90.0);
        speeds(ctx, kid, 6.0, 0.0);
        collide(ctx, kid, s, SlopeRun::BlockSlopeStep);
        assert_eq!(at(ctx, kid), (104.0, 100.0, 0.0), "contact only");
    });
}

#[test]
fn free_spot_uses_the_mirrored_slope_on_the_left() {
    with_kid(rainbow, |ctx, kid, k| {
        let s = put(ctx, k.mirror, 58.0, 106.0);
        speeds(ctx, kid, -6.0, 0.0);
        collide(ctx, kid, s, SlopeRun::BlockSlopeStep);
        assert_eq!(
            at(ctx, kid),
            (92.0, 97.0, 0.0),
            "contact at 95 (box left 90), then 3 left and up"
        );
    });
}

#[test]
fn free_spot_steps_up_only_on_the_rows_uphill_side() {
    // Rainbow (kid/yuutu-2.md A1-160): the block event steps up on both sides, nanameblockL's
    // event only on a right hit and nanameblockR's only on a left hit. A `slope` and a
    // `slope_mirror` share one cell ahead, like the peak of lasroom01 (a1-slope-b f52-94: walking
    // right the kid stays at x 376). The mirror's right hit only contacts; the block's steps up.
    for (row, want) in [("mirror", (104.0, 100.0, 0.0)), ("floor", (107.0, 97.0, 0.0))] {
        with_kid(rainbow, |ctx, kid, k| {
            put(ctx, k.slope, 110.0, 106.0);
            let other = match row {
                "mirror" => put(ctx, k.mirror, 110.0, 106.0),
                _ => put(ctx, k.floor, 110.0, 106.0),
            };
            speeds(ctx, kid, 6.0, 0.0);
            collide(ctx, kid, other, SlopeRun::BlockSlopeStep);
            assert_eq!(at(ctx, kid), want, "{row}");
        });
    }
    // The mirrored case: a left hit in the `slope` row only contacts.
    with_kid(rainbow, |ctx, kid, k| {
        put(ctx, k.mirror, 58.0, 106.0);
        let s = put(ctx, k.slope, 58.0, 106.0);
        speeds(ctx, kid, -6.0, 0.0);
        collide(ctx, kid, s, SlopeRun::BlockSlopeStep);
        assert_eq!(at(ctx, kid), (95.0, 100.0, 0.0));
    });
}

#[test]
fn replace_steps_up_instead_of_the_contact() {
    with_kid(
        |p| p.slope.block_step = BlockSlopeStep::Replace,
        |ctx, kid, k| {
            let s = put(ctx, k.slope, 110.0, 90.0);
            speeds(ctx, kid, 6.0, 0.0);
            collide(ctx, kid, s, SlopeRun::BlockSlopeStep);
            assert_eq!(
                at(ctx, kid),
                (103.0, 97.0, 0.0),
                "no free-spot test, no contact move"
            );
        },
    );
}

#[test]
fn replace_steps_up_only_on_the_rows_uphill_side() {
    // kid/yuutu-2.md A1-172 (rori, fairy-tale): the block event steps up on both sides, nanameblockL's
    // event only on a right hit and nanameblockR's only on a left hit (a right hit on the mirror is
    // the contact `mirror_contact` picks). A peak of a `slope` and a `slope_mirror` contacts.
    let replace = |p: &mut PhysicsProfile| p.slope.block_step = BlockSlopeStep::Replace;
    // Right hit, hs 6: the mirror row only contacts; the block's row steps up.
    for (row, want) in [("mirror", (104.0, 100.0, 0.0)), ("floor", (103.0, 97.0, 0.0))] {
        with_kid(replace, |ctx, kid, k| {
            put(ctx, k.slope, 110.0, 90.0);
            let other = match row {
                "mirror" => put(ctx, k.mirror, 110.0, 90.0),
                _ => put(ctx, k.floor, 110.0, 90.0),
            };
            speeds(ctx, kid, 6.0, 0.0);
            collide(ctx, kid, other, SlopeRun::BlockSlopeStep);
            assert_eq!(at(ctx, kid), want, "{row}");
        });
    }
    // Left hit, hs -6: the `slope` row only contacts; the mirror and the block step up.
    for (row, want) in [
        ("slope", (95.0, 100.0, 0.0)),
        ("mirror", (97.0, 97.0, 0.0)),
        ("floor", (97.0, 97.0, 0.0)),
    ] {
        with_kid(replace, |ctx, kid, k| {
            put(ctx, k.mirror, 58.0, 90.0);
            let other = match row {
                "slope" => put(ctx, k.slope, 58.0, 90.0),
                "mirror" => put(ctx, k.mirror, 58.0, 90.0),
                _ => put(ctx, k.floor, 58.0, 90.0),
            };
            speeds(ctx, kid, -6.0, 0.0);
            collide(ctx, kid, other, SlopeRun::BlockSlopeStep);
            assert_eq!(at(ctx, kid), want, "{row}");
        });
    }
}

#[test]
fn the_mirror_row_right_hit_contacts_by_the_games_rule() {
    // A right hit on a `slope_mirror` (no climb: the climb looks for a `slope`): rori contacts
    // toward 180 (a bug the original keeps), fairy-tale toward 0, the others by the block rule.
    for (rule, want_x) in [
        (MirrorContact::Normal, 104.0),
        (MirrorContact::Left, 94.0),
        (MirrorContact::Right, 104.0),
    ] {
        with_kid(
            |p| {
                p.slope.block_step = BlockSlopeStep::Replace;
                p.slope.mirror_contact = rule;
            },
            |ctx, kid, k| {
                let s = put(ctx, k.mirror, 110.0, 90.0);
                speeds(ctx, kid, 6.0, 0.0);
                collide(ctx, kid, s, SlopeRun::BlockSlopeStep);
                assert_eq!(at(ctx, kid).0, want_x, "{rule:?}");
            },
        );
    }
    // Against a `slope` the rule does not apply.
    with_kid(
        |p| {
            p.slope.block_step = BlockSlopeStep::FreeSpot;
            p.slope.mirror_contact = MirrorContact::Left;
        },
        |ctx, kid, k| {
            let s = put(ctx, k.slope, 110.0, 90.0);
            speeds(ctx, kid, 6.0, 0.0);
            collide(ctx, kid, s, SlopeRun::BlockSlopeStep);
            assert_eq!(at(ctx, kid).0, 104.0);
        },
    );
}

#[test]
fn por_rise_climbs_by_the_first_free_offset() {
    with_kid(
        |_| {},
        |ctx, kid, k| {
            let s = put(ctx, k.slope, 110.0, 106.0);
            speeds(ctx, kid, 6.0, 0.0);
            collide(ctx, kid, s, SlopeRun::SlopePorRise);
            // Offsets 0..2 still overlap (box bottom 108, 107, 106), 3 is free: rise 3.
            assert_eq!(at(ctx, kid), (103.0, 97.0, 0.0));
        },
    );
}

#[test]
fn por_rise_is_zero_when_a_slope_still_overlaps_nine_up() {
    with_kid(
        |_| {},
        |ctx, kid, k| {
            let s = put(ctx, k.slope, 110.0, 80.0);
            speeds(ctx, kid, 6.0, 0.0);
            collide(ctx, kid, s, SlopeRun::SlopePorRise);
            // Rise 0, but x still moves 3 toward hspeed.
            assert_eq!(at(ctx, kid), (103.0, 100.0, 0.0));
        },
    );
}

#[test]
fn yane_h_climbs_only_when_ground_is_under_the_kid_too() {
    with_kid(
        |_| {},
        |ctx, kid, k| {
            let s = put(ctx, k.slope, 110.0, 80.0);
            put(ctx, k.floor, 90.0, 109.0);
            speeds(ctx, kid, 6.0, 2.0);
            collide(ctx, kid, s, SlopeRun::SlopeYane);
            assert_eq!(at(ctx, kid), (103.0, 97.0, 0.0));
        },
    );
    with_kid(
        |_| {},
        |ctx, kid, k| {
            let s = put(ctx, k.slope, 110.0, 80.0);
            speeds(ctx, kid, 6.0, 2.0);
            collide(ctx, kid, s, SlopeRun::SlopeYane);
            assert_eq!(at(ctx, kid).0, 100.0, "no ground below: no climb");
        },
    );
}

#[test]
fn yane_m_mirrors_the_climb_and_h_has_no_leftward_move() {
    with_kid(
        |_| {},
        |ctx, kid, k| {
            let s = put(ctx, k.mirror, 58.0, 80.0);
            put(ctx, k.floor, 90.0, 109.0);
            speeds(ctx, kid, -6.0, 2.0);
            collide(ctx, kid, s, SlopeRun::SlopeYane);
            assert_eq!(at(ctx, kid), (97.0, 97.0, 0.0));
        },
    );
    with_kid(
        |_| {},
        |ctx, kid, k| {
            let s = put(ctx, k.slope, 58.0, 80.0);
            put(ctx, k.floor, 90.0, 109.0);
            speeds(ctx, kid, -6.0, 2.0);
            collide(ctx, kid, s, SlopeRun::SlopeYane);
            assert_eq!(at(ctx, kid).0, 100.0, "H with hspeed < 0: no contact move");
        },
    );
}

#[test]
fn yane_m_downhill_hit_contacts_toward_180() {
    // kid/yuutu-machinary.md: yaneM with hspeed > 0 contacts toward direction 180 (left), although the kid
    // moves right; nothing blocks on the left, so he moves the full abs(hspeed) left.
    with_kid(
        |_| {},
        |ctx, kid, k| {
            let s = put(ctx, k.mirror, 106.0, 80.0);
            speeds(ctx, kid, 6.0, 0.0);
            collide(ctx, kid, s, SlopeRun::SlopeYane);
            assert_eq!(at(ctx, kid), (94.0, 100.0, 0.0));
        },
    );
}

#[test]
fn yane_walks_down_its_own_slope_by_the_steps_h() {
    // kid/yuutu-machinary.md step 4: H with h < 0 and a yaneH 1 px below moves 3 left and 3 down; M is the
    // mirror (h > 0). The kid's bottom row is y 108, so a slope at y 109 is 1 px below.
    let cases = [
        // (mirror slope, h, expected)
        (false, -1, (97.0, 103.0, 0.0)),
        (false, 1, (100.0, 100.0, 0.0)),
        (false, 0, (100.0, 100.0, 0.0)),
        (true, 1, (103.0, 103.0, 0.0)),
        (true, -1, (100.0, 100.0, 0.0)),
    ];
    for (mirror, h, want) in cases {
        with_kid(
            |_| {},
            |ctx, kid, k| {
                let s = put(ctx, if mirror { k.mirror } else { k.slope }, 90.0, 109.0);
                kstate(ctx, kid).ext.walk_h = h;
                collide(ctx, kid, s, SlopeRun::SlopeYane);
                assert_eq!(at(ctx, kid), want, "mirror {mirror}, h {h}");
            },
        );
    }
    // Only a slope of the event's own object counts: the H event with a yaneM below does nothing.
    with_kid(
        |_| {},
        |ctx, kid, k| {
            let s = put(ctx, k.slope, 300.0, 300.0);
            put(ctx, k.mirror, 90.0, 109.0);
            kstate(ctx, kid).ext.walk_h = -1;
            collide(ctx, kid, s, SlopeRun::SlopeYane);
            assert_eq!(at(ctx, kid), (100.0, 100.0, 0.0));
        },
    );
}

#[test]
fn walk_keeps_h_for_the_slope_event() {
    for (held, want) in [(Action::Left, -1), (Action::Right, 1)] {
        with_kid(
            |_| {},
            |ctx, kid, _| {
                input(ctx, &[held], &[]);
                kid::run_action(ctx, kid, &KidAction::Common(CommonAction::Walk)).unwrap();
                assert_eq!(kstate(ctx, kid).ext.walk_h, want);
            },
        );
    }
}

#[test]
fn a_slope_in_ground_classes_gives_the_single_jump() {
    // Poronkusema's playerJump also counts a nanameblock 1 px below (kid/yuutu.md).
    for (classes, want) in [
        (ClassMask(ClassMask::BLOCK.0 | ClassMask::SLOPE.0), -8.5),
        (ClassMask::BLOCK, 0.0),
    ] {
        with_kid(
            |p| p.jump.ground_classes = classes,
            |ctx, kid, k| {
                put(ctx, k.slope, 90.0, 109.0);
                kstate(ctx, kid).djump = false;
                input(ctx, &[Action::Jump], &[Action::Jump]);
                kid::run_action(ctx, kid, &KidAction::Common(CommonAction::Jump)).unwrap();
                assert_eq!(ctx.w.get(kid).unwrap().m.vspeed().get(), want);
            },
        );
    }
}

#[test]
fn slope_jump_forces_a_single_jump_within_the_probe() {
    with_kid(
        |p| p.slope.jump_probe = r(2.0),
        |ctx, kid, k| {
            put(ctx, k.slope, 90.0, 110.0);
            kstate(ctx, kid).djump = false;
            input(ctx, &[Action::Jump], &[Action::Jump]);
            kid::run_action(ctx, kid, &KidAction::Slope(SlopeAction::SlopeJump)).unwrap();
            assert_eq!(ctx.w.get(kid).unwrap().m.vspeed().get(), -8.5);
            assert!(kstate(ctx, kid).djump);
        },
    );
    with_kid(
        |p| p.slope.jump_probe = r(2.0),
        |ctx, kid, k| {
            put(ctx, k.slope, 90.0, 112.0);
            input(ctx, &[Action::Jump], &[Action::Jump]);
            kid::run_action(ctx, kid, &KidAction::Slope(SlopeAction::SlopeJump)).unwrap();
            assert_eq!(ctx.w.get(kid).unwrap().m.vspeed().get(), 0.0, "3 px away");
        },
    );
}

fn snap(ctx: &mut Ctx, kid: InstId) {
    kid::run_action(ctx, kid, &KidAction::Slope(SlopeAction::DownhillSnap)).unwrap();
}

#[test]
fn rainbow_snap_follows_a_slope_down_to_contact() {
    with_kid(
        |p| p.slope.downhill = Downhill::Rainbow,
        |ctx, kid, k| {
            put(ctx, k.slope, 90.0, 112.0);
            snap(ctx, kid);
            assert_eq!(at(ctx, kid).1, 103.0);
        },
    );
}

#[test]
fn por_snap_needs_the_slope_last_step_and_remembers_it() {
    with_kid(
        |p| p.slope.downhill = Downhill::Por,
        |ctx, kid, k| {
            put(ctx, k.slope, 90.0, 112.0);
            snap(ctx, kid);
            assert_eq!(at(ctx, kid).1, 100.0, "not on a slope last step: no snap");
            assert!(!kstate(ctx, kid).on_slope_last);
            kstate(ctx, kid).on_slope_last = true;
            snap(ctx, kid);
            assert_eq!(at(ctx, kid).1, 103.0);
            assert!(kstate(ctx, kid).on_slope_last, "a slope is 1 px below now");
        },
    );
}

#[test]
fn por_snap_sets_the_running_sprite_while_a_direction_is_held() {
    with_kid(
        |p| p.slope.downhill = Downhill::Por,
        |ctx, kid, k| {
            put(ctx, k.slope, 90.0, 112.0);
            kstate(ctx, kid).on_slope_last = true;
            input(ctx, &[Action::Left], &[]);
            speeds(ctx, kid, 3.0, 0.0);
            set_sprite(ctx, kid, k.sprites.fall);
            snap(ctx, kid);
            assert_eq!(sprite(ctx, kid), Some(k.sprites.running));
        },
    );
}

#[test]
fn por_snap_sets_the_idle_sprite_with_no_direction() {
    with_kid(
        |p| p.slope.downhill = Downhill::Por,
        |ctx, kid, k| {
            put(ctx, k.slope, 90.0, 112.0);
            kstate(ctx, kid).on_slope_last = true;
            speeds(ctx, kid, 0.0, 0.0);
            set_sprite(ctx, kid, k.sprites.fall);
            snap(ctx, kid);
            assert_eq!(sprite(ctx, kid), Some(k.sprites.idle));
        },
    );
}

#[test]
fn por_snap_picks_the_sprite_from_hspeed_not_the_keys() {
    // A1-152 (POR Objects/player.events/End Step.xml): `if(hspeed != 0)` running, else idle.
    for (held, hs, running) in [(Some(Action::Left), 0.0, false), (None, 3.0, true)] {
        with_kid(
            |p| p.slope.downhill = Downhill::Por,
            |ctx, kid, k| {
                put(ctx, k.slope, 90.0, 112.0);
                kstate(ctx, kid).on_slope_last = true;
                if let Some(a) = held {
                    input(ctx, &[a], &[]);
                }
                speeds(ctx, kid, hs, 0.0);
                snap(ctx, kid);
                let want = if running {
                    k.sprites.running
                } else {
                    k.sprites.idle
                };
                assert_eq!(sprite(ctx, kid), Some(want), "held {held:?}, hspeed {hs}");
            },
        );
    }
}

#[test]
fn por_slope_fall_sprite_matches_the_original() {
    // A1-153: `nanameOn = fase` compares with the undefined `fase` (0), so the fall sprite is set
    // only off a slope. `air_sprite_probe = 1` is the Poronkusema profile's slope 1 px below.
    let por = |p: &mut PhysicsProfile| {
        p.slope.downhill = Downhill::Por;
        p.slope.air_sprite_probe = r(1.0);
    };
    with_kid(por, |ctx, kid, k| {
        put(ctx, k.slope, 90.0, 109.0);
        set_sprite(ctx, kid, k.sprites.idle);
        speeds(ctx, kid, 0.0, 1.0);
        kid::run_action(ctx, kid, &KidAction::Common(CommonAction::AirSprite)).unwrap();
        assert_eq!(
            sprite(ctx, kid),
            Some(k.sprites.idle),
            "on a slope: no fall sprite"
        );
    });
    with_kid(por, |ctx, kid, k| {
        set_sprite(ctx, kid, k.sprites.idle);
        speeds(ctx, kid, 0.0, 1.0);
        kid::run_action(ctx, kid, &KidAction::Common(CommonAction::AirSprite)).unwrap();
        assert_eq!(sprite(ctx, kid), Some(k.sprites.fall), "off a slope: fall sprite");
    });
}

#[test]
fn fairy_tale_snap_needs_no_block_below() {
    with_kid(
        |p| p.slope.downhill = Downhill::FairyTale,
        |ctx, kid, k| {
            put(ctx, k.slope, 90.0, 110.0);
            snap(ctx, kid);
            assert_eq!(at(ctx, kid).1, 101.0);
        },
    );
    with_kid(
        |p| p.slope.downhill = Downhill::FairyTale,
        |ctx, kid, k| {
            put(ctx, k.slope, 90.0, 110.0);
            put(ctx, k.floor, 90.0, 109.0);
            snap(ctx, kid);
            assert_eq!(at(ctx, kid).1, 100.0);
        },
    );
}

#[test]
fn keep_hspeed_leaves_hspeed_on_a_downhill_slope() {
    for (keep, want) in [(true, 0.5), (false, -3.0)] {
        with_kid(
            |p| p.slope.keep_hspeed = keep,
            |ctx, kid, k| {
                put(ctx, k.slope, 90.0, 109.0);
                speeds(ctx, kid, 0.5, 0.0);
                input(ctx, &[Action::Left], &[]);
                kid::run_action(ctx, kid, &KidAction::Common(CommonAction::Walk)).unwrap();
                assert_eq!(at(ctx, kid).2, want, "keep_hspeed {keep}");
            },
        );
    }
}

#[test]
fn the_slope_mirror_class_has_its_name() {
    assert!(
        ClassMask::NAMED
            .iter()
            .any(|(c, n)| *c == ClassMask::SLOPE_MIRROR && *n == "slope_mirror")
    );
}
