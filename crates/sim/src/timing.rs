//! Timing triggers and splits (docs/ARCHITECTURE.md row 16; docs/ARCHITECTURE.md).
//!
//! Timing counts ticks, never rendered frames. Evaluated at tick row 16.
//!
//! The chain is `start`, then each stage in order, then the map's unordered `required` entries
//! (a ranked run only), then `end`. A trigger fires at most once. Nothing fires before `start`.
//! A stage is looked at only after the stage before it fired, so stages never fire out of order;
//! a requirement fires on the first tick its condition holds, whichever order the run reaches
//! them. Several triggers may fire in one tick (they are listed in chain order with the same
//! tick). `end` may fire with stages or requirements still unreached; its index is still
//! `stages.len() + required.len() + 1`. After `end` fired, nothing fires.
//!
//! Split indices: 0 is the start, `1..=stages.len()` the stages, `stages.len()+1..=+required.len()`
//! the requirements by their declaration order, and the end last. A hub map's requirement splits
//! therefore appear in `required`, not index, order: they are recorded in the order reached.
//!
//! A ranked (stripped) run whose `end` fires with content missing is not a clear:
//! [`TimingDef::missing`] names the unreached stage ids (when `require_stages`) and requirement
//! ids. A Play original run ignores `require_stages` and `required`, so Classic is unaffected.
//!
//! The tick of a split is `World::tick` after row 16's increment: the number of ticks run so far.
//! So `run_start` fires at tick 1 (the first tick of a new game) and a run's time is
//! `end.tick - start.tick`.
//!
//! Trigger conditions: `run_start` is true at once; `run_end` is true in the tick `game_clear`
//! (or anything else) called [`raise_run_end`]; `enter_room(r)` is true while the world is in
//! room `r` at row 16, which is the first tick after the room change (or the start of the run
//! in that room) because the chain only looks at it once the trigger before it fired.

use serde::{Deserialize, Serialize};

use crate::def::{GameDef, RoomId};
use crate::error::SimError;
use crate::stripped::PlayMode;
use crate::world::{Value, World};

/// One trigger from the `[timing]` vocabulary.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum TimingTrigger {
    /// The run starts (first tick of a new game).
    RunStart,
    /// The run ends (`game_clear` raised it).
    RunEnd,
    /// The kid enters this room.
    EnterRoom(RoomId),
}

/// One stage split: its package id and the trigger that ends it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct StageDef {
    /// The stage id, from `[timing].stages` or a map's. Reported when the stage is unreached.
    pub id: String,
    /// The trigger that ends the stage.
    pub trigger: TimingTrigger,
}

/// One unordered requirement of a map (docs/format/game.md, Timing triggers): content a ranked
/// run must reach before `end`, in any order.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Requirement {
    /// The kid's world is in this room; the first tick it is counts.
    EnterRoom(RoomId),
    /// The package global `name` is set, or its `index`th element when `index` is given.
    Global {
        /// The global's GML name.
        name: String,
        /// The array index, when the requirement names an element.
        index: Option<usize>,
    },
}

impl Requirement {
    /// The id `replay verify` reports when this requirement was not reached: the room's id, or
    /// `name[index]`.
    pub fn id(&self, def: &GameDef) -> String {
        match self {
            Requirement::EnterRoom(room) => def
                .room(*room)
                .map_or_else(|| format!("#{}", room.0), |r| r.name.clone()),
            Requirement::Global { name, index } => match index {
                Some(index) => format!("{name}[{index}]"),
                None => name.clone(),
            },
        }
    }

    /// Whether the requirement's condition holds in `w`. A global counts as set when it has a
    /// value that is not [`Value::None`], the rule flags use (`crate::flags`); an indexed one
    /// needs its element to be set.
    fn fired(&self, def: &GameDef, w: &World) -> bool {
        match self {
            Requirement::EnterRoom(room) => w.room == *room,
            Requirement::Global { name, index } => {
                let Some(id) = crate::room::known_var(def, w, name) else {
                    return false;
                };
                let Some(value) = w.globals.get(&id) else {
                    return false;
                };
                match index {
                    None => !matches!(value, Value::None),
                    Some(index) => value
                        .as_array()
                        .and_then(|items| items.get(*index))
                        .is_some_and(|element| !matches!(element, Value::None)),
                }
            }
        }
    }
}

/// The game's `[timing]` table, or one map's chain over it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct TimingDef {
    /// Starts the timer.
    pub start: TimingTrigger,
    /// Stops the timer; a verified run must reach it.
    pub end: TimingTrigger,
    /// Stage splits, in order.
    pub stages: Vec<StageDef>,
    /// A ranked run must fire every stage before `end` (docs/format/game.md, Timing triggers).
    /// Play original ignores it.
    #[serde(default)]
    pub require_stages: bool,
    /// Unordered requirements a ranked run must each reach once before `end`. Play original
    /// ignores them.
    #[serde(default)]
    pub required: Vec<Requirement>,
}

impl Default for TimingDef {
    fn default() -> TimingDef {
        TimingDef {
            start: TimingTrigger::RunStart,
            end: TimingTrigger::RunEnd,
            stages: Vec::new(),
            require_stages: false,
            required: Vec::new(),
        }
    }
}

