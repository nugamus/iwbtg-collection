//! The kid built-in (docs/architecture/sim/kid.md).
//!
//! The kid's events run ordered lists of named actions read from `physics.toml`; every spec rule
//! is a field value or a named action in `actions/`. Nothing family-specific hides in an
//! `if family == B`. This file declares the module tree and the action routing ([`KidAction`],
//! [`run_action`], [`KidCollisionRun`], [`run_collision`]); the families add their actions as
//! variants of the enums in their own files under `actions/`, `collisions/` and `state_*.rs`.

pub mod api;
pub mod boundary;
pub mod death;
pub mod presets;
pub mod state;
pub mod state_b;
pub mod state_ext;

/// Named kid actions, one file per family or topic.
pub mod actions {
    pub mod a1;
    pub mod a2;
    pub mod a3;
    pub mod a4;
    pub mod a5;
    pub mod b;
    pub mod c;
    pub mod common;
    pub mod flip;
    pub mod ice;
    pub mod ladder;
    pub mod slope;
}

/// Named collision runs (`events.collisions` entries).
pub mod collisions {
    pub mod b;
    pub mod block;
    pub mod moving_block;
    pub mod platform;
    pub mod slope;
}

use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

pub use state::{KidGlobals, KidState};

use crate::def::PhysicsProfile;
use crate::def::physics::{BoundaryModel, KeyOn, KidScriptSlot};
use crate::error::SimError;
use crate::events::{EventKind, EventSet};
use crate::world::{Ctx, Flow, InstId};

/// Kid effects for the client (death, blood).
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct KidOutput {}

/// One named action in a `physics.toml` event list (`step = ["walk", "jump", ...]`, docs/architecture/sim/kid.md).
///
/// Split by owner like `KindState`: each part is the enum of one file under `actions/`, and the
/// name in the file picks the part whose enum has that name (`untagged`). Names must be unique
/// across parts.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(untagged)]
pub enum KidAction {
    /// Every family.
    Common(actions::common::CommonAction),
    /// Rely variant.
    A1(actions::a1::A1Action),
    /// Aslant variant.
    A2(actions::a2::A2Action),
    /// Showdown variant.
    A3(actions::a3::A3Action),
    /// Machinary variant.
    A4(actions::a4::A4Action),
    /// Little Runner variant.
    A5(actions::a5::A5Action),
    /// Kaenbyou engine.
    B(actions::b::BAction),
    /// Xia engine.
    C(actions::c::CAction),
    /// Gravity flips.
    Flip(actions::flip::FlipAction),
    /// Slip blocks and ice.
    Ice(actions::ice::IceAction),
    /// Ladders.
    Ladder(actions::ladder::LadderAction),
    /// Slopes.
    Slope(actions::slope::SlopeAction),
    /// A script slot (`{ do = "script", fn = "dash" }`, decision 0004).
    Script(KidScriptSlot),
}

/// Runs one named action on the kid `me`, in the file that owns it.
pub fn run_action(ctx: &mut Ctx, me: InstId, action: &KidAction) -> Result<Flow, SimError> {
    match action {
        KidAction::Common(a) => actions::common::run(ctx, me, a),
        KidAction::A1(a) => actions::a1::run(ctx, me, a),
        KidAction::A2(a) => actions::a2::run(ctx, me, a),
        KidAction::A3(a) => actions::a3::run(ctx, me, a),
        KidAction::A4(a) => actions::a4::run(ctx, me, a),
        KidAction::A5(a) => actions::a5::run(ctx, me, a),
        KidAction::B(a) => actions::b::run(ctx, me, a),
        KidAction::C(a) => actions::c::run(ctx, me, a),
        KidAction::Flip(a) => actions::flip::run(ctx, me, a),
        KidAction::Ice(a) => actions::ice::run(ctx, me, a),
        KidAction::Ladder(a) => actions::ladder::run(ctx, me, a),
        KidAction::Slope(a) => actions::slope::run(ctx, me, a),
        KidAction::Script(a) => run_script_slot(ctx, me, a, None),
    }
}

/// Runs a script slot on the kid `me` (decision 0004). `other` is the collision slot's argument.
/// The function lives in the current room profile's `[script] file`; `this` is bound to the kid.
/// A room request from the slot stops the rest of the event list, as a built-in's request does.
fn run_script_slot(
    ctx: &mut Ctx,
    me: InstId,
    slot: &KidScriptSlot,
    other: Option<InstId>,
) -> Result<Flow, SimError> {
    let Some(sid) = ctx.physics().script.file else {
        return Err(SimError::invariant(format!(
            "kid slot `{}` runs but the profile names no `[script] file`",
            slot.function
        )));
    };
    let before = ctx.w.room_requests;
    let flow = ctx.scripts.call_slot(ctx, sid, me, &slot.function, other)?;
    if flow.is_halt() {
        return Ok(flow);
    }
    if ctx.w.room_requests != before {
        return Ok(Flow::AbortTick);
    }
    Ok(Flow::Continue)
}

/// One named collision run in `events.collisions` (`{ with = "block", run = "block_standard" }`,
/// docs/architecture/sim/kid.md). Split by owner like [`KidAction`].
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(untagged)]
pub enum KidCollisionRun {
    /// `block_standard` and friends.
    Block(collisions::block::BlockRun),
    /// `platform_standard`.
    Platform(collisions::platform::PlatformRun),
    /// Kaenbyou engine runs.
    B(collisions::b::BRun),
    /// `kill`.
    Death(death::DeathRun),
    /// Slope runs.
    Slope(collisions::slope::SlopeRun),
    /// poronkusema `moving_block_por`.
    MovingBlock(collisions::moving_block::MovingBlockRun),
    /// A script collision slot (`{ do = "script", fn = "dash_touch" }`), called with `other`
    /// (decision 0004).
    Script(KidScriptSlot),
}

