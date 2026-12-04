//! Kid actions specific to Xia engine (kid/xia.md: `vine_probe`, the vines, the suicide press, the
//! slide block and slope Step rows; docs/ARCHITECTURE.md).

use serde::Deserialize;

use super::common::{down, state, state_mut, vine_distances};
use crate::builtins::block::slide_of;
use crate::collide::move_contact_solid;
use crate::collide::query::{Target, instance_place, place_free, place_meeting};
use crate::def::{Builtin, ClassMask};
use crate::error::SimError;
use crate::input::Action;
use crate::kid::api::{KillCause, kill};
use crate::num::{Real, gm_eq, gm_ge, gm_gt, gm_le, gm_lt, gm_ne};
use crate::rules::NumRules;
use crate::world::{Ctx, Flow, InstId};

/// A slope kind carries `slope` (rising right) or `slope_mirror` (rising left); the original's
/// `objSlope` parent test matches both.
const SLOPES: ClassMask = ClassMask(ClassMask::SLOPE.0 | ClassMask::SLOPE_MIRROR.0);

/// The actions this file implements, by their `physics.toml` names (snake case). Part of
/// `kid::KidAction`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CAction {
    /// Step 3-4: `onVineL` / `onVineR`: the distance to the nearest left or right vine is at most
    /// 1 and the kid is free 1 px in the gravity direction. Computed before the jump code; the
    /// `vines` action (step 12) reads them.
    VineProbe,
    /// Step 8 (C-045): `instance_place(x, y + grav, objSlideBlock)`: the block 1 px below in the
    /// gravity direction adds its `slide` (the slide block's own `h`) to `hspeed`, once, unclamped.
    SlideBlock,
    /// Step 10: the Suicide key pressed (not held) runs `killPlayer`, when not frozen.
    SuicidePress,
    /// Key C pressed (kid/xia.md "Key C pressed"): the kid moves to the top-left of the
    /// `kid_start` marker (17 px left of and 23 px above the normal spawn). Speeds, `djump` and
    /// the room are unchanged; frozen does not gate it. Nothing without a marker in the room.
    /// Listed under `events.keys` for the client action `extra1`.
    TeleportToStart,
    /// Step 13 (C-050): the slopes, when an `objSlope` exists and `hspeed` is not 0. Falling onto a
    /// slope snaps and sets `djump`; otherwise a kid standing on something may step down or up;
    /// both move `x`/`y` directly, set `hspeed` 0 and then set `xprevious`/`yprevious`.
    SlopeC,
}

/// Runs one action on the kid `me`. `kid::run_action` routes here.
pub fn run(ctx: &mut Ctx, me: InstId, action: &CAction) -> Result<Flow, SimError> {
    match action {
        CAction::VineProbe => {
            vine_probe(ctx, me)?;
            Ok(Flow::Continue)
        }
        CAction::SlideBlock => {
            slide_block(ctx, me)?;
            Ok(Flow::Continue)
        }
        CAction::SuicidePress => suicide_press(ctx, me),
        CAction::TeleportToStart => {
            teleport_to_start(ctx, me)?;
            Ok(Flow::Continue)
        }
        CAction::SlopeC => {
            slope_c(ctx, me)?;
            Ok(Flow::Continue)
        }
    }
}

fn teleport_to_start(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let marker = ctx
        .w
        .iter_alive()
        .filter(|i| ctx.def.kind(i.kind).is_some_and(|k| k.base == Builtin::KidStart))
        .map(|i| (i.m.x(), i.m.y()))
        .next();
    let Some((x, y)) = marker else { return Ok(()) };
    if let Some(i) = ctx.w.get_mut(me) {
        i.m.set_x(x)?;
        i.m.set_y(y)?;
    }
    Ok(())
}

