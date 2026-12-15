//! Deterministic simulation for IWBTG Collection.
//!
//! No Bevy, no IO, no threads, no clock. The same package and inputs give bit-identical state on
//! Windows, WASM and Linux. See `docs/ARCHITECTURE.md` and the open-question registers in
//! `docs/ARCHITECTURE.mdregister-*.md`.
#![forbid(unsafe_code)]
#![deny(
    clippy::print_stdout,
    clippy::print_stderr,
    clippy::float_cmp,
    clippy::cast_possible_truncation
)]
// The sim never panics on any input (a wasm32 panic aborts the run): production code reports
// errors through SimError instead.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

// Existing modules.
pub mod input;
pub mod mods;
pub mod num;
pub mod replay;
pub mod trace;

// Contracts and their modules.
pub mod alarm;
pub mod anim;
pub mod background;
pub mod builtins;
pub mod collide;
pub mod def;
pub mod draw;
pub mod error;
pub mod events;
pub mod flags;
pub mod hash;
pub mod input_state;
pub mod kid;
pub mod motion;
pub mod output;
pub mod particles;
pub mod path;
pub mod probe;
pub mod restart;
pub mod rng;
pub mod room;
pub mod rules;
pub mod run_globals;
pub mod save;
pub mod script;
#[cfg(feature = "trace-setup")]
pub mod setup;
pub mod sim;
pub mod sound;
pub mod stripped;
mod tick;
pub mod timeline;
pub mod timing;
pub mod view;
pub mod world;

pub use def::GameDef;
pub use error::SimError;
pub use room::StartPoint;
pub use rules::{Runner, RunnerRules};
pub use sim::{Sim, SimOptions, StepResult};
pub use world::{Ctx, SimStatus, World};

/// Stand-ins the tests drive the pipeline with: [`tick`]'s hook set, the recording room host and
/// the `_with` phase entry points. Compiled only for this crate's tests (`cargo build` without
/// the `test_support` feature does not expose it).
#[cfg(any(test, feature = "test_support"))]
pub mod test_support;

/// Changes whenever a sim change could alter any outcome, including any Rhai upgrade and any
/// state-hash encoding change (`HASH_LAYOUT`) (architecture "Versions").
///
/// 1: the first sim. 2: `HASH_LAYOUT` 3, the named RNG streams added to the hashed state
/// (#1157/#1292, bumped by #1303). 3: `HASH_LAYOUT` 4, the package key bindings added to the
/// hashed state (#1954). 4: `HASH_LAYOUT` 5, the room background layers added to the hashed
/// state (#570).
pub const SIM_VERSION: u32 = 4;

/// The freeze point (docs/ARCHITECTURE.md): the first `SIM_VERSION` whose outcomes are
/// kept. `None` until the freeze, and the bump check (`tests/sim_version_bump.rs`) is inert. Once
/// set, a change to any pinned golden hash without a `SIM_VERSION` bump fails that test and
/// `cargo xtask repin`.
pub const SIM_VERSION_FREEZE: Option<u32> = None;
