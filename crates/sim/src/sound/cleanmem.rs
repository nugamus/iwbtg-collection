//! CleanMem DLL calls: no-ops (docs/ARCHITECTURE.md). CleanMem only trims the process
//! working set; it has no effect on game state or audio (CLONE_SPEC sound, CleanMem).

use crate::num::Real;
use crate::rules::sound::SoundModel;
use crate::world::Ctx;

/// `halo_shg_clean`: 1 (success), or 0 under [`SoundModel::Stub`]. Does nothing.
pub fn clean(ctx: &Ctx) -> Real {
    if ctx.sound_model() == SoundModel::Stub {
        Real::ZERO
    } else {
        Real::ONE
    }
}

/// `halo_shg_get_mem`: a fixed positive byte count (1 MiB), or 0 under [`SoundModel::Stub`].
pub fn get_mem(ctx: &Ctx) -> Real {
    if ctx.sound_model() == SoundModel::Stub {
        Real::ZERO
    } else {
        Real::new(1_048_576.0)
    }
}
