//! Built-in `warp` (mechanics `warp`, roomChanger; docs/ARCHITECTURE.md;
//! docs/format/builtins/warp.md). Tier 1.
//!
//! Collision with the kid, when `on_collide`: set the transition for the client, request the
//! room (deferred to tick row 15, Confirmed), then in the same handler either destroy the kid
//! and the bow when `warp_x` and `warp_y` are both 0 (the new room's `kid_start` makes a fresh
//! kid) or move the kid (he keeps his speed and djump). Returns `AbortTick`.
//!
//! The move, in order (KID-B roomChanger family; KID-A4 NY roomChanger): with `clear_rising`, a
//! negative vspeed becomes 0 (not adjusted for reversed gravity). Then each axis: `zero_axis =
//! "set"` sets x to `warp_x` and y to `warp_y`; `zero_axis = "keep"` sets only an axis whose
//! target is not 0 and moves a 0 axis by `screen_shift` screens (800 px in x, 608 px in y).
//!
//! Gate (LR warpToBoss, KAE warpCount, XIA objWarpfin; mechanics builtin.warp "Gated forms"):
//! with `gate_bosses` or `gate_items`, every Step counts the listed boss and item flags that are
//! set; the gate is open while the count reaches `gate_need` (default: all listed). Closed,
//! `gate_closed = "hide"` makes the warp invisible and its touch do nothing; `"destroy"`
//! destroys it. It starts closed and only Step opens it, so a flag set during a tick opens the
//! gate at the next Step.

use serde::{Deserialize, Serialize};

use super::{
    BuiltinOutput, BuiltinState, ParamError, ParamSpec, ParamType, enumerated, flag, legacy, param_bool,
    param_enum, param_kind, param_real, real, state_of,
};
use crate::def::{ClassMask, EngineKind, KindDef, KindId, ParamValue, Params, RoomId};
use crate::draw::{Draw, TextAlign, TextDraw};
use crate::error::SimError;
use crate::events::{EventKind, EventSet};
use crate::num::{Real, gm_eq, gm_lt};
use crate::output::OutputEvent;
use crate::room::{RoomOutput, RoomRequest};
use crate::world::{Ctx, Flow, InstId, World};

const SPECS: &[ParamSpec] = &[
    ParamSpec {
        name: "room_to",
        ty: ParamType::Room,
        required: true,
        legacy: None,
    },
    real("warp_x"),
    real("warp_y"),
    real("transition"),
    real("transition_steps"),
    flag("on_collide"),
    flag("visible"),
    enumerated("zero_axis", ZERO_AXIS),
    real("screen_shift"),
    flag("clear_rising"),
    ParamSpec {
        name: "gate_bosses",
        ty: ParamType::List(&ParamType::Real),
        required: false,
        legacy: None,
    },
    ParamSpec {
        name: "gate_items",
        ty: ParamType::List(&ParamType::Real),
        required: false,
        legacy: None,
    },
    real("gate_need"),
    legacy(
        enumerated("gate_closed", GATE_CLOSED),
        &["keep-celebrating-for-xia"],
        None,
        1269,
    ),
    ParamSpec {
        name: "gate_absent",
        ty: ParamType::Kind,
        required: false,
        legacy: None,
    },
    ParamSpec {
        name: "label",
        ty: ParamType::Text,
        required: false,
        legacy: None,
    },
    real("label_offset_x"),
    real("label_offset_y"),
    real("label_size"),
];

/// `gate_closed` values.
const GATE_CLOSED: &[&str] = &["hide", "destroy"];

/// The params that give a warp a Step event: the flag gate and the absent-kind gate.
pub(crate) const GATE_PARAMS: &[&str] = &["gate_bosses", "gate_items", "gate_absent"];

/// Every param that changes a warp's event set (`gate_absent` Step, `label` Draw). The label's
/// offset and size ride along so a placed instance's derived kind carries them.
pub(crate) const EVENT_PARAMS: &[&str] = &[
    "gate_bosses",
    "gate_items",
    "gate_absent",
    "label",
    "label_offset_x",
    "label_offset_y",
    "label_size",
];

