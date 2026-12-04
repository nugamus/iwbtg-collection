//! Game package reading and validation (docs/format/v0.md).
//!
//! A package is read into [`PackageFiles`] (path to bytes), so the client, the server and WASM
//! share one code path. [`check()`] validates it and returns readable [`Diagnostic`]s with file,
//! line and column. [`load_game`] turns it into the `GameDef` the sim runs (docs/format/v0.md).
#![forbid(unsafe_code)]

pub mod art;
pub mod check;
pub mod compat;
pub mod developer;
pub mod diag;
pub mod engine_pack;
pub mod files;
pub mod fmt;
pub mod ids;
pub mod iwbz;
pub mod key_art;
pub mod manifest;
pub mod migrate;
pub mod number;
/// The `iwbtg pkg` commands (#1120): the binary in `crates/tools` registers them.
pub mod pkg_cmd;
#[cfg(feature = "schema")]
pub mod schema;

// Loader (docs/format/v0.md).
pub mod load;
pub mod masks;
pub mod objects;
pub mod order;
pub mod params;
pub mod particles;
pub mod paths;
pub mod physics;
pub mod reach;
/// The signed removal list, shared by the server and `iwbtg removals sign`.
#[cfg(feature = "removal")]
pub mod removal;
pub mod rooms;
pub mod sounds;
pub mod sprites;
pub mod text;
pub mod ties;
pub mod timelines;
pub mod tracemap;
pub mod tricks;
pub mod vars;
/// Replay verification, shared by `iwbtg replay verify` and the server.
pub mod verify;

pub use check::check;
pub use developer::{DeveloperMode, DeveloperSource, resolve};
pub use diag::{Diagnostic, Severity, has_errors};
pub use files::{LoadError, PackageFiles, content_hash_asset, content_hash_file};
pub use load::{LoadMode, load_game};
pub use manifest::{FORMAT_VERSION, Manifest};