fn vine_probe(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let n = &ctx.rules.num;
    let s = state(ctx, me)?;
    let Some(i) = ctx.w.get(me) else { return Ok(()) };
    let (x, y) = (i.m.x(), i.m.y());
    let (dr, dl) = vine_distances(ctx, me)?;
    let free = place_free(ctx, me, x, y + Real::new(f64::from(down(&s))))?;
    let (left, right) = (free && gm_le(dl, Real::ONE, n), free && gm_le(dr, Real::ONE, n));
    let ext = &mut state_mut(ctx, me)?.ext;
    ext.on_vine_l = left;
    ext.on_vine_r = right;
    Ok(())
}

fn suicide_press(ctx: &mut Ctx, me: InstId) -> Result<Flow, SimError> {
    let s = state(ctx, me)?;
    if s.frozen || ctx.w.engine.kid.frozen || !ctx.w.input.pressed(Action::Suicide) {
        return Ok(Flow::Continue);
    }
    kill(ctx, me, KillCause::Suicide)
}

/// Step 8, `slide_block` (C-045): the block 1 px below in the gravity direction adds its `slide`
/// to `hspeed`. Unlike the slip walk, the gravity direction is the instance's, and the check runs
/// even while frozen and at rest (the original has it outside the frozen test).
fn slide_block(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let s = state(ctx, me)?;
    let Some(i) = ctx.w.get(me) else { return Ok(()) };
    let (x, y) = (i.m.x(), i.m.y());
    let below = y + Real::new(f64::from(down(&s)));
    let Some(block) = instance_place(ctx, me, x, below, Target::Class(ClassMask::BLOCK))? else {
        return Ok(());
    };
    let slide = slide_of(ctx.w, block);
    if let Some(i) = ctx.w.get_mut(me) {
        i.m.set_hspeed(i.m.hspeed() + slide)?;
    }
    Ok(())
}

/// Step 13, `slope_c` (C-050). The outer test is `instance_exists(objSlope) && hspeed != 0`;
/// `notOnBlock` is the original's C-041 `place_free(x, y + grav)`.
fn slope_c(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let n = ctx.rules.num.clone();
    let s = state(ctx, me)?;
    let Some(i) = ctx.w.get(me) else { return Ok(()) };
    let (x, y, hs, vs, gravity) = (i.m.x(), i.m.y(), i.m.hspeed(), i.m.vspeed(), i.m.gravity());
    if ctx.w.count_of(SLOPES) == 0 || gm_eq(hs, Real::ZERO, &n) {
        return Ok(());
    }
    let down = Real::new(f64::from(down(&s)));
    let not_on_block = place_free(ctx, me, x, y + down)?;
    // 1. Falling onto a slope: a slope at the position after the horizontal move and gravity,
    //    moving with gravity and not standing on a block.
    let falling = place_meeting(ctx, me, x + hs, y + vs + gravity, Target::Class(SLOPES))?
        && gm_gt((vs + gravity) * down, Real::ZERO, &n)
        && not_on_block;
    if falling {
        fall_onto(ctx, me, x, y, hs, vs)?;
    } else if !not_on_block {
        // 2. Moving down a slope, when standing on something.
        step_down(ctx, me, x, y, hs, down, &n)?;
    }
    // 3. Moving up a slope, also after the branch above (the original's separate `if`).
    let Some(i) = ctx.w.get(me) else { return Ok(()) };
    let (x, y, hs) = (i.m.x(), i.m.y(), i.m.hspeed());
    if place_meeting(ctx, me, x + hs, y, Target::Class(SLOPES))? {
        step_up(ctx, me, x, y, hs, down, &n)?;
    }
    // 4. `xprevious`/`yprevious` for the solid collisions of the End Step.
    let Some(i) = ctx.w.get(me) else { return Ok(()) };
    let (x, y) = (i.m.x(), i.m.y());
    let i = ctx.w.get_mut(me).ok_or_else(missing)?;
    i.m.set_xprevious(x)?;
    i.m.set_yprevious(y)?;
    Ok(())
}

fn missing() -> SimError {
    SimError::invariant("slope_c: kid vanished")
}