/// Runs one named collision run for the kid `me` against `other`, in the file that owns it.
pub fn run_collision(
    ctx: &mut Ctx,
    me: InstId,
    other: InstId,
    run: &KidCollisionRun,
) -> Result<Flow, SimError> {
    match run {
        KidCollisionRun::Block(r) => collisions::block::run(ctx, me, other, r),
        KidCollisionRun::Platform(r) => collisions::platform::run(ctx, me, other, r),
        KidCollisionRun::B(r) => collisions::b::run(ctx, me, other, r),
        KidCollisionRun::Death(r) => death::run(ctx, me, other, r),
        KidCollisionRun::Slope(r) => collisions::slope::run(ctx, me, other, r),
        KidCollisionRun::MovingBlock(r) => collisions::moving_block::run(ctx, me, other, r),
        KidCollisionRun::Script(s) => run_script_slot(ctx, me, s, Some(other)),
    }
}

/// Runs `list` on the kid in order; stops at the first flow that is not `Continue`.
fn run_list(ctx: &mut Ctx, me: InstId, list: &[KidAction]) -> Result<Flow, SimError> {
    for a in list {
        if let KidAction::Common(actions::common::CommonAction::StopIfFrozen) = a {
            if actions::common::stop_if_frozen(ctx, me)? {
                return Ok(Flow::Continue);
            }
            continue;
        }
        if let KidAction::Common(actions::common::CommonAction::StopIfFrozen2) = a {
            if actions::common::stop_if_frozen2(ctx, me)? {
                return Ok(Flow::Continue);
            }
            continue;
        }
        let flow = run_action(ctx, me, a)?;
        if flow != Flow::Continue {
            return Ok(flow);
        }
    }
    Ok(Flow::Continue)
}

/// Runs one event on a kid instance: the profile's action list for that event, through
/// [`run_action`]. Create, Room Start, Step and End Step are wired; keys, alarms, collisions and
/// the boundary are not wired yet.
pub fn on_event(ctx: &mut Ctx, me: InstId, ev: &EventKind) -> Result<Flow, SimError> {
    let phys = ctx.physics();
    let e = &phys.events;
    if let EventKind::Collision { with, other } = ev {
        // Every row of the one handler class the collision phase picked for this pair (C8,
        // R12b), in row order: several rows with one class are one GM event's actions.
        for row in e.collisions.iter().filter(|c| c.with == *with) {
            let flow = run_collision(ctx, me, *other, &row.run)?;
            if flow != Flow::Continue {
                return Ok(flow);
            }
        }
        return Ok(Flow::Continue);
    }
    if let Some(flow) = boundary::on_event(ctx, me, ev)? {
        return Ok(flow);
    }
    let list = match ev {
        EventKind::Alarm(n) => {
            for row in e.alarms.iter().filter(|a| a.n == *n) {
                let flow = run_list(ctx, me, &row.run)?;
                if flow != Flow::Continue {
                    return Ok(flow);
                }
            }
            return Ok(Flow::Continue);
        }
        EventKind::KeyHeld(a) | EventKind::KeyPress(a) | EventKind::KeyRelease(a) => {
            let on = match ev {
                EventKind::KeyHeld(_) => KeyOn::Held,
                EventKind::KeyPress(_) => KeyOn::Press,
                _ => KeyOn::Release,
            };
            for row in e.keys.iter().filter(|k| k.action == *a && k.on == on) {
                let flow = run_list(ctx, me, &row.run)?;
                if flow != Flow::Continue {
                    return Ok(flow);
                }
            }
            return Ok(Flow::Continue);
        }
        EventKind::Create => &e.create,
        EventKind::RoomStart => &e.room_start,
        EventKind::Step => &e.step,
        EventKind::EndStep => &e.end_step,
        _ => return Ok(Flow::Continue),
    };
    let flow = run_list(ctx, me, list)?;
    if flow == Flow::Continue && matches!(ev, EventKind::Step) {
        // The original's autorun action is the Step's fifth action, after movement, nudge and
        // vines (#1792, A2-101); running it after the whole list keeps that order without adding
        // an action to every profile's event list.
        actions::common::apply_autorun(ctx, me)?;
    }
    Ok(flow)
}

/// What a kid kind with this profile handles.
pub fn event_set(p: &PhysicsProfile) -> EventSet {
    EventSet {
        step: !p.events.step.is_empty(),
        end_step: !p.events.end_step.is_empty() || p.events.boundary == BoundaryModel::EndStepOrigin,
        outside_room: p.events.boundary == BoundaryModel::OutsideRoomKill,
        intersect_boundary: matches!(
            p.events.boundary,
            BoundaryModel::IntersectOrigin | BoundaryModel::IntersectOriginFixed
        ),
        room_start: !p.events.room_start.is_empty(),
        alarms: p.events.alarms.iter().fold(0, |m, a| m | (1u16 << a.n.min(11))),
        key_held: key_bits(p, KeyOn::Held),
        key_press: key_bits(p, KeyOn::Press),
        key_release: key_bits(p, KeyOn::Release),
        collisions: p
            .events
            .collisions
            .iter()
            .map(|c| c.with)
            .fold(SmallVec::new(), |mut v, c| {
                if !v.contains(&c) {
                    v.push(c);
                }
                v
            }),
        ..EventSet::default()
    }
}

/// The bits of the actions with a key row on `on`.
fn key_bits(p: &PhysicsProfile, on: KeyOn) -> u32 {
    p.events
        .keys
        .iter()
        .filter(|k| k.on == on)
        .fold(0, |m, k| m | k.action.bit())
}
