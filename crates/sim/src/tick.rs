//! The tick pipeline (docs/ARCHITECTURE.md).
//!
//! One function per row of the table in docs/ARCHITECTURE.md (`events::run_phase_with`). Phase placement
//! that the spec marks Inferred or UNKNOWN is a `TickRules` field, never an `if` in built-ins.
//!
//! CLONE_SPEC tick loop, Confirmed (recorder) order (traces/rely-the-needle-4-2/t-evo-1.csv):
//! `xprevious`/`yprevious` at tick start, Begin Step, timeline moments, Alarm, Keyboard, Step,
//! motion, End of Path, Outside Room, Intersect Boundary, Collision, End Step, Draw, then the
//! animation update with Animation End; then the destroy sweep and the room change.
//!
//! [`Hooks`] holds the calls into the other modules, so the pipeline runs with test
//! stand-ins (the `Probe` built-in) before they merge; [`Hooks::ENGINE`] is the real set.

use crate::collide::{bbox, overlap, resolve};
use crate::def::{GameDef, IRect};
use crate::error::SimError;
use crate::events::{self, Phase};
use crate::input::InputFrame;
use crate::motion::{self, MotionEvents};
use crate::num::Real;
use crate::room::{self, RoomRequest};
use crate::rules::rng::StreamLayout;
use crate::rules::tick::{
    AnimSlot, BoundarySlot, ClockPolicy, DirectLatch, PrevCapture, TickRules, TimelineSlot, TimingRules,
};
use crate::sound;
use crate::stripped;
use crate::timing::{self, Split};
use crate::view;
use crate::world::{Ctx, Flow, InstId, World};

/// A collision event run inside [`Hooks::solid_resolve`].
pub type EventRun<'r> = &'r mut dyn FnMut(&mut Ctx) -> Flow;

/// The pipeline's calls into other WPs' modules, as plain function pointers.
#[derive(Clone, Copy, Debug)]
pub struct Hooks {
    /// `xprevious = x; yprevious = y` (`Motion::capture_previous`).
    pub capture_previous: fn(&mut Ctx, InstId) -> Result<(), SimError>,
    /// Automatic motion of one instance (`motion::apply_auto_motion`).
    pub auto_motion: fn(&mut Ctx, InstId) -> Result<MotionEvents, SimError>,
    /// The instance's box at its position, room space, inclusive (`bbox::instance_box`);
    /// `None` without a mask.
    pub bbox: fn(&Ctx, InstId) -> Result<Option<IRect>, SimError>,
    /// Whether two instances overlap at their positions (`overlap::overlaps`).
    pub overlaps: fn(&Ctx, InstId, InstId) -> Result<bool, SimError>,
    /// True when `overlaps` is the engine's test (or answers like it): two instances overlap
    /// only when their collision boxes (`bbox::instance_box`) intersect. The collision phase
    /// then gathers pairs through the broadphase grid (#781); false makes it scan every
    /// instance, for stand-in overlap tests and as the reference the differential test compares
    /// against.
    pub broadphase: bool,
    /// The solid put-back around one collision event (`resolve::solid_resolve`).
    pub solid_resolve: fn(&mut Ctx, InstId, InstId, EventRun) -> Result<Flow, SimError>,
    /// View follow, once per tick before the Draw slot (`view::follow_update`, R19).
    pub view_follow: fn(&mut Ctx) -> Result<(), SimError>,
    /// The room change sequence (`room::perform_change`).
    pub room_change: fn(&mut Ctx, RoomRequest) -> Result<(), SimError>,
    /// Sound expiry, once per tick at row 16 (`sound::tick`).
    pub sound_tick: fn(&mut Ctx),
    /// Timing triggers at row 16 (`timing::evaluate`).
    pub timing: fn(&mut World, &GameDef) -> Result<Vec<Split>, SimError>,
}

fn engine_capture_previous(ctx: &mut Ctx, id: InstId) -> Result<(), SimError> {
    if let Some(inst) = ctx.w.get_mut(id) {
        inst.m.capture_previous();
    }
    Ok(())
}