/// C-050.1. Saves the position, pre-applies gravity and the horizontal move, contacts solids when
/// the vertical move would overlap one, and keeps the result only when the kid ends 1 px above a
/// solid and free; otherwise restores everything.
fn fall_onto(ctx: &mut Ctx, me: InstId, x: Real, y: Real, hs: Real, vs: Real) -> Result<(), SimError> {
    let n = ctx.rules.num.clone();
    let s = state(ctx, me)?;
    let Some(i) = ctx.w.get(me) else { return Ok(()) };
    let (gravity, down) = (i.m.gravity(), Real::new(f64::from(down(&s))));
    let i = ctx.w.get_mut(me).ok_or_else(missing)?;
    i.m.set_vspeed(vs + gravity)?;
    i.m.set_x(x + hs)?;
    i.m.set_hspeed(Real::ZERO)?;
    let v = vs + gravity;
    if !place_free(ctx, me, x + hs, y + v)? {
        let dir = if gm_gt(down, Real::ZERO, &n) {
            Real::new(270.0)
        } else {
            Real::new(90.0)
        };
        move_contact_solid(ctx, me, dir, Real::new(v.get().abs()))?;
        let i = ctx.w.get_mut(me).ok_or_else(missing)?;
        i.m.set_vspeed(Real::ZERO)?;
    }
    let i = ctx.w.get(me).ok_or_else(missing)?;
    let (cx, cy, cv) = (i.m.x(), i.m.y(), i.m.vspeed());
    let ny = cy + cv;
    let i = ctx.w.get_mut(me).ok_or_else(missing)?;
    i.m.set_y(ny)?;
    let snapped = !place_free(ctx, me, cx, ny + down)? && place_free(ctx, me, cx, ny)?;
    if snapped {
        state_mut(ctx, me)?.djump = true;
    } else {
        let i = ctx.w.get_mut(me).ok_or_else(missing)?;
        i.m.set_x(x)?;
        i.m.set_y(y)?;
        i.m.set_hspeed(hs)?;
        i.m.set_vspeed(vs)?;
    }
    Ok(())
}

/// C-050.2. Steps down by at most `floor(move_limit * hTest / hspeed)` pixels for a horizontal
/// try of `hTest`, shrinking the try by 1 px toward 0 when the drop is blocked.
fn step_down(
    ctx: &mut Ctx,
    me: InstId,
    x: Real,
    y: Real,
    hs: Real,
    down: Real,
    n: &NumRules,
) -> Result<(), SimError> {
    let on_slope = place_meeting(ctx, me, x, y + down, Target::Class(SLOPES))?;
    let move_limit = Real::new(hs.get().abs());
    let mut h_test = hs;
    let mut go = true;
    while go {
        let mut y_slope = Real::ZERO;
        loop {
            let (px, py) = (x + h_test, y - y_slope + down);
            let slope = place_meeting(ctx, me, px, py, Target::Class(SLOPES))?;
            let block = place_meeting(ctx, me, px, py, Target::Class(ClassMask::BLOCK))?;
            let drop = Real::new((move_limit * (h_test / hs)).get().floor());
            let more = (!slope || (on_slope && !block)) && gm_gt(y_slope * down, -drop, n);
            if !more {
                break;
            }
            y_slope -= down;
        }
        let (px, py) = (x + h_test, y - y_slope + down);
        let slope = place_meeting(ctx, me, px, py, Target::Class(SLOPES))?;
        let block = place_meeting(ctx, me, px, py, Target::Class(ClassMask::BLOCK))?;
        if slope || (on_slope && block) {
            let free_above =
                !place_meeting(ctx, me, x + h_test, y - y_slope, Target::Class(ClassMask::BLOCK))?;
            if gm_ne(y_slope, Real::ZERO, n) && free_above {
                let i = ctx.w.get_mut(me).ok_or_else(missing)?;
                i.m.set_y(y - y_slope)?;
                i.m.set_x(x + h_test)?;
                i.m.set_hspeed(Real::ZERO)?;
                go = false;
            } else {
                shrink(&mut h_test, &mut go, n);
            }
        } else {
            go = false;
        }
    }
    Ok(())
}

