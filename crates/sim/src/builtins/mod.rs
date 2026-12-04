//! Built-in kinds other than the kid (docs/ARCHITECTURE.md).
//!
//! One file per built-in, documented in `docs/format/builtins/<kind>.md`. Each file has the same
//! four entry points (`param_specs`, `event_set`, `init_state`, `on_event`); the trait table
//! (`def::traits`) registers them, so this file only re-exports the table's lookups.

pub mod state;

// Tier 1.
pub mod block;
pub mod blood;
pub mod blood_emitter;
pub mod bow;
pub mod camera;
pub mod death_sound;
pub mod difficulty_warp;
pub mod game_over;
pub mod kid_bullet;
pub mod kid_start;
pub mod killer;
pub mod platform;
pub mod save;
pub mod spike;
pub mod warp;
pub mod world;

// Tier 2.
pub mod boss_gate;
pub mod boss_item;
pub mod bullet_blocker;
pub mod drop_platform;
pub mod edge_warp;
pub mod fake_block;
pub mod game_clear;
pub mod gravity_flip;
pub mod hidden_block;
pub mod item_viewer;
pub mod moving_platform;
pub mod music;
pub mod playerface;
pub mod secret_item;
pub mod slope;
pub mod trap;
pub mod trigger;
pub mod vine;
pub mod water;

// Tier 3.
pub mod breakable_block;
pub mod conveyor;
pub mod decor;
pub mod jump_refresher;
pub mod kid_param_zone;
pub mod ladder;
pub mod orbit;
pub mod particle_system;
pub mod path_platform;
pub mod scripted;
pub mod sign;
pub mod spring;
pub mod time_limit;
pub mod trap_stopper;

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

pub use state::BuiltinState;

use crate::def::{Builtin, KindDef, KindId, ParamValue, Params};
use crate::error::SimError;
use crate::events::{EventKind, EventSet};
use crate::num::Real;
use crate::world::{Ctx, Flow, InstId, KindState};

/// Mechanism globals: trigger models, boss and item flags, plus the two flag words the save
/// slot holds.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct MechGlobals {
    /// Boss flags, one bit per boss (`SaveSlot::bosses`).
    pub bosses: u16,
    /// Item flags, one bit per item (`SaveSlot::items`).
    pub items: u16,
    /// `global.triggered`, the `global_last` trigger model (kaenbyou).
    pub global_triggered: Real,
    /// `global.trigger[n]`, the `flag_array` trigger model.
    pub trigger_flags: BTreeSet<i64>,
    /// `global.stop[n]`, the `flag_array` model's second array (little-runner).
    pub stop_flags: BTreeSet<i64>,
    /// `global.switchTrigger[n]`, the `switch_array` trigger model (spook house).
    pub switches: BTreeSet<i64>,
    /// The music flag (`global.music`, true is muted); the `world` built-in flips it on a Mute
    /// press and music objects read it.
    pub music_muted: bool,
    /// The sound flag (`global.audio_sound_muted`, true is muted); the kaenbyou `death_sound`
    /// reads it before playing. The original takes it from options.ini and no game toggles it.
    pub sound_muted: bool,
}

impl MechGlobals {
    /// `global.boss[i]` (bit `i` of `bosses`; `i` is 0 to 15).
    pub fn boss(&self, i: u8) -> bool {
        self.bosses & (1u16 << i) != 0
    }

    /// Sets `global.boss[i]`.
    pub fn set_boss(&mut self, i: u8) {
        self.bosses |= 1u16 << i;
    }

    /// `global.item[i]` (bit `i` of `items`; `i` is 0 to 15).
    pub fn item(&self, i: u8) -> bool {
        self.items & (1u16 << i) != 0
    }

    /// Sets `global.item[i]`.
    pub fn set_item(&mut self, i: u8) {
        self.items |= 1u16 << i;
    }

    /// Clears every trigger array and `global.triggered` (a `game_restart`; the `switch_array`
    /// model's world Room End calls [`MechGlobals::clear_switches`] instead).
    pub fn clear_triggers(&mut self) {
        self.global_triggered = Real::ZERO;
        self.trigger_flags.clear();
        self.stop_flags.clear();
        self.switches.clear();
    }

    /// Clears the switch array (spook house world Room End).
    pub fn clear_switches(&mut self) {
        self.switches.clear();
    }
}

/// A flag index param: a whole number 0 to 15 (the save slot holds 16 flags per word).
pub(crate) fn flag_index(p: &Params, name: &str) -> Result<u8, ParamError> {
    let v = param_real(p, name)?.ok_or_else(|| param_error(name, "is required"))?;
    let n = warp::whole(v, name)?;
    u8::try_from(n)
        .ok()
        .filter(|n| *n < 16)
        .ok_or_else(|| param_error(name, "must be 0 to 15 (the save slot holds 16 flags)"))
}