/// The label defaults: the original `warpText` draws `text` at `(x+16, y-20)`, font12, black,
/// centred (`Objects/warpText.events/Draw.xml`, kaenbyou and eat-the-lemon).
const LABEL_OFFSET_X: f64 = 16.0;
/// See [`LABEL_OFFSET_X`].
const LABEL_OFFSET_Y: f64 = -20.0;
/// Font12: the original's pixel height.
const LABEL_SIZE: f64 = 12.0;
/// `c_black`.
const LABEL_COLOUR: u32 = 0x000000;

/// `zero_axis` values: `set` writes both targets, `keep` leaves a 0 axis (plus `screen_shift`).
const ZERO_AXIS: &[&str] = &["set", "keep"];

/// One screen in x and in y, for `screen_shift` (KID-B roomChanger: screens times 800 and 608).
const SCREEN_W: f64 = 800.0;
/// See [`SCREEN_W`].
const SCREEN_H: f64 = 608.0;

/// A warp's settings.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct WarpState {
    /// Where it goes.
    pub room_to: RoomId,
    /// Kid x there; 0 with `warp_y` 0 means destroy the kid.
    pub warp_x: Real,
    /// Kid y there.
    pub warp_y: Real,
    /// `transition_kind` (0 none, 21 fade out and in).
    pub transition: u8,
    /// `transition_steps`.
    pub transition_steps: u32,
    /// `onCollide`: the touch does something (warp sets it true in Create).
    pub on_collide: bool,
    /// `visible` override.
    pub visible: Option<bool>,
    /// How the kid is moved when he is kept.
    pub moves: WarpMove,
    /// The boss and item gate, if any.
    pub gate: Option<WarpGate>,
}

/// A warp's boss and item gate.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct WarpGate {
    /// The listed boss flags, one bit each (`MechGlobals::bosses`).
    pub bosses: u16,
    /// The listed item flags, one bit each (`MechGlobals::items`).
    pub items: u16,
    /// How many listed flags must be set.
    pub need: u8,
    /// Closed means destroyed (`gate_closed = "destroy"`), not hidden.
    pub destroy: bool,
    /// A kind the gate waits on (`gate_absent`): open only while no live instance of it exists.
    pub absent: Option<KindId>,
    /// Open as of the last Step.
    pub open: bool,
}

/// A warp's label (`warpText`): the line the client draws above it each Draw tick.
#[derive(Clone, PartialEq, Eq, Debug)]
struct WarpLabel {
    /// The line.
    text: String,
    /// Offset from the instance's `x`.
    offset_x: Real,
    /// Offset from the instance's `y` (the text's top).
    offset_y: Real,
    /// Pixel height.
    size: Real,
}

/// How a warp moves a kid it keeps (not used by `edge_warp` or the kid's boundary).
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct WarpMove {
    /// `zero_axis = "keep"`: an axis whose target is 0 is not set (NY XX and YY, KAE).
    pub keep_zero_axis: bool,
    /// Screens a kept 0 axis moves by (KAE `screens`); 0 unless `keep_zero_axis`.
    pub screen_shift: Real,
    /// A negative vspeed becomes 0 first (KAE).
    pub clear_rising: bool,
}

/// The params this built-in accepts (`builtins::param_specs` routes here).
pub fn param_specs() -> &'static [ParamSpec] {
    SPECS
}

/// The kid classes a touch handler listens for.
pub(crate) const KIDS: ClassMask = ClassMask(ClassMask::KID.0 | ClassMask::KID_FLIPPED.0);

/// What a kind with this base handles: the kid touching it, Step for a gate, and Draw for a
/// label.
pub fn event_set(kind: &KindDef) -> EventSet {
    let mut set = EventSet::default();
    set.collisions.push(KIDS);
    set.step = GATE_PARAMS.iter().any(|p| kind.params.0.contains_key(*p));
    set.draw = kind.params.0.contains_key("label");
    set
}