fn engine_auto_motion(ctx: &mut Ctx, id: InstId) -> Result<MotionEvents, SimError> {
    let def = ctx.def;
    let rules = &ctx.rules.motion;
    match ctx.w.get_mut(id) {
        Some(inst) => motion::apply_auto_motion(&mut inst.m, inst.path.as_mut(), def, rules),
        None => Ok(MotionEvents::default()),
    }
}

fn engine_bbox(ctx: &Ctx, id: InstId) -> Result<Option<IRect>, SimError> {
    let Some(inst) = ctx.w.get(id) else {
        return Ok(None);
    };
    let at = (inst.m.x(), inst.m.y());
    Ok(bbox::instance_box(ctx.def, inst, at, &ctx.rules.collide)?.map(|p| p.bbox))
}

fn engine_overlaps(ctx: &Ctx, a: InstId, b: InstId) -> Result<bool, SimError> {
    let (Some(ia), Some(ib)) = (ctx.w.get(a), ctx.w.get(b)) else {
        return Ok(false);
    };
    let rules = &ctx.rules.collide;
    let pa = bbox::instance_box(ctx.def, ia, (ia.m.x(), ia.m.y()), rules)?;
    let pb = bbox::instance_box(ctx.def, ib, (ib.m.x(), ib.m.y()), rules)?;
    match (pa, pb) {
        (Some(pa), Some(pb)) => overlap::overlaps(&pa, &pb),
        _ => Ok(false),
    }
}

fn engine_solid_resolve(ctx: &mut Ctx, a: InstId, b: InstId, run: EventRun) -> Result<Flow, SimError> {
    resolve::solid_resolve(ctx, a, b, |c| run(c))
}

impl Hooks {
    /// The real modules.
    pub const ENGINE: Hooks = Hooks {
        capture_previous: engine_capture_previous,
        auto_motion: engine_auto_motion,
        bbox: engine_bbox,
        overlaps: engine_overlaps,
        broadphase: true,
        solid_resolve: engine_solid_resolve,
        view_follow: view::follow_update,
        room_change: room::perform_change,
        sound_tick: sound::tick,
        timing: timing::evaluate,
    };
}

/// Runs one tick (rows 0-16) and returns the splits it recorded; the test entry point behind
/// [`Hooks`]. An error halts the sim. When a phase returns `Flow::Halt` (the world is already
/// `Halted`), the tick stops there: no sweep, no room change, no `tick += 1`. Uses
/// [`Hooks::ENGINE`]; see [`run_tick_with`].
#[cfg_attr(
    not(any(test, feature = "test_support")),
    allow(dead_code, reason = "reached only through test_support")
)]
pub fn run_tick(ctx: &mut Ctx, input: InputFrame) -> Result<Vec<Split>, SimError> {
    run_tick_with(ctx, input, &Hooks::ENGINE)
}

/// [`run_tick`] with explicit hooks.
///
/// A room request applies `TickRules::room_request` (R8): under `AbortTick` the rest of rows
/// 2-13 is skipped and the tick goes on at row 14. Row 15 resets `room_tick` to 0 after a room
/// change; otherwise row 16 counts it up.
#[cfg_attr(
    not(any(test, feature = "test_support")),
    allow(dead_code, reason = "reached only through test_support")
)]
pub fn run_tick_with(ctx: &mut Ctx, input: InputFrame, hooks: &Hooks) -> Result<Vec<Split>, SimError> {
    debug_assert!(
        ctx.rules.tick.timing.all_ticks(),
        "the sim advances timed systems in ticks only (TimingRules)"
    );
    if run_rows(ctx, input, hooks).is_none() {
        return Ok(Vec::new());
    }
    finish_tick(ctx, hooks)
}