impl TimingDef {
    /// The ids of required content `state` has not reached: every stage when `require_stages`
    /// is set, and every `required` entry that has not fired. Empty for a map that requires
    /// nothing. A ranked run whose `end` fired with any of these is not a clear.
    pub fn missing(&self, def: &GameDef, state: &TimingState) -> Vec<String> {
        let mut out = Vec::new();
        if self.require_stages {
            out.extend(
                self.stages
                    .iter()
                    .skip(usize::from(state.stages_done))
                    .map(|stage| stage.id.clone()),
            );
        }
        for (i, requirement) in self.required.iter().enumerate() {
            if !u16::try_from(i).is_ok_and(|i| state.required_done.contains(&i)) {
                out.push(requirement.id(def));
            }
        }
        out
    }
}

/// A split: which trigger fired, at which tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Split {
    /// 0 is the start, `1..=stages.len()` the stages, the requirements next by declaration
    /// index, and `stages.len() + required.len() + 1` the end.
    pub index: u16,
    /// The tick it fired at.
    pub tick: u64,
}

/// Timing state kept in `World::timing` (hashed with the world).
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct TimingState {
    /// Set by [`raise_run_end`] (`game_clear` and anything else that ends the run); read and
    /// cleared by [`evaluate`] at tick row 16.
    pub run_end_raised: bool,
    /// The `start` trigger fired.
    pub started: bool,
    /// A stripped run's timer has started: set by the first tick whose frame has any action
    /// (`stripped::begin_tick`, docs/decisions/0006-product.md, Two ways to play each game). Play original
    /// counts from its start trigger and leaves this false.
    #[serde(default)]
    pub timer_started: bool,
    /// How many stage triggers fired; the next one to look at.
    pub stages_done: u16,
    /// The `end` trigger fired.
    pub ended: bool,
    /// Ranked time: ticks run while the timer ran (after `start`, up to and including the tick
    /// `end` fired in) and no cutscene or dialogue region held (`stripped::begin_tick`, #34).
    /// With the frozen ticks it adds up to `end.tick - start.tick`.
    #[serde(default)]
    pub ranked_ticks: u64,
    /// Ticks the timer ran while a region held: frozen, not ranked time (#34).
    #[serde(default)]
    pub frozen_ticks: u64,
    /// Per dialogue region (`StrippedDef::dialogues`, same order): ticks it has held since it
    /// began or since the last press of its `advance`. Empty until a stripped run's first tick,
    /// and in Play original.
    #[serde(default)]
    pub dialogue_waits: Vec<u32>,
    /// The `required` entries that fired, by their index in the map's `required`, in the order
    /// reached (a hub map's requirement splits). Empty in Play original, which ignores them.
    #[serde(default)]
    pub required_done: Vec<u16>,
}

/// Raises the `run_end` trigger for this tick's row 16. The `game_clear` built-in calls
/// this; nothing else needs to know how timing works.
pub fn raise_run_end(w: &mut World) {
    w.timing.run_end_raised = true;
}

/// Tick row 16: the splits whose trigger fired this tick. Updates `World::timing`, so a
/// trigger fires once (a stage split is not repeated on later ticks in the same room).
pub fn evaluate(w: &mut World, def: &GameDef) -> Result<Vec<Split>, SimError> {
    // A raise only counts for the tick it was made in.
    let raised = std::mem::take(&mut w.timing.run_end_raised);
    let mut out = Vec::new();
    if w.timing.ended {
        return Ok(out);
    }
    let timing = def.map_timing(w.map);
    let fired = |t: TimingTrigger, w: &World| match t {
        TimingTrigger::RunStart => true,
        TimingTrigger::RunEnd => raised,
        TimingTrigger::EnterRoom(r) => w.room == r,
    };
    let tick = w.tick;
    if !w.timing.started {
        if !fired(timing.start, w) {
            return Ok(out);
        }
        w.timing.started = true;
        out.push(Split { index: 0, tick });
    }
    while let Some(stage) = timing.stages.get(usize::from(w.timing.stages_done)) {
        if !fired(stage.trigger, w) {
            break;
        }
        w.timing.stages_done = w
            .timing
            .stages_done
            .checked_add(1)
            .ok_or_else(|| SimError::overflow("timing stages"))?;
        out.push(Split {
            index: w.timing.stages_done,
            tick,
        });
    }
    if w.mode == PlayMode::Stripped {
        let base = u16::try_from(timing.stages.len()).map_err(|_| SimError::overflow("timing stages"))?;
        for (i, requirement) in timing.required.iter().enumerate() {
            let i = u16::try_from(i).map_err(|_| SimError::overflow("timing requirements"))?;
            if w.timing.required_done.contains(&i) || !requirement.fired(def, w) {
                continue;
            }
            w.timing.required_done.push(i);
            // Requirement `i` keeps its declaration index; the splits list keeps reached order.
            let index = base
                .checked_add(i)
                .and_then(|index| index.checked_add(1))
                .ok_or_else(|| SimError::overflow("timing requirements"))?;
            out.push(Split { index, tick });
        }
    }
    if fired(timing.end, w) {
        w.timing.ended = true;
        let count = timing
            .stages
            .len()
            .checked_add(timing.required.len())
            .and_then(|n| n.checked_add(1))
            .ok_or_else(|| SimError::overflow("timing stages"))?;
        let index = u16::try_from(count).map_err(|_| SimError::overflow("timing stages"))?;
        out.push(Split { index, tick });
    }
    Ok(out)
}
