//! The event and spawn layer the room sequence runs on. [`EngineHost`](super::EngineHost) is the
//! real one; the tests' recording host implements this trait too. The module is public only with
//! the `test_support` feature (`crate::test_support`).

use crate::def::KindId;
use crate::error::SimError;
use crate::events::EventKind;
use crate::num::Real;
use crate::save::SaveSlot;
use crate::world::{Ctx, Flow, InstId, Instance, SpawnInit, World};

/// The event and spawn layer the room sequence runs on. [`EngineHost`](super::EngineHost) is the
/// real one; tests use a recording host.
pub trait RoomHost {
    /// The instances a phase visits, in dispatch order (`events::dispatch_order`, R2).
    fn dispatch_order(&mut self, w: &World, filter: &dyn Fn(&Instance) -> bool) -> Vec<InstId>;

    /// Runs one event on one instance (`events::dispatch`).
    fn dispatch(&mut self, ctx: &mut Ctx, me: InstId, ev: &EventKind) -> Flow;

    /// Creates an instance and runs its Create unless `init.run_create` is off (`Ctx::spawn`).
    fn spawn(
        &mut self,
        ctx: &mut Ctx,
        kind: KindId,
        x: Real,
        y: Real,
        init: SpawnInit,
    ) -> Result<InstId, SimError>;

    /// Loads a save slot: creates the kid at the saved spot (`save::load_into`).
    fn load_save(&mut self, ctx: &mut Ctx, slot: &SaveSlot) -> Result<InstId, SimError>;
}