/// Rows 0-14 of a tick. `None` when the sim halted (no sweep, no room change). Follow with
/// [`finish_tick`]; between the two, `World::pending` still holds a room request, and the world
/// is what the original's recorder samples on the tick of a room change (the old room's
/// instances; #450).
pub fn run_rows(ctx: &mut Ctx, input: InputFrame, hooks: &Hooks) -> Option<()> {
    let rules = &ctx.rules.tick;
    // Row 0: the region step (ranked timer freeze, dialogue presses; #34), then the input.
    ctx.w.room_requests = 0;
    // Backgrounds scroll once per tick (ROOM-095), before the event phases, so the room's first
    // frame after entry is still at its file offset. The phase and fraction keeping are OPEN
    // (ROOM-121); this keeps full precision.
    crate::background::scroll(&mut ctx.w.backgrounds);
    ctx.scripts.begin_tick();
    // A script-bound action takes its bits from its key from this tick on (`input.bind`, #1954).
    let input = ctx.w.input_bindings.apply(input);
    let input = stripped::begin_tick(ctx.w, ctx.def, input);
    ctx.w
        .input
        .latch_with(input, rules.direct_latch == DirectLatch::Latch);
    // Rows 1-13; `None` from `rows` means the sim halted.
    rows(ctx, hooks)?;
    // Row 14.
    ctx.w.sweep();
    Some(())
}

/// Rows 15-16 of a tick, after [`run_rows`] returned `Some`.
pub fn finish_tick(ctx: &mut Ctx, hooks: &Hooks) -> Result<Vec<Split>, SimError> {
    // Row 15.
    let changed = match ctx.w.pending.take() {
        Some(req) => {
            (hooks.room_change)(ctx, req)?;
            ctx.w.room_tick = 0;
            true
        }
        None => false,
    };
    ctx.w.room_requests = 0;
    ctx.scripts.begin_tick();
    // Row 16.
    (hooks.sound_tick)(ctx);
    ctx.w.tick = ctx
        .w
        .tick
        .checked_add(1)
        .ok_or_else(|| SimError::overflow("tick"))?;
    if !changed {
        ctx.w.room_tick = ctx
            .w
            .room_tick
            .checked_add(1)
            .ok_or_else(|| SimError::overflow("room_tick"))?;
    }
    ctx.w.flush_grid(ctx.def, &ctx.rules.collide)?;
    (hooks.timing)(ctx.w, ctx.def)
}

/// Rows 1-13. `Some(())` when the tick goes on to row 14 (normally or after a room request),
/// `None` when the sim halted.
fn rows(ctx: &mut Ctx, hooks: &Hooks) -> Option<()> {
    let rules = &ctx.rules.tick;
    let plan = phase_plan(rules.prev_capture, rules.boundary_slot, &rules.timing);
    for phase in plan {
        if phase == Phase::Draw
            && let Err(e) = (hooks.view_follow)(ctx)
        {
            ctx.halt(e);
            return None;
        }
        match events::run_phase_with(ctx, phase, hooks) {
            Flow::Continue => {}
            Flow::AbortTick => return Some(()),
            Flow::Halt => return None,
        }
        if phase == Phase::EndStep
            && let Err(e) = particle_update(ctx)
        {
            ctx.halt(e);
            return None;
        }
    }
    Some(())
}

/// R30: the one phase plan for rows 1-13 (decision 0005, "One scheduler").
///
/// Every timed system advances exactly once per tick. `TimingRules` decides where the timeline
/// and animation phases sit and declares their unit; paths advance inside [`Phase::Motion`] and
/// alarms have their own phase. The non-timer phases keep their recorded slots (`prev_capture`,
/// `boundary_slot`).
fn phase_plan(prev: PrevCapture, boundary: BoundarySlot, timing: &TimingRules) -> Vec<Phase> {
    let mut plan: Vec<Phase> = Vec::with_capacity(14);
    if prev == PrevCapture::TickStart {
        plan.push(Phase::CapturePrevious);
    }
    plan.push(Phase::BeginStep);
    if timing.timeline_slot == TimelineSlot::AfterBeginStep {
        plan.push(Phase::Timelines);
    }
    plan.extend([
        Phase::Alarms,
        Phase::Keyboard,
        Phase::Mouse,
        Phase::Step,
        Phase::Motion,
    ]);
    if timing.anim_slot == AnimSlot::AfterMotion {
        plan.push(Phase::Animation);
    }
    if boundary == BoundarySlot::AfterMotion {
        plan.push(Phase::Boundary);
    }
    plan.push(Phase::Collision);
    if boundary == BoundarySlot::AfterCollision {
        plan.push(Phase::Boundary);
    }
    plan.extend([Phase::EndStep, Phase::Draw]);
    if timing.anim_slot == AnimSlot::AfterDraw {
        plan.push(Phase::Animation);
    }
    plan
}