/// The absent-kind gate, `None` when the warp does not set one.
fn gate_absent(params: &Params) -> Result<Option<KindId>, ParamError> {
    param_kind(params, "gate_absent")
}

/// The label params, `None` when the kind sets no `label`. A `label_offset_*`/`label_size`
/// without a `label` is an error.
fn label_params(params: &Params) -> Result<Option<WarpLabel>, ParamError> {
    let text = match params.0.get("label") {
        Some(ParamValue::Str(s)) => s.clone(),
        Some(_) => return Err(super::param_error("label", "must be text")),
        None => {
            if let Some(name) = ["label_offset_x", "label_offset_y", "label_size"]
                .into_iter()
                .find(|n| params.0.contains_key(*n))
            {
                return Err(super::param_error(name, "needs a label"));
            }
            return Ok(None);
        }
    };
    let size = param_real(params, "label_size")?.unwrap_or(Real::new(LABEL_SIZE));
    // gm-compare: ok (a param check, not a GML test)
    if size.get() <= 0.0 {
        return Err(super::param_error("label_size", "must be greater than 0"));
    }
    Ok(Some(WarpLabel {
        text,
        offset_x: param_real(params, "label_offset_x")?.unwrap_or(Real::new(LABEL_OFFSET_X)),
        offset_y: param_real(params, "label_offset_y")?.unwrap_or(Real::new(LABEL_OFFSET_Y)),
        size,
    }))
}

/// A non-negative whole number param as `u32`.
pub(crate) fn whole(v: Real, name: &str) -> Result<u32, ParamError> {
    let x = v.get();
    if x < 0.0 || x.fract() != 0.0 {
        return Err(super::param_error(name, "must be a whole number, 0 or more"));
    }
    u32::try_from(crate::num::to_int_trunc(v).map_err(|_| super::param_error(name, "out of range"))?)
        .map_err(|_| super::param_error(name, "out of range"))
}

/// A new instance's state from its params.
pub fn init_state(params: &Params) -> Result<BuiltinState, ParamError> {
    let room_to = match params.0.get("room_to") {
        Some(ParamValue::Room(r)) => *r,
        _ => return Err(super::param_error("room_to", "a warp needs the room it goes to")),
    };
    label_params(params)?;
    let zero = Real::ZERO;
    Ok(BuiltinState::Warp(WarpState {
        room_to,
        warp_x: param_real(params, "warp_x")?.unwrap_or(zero),
        warp_y: param_real(params, "warp_y")?.unwrap_or(zero),
        transition: u8::try_from(whole(
            param_real(params, "transition")?.unwrap_or(zero),
            "transition",
        )?)
        .map_err(|_| super::param_error("transition", "must be 0 to 255"))?,
        transition_steps: whole(
            param_real(params, "transition_steps")?.unwrap_or(zero),
            "transition_steps",
        )?,
        on_collide: param_bool(params, "on_collide")?.unwrap_or(true),
        visible: param_bool(params, "visible")?,
        moves: move_params(params)?,
        gate: gate_params(params)?,
    }))
}

/// A flag list param as bits and their count: one whole number 0 to 15 or a list of them.
fn flag_list(params: &Params, name: &str) -> Result<(u16, u8), ParamError> {
    let one = |v: &ParamValue| -> Result<u16, ParamError> {
        let mut p = Params::default();
        p.0.insert(name.to_owned(), v.clone());
        Ok(1u16 << super::flag_index(&p, name)?)
    };
    let mut bits = 0u16;
    match params.0.get(name) {
        None => {}
        Some(ParamValue::List(l)) => {
            for v in l {
                let b = one(v)?;
                if bits & b != 0 {
                    return Err(super::param_error(name, "lists a flag twice"));
                }
                bits |= b;
            }
        }
        Some(v) => bits = one(v)?,
    }
    Ok((bits, u8::try_from(bits.count_ones()).unwrap_or(u8::MAX)))
}

