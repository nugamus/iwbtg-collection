//! The state hash (docs/ARCHITECTURE.md).
//!
//! BLAKE3 over the postcard encoding of a canonical [`HashView`] borrowed from the `World`: every
//! hashed field in a fixed order, `setup_applied` included, `output`, the grid, the per-tick
//! `room_requests` counter and the client's `particle_defs` (#866) and `particle_clears` (#883)
//! tables excluded. The RNG stream layout and each named stream's state are hashed (`streams`),
//! so a replay observes them (#1157). Postcard writes lengths as varints and reals as their
//! little-endian bits, so wasm32 and x86_64 give the same bytes. `std::hash` and its hashers are
//! never used here.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::def::{RoomId, VarId};
use crate::input_state::InputState;
use crate::num::Real;
use crate::particles::Particles;
use crate::rng::{Rng, RngStreams};
use crate::room::RoomRequests;
use crate::save::SaveSlot;
use crate::sound::SoundState;
use crate::stripped::PlayMode;
use crate::timing::TimingState;
use crate::view::View;
use crate::world::{EngineGlobals, InstId, Instance, SimStatus, Value, World};

/// Version of the [`HashView`] layout. Part of the hashed bytes, so a layout change can never
/// match an old hash by accident.
pub const HASH_LAYOUT: u32 = 5;

/// Replay checkpoints are taken every this many ticks (architecture "Replays").
pub const CHECKPOINT_INTERVAL: u64 = 500;

/// Every hashed part of a `World`, in a fixed order.
#[derive(Serialize)]
pub struct HashView<'a> {
    pub(crate) layout: u32,
    pub(crate) tick: u64,
    pub(crate) room: RoomId,
    pub(crate) room_tick: u64,
    pub(crate) room_speed: Real,
    pub(crate) instances: &'a [Instance],
    pub(crate) room_entry: &'a BTreeMap<InstId, u64>,
    pub(crate) next_entry: u64,
    pub(crate) next_id: u64,
    pub(crate) var_names: &'a BTreeMap<String, VarId>,
    pub(crate) globals: &'a BTreeMap<VarId, Value>,
    pub(crate) engine: &'a EngineGlobals,
    pub(crate) rng: &'a Rng,
    pub(crate) streams: &'a RngStreams,
    pub(crate) input: &'a InputState,
    pub(crate) input_bindings: &'a crate::input::InputBindings,
    pub(crate) views: &'a [View; 8],
    pub(crate) backgrounds: &'a [crate::background::Background],
    pub(crate) pending: &'a RoomRequests,
    pub(crate) persistent_rooms: &'a BTreeMap<RoomId, Vec<Instance>>,
    /// The save in the slot `global.savenum` names, encoded as the one `Option<SaveSlot>` was
    /// before the three-slot select (#100), so existing hashes do not move.
    pub(crate) save: Option<&'a SaveSlot>,
    pub(crate) sound: &'a SoundState,
    pub(crate) timing: &'a TimingState,
    pub(crate) particles: &'a Particles,
    pub(crate) status: &'a SimStatus,
    pub(crate) mode: PlayMode,
    pub(crate) map: u16,
    pub(crate) setup_applied: bool,
}

impl<'a> HashView<'a> {
    /// The view of `w`.
    pub fn of(w: &'a World) -> HashView<'a> {
        w.hash_view()
    }
}

/// A postcard flavor that feeds BLAKE3 instead of a buffer.
struct Blake3Flavor(blake3::Hasher);

impl postcard::ser_flavors::Flavor for Blake3Flavor {
    type Output = blake3::Hasher;

    fn try_push(&mut self, data: u8) -> postcard::Result<()> {
        self.0.update(&[data]);
        Ok(())
    }

    fn try_extend(&mut self, data: &[u8]) -> postcard::Result<()> {
        self.0.update(data);
        Ok(())
    }

    fn finalize(self) -> postcard::Result<blake3::Hasher> {
        Ok(self.0)
    }
}

/// The 32-byte state hash. Replay checkpoints store the first 16 bytes.
///
/// Serializing the view cannot fail for these types; if it ever did, the hash covers a fixed
/// marker and the error text instead, so the result is still deterministic and never equals a
/// real state's hash.
pub fn state_hash(w: &World) -> [u8; 32] {
    match postcard::serialize_with_flavor(&HashView::of(w), Blake3Flavor(blake3::Hasher::new())) {
        Ok(h) => *h.finalize().as_bytes(),
        Err(e) => {
            let mut h = blake3::Hasher::new();
            h.update(b"iwbtg-sim state hash: serialization failed: ");
            h.update(e.to_string().as_bytes());
            *h.finalize().as_bytes()
        }
    }
}

/// The replay checkpoint at this tick: the first 16 bytes of [`state_hash`] on ticks that are
/// a multiple of [`CHECKPOINT_INTERVAL`] (tick 0 included), else `None` (tick row 16).
pub fn checkpoint(w: &World) -> Option<[u8; 16]> {
    if !w.tick.is_multiple_of(CHECKPOINT_INTERVAL) {
        return None;
    }
    let full = state_hash(w);
    let mut out = [0u8; 16];
    out.copy_from_slice(full.get(..16)?);
    Some(out)
}
