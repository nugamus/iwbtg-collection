//! Run-wide engine globals: difficulty, deaths, time, save slot number, clear flag
//! (docs/architecture/sim/world.md). `room::start_game` sets `difficulty` from the `StartPoint`.

use serde::{Deserialize, Serialize};

use crate::error::SimError;
use crate::world::Value;

/// The value `global.difficulty` may take, the one rule a ranked start's `difficulty`, room
/// creation code's `set_global` and a script's `global.difficulty = v` share (#568, #1742): a
/// whole number from 0 to 255. `None` for anything else.
pub fn difficulty_of(value: &Value) -> Option<u8> {
    match value {
        Value::Real(r) => {
            let n = r.get();
            (0u8..=255).find(|d| f64::from(*d).total_cmp(&n).is_eq())
        }
        _ => None,
    }
}

/// Run-wide engine globals.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct RunGlobals {
    /// The engines' `global.difficulty`, as the game numbers it. Set by `room::start_game` from
    /// `StartPoint::NewGame`, `StartPoint::Room` or `StartPoint::RoomWithSave`, by a ranked
    /// start's `difficulty` global, by room creation code's `set_global`, by a script's
    /// `global.difficulty = v` (#1742), by the `difficulty_warp` built-in, and by a save load.
    /// It is the one value a script reads as `global.difficulty`.
    pub difficulty: u8,
    /// The death counter (`global.death`). Checked: an overflow halts the sim
    /// (docs/architecture/sim/determinism.md).
    pub deaths: u32,
    /// The play time counter, in the unit the game counts (`global.time`). Checked.
    pub time: u32,
    /// The save slot number (`global.slot`, 1 unless the game has a slot menu).
    pub slot: u8,
    /// The game was cleared (`global.clear`).
    pub clear: bool,
    /// The retry that is waiting in the boot room (see [`BootLoad`]).
    pub boot_load: Option<BootLoad>,
}

/// A `GameRestartViaBoot` retry that has not finished loading (docs/architecture/sim/rooms.md).
///
/// In the original the temp file holds the slot number, and the init object in rInit loads
/// from it in its Step. The sim has no temp file, so this marker is it: `restart::run_restart`
/// sets it, `room::game_restart` keeps it (the file survives `game_restart`, the globals do
/// not), `restart::boot_step` (called by the `world` built-in's Step) counts it down, and
/// `restart::run_reset` deletes it (F2 deletes the temp file).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct BootLoad {
    /// Boot ticks left, counting the tick that loads.
    pub ticks_left: u8,
}

impl RunGlobals {
    /// Adds `n` deaths.
    pub fn add_deaths(&mut self, n: u32) -> Result<(), SimError> {
        self.deaths = self
            .deaths
            .checked_add(n)
            .ok_or_else(|| SimError::overflow("global.death"))?;
        Ok(())
    }

    /// Adds `n` to the play time counter.
    pub fn add_time(&mut self, n: u32) -> Result<(), SimError> {
        self.time = self
            .time
            .checked_add(n)
            .ok_or_else(|| SimError::overflow("global.time"))?;
        Ok(())
    }
}