/// The gate params. A gate exists with a flag list or with an absent kind (`gate_absent`).
/// `gate_need` needs a flag list; a hiding gate drives `visible`, so `visible` cannot be set too.
fn gate_params(params: &Params) -> Result<Option<WarpGate>, ParamError> {
    let (bosses, nb) = flag_list(params, "gate_bosses")?;
    let (items, ni) = flag_list(params, "gate_items")?;
    let listed = nb + ni;
    let absent = gate_absent(params)?;
    let need = param_real(params, "gate_need")?;
    let closed = param_enum(params, "gate_closed", GATE_CLOSED)?;
    if listed == 0 && absent.is_none() {
        if need.is_some() || closed.is_some() {
            return Err(super::param_error(
                "gate_need",
                "gate_need and gate_closed need gate_bosses, gate_items or gate_absent",
            ));
        }
        return Ok(None);
    }
    if listed == 0 && need.is_some() {
        return Err(super::param_error("gate_need", "needs gate_bosses or gate_items"));
    }
    let need = match need {
        None => listed,
        Some(v) => u8::try_from(whole(v, "gate_need")?)
            .ok()
            .filter(|n| *n <= listed)
            .ok_or_else(|| super::param_error("gate_need", "is more than the listed flags"))?,
    };
    let destroy = closed == Some("destroy");
    if !destroy && params.0.contains_key("visible") {
        return Err(super::param_error(
            "visible",
            "a gate with gate_closed = \"hide\" sets visible itself",
        ));
    }
    Ok(Some(WarpGate {
        bosses,
        items,
        need,
        destroy,
        absent,
        open: false,
    }))
}
/// The move params; `screen_shift` needs `zero_axis = "keep"`.
fn move_params(params: &Params) -> Result<WarpMove, ParamError> {
    let keep_zero_axis = param_enum(params, "zero_axis", ZERO_AXIS)? == Some("keep");
    let screen_shift = param_real(params, "screen_shift")?.unwrap_or(Real::ZERO);
    // gm-compare: ok (a param check, not a GML test)
    if screen_shift.get() != 0.0 && !keep_zero_axis {
        return Err(super::param_error(
            "screen_shift",
            "moves only an axis that is kept: set zero_axis = \"keep\"",
        ));
    }
    Ok(WarpMove {
        keep_zero_axis,
        screen_shift,
        clear_rising: param_bool(params, "clear_rising")?.unwrap_or(false),
    })
}

/// Moves a kept kid: `clear_rising`, then each axis by `zero_axis` and `screen_shift`.
fn move_kid(ctx: &mut Ctx, kid: InstId, s: &WarpState) -> Result<(), SimError> {
    let n = &ctx.rules.num;
    let Some(k) = ctx.w.get_mut(kid) else {
        return Ok(());
    };
    let m = &s.moves;
    if m.clear_rising && gm_lt(k.m.vspeed(), Real::ZERO, n) {
        k.m.set_vspeed(Real::ZERO)?;
    }
    if !m.keep_zero_axis {
        k.m.set_x(s.warp_x)?;
        k.m.set_y(s.warp_y)?;
        return Ok(());
    }
    let x = if gm_eq(s.warp_x, Real::ZERO, n) {
        k.m.x() + m.screen_shift * Real::new(SCREEN_W)
    } else {
        s.warp_x
    };
    k.m.set_x(x)?;
    let y = if gm_eq(s.warp_y, Real::ZERO, n) {
        k.m.y() + m.screen_shift * Real::new(SCREEN_H)
    } else {
        s.warp_y
    };
    k.m.set_y(y)
}

/// Destroys every kid (both kinds) and the bow (what the roomChanger does for a warp to (0, 0)).
pub(crate) fn destroy_kid_and_bow(ctx: &mut Ctx) -> Result<(), SimError> {
    let bow = ctx.def.engine_kind(EngineKind::Bow);
    let ids: Vec<InstId> = ctx
        .w
        .iter_alive()
        .filter(|i| i.classes.intersects(KIDS) || Some(i.kind) == bow)
        .map(|i| i.id)
        .collect();
    for id in ids {
        if ctx.destroy(id).is_halt() {
            return Err(ctx.halted_error());
        }
    }
    Ok(())
}

