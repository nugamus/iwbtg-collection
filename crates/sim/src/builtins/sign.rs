//! Built-in `sign` (mechanics `builtin.sign`; docs/ARCHITECTURE.md;
//! docs/format/builtins/sign.md). Tier 3.
//!
//! Raises a client text box. `mode`:
//!
//! - `on_up_press` (FT object796, ANI kanbanED variant): each Step, when Up is pressed this tick
//!   and the sign overlaps a kid, it emits `BuiltinOutput::TextBox` with its `text`.
//! - `while_overlapping` (KID-C objSign): the kid touching it emits the text every tick it does.
//!
//! Showing, wrapping and closing the box is the client's (the sim never reads anything back).
//! `textbox_ticks` is how long the client keeps the box up after the last tick that raised it.

use serde::{Deserialize, Serialize};

use super::warp::{KIDS, whole};
use super::{
    BuiltinOutput, BuiltinState, ParamError, ParamSpec, ParamType, enumerated, param_enum, param_error,
    param_real, real, state_of,
};
use crate::collide::Target;
use crate::collide::query::place_meeting;
use crate::def::{KindDef, ParamValue, Params};
use crate::error::SimError;
use crate::events::{EventKind, EventSet};
use crate::input::Action;
use crate::output::OutputEvent;
use crate::world::{Ctx, Flow, InstId};

const MODES: &[&str] = &["on_up_press", "while_overlapping"];

/// The client-side duration when the package does not set one: 3 s at 50 Hz. The original's box
/// is a modal `show_message`, and no spec or trace yet says how it closes or how long it stays,
/// so it is package data a game overrides when it can say (#459).
const DEFAULT_TEXTBOX_TICKS: u32 = 150;

const SPECS: &[ParamSpec] = &[
    ParamSpec {
        name: "text",
        ty: ParamType::Text,
        required: true,
        legacy: None,
    },
    enumerated("mode", MODES),
    real("textbox_ticks"),
];

/// A sign's settings.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SignState {
    /// The message.
    pub text: String,
    /// Shows on an Up press (else while a kid overlaps).
    pub on_up_press: bool,
    /// Sim ticks the client keeps the box up after the last tick that raised it.
    pub textbox_ticks: u32,
}

/// The params this built-in accepts (`builtins::param_specs` routes here).
pub fn param_specs() -> &'static [ParamSpec] {
    SPECS
}

/// What a kind with this base handles: Step (the Up press test) and a kid touching it. Both are
/// listed; the mode decides which one acts.
pub fn event_set(_kind: &KindDef) -> EventSet {
    let mut set = EventSet {
        step: true,
        ..EventSet::default()
    };
    set.collisions.push(KIDS);
    set
}

/// A new instance's state from its params.
pub fn init_state(params: &Params) -> Result<BuiltinState, ParamError> {
    let text = match params.0.get("text") {
        Some(ParamValue::Str(s)) => s.clone(),
        _ => return Err(param_error("text", "a sign needs its text")),
    };
    let on_up_press = param_enum(params, "mode", MODES)?.unwrap_or("on_up_press") == "on_up_press";
    let textbox_ticks = match param_real(params, "textbox_ticks")? {
        Some(v) => {
            let ticks = whole(v, "textbox_ticks")?;
            if ticks == 0 {
                return Err(param_error("textbox_ticks", "must be at least 1 tick"));
            }
            ticks
        }
        None => DEFAULT_TEXTBOX_TICKS,
    };
    Ok(BuiltinState::Sign(SignState {
        text,
        on_up_press,
        textbox_ticks,
    }))
}

/// Runs one event on a sign.
pub fn on_event(ctx: &mut Ctx, me: InstId, ev: &EventKind) -> Result<Flow, SimError> {
    let Some(BuiltinState::Sign(s)) = state_of(ctx, me) else {
        return Ok(Flow::Continue);
    };
    let text = s.text.clone();
    let ticks = s.textbox_ticks;
    let show = match ev {
        EventKind::Step if s.on_up_press && ctx.w.input.pressed(Action::Up) => {
            let Some(inst) = ctx.w.get(me) else {
                return Ok(Flow::Continue);
            };
            let (x, y) = (inst.m.x(), inst.m.y());
            place_meeting(ctx, me, x, y, Target::Class(KIDS))?
        }
        EventKind::Collision { with, .. } => with.intersects(KIDS) && !s.on_up_press,
        _ => false,
    };
    if show {
        ctx.emit(OutputEvent::Builtin(BuiltinOutput::TextBox { text, ticks }));
    }
    Ok(Flow::Continue)
}