/// Row 11b: the particle update, once per tick after End Step and before Draw (CLONE_SPEC
/// numbers, Confirmed (recorder), "Particle draw rules" 1; N10). Only with
/// `NumRules::particles_draw_rng` (on in engine_rev 0). A tick that a room request ended at an earlier row skips it
/// with End Step and Draw, and live particles do not age that tick (Confirmed (recorder),
/// CLONE_SPEC "Particle draw rules" item 9, research#181).
///
/// The draws come from the `effects` stream under [`StreamLayout::Split`] (`standard`) and from
/// `rng` under [`StreamLayout::Shared`] (`gm8`), so a particle burst cannot shift a gameplay
/// decision in `standard`.
fn particle_update(ctx: &mut Ctx) -> Result<(), SimError> {
    if !ctx.rules.num.particles_draw_rng {
        return Ok(());
    }
    let World {
        particles,
        rng,
        streams,
        ..
    } = &mut *ctx.w;
    let source = match streams.layout {
        StreamLayout::Shared => rng,
        StreamLayout::Split => &mut streams.effects,
    };
    particles.update(source)
}

/// One second on the run's clock, in ticks (R30, decision 0005).
///
/// Under [`ClockPolicy::Fixed`] (`standard`) it is the package's
/// [`GameDef::tick_rate`](crate::def::GameDef::tick_rate). Under the legacy [`ClockPolicy::RoomSpeed`]
/// (`gm8`, the default for every current package) it is `World::room_speed`: the room file's
/// speed on entry and the tick rate after the world's Room Start (R14). The play timer and
/// `time_limit` re-arm with this value; no other sim system needs a second.
pub fn second_ticks(def: &GameDef, rules: &TickRules, w: &World) -> Real {
    match rules.timing.clock {
        ClockPolicy::Fixed => Real::new(f64::from(def.tick_rate)),
        ClockPolicy::RoomSpeed => w.room_speed,
    }
}

/// GML `fps` (R28, Design): the game's tick rate, never a measured frame rate; 0 during the
/// warm-up `TickRules::fps_zero_ticks` (the recorder's first 51 frames; see [`fps_reads_zero`]).
#[cfg_attr(
    not(any(test, feature = "test_support")),
    allow(dead_code, reason = "reached only through test_support")
)]
pub fn real_time_fps(def: &GameDef, rules: &TickRules, w: &World) -> Real {
    if fps_reads_zero(rules, w) {
        Real::new(0.0)
    } else {
        Real::new(f64::from(def.tick_rate))
    }
}

/// GML `current_time` and other millisecond clocks (R28, Design): `tick * 1000 / tick_rate`,
/// rounded down, from the run's tick count, never a clock.
#[cfg_attr(
    not(any(test, feature = "test_support")),
    allow(dead_code, reason = "reached only through test_support")
)]
pub fn real_time_ms(w: &World, def: &GameDef) -> Result<Real, SimError> {
    let rate = u64::from(def.tick_rate);
    let ms = w
        .tick
        .checked_mul(1000)
        .and_then(|t| t.checked_div(rate))
        .ok_or_else(|| SimError::overflow("current_time"))?;
    // Exact below 2^53 ms (285,000 years of ticks).
    Ok(Real::new(ms as f64))
}

/// Whether GML `fps` reads 0 on this tick: `World::tick` (the ticks run before this one) is
/// below `TickRules::fps_zero_ticks`. Always false in normal play (the default 0).
pub fn fps_reads_zero(rules: &TickRules, w: &World) -> bool {
    w.tick < rules.fps_zero_ticks
}
