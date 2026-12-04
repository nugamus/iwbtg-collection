//! Built-in `blood` (a blood drop; CLONE_SPEC numbers "Hidden RNG consumers", kid/yuutu.md Death,
//! kid/yuutu-showdown.md blood; docs/ARCHITECTURE.md; docs/format/builtins/blood.md). Tier 1.
//!
//! Create draws from the effects stream (`gm8`: the one gameplay RNG), in this order (Confirmed
//! (recorder) rely `num-rng-b.csv`, all 40 blood of frame 15 bit for bit): the frame,
//! `choose(0, 1, 2)`, then the gravity,
//! `0.1 + random(0.2)` (`-0.1 + random(-0.2)` when `flipped`). `image_speed` is 0, so blood never
//! animates. The emitter sets direction and speed after Create (`blood_emitter`).
//!
//! Outside Room destroys it (A1, A3) unless `outside_room_destroys` is false (eat-the-new-year,
//! machinary). `stops_on` lists the collision classes a drop stops on: a Collision with one of
//! them (whose block `blood_sticks` is on) moves the drop to contact and sets its speed and
//! gravity to 0 (kid/yuutu-showdown.md blood). The originals select per game: block, platform,
//! fake block (niseblock), moving block; rely, poronkusema and get-the-rainbow-feather have no
//! stopping event, so they list none (#960, #1956). A platform carries the block class, and in
//! the originals its own (empty) collision event suppresses the block one; when block stops but
//! platform does not, the built-in adds a platform handler that does nothing. The old `sticks`
//! flag still loads as a one-class alias. OPEN: the contact rule at fractional positions; this
//! steps back to the previous position and then forward pixel by pixel along the motion while
//! the next pixel is free.

use serde::{Deserialize, Serialize};

use super::{BuiltinState, ParamError, ParamSpec, ParamType, flag, param_bool, param_error, state_of};
use crate::collide::Target;
use crate::collide::query::place_meeting;
use crate::def::{ClassMask, KindDef, ParamValue, Params};
use crate::error::SimError;
use crate::events::{EventKind, EventSet};
use crate::num::{self, Real};
use crate::rng::Stream;
use crate::world::{Ctx, Flow, InstId};

const SPECS: &[ParamSpec] = &[
    flag("flipped"),
    ParamSpec {
        name: "stops_on",
        ty: ParamType::List(&ParamType::Class),
        required: false,
        legacy: None,
    },
    flag("sticks"),
    flag("outside_room_destroys"),
];

/// `stops_on`, or `None` when the package does not set it.
fn listed(params: &Params) -> Result<Option<Vec<ClassMask>>, ParamError> {
    let items: Vec<&ParamValue> = match params.0.get("stops_on") {
        None => return Ok(None),
        Some(ParamValue::List(items)) => items.iter().collect(),
        Some(single) => vec![single],
    };
    items
        .into_iter()
        .map(|v| match v {
            ParamValue::Str(s) => ClassMask::from_name(s)
                .ok_or_else(|| param_error("stops_on", &format!("`{s}` is not a class name"))),
            _ => Err(param_error("stops_on", "must list collision classes")),
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

/// The classes a drop stops on. An unset `stops_on` falls back to the old `sticks` flag, whose
/// default (true) is `block`.
fn stop_classes(params: &Params) -> Vec<ClassMask> {
    match listed(params) {
        Ok(Some(classes)) => classes,
        _ => match param_bool(params, "sticks") {
            Ok(Some(false)) => Vec::new(),
            _ => vec![ClassMask::BLOCK],
        },
    }
}

/// A blood drop's settings.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct BloodState {
    /// The kid was flipped: gravity is negative.
    pub flipped: bool,
}

/// The params this built-in accepts (`builtins::param_specs` routes here).
pub fn param_specs() -> &'static [ParamSpec] {
    SPECS
}

/// What a kind with this base handles: Outside Room (unless off), and the stop collisions.
pub fn event_set(kind: &KindDef) -> EventSet {
    let mut set = EventSet {
        outside_room: !matches!(
            kind.params.0.get("outside_room_destroys"),
            Some(ParamValue::Bool(false))
        ),
        ..EventSet::default()
    };
    let mut classes = stop_classes(&kind.params);
    // A platform carries the block class, and a moving platform a package marks with
    // `counts_as = ["moving_block"]` carries both. When a parent stops but the child does not,
    // the child's own empty event in the originals suppresses the parent one: a no-op handler
    // takes the pair instead of letting it inherit the stop. The moving-block one goes first:
    // both rank equally specific, and a moving platform must reach its no-op, not the platform
    // stop.
    let inherited = classes.contains(&ClassMask::BLOCK) || classes.contains(&ClassMask::PLATFORM);
    if inherited && !classes.contains(&ClassMask::MOVING_BLOCK) {
        classes.insert(0, ClassMask::MOVING_BLOCK);
    }
    if classes.contains(&ClassMask::BLOCK) && !classes.contains(&ClassMask::PLATFORM) {
        classes.push(ClassMask::PLATFORM);
    }
    set.collisions.extend(classes);
    set
}

/// A new instance's state from its params.
pub fn init_state(params: &Params) -> Result<BuiltinState, ParamError> {
    param_bool(params, "flipped")?;
    listed(params)?;
    param_bool(params, "sticks")?;
    param_bool(params, "outside_room_destroys")?;
    Ok(BuiltinState::Blood(BloodState {
        flipped: param_bool(params, "flipped")?.unwrap_or(false),
    }))
}

/// The kind's params, as `event_set` reads them (`stops_on`, `outside_room_destroys`).
fn params_of<'a>(ctx: &'a Ctx, me: InstId) -> Option<&'a Params> {
    let kind = ctx.w.get(me)?.kind;
    ctx.def.kinds.get(kind.index()?).map(|k| &k.params)
}

