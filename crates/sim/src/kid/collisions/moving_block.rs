//! The poronkusema `moving_block_por` collision run (docs/ARCHITECTURE.md, tier 3).
//! Spec: kid/yuutu.md poronkusema, "Collision with movingBlock" (64 x 64, a non-solid child
//! of block; the game places none, so every reading below is from the event code only).

use serde::Deserialize;

use crate::builtins::moving_platform::yspeed_of;
use crate::collide::query::{Target, instance_place, place_meeting};
use crate::def::{ClassMask, GameDef, KindId};
use crate::error::SimError;
use crate::kid::api::{refresh_air_jump, set_on_platform};
use crate::num::{Real, gm_ge, gm_le};
use crate::world::{Ctx, Flow, InstId};

/// The collision runs this file implements, by their `physics.toml` names (snake case). Part
/// of `kid::KidCollisionRun`.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MovingBlockRun {
    /// Poronkusema, Collision with movingBlock, as three independent tests (not an `else`
    /// chain), in this order:
    /// - ride from above: the kid's mask at `y + vspeed + 2` meets the class, `vspeed -
    ///   other.yspeed >= 0` and `yprevious <= other.yprevious - 8`: `y = other.y - 9`, `vspeed`
    ///   the block's, `onPlatform` and `djump` set;
    /// - bump from below: the mask at `y + vspeed - other.vspeed` meets the class, and the kid's
    ///   `yprevious >= other.yprevious + other.sprite_height + 10`: `y = other.y + height + 12` and
    ///   `vspeed` the block's when that is 0 or more, else 0;
    /// - pushed out sideways: `c = instance_place(x, y, movingBlock)`, then, while the kid still
    ///   meets `c`, `x = c.x - 6` when `x <= c.x + c.sprite_width / 2`, and `x = c.x +
    ///   c.sprite_width + 5` when the re-tested `x >= c.x + c.sprite_width / 2`. Both comparisons
    ///   include equality.
    ///
    /// `other.yspeed` is the block's hand-applied speed, 0 for a kind without one.
    MovingBlockPor,
}

/// Runs one collision run for the kid `me` against `other`. `kid::run_collision` routes here.
pub fn run(ctx: &mut Ctx, me: InstId, other: InstId, run: &MovingBlockRun) -> Result<Flow, SimError> {
    match run {
        MovingBlockRun::MovingBlockPor => moving_block_por(ctx, me, other)?,
    }
    Ok(Flow::Continue)
}

/// A kind's sprite size, or 64 x 64 when it has none (movingBlock is 64 x 64).
fn sprite_size(def: &GameDef, kind: KindId) -> (Real, Real) {
    let (w, h) = def
        .kind(kind)
        .and_then(|k| k.sprite)
        .and_then(|s| s.index())
        .and_then(|i| def.sprites.get(i))
        .map_or((64, 64), |s| (s.size.0, s.size.1));
    (Real::new(f64::from(w)), Real::new(f64::from(h)))
}

fn moving_block_por(ctx: &mut Ctx, me: InstId, other: InstId) -> Result<(), SimError> {
    let def = ctx.def;
    let n = &ctx.rules.num;
    let missing = || SimError::invariant("moving_block_por: kid or block vanished");
    let class = Target::Class(ClassMask::MOVING_BLOCK);
    let (oy, ovs, oyp, yspeed, okind) = {
        let o = ctx.w.get(other).ok_or_else(missing)?;
        (
            o.m.y(),
            o.m.vspeed(),
            o.m.yprevious(),
            yspeed_of(ctx.w, other),
            o.kind,
        )
    };
    let (_, oh) = sprite_size(def, okind);

    // Ride from above.
    let (kx, ky, kvs, kyp) = {
        let k = ctx.w.get(me).ok_or_else(missing)?;
        (k.m.x(), k.m.y(), k.m.vspeed(), k.m.yprevious())
    };
    if place_meeting(ctx, me, kx, ky + kvs + Real::new(2.0), class)?
        && gm_ge(kvs - yspeed, Real::ZERO, n)
        && gm_le(kyp, oyp - Real::new(8.0), n)
    {
        let i = ctx.w.get_mut(me).ok_or_else(missing)?;
        i.m.set_y(oy - Real::new(9.0))?;
        i.m.set_vspeed(ovs)?;
        set_on_platform(ctx, me, true);
        refresh_air_jump(ctx, me);
    }

    // Bump from below: a separate `if`, reading the kid after the ride may have moved it.
    let (kx, ky, kvs, kyp) = {
        let k = ctx.w.get(me).ok_or_else(missing)?;
        (k.m.x(), k.m.y(), k.m.vspeed(), k.m.yprevious())
    };
    if place_meeting(ctx, me, kx, ky + kvs - ovs, class)? && gm_ge(kyp, oyp + oh + Real::new(10.0), n) {
        let i = ctx.w.get_mut(me).ok_or_else(missing)?;
        i.m.set_y(oy + oh + Real::new(12.0))?;
        i.m.set_vspeed(if gm_ge(ovs, Real::ZERO, n) {
            ovs
        } else {
            Real::ZERO
        })?;
    }

    // Pushed out sideways, also a separate `if`. Both sides include equality.
    let (kx, ky) = {
        let k = ctx.w.get(me).ok_or_else(missing)?;
        (k.m.x(), k.m.y())
    };
    if let Some(c) = instance_place(ctx, me, kx, ky, class)? {
        let (cx, cw) = {
            let ci = ctx.w.get(c).ok_or_else(missing)?;
            (ci.m.x(), sprite_size(def, ci.kind).0)
        };
        let middle = cx + cw * Real::new(0.5);
        if place_meeting(ctx, me, kx, ky, Target::Inst(c))? && gm_le(kx, middle, n) {
            let i = ctx.w.get_mut(me).ok_or_else(missing)?;
            i.m.set_x(cx - Real::new(6.0))?;
        }
        let kx = ctx.w.get(me).ok_or_else(missing)?.m.x();
        if place_meeting(ctx, me, kx, ky, Target::Inst(c))? && gm_ge(kx, middle, n) {
            let i = ctx.w.get_mut(me).ok_or_else(missing)?;
            i.m.set_x(cx + cw + Real::new(5.0))?;
        }
    }
    Ok(())
}