/// Sets the transition for the next room change (client-visual only). Kind 0 is none.
pub(crate) fn emit_transition(ctx: &mut Ctx, kind: u8, steps: u32) {
    if kind > 0 {
        ctx.emit(OutputEvent::Room(RoomOutput::Transition { kind, steps }));
    }
}

/// A gate's Step: count the listed flags that are set and check the absent kind, then open,
/// hide or destroy.
fn gate_step(ctx: &mut Ctx, me: InstId, g: &WarpGate) -> Flow {
    let set = {
        let mech = &ctx.w.engine.mech;
        (g.bosses & mech.bosses).count_ones() + (g.items & mech.items).count_ones()
    };
    let open = set >= u32::from(g.need) && g.absent.is_none_or(|k| absent_gone(ctx, k));
    if let Some(BuiltinState::Warp(WarpState { gate: Some(st), .. })) = super::state_mut(ctx, me) {
        st.open = open;
    }
    if g.destroy {
        return if open { Flow::Continue } else { ctx.destroy(me) };
    }
    if let Some(inst) = ctx.w.get_mut(me) {
        inst.visible = open;
    }
    Flow::Continue
}

/// Whether no live instance of `absent` (or a kind derived from it) exists.
fn absent_gone(ctx: &Ctx, absent: KindId) -> bool {
    let dead = ctx.rules.tick.dead_in_queries;
    !ctx.w
        .instances()
        .iter()
        .any(|i| World::visible_instance(i, dead) && ctx.def.kind_covers(absent, i.kind))
}

/// Queues the label's draw for this tick (`warpText`): black, centred, at the label offset.
fn draw_label(ctx: &mut Ctx, me: InstId, label: &WarpLabel) {
    let Some(inst) = ctx.w.get(me) else {
        return;
    };
    ctx.emit(OutputEvent::Builtin(BuiltinOutput::Draw(Draw::Text(TextDraw {
        text: label.text.clone(),
        x: inst.m.x() + label.offset_x,
        y: inst.m.y() + label.offset_y,
        size: label.size,
        colour: LABEL_COLOUR,
        alpha: Real::ONE,
        align: TextAlign::Centre,
    }))));
}

/// Runs one event on a warp.
pub fn on_event(ctx: &mut Ctx, me: InstId, ev: &EventKind) -> Result<Flow, SimError> {
    let Some(BuiltinState::Warp(s)) = state_of(ctx, me) else {
        return Ok(Flow::Continue);
    };
    let s = s.clone();
    // The label is read from the kind's params, not from hashed state: a new `WarpState` field
    // would move every pinned state hash. `init_state` checked the types.
    let label = ctx
        .w
        .get(me)
        .and_then(|i| ctx.def.kind(i.kind))
        .and_then(|k| label_params(&k.params).ok().flatten());
    match ev {
        EventKind::Create => {
            let hidden = s.gate.as_ref().is_some_and(|g| !g.destroy);
            let visible = if hidden { Some(false) } else { s.visible };
            if let (Some(v), Some(inst)) = (visible, ctx.w.get_mut(me)) {
                inst.visible = v;
            }
            Ok(Flow::Continue)
        }
        EventKind::Step => Ok(s.gate.as_ref().map_or(Flow::Continue, |g| gate_step(ctx, me, g))),
        EventKind::Draw => {
            if let Some(label) = &label {
                draw_label(ctx, me, label);
            }
            Ok(Flow::Continue)
        }
        EventKind::Collision { with, other }
            if with.intersects(KIDS) && s.on_collide && s.gate.as_ref().is_none_or(|g| g.open) =>
        {
            emit_transition(ctx, s.transition, s.transition_steps);
            ctx.request_room(RoomRequest::Goto(s.room_to));
            // gm-compare: ok (the (0, 0) sentinel of the params, not a GML test)
            if s.warp_x.get() == 0.0 && s.warp_y.get() == 0.0 {
                destroy_kid_and_bow(ctx)?;
            } else {
                move_kid(ctx, *other, &s)?;
            }
            Ok(Flow::AbortTick)
        }
        _ => Ok(Flow::Continue),
    }
}
