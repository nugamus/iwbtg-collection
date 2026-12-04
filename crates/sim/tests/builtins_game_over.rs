//! game_over: placement relative to view 0, the alarm delay and the fade.

/// The engine hooks without the sound model (WP10) and timing triggers (WP8b), which are
/// not implemented yet.
use crate::builtins_rely_c_support::*;
use iwbtg_sim::builtins::{self, game_over};
use iwbtg_sim::def::{Builtin, ParamValue, Params};
use iwbtg_sim::events::EventKind;
use iwbtg_sim::world::World;

#[test]
fn game_over_is_placed_relative_to_view_zero() {
    let g = over_game(Params::default());
    let mut w = World::new(g.room, 1);
    w.views[0].x = r(800.0);
    w.views[0].y = r(608.0);
    let id = spawn(&g, &mut w, kind_id(&g, "over"), 5.0, 5.0);
    let i = w.get(id).unwrap();
    assert_eq!((i.m.x(), i.m.y()), (r(1200.0), r(912.0)), "view + (400, 304)");
    assert_eq!(i.img.alpha(), r(1.0), "no fade_in: full alpha at once");
    assert!(i.visible, "no delay: visible at once");
    let g = over_game(params(&[("offset_x", real(480.0)), ("offset_y", real(270.0))]));
    let mut w = World::new(g.room, 1);
    let id = spawn(&g, &mut w, kind_id(&g, "over"), 5.0, 5.0);
    assert_eq!(
        (w.get(id).unwrap().m.x(), w.get(id).unwrap().m.y()),
        (r(480.0), r(270.0))
    );
    let g = over_game(params(&[("view_relative", ParamValue::Bool(false))]));
    let mut w = World::new(g.room, 1);
    let id = spawn(&g, &mut w, kind_id(&g, "over"), 5.0, 6.0);
    assert_eq!(
        (w.get(id).unwrap().m.x(), w.get(id).unwrap().m.y()),
        (r(5.0), r(6.0))
    );
}

#[test]
fn game_over_delay_hides_it_until_alarm_zero() {
    let g = over_game(params(&[("delay", real(30.0))]));
    let mut w = World::new(g.room, 1);
    let id = spawn(&g, &mut w, kind_id(&g, "over"), 0.0, 0.0);
    assert!(!w.get(id).unwrap().visible);
    assert_eq!(w.get(id).unwrap().alarms[0], r(30.0));
    fire(&g, &mut w, id, &EventKind::Alarm(0));
    assert!(w.get(id).unwrap().visible);
}

/// Most originals (animus, wanna, showdown, little-runner, ...) never fade, overlay or bob:
/// Create shows the text at full alpha and Step leaves it alone.
#[test]
fn game_over_default_keeps_full_alpha_and_still() {
    let g = over_game(Params::default());
    let mut w = World::new(g.room, 1);
    let id = spawn(&g, &mut w, kind_id(&g, "over"), 0.0, 0.0);
    let y = w.get(id).unwrap().m.y();
    for _ in 0..70 {
        fire(&g, &mut w, id, &EventKind::Step);
    }
    let i = w.get(id).unwrap();
    assert_eq!(i.img.alpha(), r(1.0));
    assert_eq!(game_over::overlay_alpha(&w, id), r(0.0));
    assert_eq!(i.m.y(), y, "no bob");
}

/// rely (and rain for the fade): image alpha 0.01 a Step, the overlay 0.015 a Step up to 0.6,
/// the bob 32 * sin(phase) with the phase rising pi/100 a Step.
#[test]
fn game_over_rely_fades_overlays_and_bobs_in_step() {
    let g = over_game(params(&[
        ("fade_in", real(0.01)),
        ("overlay", yes()),
        ("bob", yes()),
    ]));
    let mut w = World::new(g.room, 1);
    let id = spawn(&g, &mut w, kind_id(&g, "over"), 0.0, 0.0);
    assert_eq!(w.get(id).unwrap().img.alpha(), r(0.0), "fade_in starts at 0");
    assert_eq!(
        w.get(id).unwrap().m.ystart(),
        r(304.0),
        "bob starts at the placed y"
    );
    for _ in 0..70 {
        fire(&g, &mut w, id, &EventKind::Step);
    }
    let a = w.get(id).unwrap().img.alpha().get();
    assert!((a - 0.7).abs() < 1e-12, "alpha rises 0.01 a tick: {a}");
    assert_eq!(
        game_over::overlay_alpha(&w, id),
        r(0.600_000_000_000_000_1),
        "the overlay stops at the GML literal 0.6, read as 0.6000000000000001 (N14)"
    );
    // 70 Steps: the first leaves the phase at 0, the 70th uses 69 * pi/100.
    let want = 304.0 + 32.0 * iwbtg_sim::num::sin(r(69.0 * std::f64::consts::PI / 100.0)).get();
    assert!(
        (w.get(id).unwrap().m.y().get() - want).abs() < 1e-9,
        "bob by 32 * sin(phase)"
    );
    for _ in 0..30 {
        fire(&g, &mut w, id, &EventKind::Step);
    }
    assert_eq!(w.get(id).unwrap().img.alpha(), r(1.0), "the fade stops at 1");
    let set = builtins::event_set(
        Builtin::GameOver,
        &g.def.kinds[usize::try_from(kind_id(&g, "over").0).unwrap()],
    );
    assert!(set.step);
    assert!(
        !set.late,
        "the fades moved from the Draw slot's Late handler to Step"
    );
}