/// Runs one event on a blood drop.
pub fn on_event(ctx: &mut Ctx, me: InstId, ev: &EventKind) -> Result<Flow, SimError> {
    let Some(BuiltinState::Blood(s)) = state_of(ctx, me) else {
        return Ok(Flow::Continue);
    };
    let flipped = s.flipped;
    match ev {
        EventKind::Create => {
            // The order is the recorded one: the frame first, then the gravity. These are visual
            // values, so `standard` draws them from the effects stream (#1157).
            let frame = ctx.w.stream_mut(Stream::Effects).choose(3)?;
            let (base, spread) = if flipped { (-0.1, -0.2) } else { (0.1, 0.2) };
            let g = Real::new(base) + ctx.w.stream_mut(Stream::Effects).random(Real::new(spread));
            if let Some(inst) = ctx.w.get_mut(me) {
                inst.img.set_index(Real::new(f64::from(frame)))?;
                inst.img.set_speed(Real::ZERO)?;
                inst.m.set_gravity(g)?;
            }
            Ok(Flow::Continue)
        }
        EventKind::OutsideRoom => Ok(ctx.destroy(me)),
        EventKind::Collision { with, other } => {
            // The inherited no-op handlers (platform, moving block) are not in `stops_on`; a
            // listed block, fake block, platform or moving block is the class the contact walk
            // looks for.
            let stops = params_of(ctx, me).map(stop_classes).unwrap_or_default();
            if stops.iter().any(|c| c.intersects(*with)) && super::block::blood_sticks(ctx.w, *other) {
                stick(ctx, me, *with)?;
            }
            Ok(Flow::Continue)
        }
        _ => Ok(Flow::Continue),
    }
}

/// Moves to contact with the class it hit and stops (speed and gravity 0).
fn stick(ctx: &mut Ctx, me: InstId, class: ClassMask) -> Result<(), SimError> {
    let Some(inst) = ctx.w.get(me) else {
        return Ok(());
    };
    let (px, py) = (inst.m.xprevious(), inst.m.yprevious());
    let (h, v) = (inst.m.hspeed(), inst.m.vspeed());
    let (mut x, mut y) = (px, py);
    let (dx, dy) = (h.get(), v.get());
    let len = (dx * dx + dy * dy).sqrt();
    if len > 0.0 {
        let (sx, sy) = (Real::new(dx / len), Real::new(dy / len));
        let mut left = len;
        while left >= 1.0 && !place_meeting(ctx, me, x + sx, y + sy, Target::Class(class))? {
            x += sx;
            y += sy;
            left -= 1.0;
        }
    }
    if let Some(inst) = ctx.w.get(me) {
        // The writes below set every value it already has: the drop is at rest at `(x, y)`.
        // Writing them would mark the grid moved and make the pair walk re-gather this drop's
        // whole cell after every pair, which turns a death's pile of ~800 stuck drops into
        // near-quadratic work (#1139).
        let r = &ctx.rules.num;
        if num::gm_eq(inst.m.hspeed(), Real::ZERO, r)
            && num::gm_eq(inst.m.vspeed(), Real::ZERO, r)
            && num::gm_eq(inst.m.gravity(), Real::ZERO, r)
            && num::gm_eq(inst.m.x(), x, r)
            && num::gm_eq(inst.m.y(), y, r)
        {
            return Ok(());
        }
    }
    if let Some(inst) = ctx.w.get_mut(me) {
        inst.m.set_x(x)?;
        inst.m.set_y(y)?;
        inst.m.set_hspeed(Real::ZERO)?;
        inst.m.set_vspeed(Real::ZERO)?;
        inst.m.set_gravity(Real::ZERO)?;
    }
    Ok(())
}
