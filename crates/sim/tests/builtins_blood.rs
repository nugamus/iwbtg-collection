//! blood: the Create frame and gravity, the outside-room destroy, the block stick and the
//! no-op write of an at-rest stick (#1139), and the per-package stop classes (#1956).

/// The engine hooks without the sound model (WP10) and timing triggers (WP8b), which are
/// not implemented yet.
use crate::builtins_rely_c_support::*;
use iwbtg_sim::builtins;
use iwbtg_sim::def::{ClassMask, ParamValue, Params};
use iwbtg_sim::events::EventKind;
use iwbtg_sim::rng::{Rng, RngStreams};
use iwbtg_sim::rules::rng::StreamLayout;
use iwbtg_sim::world::{InstId, World};

/// Gives the game's blood kind `p` and rebuilds its event set, as the loader would.
fn blood_params(g: &mut G, p: Params) {
    let i = g.blood.index().unwrap();
    g.def.kinds[i].params = p;
    let kind = g.def.kinds[i].clone();
    g.def.kinds[i].events = builtins::event_set(kind.base, &kind);
}

fn classes(word: &str) -> ParamValue {
    ParamValue::List(vec![ParamValue::Str(word.into())])
}

/// Puts a drop at `x` moving right at 6, from x - 6 (the block test's geometry).
fn moving_right(w: &mut World, id: InstId, x: f64) {
    let i = w.get_mut(id).unwrap();
    i.m.motion_set(r(0.0), r(6.0)).unwrap();
    i.m.capture_previous();
    i.m.set_x(r(x)).unwrap();
}

/// Whether one collision stopped the drop at contact (x 96, speed and gravity 0).
fn stopped(w: &World, id: InstId) -> bool {
    let i = w.get(id).unwrap();
    (i.m.x(), i.m.hspeed(), i.m.vspeed(), i.m.gravity()) == (r(96.0), r(0.0), r(0.0), r(0.0))
}

#[test]
fn blood_create_draws_the_frame_then_the_gravity() {
    let g = game(Params::default(), Vec::new);
    let mut w = World::new(g.room, 7);
    let mut mirror = Rng::new(7);
    let frame = mirror.choose(3).unwrap();
    let gravity = r(0.1) + mirror.random(r(0.2));
    let id = spawn(&g, &mut w, g.blood, 10.0, 10.0);
    let i = w.get(id).unwrap();
    assert_eq!(i.img.index(), r(f64::from(frame)));
    assert_eq!(i.img.speed(), r(0.0), "blood never animates");
    assert_eq!(i.m.gravity(), gravity);
    assert_eq!(w.rng, mirror, "exactly two draws");
}

#[test]
fn blood_create_draws_the_effects_stream_in_a_split_layout() {
    let g = game(Params::default(), Vec::new);
    let mut w = World::new(g.room, 7);
    w.streams = RngStreams::seeded(7, StreamLayout::Split);
    let gameplay = w.rng.clone();
    let mut effects = w.streams.effects.clone();
    let _ = spawn(&g, &mut w, g.blood, 10.0, 10.0);
    assert_eq!(w.rng, gameplay, "the gameplay stream is untouched");
    effects.choose(3).unwrap();
    effects.random(r(0.2));
    assert_eq!(
        w.streams.effects, effects,
        "the frame then the gravity, from the effects stream"
    );
}

#[test]
fn blood_flipped_has_negative_gravity() {
    let g = game(Params::default(), Vec::new);
    let mut w = World::new(g.room, 7);
    let mut mirror = Rng::new(7);
    mirror.choose(3).unwrap();
    let gravity = r(-0.1) + mirror.random(r(-0.2));
    let id = spawn_at(&g, &mut w, g.blood, 0.0, 0.0, params(&[("flipped", yes())]));
    assert_eq!(w.get(id).unwrap().m.gravity(), gravity);
    assert!(gravity.get() < -0.1 && gravity.get() > -0.3);
}

