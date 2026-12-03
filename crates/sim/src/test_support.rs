//! The test-only surface of the sim: the pipeline with explicit [`Hooks`], the room sequence on a
//! recording [`RoomHost`], and the probe kinds' state. Compiled only for this crate's tests; a
//! build without the `test_support` feature does not expose it.
//!
//! The production paths are the `Sim` tick split (`tick::run_rows` / `tick::finish_tick`),
//! `events::run_phase`, `events::collision_phase`, `room::start_game` and
//! `room::perform_change`, which always use [`Hooks::ENGINE`] and `room::EngineHost`.

pub use crate::room::host::RoomHost;

/// The tick pipeline, its hook set and the phase entry points, for tests that stand in for the
/// engine's modules.
pub mod tick {
    pub use crate::tick::*;
}

use crate::events::Phase;
use crate::room::{RoomRequest, StartPoint};
use crate::tick::Hooks;
use crate::world::{Ctx, Flow};

/// [`crate::events::run_phase`] with explicit hooks.
pub fn run_phase_with(ctx: &mut Ctx, phase: Phase, hooks: &Hooks) -> Flow {
    crate::events::run_phase_with(ctx, phase, hooks)
}

/// [`crate::events::collision_phase`] with explicit hooks.
pub fn collision_phase_with(ctx: &mut Ctx, hooks: &Hooks) -> Flow {
    crate::events::collision_phase_with(ctx, hooks)
}

/// [`crate::room::start_game`] on an explicit host.
pub fn start_game_with<H: RoomHost + ?Sized>(
    ctx: &mut Ctx,
    start: &StartPoint,
    host: &mut H,
) -> Result<(), crate::error::SimError> {
    crate::room::start_game_with(ctx, start, host)
}

/// [`crate::room::perform_change`] on an explicit host.
pub fn perform_change_with<H: RoomHost + ?Sized>(
    ctx: &mut Ctx,
    req: RoomRequest,
    host: &mut H,
) -> Result<(), crate::error::SimError> {
    crate::room::perform_change_with(ctx, req, host)
}
