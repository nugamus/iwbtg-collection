//! Built-in `game_over` (GAMEOVER; kid/yuutu.md Death, kid/yuutu-aslant.md, kid/kaenbyou.md;
//! docs/ARCHITECTURE.md; docs/format/builtins/game_over.md). Tier 1.
//!
//! Create places it relative to view 0 (`offset_x`, `offset_y`: rely 400, 304; POR 480, 270;
//! A2 and B 400, 300) and, with a `delay` (A2 and B: 30), hides it until Alarm 0. The fades run
//! in Step, as the originals' `Step` events do: `fade_in` raises the image alpha from 0 to 1
//! (rely and rain: 0.01), `overlay` raises a full-view black rectangle's alpha to 0.6 at 0.015 a
//! tick and `bob` moves the instance by `32 * sin(phase)` with the phase rising pi/100 a tick
//! (rely). The client reads the overlay alpha with [`overlay_alpha`]; the bob is the instance's
//! own `y`, so nothing else reads it.

use serde::{Deserialize, Serialize};

use super::{BuiltinState, ParamError, ParamSpec, flag, param_bool, param_real, real, state_mut, state_of};
use crate::alarm;
use crate::def::{KindDef, Params};
use crate::error::SimError;
use crate::events::{EventKind, EventSet};
use crate::num::{self, Real};
use crate::world::{Ctx, Flow, InstId, KindState, World};

const SPECS: &[ParamSpec] = &[
    real("offset_x"),
    real("offset_y"),
    flag("view_relative"),
    real("delay"),
    real("fade_in"),
    flag("overlay"),
    flag("bob"),
];

/// A GAMEOVER's settings and fade state.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct GameOverState {
    /// Offset from view 0.
    pub offset: (Real, Real),
    /// Position is view 0 plus the offset (else the spawn position stays).
    pub view_relative: bool,
    /// Ticks hidden after Create (0 shows it at once).
    pub delay: Real,
    /// Alpha added each Step while below 1 (0: Create leaves it at 1, no fade).
    pub fade_in: Real,
    /// A black overlay's alpha rises 0.015 a Step up to 0.6.
    pub overlay: bool,
    /// The instance bobs `32 * sin(phase)`.
    pub bob: bool,
    /// The black overlay's alpha.
    pub overlay_alpha: Real,
    /// The bob phase, radians.
    pub phase: Real,
}

/// The params this built-in accepts (`builtins::param_specs` routes here).
pub fn param_specs() -> &'static [ParamSpec] {
    SPECS
}

/// What a kind with this base handles: Step and alarm 0.
pub fn event_set(_kind: &KindDef) -> EventSet {
    EventSet {
        step: true,
        alarms: 1,
        ..EventSet::default()
    }
}

/// A new instance's state from its params.
pub fn init_state(params: &Params) -> Result<BuiltinState, ParamError> {
    let r = |name: &str, d: f64| Ok::<Real, ParamError>(param_real(params, name)?.unwrap_or(Real::new(d)));
    let delay = r("delay", 0.0)?;
    let fade_in = r("fade_in", 0.0)?;
    // gm-compare: ok (load-time param validation)
    if delay.get() < 0.0 {
        return Err(super::param_error("delay", "must be 0 or more"));
    }
    // gm-compare: ok (load-time param validation)
    if fade_in.get() < 0.0 {
        return Err(super::param_error("fade_in", "must be 0 or more"));
    }
    Ok(BuiltinState::GameOver(GameOverState {
        offset: (r("offset_x", 400.0)?, r("offset_y", 304.0)?),
        view_relative: param_bool(params, "view_relative")?.unwrap_or(true),
        delay,
        fade_in,
        overlay: param_bool(params, "overlay")?.unwrap_or(false),
        bob: param_bool(params, "bob")?.unwrap_or(false),
        overlay_alpha: Real::ZERO,
        phase: Real::ZERO,
    }))
}

/// Runs one event on a GAMEOVER.
pub fn on_event(ctx: &mut Ctx, me: InstId, ev: &EventKind) -> Result<Flow, SimError> {
    let Some(BuiltinState::GameOver(s)) = state_of(ctx, me) else {
        return Ok(Flow::Continue);
    };
    let s = s.clone();
    match ev {
        EventKind::Create => {
            let (vx, vy) = (ctx.w.views[0].x, ctx.w.views[0].y);
            let rules = &ctx.rules.num;
            let Some(inst) = ctx.w.get_mut(me) else {
                return Ok(Flow::Continue);
            };
            if s.view_relative {
                let y = vy + s.offset.1;
                inst.m.set_x(vx + s.offset.0)?;
                inst.m.set_y(y)?;
                // The original's bob starts from the placed y (GM's ystart).
                inst.m.set_ystart(y)?;
            }
            // gm-compare: ok (a fade_in of 0 means no fade, not a GML test)
            if s.fade_in.get() > 0.0 {
                inst.img.set_alpha(Real::ZERO)?;
            }
            // gm-compare: ok (a delay param of 0 means no delay, not a GML test)
            if s.delay.get() > 0.0 {
                inst.visible = false;
                alarm::set(inst, 0, s.delay, rules)?;
            }
            Ok(Flow::Continue)
        }
        EventKind::Alarm(0) => {
            if let Some(inst) = ctx.w.get_mut(me) {
                inst.visible = true;
            }
            Ok(Flow::Continue)
        }
        EventKind::Step => {
            let rules = &ctx.rules.num;
            if let Some(inst) = ctx.w.get_mut(me) {
                // gm-compare: ok (a fade_in of 0 means no fade, not a GML test)
                if s.fade_in.get() > 0.0 {
                    let a = num::gm_min(inst.img.alpha() + s.fade_in, Real::ONE, rules);
                    inst.img.set_alpha(a)?;
                }
                if s.bob {
                    let y = inst.m.ystart() + Real::new(32.0) * num::sin(s.phase);
                    inst.m.set_y(y)?;
                }
            }
            if let Some(BuiltinState::GameOver(st)) = state_mut(ctx, me) {
                if s.overlay {
                    // 0.6 is a GML literal: the recorder reads it as 0.6000000000000001 (N14).
                    let cap = Real::new(0.600_000_000_000_000_1);
                    st.overlay_alpha = num::gm_min(st.overlay_alpha + Real::new(0.015), cap, rules);
                }
                if s.bob {
                    st.phase += Real::new(std::f64::consts::PI / 100.0);
                }
            }
            Ok(Flow::Continue)
        }
        _ => Ok(Flow::Continue),
    }
}

fn state(w: &World, id: InstId) -> Option<&GameOverState> {
    match &w.get(id)?.state {
        KindState::Builtin(BuiltinState::GameOver(s)) => Some(s),
        _ => None,
    }
}

/// The black overlay's alpha (0 for anything that is not a GAMEOVER).
pub fn overlay_alpha(w: &World, id: InstId) -> Real {
    state(w, id).map_or(Real::ZERO, |s| s.overlay_alpha)
}