#[test]
fn blood_is_destroyed_outside_the_room() {
    let g = game(Params::default(), Vec::new);
    let mut w = World::new(g.room, 1);
    let id = spawn(&g, &mut w, g.blood, 10.0, 10.0);
    fire(&g, &mut w, id, &EventKind::OutsideRoom);
    assert!(!w.get(id).unwrap().alive);
}

#[test]
fn blood_sticks_to_a_block_at_contact() {
    let g = game(Params::default(), Vec::new);
    let mut w = World::new(g.room, 1);
    let blk = spawn(&g, &mut w, g.block, 100.0, 0.0);
    // Moving right at 6 a tick: it was at x 90 (4 px box, reaches 93) and is now at 96,
    // inside the block at 100.
    let id = spawn(&g, &mut w, g.blood, 90.0, 10.0);
    {
        let i = w.get_mut(id).unwrap();
        i.m.motion_set(r(0.0), r(6.0)).unwrap();
        i.m.capture_previous();
        i.m.set_x(r(96.0)).unwrap();
    }
    fire(
        &g,
        &mut w,
        id,
        &EventKind::Collision {
            with: ClassMask::BLOCK,
            other: blk,
        },
    );
    let i = w.get(id).unwrap();
    assert_eq!(
        (i.m.x(), i.m.hspeed(), i.m.vspeed(), i.m.gravity()),
        (r(96.0), r(0.0), r(0.0), r(0.0))
    );
    // A block with blood_sticks = false does not stop it.
    let slick = spawn_at(
        &g,
        &mut w,
        g.block,
        200.0,
        0.0,
        params(&[("blood_sticks", ParamValue::Bool(false))]),
    );
    let id = spawn(&g, &mut w, g.blood, 190.0, 10.0);
    w.get_mut(id).unwrap().m.motion_set(r(0.0), r(6.0)).unwrap();
    fire(
        &g,
        &mut w,
        id,
        &EventKind::Collision {
            with: ClassMask::BLOCK,
            other: slick,
        },
    );
    assert_eq!(w.get(id).unwrap().m.hspeed(), r(6.0));
}

/// #1139: a drop already at rest at its stuck place is not written again, so the grid is not
/// marked moved and the pair walk need not re-gather the cell after its pair.
#[test]
fn a_resting_stick_does_not_mark_the_drop_moved() {
    let g = game(Params::default(), Vec::new);
    let mut w = World::new(g.room, 1);
    let blk = spawn(&g, &mut w, g.block, 100.0, 0.0);
    // Contact, as in `blood_sticks_to_a_block_at_contact`.
    let id = spawn(&g, &mut w, g.blood, 90.0, 10.0);
    let ev = EventKind::Collision {
        with: ClassMask::BLOCK,
        other: blk,
    };
    {
        let i = w.get_mut(id).unwrap();
        i.m.motion_set(r(0.0), r(6.0)).unwrap();
        i.m.capture_previous();
        i.m.set_x(r(96.0)).unwrap();
    }
    fire(&g, &mut w, id, &ev);
    // A later tick at rest: capture_previous, then the same collision. Nothing changes, so
    // nothing is marked moved (the grid starts clean).
    w.get_mut(id).unwrap().m.capture_previous();
    w.grid = iwbtg_sim::collide::grid::Grid::default();
    fire(&g, &mut w, id, &ev);
    assert!(
        !w.grid.moved().contains(&id),
        "an at-rest stick writes nothing, so the grid is not marked moved"
    );
}