/// C-050.3. Steps up by at most `floor(move_limit * hTest / hspeed)` pixels when the spot above
/// the horizontal try is free, shrinking the try by 1 px toward 0 otherwise.
fn step_up(
    ctx: &mut Ctx,
    me: InstId,
    x: Real,
    y: Real,
    hs: Real,
    down: Real,
    n: &NumRules,
) -> Result<(), SimError> {
    let move_limit = Real::new(hs.get().abs());
    let mut h_test = hs;
    let mut go = true;
    while go {
        let mut y_slope = Real::ZERO;
        loop {
            let hit = place_meeting(ctx, me, x + h_test, y - y_slope, Target::Class(SLOPES))?;
            let climb = Real::new((move_limit * (h_test / hs)).get().floor());
            if !(hit && gm_lt(y_slope * down, climb, n)) {
                break;
            }
            y_slope += down;
        }
        if place_free(ctx, me, x + h_test, y - y_slope)? {
            let i = ctx.w.get_mut(me).ok_or_else(missing)?;
            i.m.set_y(y - y_slope)?;
            i.m.set_x(x + h_test)?;
            i.m.set_hspeed(Real::ZERO)?;
            go = false;
        } else {
            shrink(&mut h_test, &mut go, n);
        }
    }
    Ok(())
}

/// One 1 px step of `hTest` toward 0; `go` clears when it reaches 0.
fn shrink(h_test: &mut Real, go: &mut bool, n: &NumRules) {
    if gm_gt(*h_test, Real::ZERO, n) {
        *h_test -= Real::ONE;
        if gm_le(*h_test, Real::ZERO, n) {
            *go = false;
        }
    } else if gm_lt(*h_test, Real::ZERO, n) {
        *h_test += Real::ONE;
        if gm_ge(*h_test, Real::ZERO, n) {
            *go = false;
        }
    } else {
        *go = false;
    }
}

/// Step 12, vines (`vine.model = "distance_sym_early"`), from the flags `vine_probe` left:
/// `xScale` is -1 on a right vine (which wins when both are set), else 1; `vspeed = 2 * grav`
/// overrides the jump code; sliding sprite, `image_speed` 0.5. A Right press on a left vine or a
/// Left press on a right vine then kicks (Jump held, a direct read: `hspeed` +-15, `vspeed = -9 *
/// grav`, jump sprite) or lets go (`hspeed` +-3, fall sprite).
pub(crate) fn vines(ctx: &mut Ctx, me: InstId) -> Result<(), SimError> {
    let def = ctx.def;
    let p = ctx.physics();
    let s = state(ctx, me)?;
    let (on_l, on_r) = (s.ext.on_vine_l, s.ext.on_vine_r);
    if !on_l && !on_r {
        return Ok(());
    }
    let sign = Real::new(f64::from(down(&s)));
    let input = &mut ctx.w.input;
    let kick = (on_l && input.pressed(Action::Right)) || (on_r && input.pressed(Action::Left));
    let jump_held = input.direct(Action::Jump);
    let facing: i8 = if on_r { -1 } else { 1 };
    state_mut(ctx, me)?.facing = facing;
    let (kick_h, kick_v) = (p.vine.kick[0], p.vine.kick[1]);
    let drop = p.vine.drop;
    let Some(i) = ctx.w.get_mut(me) else { return Ok(()) };
    i.img.set_xscale(Real::new(f64::from(facing)))?;
    i.m.set_vspeed(p.vine.slide * sign)?;
    super::common::set_sprite(def, &mut i.img, p.sprites.sliding);
    i.img.set_speed(p.numbers.image_speed_run)?;
    if kick {
        let dir = if on_r { -Real::ONE } else { Real::ONE };
        if jump_held {
            i.m.set_hspeed(dir * kick_h)?;
            // `kick[1]` is the unflipped -9; the original writes -9 * grav.
            i.m.set_vspeed(kick_v * sign)?;
            super::common::set_sprite(def, &mut i.img, p.sprites.jump);
            super::common::play_sound(ctx, p.sounds.vine_kick)?;
        } else {
            i.m.set_hspeed(dir * drop)?;
            super::common::set_sprite(def, &mut i.img, p.sprites.fall);
        }
    }
    Ok(())
}