/// Built-in effects for the client. Visual only: the sim never reads them back.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum BuiltinOutput {
    /// A `blood_emitter` in `particles` mode made one Step's particle stream (Kaenbyou engine death).
    DeathParticles {
        /// Emitter x.
        x: Real,
        /// Emitter y.
        y: Real,
        /// Particles this Step.
        count: u32,
        /// The kid was flipped: the particles fall up.
        flipped: bool,
    },
    /// A `sign` raised its message this tick (the client shows a text box while it keeps coming).
    TextBox {
        /// The text.
        text: String,
        /// Sim ticks the client keeps the box up after the last tick that raised it (the sign's
        /// `textbox_ticks`).
        ticks: u32,
    },
    /// A built-in drew a call for the client this tick (`warp`'s label), as a script's `draw(d)`
    /// does. Never state.
    Draw(crate::draw::Draw),
}

/// One parameter a built-in accepts; `crates/format` validates package params against these.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ParamSpec {
    /// Param name in the package.
    pub name: &'static str,
    /// Its type.
    pub ty: ParamType,
    /// Must be given (no default).
    pub required: bool,
    /// `Some` when the survey (`docs/format/builtins-survey.md`) marks this param **move**:
    /// a documented format-0 legacy alias kept so existing packages and their `gameplay_hash`
    /// do not change (#1076, #1375).
    pub legacy: Option<LegacyParam>,
}

/// A **move** param's legacy marker (#1076, #1375): the games that may still use it and the
/// issue that replaces it at a format major or through a script/profile.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LegacyParam {
    /// The games that may use it, by `docs/games/<game>.md` id (`rely-the-needle-4-2`).
    pub games: &'static [&'static str],
    /// The one-game values of a param that is otherwise general, or `None` when the whole param
    /// is the alias. `trap.launch` is the case: `velocity`, `angle` and `path` are general forms,
    /// and only `step_toward` is go-the-spook-house's switch-trap behaviour (#1795).
    pub values: Option<&'static [&'static str]>,
    /// The issue that replaces the param (#1267, #1268, #1269 or #1270).
    pub issue: u16,
}

impl LegacyParam {
    /// Whether `package_id` (the manifest `id`) is one of [`LegacyParam::games`]. The converter
    /// names a package from its title, dropping "I wanna" and a trailing version
    /// (`rely-the-needle-4-2` is `rely_the_needle`); a hand-written port may keep the slug's own
    /// underscores (`rely_the_needle_4_2`). Both name the game, so both are accepted.
    pub fn allows(&self, package_id: &str) -> bool {
        self.games.iter().any(|game| package_in_game(package_id, game))
    }
}

impl ParamSpec {
    /// The param is required (the default is optional).
    pub(crate) const fn required(mut self) -> Self {
        self.required = true;
        self
    }
}

/// A flag param (`visible`, `solid`, ...).
pub(crate) const fn flag(name: &'static str) -> ParamSpec {
    ParamSpec {
        name,
        ty: ParamType::Bool,
        required: false,
        legacy: None,
    }
}

/// A number param. Its range, when the kind has one, is checked by the kind's `init_state`.
pub(crate) const fn real(name: &'static str) -> ParamSpec {
    ParamSpec {
        name,
        ty: ParamType::Real,
        required: false,
        legacy: None,
    }
}

/// An enum param (`mode`, `variant`, ...).
pub(crate) const fn enumerated(name: &'static str, words: &'static [&'static str]) -> ParamSpec {
    ParamSpec {
        name,
        ty: ParamType::Enum(words),
        required: false,
        legacy: None,
    }
}

/// A move param's legacy marker (#1076, #1375).
pub(crate) const fn legacy(
    mut spec: ParamSpec,
    games: &'static [&'static str],
    values: Option<&'static [&'static str]>,
    issue: u16,
) -> ParamSpec {
    spec.legacy = Some(LegacyParam { games, values, issue });
    spec
}

/// Whether a snake_case package id names the survey game `slug`.
fn package_in_game(package_id: &str, slug: &str) -> bool {
    let underscored = slug.replace('-', "_");
    if package_id == underscored {
        return true;
    }
    // Drop a trailing run of numeric components (`rely_the_needle_4_2` -> `rely_the_needle`).
    let mut trimmed = underscored.as_str();
    while let Some((head, tail)) = trimmed.rsplit_once('_') {
        if tail.is_empty() || !tail.bytes().all(|b| b.is_ascii_digit()) {
            break;
        }
        trimmed = head;
    }
    package_id == trimmed
}

/// Type of a built-in parameter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ParamType {
    /// A real.
    Real,
    /// A flag.
    Bool,
    /// One of these words.
    Enum(&'static [&'static str]),
    /// A room id.
    Room,
    /// A kind id.
    Kind,
    /// A sound id.
    Sound,
    /// Free text (a sign's message).
    Text,
    /// A particle system definition (`particles/<id>.toml`).
    Particles,
    /// A collision class by its package name (`block`, `platform`, ...).
    Class,
    /// A list of values of the inner type (`system = ["a", "b"]`); a single value is a list of
    /// one, and an empty list is a load error, except for a list of [`ParamType::Class`], where
    /// empty says "none" (blood `stops_on`).
    List(&'static ParamType),
}