/// #1956: `stops_on` replaces `sticks`. Block stops; platform and moving block get no-op
/// handlers (their own empty events in the originals suppress the block one); the default is
/// block.
#[test]
fn stops_on_block_suppresses_platforms_and_moving_blocks() {
    let mut g = game(Params::default(), Vec::new);
    assert_eq!(
        g.def.kinds[g.blood.index().unwrap()].events.collisions.as_slice(),
        &[ClassMask::MOVING_BLOCK, ClassMask::BLOCK, ClassMask::PLATFORM],
        "the default is `sticks = true`, block with the platform and moving-block suppression"
    );
    blood_params(&mut g, params(&[("stops_on", classes("block"))]));
    let ev = &g.def.kinds[g.blood.index().unwrap()].events;
    assert_eq!(
        ev.collisions.as_slice(),
        &[ClassMask::MOVING_BLOCK, ClassMask::BLOCK, ClassMask::PLATFORM]
    );
    assert!(ev.outside_room);

    let mut w = World::new(g.room, 1);
    let plat = spawn(&g, &mut w, g.platform, 100.0, 0.0);
    let id = spawn(&g, &mut w, g.blood, 90.0, 10.0);
    moving_right(&mut w, id, 96.0);
    fire(
        &g,
        &mut w,
        id,
        &EventKind::Collision {
            with: ClassMask::PLATFORM,
            other: plat,
        },
    );
    assert_eq!(
        w.get(id).unwrap().m.hspeed(),
        r(6.0),
        "listing block without platform leaves platforms free"
    );
}

/// #1956: listing platform too stops the drop on a platform (go-the-spook-house, where the
/// platform inherits the block event). A moving platform still runs its own empty event, so it
/// needs `moving_block` listed as well (the converter marks those kinds with `counts_as`).
#[test]
fn stops_on_platform_sticks_to_platforms_but_not_moving_platforms() {
    let mut g = game(Params::default(), Vec::new);
    blood_params(
        &mut g,
        params(&[(
            "stops_on",
            ParamValue::List(vec![
                ParamValue::Str("block".into()),
                ParamValue::Str("platform".into()),
            ]),
        )]),
    );
    let ev = &g.def.kinds[g.blood.index().unwrap()].events;
    assert_eq!(
        ev.collisions.as_slice(),
        &[ClassMask::MOVING_BLOCK, ClassMask::BLOCK, ClassMask::PLATFORM]
    );

    let mut w = World::new(g.room, 1);
    let plat = spawn(&g, &mut w, g.platform, 100.0, 0.0);
    let id = spawn(&g, &mut w, g.blood, 90.0, 10.0);
    moving_right(&mut w, id, 96.0);
    fire(
        &g,
        &mut w,
        id,
        &EventKind::Collision {
            with: ClassMask::PLATFORM,
            other: plat,
        },
    );
    assert!(stopped(&w, id), "a listed platform stops the drop");

    let mover = spawn(&g, &mut w, g.moving_platform, 200.0, 0.0);
    let id = spawn(&g, &mut w, g.blood, 190.0, 10.0);
    moving_right(&mut w, id, 196.0);
    fire(
        &g,
        &mut w,
        id,
        &EventKind::Collision {
            with: ClassMask::MOVING_BLOCK,
            other: mover,
        },
    );
    assert_eq!(
        w.get(id).unwrap().m.hspeed(),
        r(6.0),
        "an unlisted moving block keeps its own empty event"
    );
}

/// #1956: fake blocks (the originals' niseblock/niseblock2) stop the drop when listed.
#[test]
fn stops_on_fake_block_sticks_to_a_fake_block() {
    let mut g = game(Params::default(), Vec::new);
    blood_params(&mut g, params(&[("stops_on", classes("fake_block"))]));
    assert_eq!(
        g.def.kinds[g.blood.index().unwrap()].events.collisions.as_slice(),
        &[ClassMask::FAKE_BLOCK]
    );
    let mut w = World::new(g.room, 1);
    let fake = spawn(&g, &mut w, g.fake_block, 100.0, 0.0);
    let id = spawn(&g, &mut w, g.blood, 90.0, 10.0);
    moving_right(&mut w, id, 96.0);
    fire(
        &g,
        &mut w,
        id,
        &EventKind::Collision {
            with: ClassMask::FAKE_BLOCK,
            other: fake,
        },
    );
    assert!(stopped(&w, id), "a listed fake block stops the drop");
}

