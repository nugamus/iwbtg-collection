//! Which replay the ghost draws, and its bytes (m5 D9/I1, #64).
//!
//! *Your PB*: the ranked board's first run (`stats::Book`), whose stored replay is read from the
//! data area. *Board #1*: the online board's top replay (#59), cached under [`cache_name`]. The
//! two paths differ only in where the bytes come from; both decode to the same [`Replay`] and
//! pass the viewer's `crate::viewer::compatible` checks.

use iwbtg_sim::def::GameDef;
use iwbtg_sim::mods::ModSet;
use iwbtg_sim::replay::Replay;

use crate::settings::Ghost;
use crate::stats::{Book, map_key};
use crate::storage::Store;

/// Who the ghost is, for the card's badge and label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Who {
    Pb,
    Top,
}

/// A decoded, compatible replay and what the card says about it.
#[derive(Clone, Debug)]
pub(crate) struct Picked {
    pub replay: Replay,
    pub who: Who,
    /// When the run finished, seconds since 1970 (display only).
    pub finished_at: u64,
    /// The player's name on a board ghost; `None` for your own PB.
    pub player: Option<String>,
}

/// The PB replay on `map`'s ranked board for `mods`, read from `store`.
///
/// A PB with no stored replay (from before #476) and a replay that is missing, does not decode
/// or does not pass [`crate::viewer::compatible`] is an error: the run goes on without a ghost.
pub(crate) fn pb(
    book: &Book,
    store: &Store,
    def: &GameDef,
    hash: [u8; 32],
    map: &str,
    mods: ModSet,
) -> Result<Picked, String> {
    let run = book
        .board(&map_key(&def.id, map), true, &mods.codes())
        .and_then(|board| board.pb())
        .ok_or("there is no PB on this board")?;
    let name = run.replay.as_deref().ok_or("the PB has no stored replay")?;
    let bytes = store
        .read(name)
        .map_err(|e| format!("the PB replay cannot be read: {e}"))?
        .ok_or_else(|| format!("the PB replay `{name}` is missing"))?;
    let replay = decode(&bytes)?;
    crate::viewer::compatible(&replay, def, hash)
        .map_err(|e| format!("the PB replay cannot be used: {e}"))?;
    Ok(Picked {
        replay,
        who: Who::Pb,
        finished_at: run.finished_at,
        player: None,
    })
}

/// The ghost `store` holds for the board #1 of `map`, decoded and checked. `None` when no bytes
/// are cached; an incompatible cache is an error (the caller logs it once).
pub(crate) fn cached_top(
    store: &Store,
    def: &GameDef,
    hash: [u8; 32],
    map: &str,
    mods: ModSet,
) -> Result<Option<Picked>, String> {
    let name = cache_name(def, map, mods);
    let Some(bytes) = store
        .read(&name)
        .map_err(|e| format!("the cached ghost cannot be read: {e}"))?
    else {
        return Ok(None);
    };
    let replay = decode(&bytes)?;
    crate::viewer::compatible(&replay, def, hash)
        .map_err(|e| format!("the cached ghost cannot be used: {e}"))?;
    Ok(Some(Picked {
        replay,
        who: Who::Top,
        finished_at: 0,
        player: None,
    }))
}

/// The data-area name of the cached board #1 replay for a board: `NM` when no mods.
pub(crate) fn cache_name(def: &GameDef, map: &str, mods: ModSet) -> String {
    format!("online/ghosts/{}/{}/{}.iwbr", def.id, map, mods.codes())
}

/// Which replay to draw. `Off` draws none; `Top` reads the cache (the fetch that fills it is the
/// online module's, #59), and on the web `Top` behaves as `Off`.
pub(crate) fn pick(
    pick: Ghost,
    book: &Book,
    store: &Store,
    def: &GameDef,
    hash: [u8; 32],
    map: &str,
    mods: ModSet,
) -> Result<Option<Picked>, String> {
    match pick {
        Ghost::Off => Ok(None),
        Ghost::Pb => pb(book, store, def, hash, map, mods).map(Some),
        Ghost::Top => {
            #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
            {
                // Board #1 is Off on the web (#64).
                let _ = cached_top(store, def, hash, map, mods);
                Ok(None)
            }
            #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
            {
                cached_top(store, def, hash, map, mods)
            }
        }
    }
}

fn decode(bytes: &[u8]) -> Result<Replay, String> {
    Replay::decode(bytes).map_err(|e| format!("the ghost replay does not decode: {e}"))
}