/// A param set a built-in cannot use.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
#[error("param {param}: {message}")]
pub struct ParamError {
    /// The param name.
    pub param: String,
    /// What is wrong.
    pub message: String,
}

/// A real param, `None` when absent. A param of another type is a [`ParamError`].
pub(crate) fn param_real(p: &Params, name: &str) -> Result<Option<Real>, ParamError> {
    match p.0.get(name) {
        None => Ok(None),
        Some(ParamValue::Real(r)) if r.is_finite() => Ok(Some(*r)),
        Some(_) => Err(param_error(name, "must be a finite number")),
    }
}

/// A flag param, `None` when absent.
pub(crate) fn param_bool(p: &Params, name: &str) -> Result<Option<bool>, ParamError> {
    match p.0.get(name) {
        None => Ok(None),
        Some(ParamValue::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(param_error(name, "must be true or false")),
    }
}

/// An enum param: one of `allowed`, `None` when absent.
pub(crate) fn param_enum<'a>(
    p: &'a Params,
    name: &str,
    allowed: &[&str],
) -> Result<Option<&'a str>, ParamError> {
    match p.0.get(name) {
        None => Ok(None),
        Some(ParamValue::Str(s)) if allowed.contains(&s.as_str()) => Ok(Some(s.as_str())),
        Some(_) => Err(param_error(
            name,
            &format!("must be one of {}", allowed.join(", ")),
        )),
    }
}

/// A kind param, `None` when absent.
pub(crate) fn param_kind(p: &Params, name: &str) -> Result<Option<KindId>, ParamError> {
    match p.0.get(name) {
        None => Ok(None),
        Some(ParamValue::Kind(k)) => Ok(Some(*k)),
        Some(_) => Err(param_error(name, "must name a kind")),
    }
}

/// A [`ParamError`].
pub(crate) fn param_error(name: &str, message: &str) -> ParamError {
    ParamError {
        param: name.to_owned(),
        message: message.to_owned(),
    }
}

/// The built-in state of instance `me`, if it has one.
pub(crate) fn state_of<'a>(ctx: &'a Ctx<'_>, me: InstId) -> Option<&'a BuiltinState> {
    match &ctx.w.get(me)?.state {
        KindState::Builtin(s) => Some(s),
        _ => None,
    }
}

/// The built-in state of instance `me`, for changing it.
pub(crate) fn state_mut<'a>(ctx: &'a mut Ctx<'_>, me: InstId) -> Option<&'a mut BuiltinState> {
    match &mut ctx.w.get_mut(me)?.state {
        KindState::Builtin(s) => Some(s),
        _ => None,
    }
}

/// The base built-in of instance `me`'s kind. An unknown instance or kind is an invariant break.
fn base_of(ctx: &Ctx, me: InstId) -> Result<Builtin, SimError> {
    let inst = ctx
        .w
        .get(me)
        .ok_or_else(|| SimError::invariant(format!("event for unknown instance {}", me.0)))?;
    let kind = ctx
        .def
        .kind(inst.kind)
        .ok_or_else(|| SimError::invariant(format!("instance {} has unknown kind {}", me.0, inst.kind.0)))?;
    Ok(kind.base)
}

/// Runs one event on a built-in instance, in the built-in's own file (the one table,
/// `def::traits`).
pub fn on_event(ctx: &mut Ctx, me: InstId, ev: &EventKind) -> Result<Flow, SimError> {
    let base = base_of(ctx, me)?;
    (crate::def::traits::traits(base).on_event)(ctx, me, ev)
}

/// What a kind with this base handles. The kid's set depends on the physics profile, so the
/// loader calls `kid::event_set(&def.physics)` for `Builtin::Kid`; this gives an empty set for
/// it, as for `Inert`.
pub fn event_set(b: Builtin, kind: &KindDef) -> EventSet {
    // The one trait table (`def::traits`) owns each kind's event builder.
    (crate::def::traits::traits(b).events)(kind)
}

/// The params [`event_set`] reads for a built-in. A kind's event set is fixed at load, so a
/// placed instance that sets one of these to pick another event set than its kind's gets a
/// derived kind with that set, as for the params that pick a class (`def::class::class_params`,
/// the loader, #853); a script spawn that sets them uses that derived kind or fails
/// (`script::inst`). The `event_set_params_cover_event_set` test checks the list.
pub fn event_set_params(b: Builtin) -> &'static [&'static str] {
    // The one trait table (`def::traits`) owns the event-selection params.
    crate::def::traits::traits(b).event_params
}

/// The params a built-in accepts. The kid takes none (its settings are the physics profile).
pub fn param_specs(b: Builtin) -> &'static [ParamSpec] {
    (crate::def::traits::traits(b).params)()
}

/// The initial state of a new built-in instance from its params. The kid's state is
/// `KindState::Kid`, so `Kid` gives `Stateless` here, as do `Probe` and `Inert`.
pub fn init_state(b: Builtin, params: &Params) -> Result<BuiltinState, ParamError> {
    (crate::def::traits::traits(b).init)(params)
}