/// #1956: `moving_block` names the moving platforms a package marks with `counts_as`, so a drop
/// can stop on them apart from plain platforms.
#[test]
fn stops_on_moving_block_sticks_to_a_moving_platform() {
    let mut g = game(Params::default(), Vec::new);
    blood_params(&mut g, params(&[("stops_on", classes("moving_block"))]));
    assert_eq!(
        g.def.kinds[g.blood.index().unwrap()].events.collisions.as_slice(),
        &[ClassMask::MOVING_BLOCK]
    );
    let mut w = World::new(g.room, 1);
    let mover = spawn(&g, &mut w, g.moving_platform, 100.0, 0.0);
    let id = spawn(&g, &mut w, g.blood, 90.0, 10.0);
    moving_right(&mut w, id, 96.0);
    fire(
        &g,
        &mut w,
        id,
        &EventKind::Collision {
            with: ClassMask::MOVING_BLOCK,
            other: mover,
        },
    );
    assert!(stopped(&w, id), "a listed moving block stops the drop");
}

/// #1956: a fake block not listed does not stop it, and an empty list stops on nothing.
#[test]
fn unlisted_classes_and_an_empty_list_do_not_stop() {
    let mut g = game(Params::default(), Vec::new);
    blood_params(&mut g, params(&[("stops_on", classes("block"))]));
    let mut w = World::new(g.room, 1);
    let fake = spawn(&g, &mut w, g.fake_block, 100.0, 0.0);
    let id = spawn(&g, &mut w, g.blood, 90.0, 10.0);
    moving_right(&mut w, id, 96.0);
    fire(
        &g,
        &mut w,
        id,
        &EventKind::Collision {
            with: ClassMask::FAKE_BLOCK,
            other: fake,
        },
    );
    assert_eq!(w.get(id).unwrap().m.hspeed(), r(6.0));

    let mut g = game(Params::default(), Vec::new);
    blood_params(&mut g, params(&[("stops_on", ParamValue::List(Vec::new()))]));
    assert!(
        g.def.kinds[g.blood.index().unwrap()].events.collisions.is_empty(),
        "an empty list adds no handler"
    );
    let mut w = World::new(g.room, 1);
    let blk = spawn(&g, &mut w, g.block, 100.0, 0.0);
    let id = spawn(&g, &mut w, g.blood, 90.0, 10.0);
    moving_right(&mut w, id, 96.0);
    fire(
        &g,
        &mut w,
        id,
        &EventKind::Collision {
            with: ClassMask::BLOCK,
            other: blk,
        },
    );
    assert_eq!(w.get(id).unwrap().m.hspeed(), r(6.0));
}

/// #1956: `outside_room_destroys = false` drops the Outside Room event (eat-the-new-year,
/// machinary); the default keeps it.
#[test]
fn outside_room_destroys_can_be_turned_off() {
    let mut g = game(Params::default(), Vec::new);
    blood_params(
        &mut g,
        params(&[("outside_room_destroys", ParamValue::Bool(false))]),
    );
    assert!(!g.def.kinds[g.blood.index().unwrap()].events.outside_room);
    blood_params(&mut g, Params::default());
    assert!(g.def.kinds[g.blood.index().unwrap()].events.outside_room);
}

/// #1956: the old `sticks` flag still loads: false is the empty list, true the default.
#[test]
fn sticks_still_loads_as_the_one_class_alias() {
    for (sticks, want) in [
        (false, &[][..]),
        (
            true,
            &[ClassMask::MOVING_BLOCK, ClassMask::BLOCK, ClassMask::PLATFORM][..],
        ),
    ] {
        let mut g = game(Params::default(), Vec::new);
        blood_params(&mut g, params(&[("sticks", ParamValue::Bool(sticks))]));
        assert_eq!(
            g.def.kinds[g.blood.index().unwrap()].events.collisions.as_slice(),
            want,
            "sticks = {sticks}"
        );
    }
}
