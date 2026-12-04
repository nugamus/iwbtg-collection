//! The save slots between sessions (docs/ARCHITECTURE.md, Globals and save slot), kept through
//! `storage.rs`: files natively, browser storage on the web. The sim keeps the slots in its
//! state and never touches files; the client writes each whenever it changes, so closing the
//! window keeps the game's saves like the originals' save files. A Classic run never reads them
//! to choose a start (#1620): Play opens the game as it starts, and the game's own menu reads the
//! saves for Continue (#100). Practice still offers slot 1's spot as a start ([`start_point`]).
//!
//! Three entries per game, the template's numbered save slots (`saves/<game id>.save` for slot 1,
//! `<game id>.2.save` and `<game id>.3.save` for the other two) in the data area: postcard bytes
//! of [`SaveFile`], the versioned package provenance plus a [`Checkpoint`] (the same encoding a
//! replay's `FromSave` carries). The checkpoint names the room by its stable package name, resolved to
//! the package's current [`RoomId`] on load, so adding or reordering rooms does not move a save
//! into another room (adding a boot room did exactly that, #1144), and a save in a
//! room that is not gameplay is refused. The package id and revision decide whether this build
//! may read the save at all: a save from another package or another built-in revision is
//! refused rather than resumed under rules it was not written for (#1019). A package renamed
//! after a save was written names its old ids in `previous_ids`; the client finds the file
//! under one of them, resumes it and moves it to the current id (#1187). The version 2
//! envelope (#1019) and version 1 (#1145) migrate on read; neither recorded the precision, so
//! the migration infers it from the room's profile. Version 3 (#1384) carried a format 1
//! checkpoint, which had no progress flags; version 4 (#1775) carried a format 2 checkpoint,
//! which had no saved package globals. Both migrate to the current checkpoint with none. A file
//! that does not parse as a versioned
//! envelope (an older build's raw slot) is refused; the bytes are kept beside it as `<name>.old`.
//! Every refusal is one warning and an empty slot, never a silent resume. `--no-save-file` never
//! reads or writes them. On top of that flag, [`persist`] watches the run's own
//! [`PlayMode`](iwbtg_sim::stripped::PlayMode): a `Stripped` (Time Attack) run never writes the
//! files, whichever way it started, so a Time Attack run picked in game select cannot overwrite
//! the Classic saves with a save point or a retry (#1763). A `Original` (Classic) run keeps the
//! files; they are the game's own saves (#1620). The client never reads them to choose a run's
//! start:
//! Time Attack always starts a new game and Classic opens the game as it starts (#1620), so
//! neither mode reads the files to start; only practice offers slot 1's saved spot
//! ([`start_point`]), and practice is a Classic start. The shelf checks only whether any exists,
//! to tell a save with no Classic stats apart from an unplayed game (#1743); an
//! isolated test run keeps neither the stats nor this check, so a capture still does not depend
//! on the machine's save state (#1286).

use std::sync::OnceLock;

use bevy::prelude::*;
use iwbtg_sim::def::{GameDef, RoomId};
use iwbtg_sim::room::StartPoint;
use iwbtg_sim::save::{Checkpoint, CheckpointError, RoomKey, SavePrecision, SaveSlot, SaveSlots};
use iwbtg_sim::stripped::PlayMode;
use serde::{Deserialize, Serialize};

/// The only save format this build reads and writes.
const VERSION: u8 = 5;

/// The envelope that carried a format 2 checkpoint (#1775): read and migrated, so a save written
/// before saved package globals keeps loading.
const VERSION_CHECKPOINT_V2: u8 = 4;

/// The envelope that carried a format 1 checkpoint (#1384): read and migrated, so a save written
/// before progress flags keeps loading.
const VERSION_CHECKPOINT_V1: u8 = 3;

/// The #1019 envelope: package id and revision, room name and the sim slot, but no checkpoint.
const VERSION_SAVE_SLOT: u8 = 2;

/// The #1145 envelope: the room name and the sim slot, with no provenance.
const VERSION_NAMED_ROOM: u8 = 1;

/// What a save file holds: the shared [`Checkpoint`] payload (the same versioned encoding a
/// replay's `FromSave` carries) and the package provenance that decides whether this build may
/// read it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
struct SaveFile {
    /// This format's version, [`VERSION`].
    version: u8,
    /// The package that wrote the save (`GameDef::id`).
    package: String,
    /// The built-in behavior revision the save was written under (`GameDef::engine_rev`).
    engine_rev: u16,
    /// The checkpoint, whose room is a stable name resolved on load.
    checkpoint: Checkpoint,
}

/// The version 2 envelope (#1019): package provenance and the sim slot under a room name.
#[derive(Serialize, Deserialize)]
struct SaveFileV2 {
    /// [`VERSION_SAVE_SLOT`], consumed to reach the fields after it.
    #[allow(
        dead_code,
        reason = "the version byte is consumed by the encoding, not read here"
    )]
    version: u8,
    /// The package that wrote the save.
    package: String,
    /// The built-in behavior revision the save was written under.
    engine_rev: u16,
    /// `RoomDef::name`.
    room: String,
    /// The sim's saved slot.
    slot: SaveSlot,
}

/// The version 1 envelope (#1145): the sim's slot and the saved room's name, with no
/// provenance. Read only, to migrate a save written before [`SaveFileV2`] recorded it.
#[derive(Serialize, Deserialize)]
struct SaveFileV1 {
    /// [`VERSION_NAMED_ROOM`], consumed to reach the fields after it.
    #[allow(
        dead_code,
        reason = "the version byte is consumed by the encoding, not read here"
    )]
    version: u8,
    /// `RoomDef::name`.
    room: String,
    /// The sim's saved slot.
    slot: SaveSlot,
}

use crate::storage::{self, Store};
use crate::view::Game;

/// The save file's command-line flags (main.rs flattens each module's group, #530).
#[derive(clap::Args, Debug, Clone, Copy, Default)]
pub struct SaveArgs {
    /// Never read or write the save file: always start a new game (ranked runs, checks).
    #[arg(long)]
    pub no_save_file: bool,
}

/// The save file's place in the module list (main.rs): its flags and plugin. A ranked run always
/// turns the file off, so `prepare` folds that into the flags before the plugin reads them.
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = SaveArgs;

    fn prepare(args: &mut SaveArgs, startup: &crate::registration::Startup) -> Result<(), String> {
        args.no_save_file |= startup.ranked;
        configure(args);
        Ok(())
    }

    fn add(app: &mut bevy::prelude::App, _args: SaveArgs, _startup: &crate::registration::Startup) {
        app.add_plugins(SavePlugin);
    }
}

static OPTIONS: OnceLock<SaveArgs> = OnceLock::new();

/// Called by `main` before the game starts.
pub fn configure(args: &SaveArgs) {
    let _ = OPTIONS.set(*args);
}

fn enabled() -> bool {
    !OPTIONS.get().is_some_and(|o| o.no_save_file)
}

/// Whether this run keeps the client save file: only a Classic (`PlayMode::Original`) run does.
/// A Time Attack (`Stripped`) run is ranked whichever way it started, so its save points and
/// retries never reach the file, even without `--ranked` (#1763). `--ranked` still turns the
/// whole module off (`enabled`), so a headless check writes nothing at all.
fn keeps_save_file(mode: PlayMode) -> bool {
    mode == PlayMode::Original
}

/// A game's save in the data area of [`storage`] (native:
/// `<data folder>/iwbtg-collection/saves/<game id>.save`; web: a `localStorage` entry).
pub fn name_for(game_id: &str) -> String {
    format!("saves/{game_id}.save")
}

/// The file for save slot `slot` (1 to 3, the template's three numbered slots, MENU-013). Slot 1
/// keeps the pre-#100 name so an existing save keeps loading; the other slots add their number.
pub fn name_for_slot(game_id: &str, slot: u8) -> String {
    match slot {
        1 => name_for(game_id),
        n => format!("saves/{game_id}.{n}.save"),
    }
}

/// Whether a save exists for `game_id` or an id it was published under before a rename
/// ([`GameDef::previous_ids`]), without decoding it: the shelf asks so a save copied in from
/// another install, which has no Classic stats yet, reads `No stats yet` instead of `Not
/// started` (#1743). It never resumes, lists or deletes the save; the game's own menu does that.
/// `--no-save-file` never reads it, so neither does this.
pub fn has_save(game_id: &str, previous_ids: &[String]) -> bool {
    enabled() && Store::data().is_some_and(|store| has_save_in(&store, game_id, previous_ids))
}

/// [`has_save`] with a store, so tests can exercise it without this machine's data folder.
fn has_save_in(store: &Store, game_id: &str, previous_ids: &[String]) -> bool {
    std::iter::once(game_id)
        .chain(previous_ids.iter().map(String::as_str))
        .any(|id| {
            (1..=3).any(|slot| {
                store
                    .read(&name_for_slot(id, slot))
                    .is_ok_and(|bytes| bytes.is_some())
            })
        })
}

/// Reads a save. `Ok(None)` is nothing saved.
pub fn read(store: &Store, name: &str, def: &GameDef) -> Result<Option<SaveSlot>, String> {
    let Some(bytes) = store.read(name)? else {
        return Ok(None);
    };
    let place = store.describe(name);
    Ok(Some(decode(&bytes, def, &place)?))
}

/// Decodes the envelope, checks package and revision provenance, and resolves the checkpoint's
/// stable room name to the current [`RoomId`]. Versions 1 and 2 migrate; neither recorded the
/// checkpoint or the position precision.
fn decode(bytes: &[u8], def: &GameDef, place: &str) -> Result<SaveSlot, String> {
    let version = postcard::take_from_bytes::<u8>(bytes)
        .map(|(version, _)| version)
        .map_err(|e| not_a_save(place, def, bytes, &e.to_string()))?;
    match version {
        VERSION => {
            let file: SaveFile = exact(bytes).map_err(|e| not_a_save(place, def, bytes, &e))?;
            check_provenance(&file.package, file.engine_rev, def, place)?;
            // `to_slot` runs `Checkpoint::validate`, the same entry point the replay's
            // `FromSave` uses, so a foreign checkpoint format is refused identically (#1325).
            resolve(place, file.checkpoint.to_slot(def))
        }
        VERSION_SAVE_SLOT => {
            let file: SaveFileV2 = exact(bytes).map_err(|e| not_a_save(place, def, bytes, &e))?;
            check_provenance(&file.package, file.engine_rev, def, place)?;
            migrate(place, def, file.room, file.slot)
        }
        VERSION_CHECKPOINT_V2 => {
            let (package, engine_rev, checkpoint) =
                decode_checkpoint_v2(bytes).map_err(|e| not_a_save(place, def, bytes, &e))?;
            check_provenance(&package, engine_rev, def, place)?;
            // The upgrade reads a format 2 payload as one with no saved globals (#1775).
            resolve(place, checkpoint.to_slot(def))
        }
        VERSION_CHECKPOINT_V1 => {
            let (package, engine_rev, checkpoint) =
                decode_checkpoint_v1(bytes).map_err(|e| not_a_save(place, def, bytes, &e))?;
            check_provenance(&package, engine_rev, def, place)?;
            // `Checkpoint::decode` reads a format 1 payload as one with no flags (#1384).
            resolve(place, checkpoint.to_slot(def))
        }
        VERSION_NAMED_ROOM => {
            let file: SaveFileV1 = exact(bytes).map_err(|e| not_a_save(place, def, bytes, &e))?;
            // No provenance to compare: the room name is the whole identity a version 1 save
            // carries, and the migration still refuses it if the room is gone or not gameplay.
            migrate(place, def, file.room, file.slot)
        }
        other => Err(unknown_version(place, def, bytes, other)),
    }
}

/// Decodes `bytes` as exactly one `T`. Postcard reads the struct and ignores anything after it,
/// so without this check an appended or unknown field would be silently accepted (#1325).
fn exact<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, String> {
    let (value, rest) = postcard::take_from_bytes::<T>(bytes).map_err(|e| e.to_string())?;
    if !rest.is_empty() {
        return Err(format!("{} trailing bytes", rest.len()));
    }
    Ok(value)
}

/// A version 3 envelope (#1384): the same fields as [`SaveFile`], but its checkpoint is a format
/// 1 payload (no progress flags). Decoded field by field because the checkpoint layout changed
/// with the format, and [`Checkpoint::decode`] accepts both formats and refuses trailing bytes.
fn decode_checkpoint_v1(bytes: &[u8]) -> Result<(String, u16, Checkpoint), String> {
    let (version, rest) = postcard::take_from_bytes::<u8>(bytes).map_err(|e| e.to_string())?;
    if version != VERSION_CHECKPOINT_V1 {
        return Err(format!("not a version {VERSION_CHECKPOINT_V1} envelope"));
    }
    let (package, rest) = postcard::take_from_bytes::<String>(rest).map_err(|e| e.to_string())?;
    let (engine_rev, rest) = postcard::take_from_bytes::<u16>(rest).map_err(|e| e.to_string())?;
    let checkpoint = Checkpoint::decode(rest).map_err(|e| e.to_string())?;
    Ok((package, engine_rev, checkpoint))
}

/// A version 4 envelope (#1775): the same fields as [`SaveFile`], but its checkpoint is a format
/// 2 payload (no saved globals). Decoded field by field because the checkpoint layout changed
/// with the format; the trailing-byte check keeps the payload closed the way [`exact`] does.
fn decode_checkpoint_v2(bytes: &[u8]) -> Result<(String, u16, Checkpoint), String> {
    let (version, rest) = postcard::take_from_bytes::<u8>(bytes).map_err(|e| e.to_string())?;
    if version != VERSION_CHECKPOINT_V2 {
        return Err(format!("not a version {VERSION_CHECKPOINT_V2} envelope"));
    }
    let (package, rest) = postcard::take_from_bytes::<String>(rest).map_err(|e| e.to_string())?;
    let (engine_rev, rest) = postcard::take_from_bytes::<u16>(rest).map_err(|e| e.to_string())?;
    let (checkpoint, rest) =
        postcard::take_from_bytes::<iwbtg_sim::save::CheckpointV2>(rest).map_err(|e| e.to_string())?;
    if !rest.is_empty() {
        return Err(format!("{} trailing bytes", rest.len()));
    }
    Ok((package, engine_rev, checkpoint.upgrade()))
}

fn check_provenance(package: &str, engine_rev: u16, def: &GameDef, place: &str) -> Result<(), String> {
    // A save written before the package was renamed is still this package's (#1187).
    if package != def.id && !def.previous_ids.iter().any(|id| id == package) {
        return Err(format!(
            "{place}: the save belongs to package `{package}`, not `{}`",
            def.id
        ));
    }
    if engine_rev != def.engine_rev {
        return Err(format!(
            "{place}: the save was written under built-in revision {engine_rev}, this build reads {}",
            def.engine_rev
        ));
    }
    Ok(())
}

/// A version 1 or 2 save: build the checkpoint under the room name it stored, inferring the
/// precision from the room's profile (the old envelopes did not record it). The stored position
/// was already quantized, so the inference only labels it.
fn migrate(place: &str, def: &GameDef, room: String, mut slot: SaveSlot) -> Result<SaveSlot, String> {
    let Some(at) = def.rooms.iter().position(|r| r.name == room) else {
        return Err(format!(
            "{place}: the saved room `{room}` is not in this version of the game"
        ));
    };
    let index = u32::try_from(at).map_err(|_| format!("{place}: too many rooms"))?;
    slot.precision = SavePrecision::of_model(def.physics_in(RoomId(index)).save.position.model());
    let checkpoint =
        Checkpoint::from_parts(def, RoomKey(room), &slot).map_err(|e| format!("{place}: {e}"))?;
    resolve(place, checkpoint.to_slot(def))
}

fn resolve(place: &str, slot: Result<SaveSlot, CheckpointError>) -> Result<SaveSlot, String> {
    slot.map_err(|e| format!("{place}: {e}"))
}

/// Whether the bytes are a raw `SaveSlot`, the format before #1145: no envelope, so its first
/// byte is the room index, not a version. Requiring the index to fit this package's rooms keeps
/// a newer envelope from being mistaken for one.
fn raw_slot(def: &GameDef, bytes: &[u8]) -> bool {
    // The shared exact decode: a raw slot with bytes after it is not a raw slot (#1325).
    SaveSlot::decode(bytes)
        .is_ok_and(|slot| usize::try_from(slot.room.0).is_ok_and(|room| room < def.rooms.len()))
}

fn not_a_save(place: &str, def: &GameDef, bytes: &[u8], e: &str) -> String {
    if raw_slot(def, bytes) {
        format!("{place}: an older build's save (a raw save slot); this build reads version {VERSION}")
    } else {
        format!("{place}: not a save file ({e})")
    }
}

fn unknown_version(place: &str, def: &GameDef, bytes: &[u8], version: u8) -> String {
    if raw_slot(def, bytes) {
        format!("{place}: an older build's save (a raw save slot); this build reads version {VERSION}")
    } else {
        format!("{place}: not a save file (format version {version}, this build reads {VERSION})")
    }
}

fn write(store: &Store, name: &str, def: &GameDef, slot: &SaveSlot) -> Result<(), String> {
    // `from_slot` refuses a room this build does not have or that is not gameplay, so this build
    // never writes a save it cannot read.
    let checkpoint = Checkpoint::from_slot(def, slot).map_err(|e| e.to_string())?;
    let file = SaveFile {
        version: VERSION,
        package: def.id.clone(),
        engine_rev: def.engine_rev,
        checkpoint,
    };
    let bytes = postcard::to_stdvec(&file).map_err(|e| e.to_string())?;
    // Natively written beside the file and renamed, so a crash never leaves half a save.
    store.write(name, &bytes)
}

/// The saved spot when a good save exists, else a new game: practice's Save row (`practice.rs`,
/// #1579). A Classic run never calls this (#1620): Play opens the game as it starts. A broken
/// save or unreadable storage is a warning, not an error.
pub fn start_point(def: &GameDef) -> StartPoint {
    let new_game = StartPoint::NewGame { difficulty: 0 };
    if !enabled() {
        return new_game;
    }
    let Some(store) = Store::data() else {
        return new_game;
    };
    start_from(&store, def)
}

/// The read and the warning without the data folder: [`start_point`] with a store, so tests
/// can exercise the refusal path.
fn start_from(store: &Store, def: &GameDef) -> StartPoint {
    let new_game = StartPoint::NewGame { difficulty: 0 };
    match load_slot(store, def, 1) {
        // The envelope's checkpoint already resolved and validated the room and save point, so
        // this names the same room again; the start point carries it unresolved and the sim
        // looks the name up when it starts (#1238).
        Some(slot) => match Checkpoint::from_slot(def, &slot) {
            Ok(checkpoint) => StartPoint::FromSave(checkpoint),
            Err(e) => {
                storage::warn(&format!("ignoring the save file: {e}"));
                new_game
            }
        },
        None => new_game,
    }
}

/// The save files' slots for a Classic run (#1748, #100): the game owns Continue, New game and
/// the files, so the run starts at the game's own first room with these slots already on the
/// world, and the client never resumes at one or chooses a start from them. An empty
/// [`SaveSlots`] when storage is off or no slot has a file; a broken or foreign file is kept
/// beside its save as `<name>.old`, the same warning [`start_point`] uses.
pub fn classic_slots(def: &GameDef) -> SaveSlots {
    let mut slots = SaveSlots::default();
    if !enabled() {
        return slots;
    }
    let Some(store) = Store::data() else {
        return slots;
    };
    for i in 0..slots.slots.len() {
        slots.slots[i] = load_slot(&store, def, i as u8 + 1);
    }
    slots
}

/// Reads slot `slot` for `def`, falling back to a file a rename left under a previous id and
/// moving the one it finds to the current id (#1187). A file under the current id is
/// authoritative, even when it is unusable. `None` when there is no usable file.
fn load_slot(store: &Store, def: &GameDef, slot: u8) -> Option<SaveSlot> {
    let name = name_for_slot(&def.id, slot);
    match read(store, &name, def) {
        Ok(Some(saved)) => return Some(saved),
        Ok(None) => {}
        Err(e) => return warn_unusable(store, &name, &e),
    }
    for old in &def.previous_ids {
        let old_name = name_for_slot(old, slot);
        match read(store, &old_name, def) {
            Ok(None) => {}
            Err(e) => return warn_unusable(store, &old_name, &e),
            Ok(Some(saved)) => {
                match write(store, &name, def, &saved) {
                    Ok(()) => {
                        // Move it: the old id's bytes would otherwise stay orphaned.
                        let _ = store.remove(&old_name);
                        storage::warn(&format!(
                            "the save from package `{old}` was moved to `{}` after the rename",
                            def.id
                        ));
                    }
                    Err(e) => storage::warn(&format!(
                        "the save from package `{old}` could not be moved to `{}`: {e}",
                        def.id
                    )),
                }
                return Some(saved);
            }
        }
    }
    None
}

/// One warning for a file this build cannot use, keeping its bytes beside it.
fn warn_unusable(store: &Store, name: &str, e: &str) -> Option<SaveSlot> {
    match keep_unusable(store, name) {
        Some(kept) => storage::warn(&format!(
            "ignoring the save file: {e}; the old file is kept at {kept}"
        )),
        None => storage::warn(&format!("ignoring the save file: {e}")),
    }
    None
}

/// Keeps a copy of a save this build cannot use beside it, so the bytes survive the new game
/// (a later build, or the player, can still recover them). Returns where the copy went.
fn keep_unusable(store: &Store, name: &str) -> Option<String> {
    let bytes = store.read(name).ok().flatten()?;
    let kept = format!("{name}.old");
    match store.write(&kept, &bytes) {
        Ok(()) => Some(store.describe(&kept)),
        Err(e) => {
            storage::warn(&format!("could not keep a copy of the unusable save file: {e}"));
            None
        }
    }
}

/// The slots as last written, to spot changes, and where they go (opened once, so a browser with
/// storage turned off warns once, not at every save).
#[derive(Resource)]
struct Written {
    saves: SaveSlots,
    store: Option<Store>,
    /// The run's first frame has been seen.
    started: bool,
}

impl Default for Written {
    fn default() -> Self {
        Written {
            saves: SaveSlots::default(),
            store: Store::data(),
            started: false,
        }
    }
}

/// Writes each slot's file when the sim's slot changes; a cleared slot (a New game or delete)
/// removes its file.
fn persist(game: NonSend<Game>, viewer: Option<Res<crate::viewer::Viewer>>, mut written: ResMut<Written>) {
    // While the replay viewer shows, `game.sim` is the replayed run, not this one (#42): its
    // re-simulated save slots must not reach the player's save files. The live sim comes back
    // unchanged, so the tracked slots still match after the viewer closes.
    if viewer.as_deref().is_some_and(crate::viewer::Viewer::is_open) {
        return;
    }
    // A Time Attack run is ranked however it was picked: the save files are the Classic game's,
    // so its save points and retries never reach them (#1763). This comes after the viewer
    // guard, where `game.sim` is a replayed run rather than this one.
    if !keeps_save_file(game.sim.options().mode) {
        return;
    }
    let saves = &game.sim.world().saves;
    if !written.started {
        // The slots the game started with are already on disk (or were never saved).
        written.started = true;
        written.saves.clone_from(saves);
        return;
    }
    for (i, (now, was)) in saves.slots.iter().zip(&written.saves.slots).enumerate() {
        if now == was {
            continue;
        }
        if let Some(store) = &written.store {
            let name = name_for_slot(&game.sim.def().id, i as u8 + 1);
            let result = match now {
                Some(s) => write(store, &name, game.sim.def(), s),
                None => store.remove(&name),
            };
            if let Err(e) = result {
                // Keep playing; try again at the next change.
                storage::warn(&format!("could not update the save file: {e}"));
            }
        }
    }
    written.saves.clone_from(saves);
}

pub struct SavePlugin;

impl Plugin for SavePlugin {
    fn build(&self, app: &mut App) {
        if enabled() {
            // Each run starts from the slot its game opened with.
            crate::shell::run_resource(app, |_| Written::default());
            app.add_systems(Update, persist.in_set(crate::shell::InRun));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iwbtg_sim::def::RoomId;
    use iwbtg_sim::save::{CheckpointV1, CheckpointV2};

    fn slot() -> SaveSlot {
        SaveSlot {
            room: RoomId(0),
            x: iwbtg_sim::num::Real::new(96.0),
            y: iwbtg_sim::num::Real::new(544.0),
            precision: Default::default(),
            point: None,
            flipped: false,
            facing: 1,
            difficulty: 2,
            deaths: 7,
            time: 1234,
            bosses: 0,
            items: 3,
            clear: false,
            flags: Default::default(),
            saved_globals: Default::default(),
        }
    }

    fn demo_def() -> std::sync::Arc<GameDef> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/input.pkg");
        crate::package::open(&dir, false).unwrap().def
    }

    fn temp(name: &str) -> Store {
        let d = std::env::temp_dir().join(format!("iwbtg-save-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        Store::at(d)
    }

    const NAME: &str = "saves/x.save";

    /// The current envelope for `room`, with `def`'s provenance.
    fn envelope(def: &GameDef, room: &str, slot: SaveSlot) -> SaveFile {
        let mut checkpoint = Checkpoint::from_slot(def, &slot).unwrap();
        checkpoint.room = RoomKey(room.into());
        SaveFile {
            version: VERSION,
            package: def.id.clone(),
            engine_rev: def.engine_rev,
            checkpoint,
        }
    }

    /// The version 3 envelope (#1384): a format 1 checkpoint, written before progress flags.
    fn envelope_v3(def: &GameDef, room: &str, slot: SaveSlot) -> Vec<u8> {
        let mut checkpoint = Checkpoint::from_slot(def, &slot).unwrap();
        checkpoint.room = RoomKey(room.into());
        let v1 = CheckpointV1 {
            format: CheckpointV1::FORMAT,
            ruleset: checkpoint.ruleset,
            profile: checkpoint.profile,
            room: checkpoint.room,
            point: checkpoint.point,
            x: checkpoint.x,
            y: checkpoint.y,
            precision: checkpoint.precision,
            flipped: checkpoint.flipped,
            facing: checkpoint.facing,
            difficulty: checkpoint.difficulty,
            deaths: checkpoint.deaths,
            time: checkpoint.time,
            bosses: checkpoint.bosses,
            items: checkpoint.items,
            clear: checkpoint.clear,
        };
        postcard::to_stdvec(&(VERSION_CHECKPOINT_V1, def.id.clone(), def.engine_rev, v1)).unwrap()
    }

    /// The version 4 envelope (#1775): a format 2 checkpoint, written before saved package
    /// globals.
    fn envelope_v4(def: &GameDef, room: &str, slot: SaveSlot) -> Vec<u8> {
        let mut checkpoint = Checkpoint::from_slot(def, &slot).unwrap();
        checkpoint.room = RoomKey(room.into());
        let v2 = CheckpointV2 {
            format: CheckpointV2::FORMAT,
            ruleset: checkpoint.ruleset,
            profile: checkpoint.profile,
            room: checkpoint.room,
            point: checkpoint.point,
            x: checkpoint.x,
            y: checkpoint.y,
            precision: checkpoint.precision,
            flipped: checkpoint.flipped,
            facing: checkpoint.facing,
            difficulty: checkpoint.difficulty,
            deaths: checkpoint.deaths,
            time: checkpoint.time,
            bosses: checkpoint.bosses,
            items: checkpoint.items,
            clear: checkpoint.clear,
            flags: checkpoint.flags,
        };
        postcard::to_stdvec(&(VERSION_CHECKPOINT_V2, def.id.clone(), def.engine_rev, v2)).unwrap()
    }

    fn rooms_fixture() -> std::sync::Arc<GameDef> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rooms.pkg");
        crate::package::open(&dir, false).unwrap().def
    }

    fn room_index(def: &GameDef, name: &str) -> u32 {
        def.rooms
            .iter()
            .position(|r| r.name == name)
            .and_then(|at| u32::try_from(at).ok())
            .unwrap_or_else(|| panic!("the package has a room `{name}`"))
    }

    #[test]
    fn a_save_round_trips_through_the_file() {
        let def = demo_def();
        let store = temp("round");
        write(&store, NAME, &def, &slot()).unwrap();
        assert_eq!(read(&store, NAME, &def).unwrap(), Some(slot()));
    }

    /// #1263: the envelope records the package's declared ruleset and profile rather than the
    /// values inferred from `engine_rev` and the room's physics family.
    #[test]
    fn a_save_records_the_declared_ids() {
        let base = demo_def();
        let mut declared = (*base).clone();
        declared.declared_ruleset = Some("gm8@0".into());
        declared.declared_profile = Some("gm8/a1@2".into());
        let store = temp("declared");
        write(&store, NAME, &declared, &slot()).unwrap();
        let file: SaveFile = exact(&store.read(NAME).unwrap().unwrap()).unwrap();
        assert_eq!(file.checkpoint.ruleset.0, "gm8@0");
        assert_eq!(file.checkpoint.profile.0, "gm8/a1@2");

        // A package that declares neither keeps today's inferred ids.
        let plain = temp("declared-plain");
        write(&plain, NAME, &base, &slot()).unwrap();
        let file: SaveFile = exact(&plain.read(NAME).unwrap().unwrap()).unwrap();
        let inferred = Checkpoint::from_slot(&base, &slot()).unwrap();
        assert_eq!(file.checkpoint.ruleset, inferred.ruleset);
        assert_eq!(file.checkpoint.profile, inferred.profile);
    }

    /// #1238: a saved game starts from the file's checkpoint, which the sim resolves; a missing
    /// file is a new game.
    #[test]
    fn a_saved_game_starts_from_the_files_checkpoint() {
        let def = demo_def();
        let store = temp("start");
        write(&store, &name_for(&def.id), &def, &slot()).unwrap();
        match start_from(&store, &def) {
            StartPoint::FromSave(checkpoint) => {
                assert_eq!(checkpoint, Checkpoint::from_slot(&def, &slot()).unwrap());
            }
            other => panic!("expected a save start, got {other:?}"),
        }
        assert_eq!(
            start_from(&temp("start-empty"), &def),
            StartPoint::NewGame { difficulty: 0 }
        );
    }

    /// #1743: the shelf only asks whether a save is there, never whether it is usable; a save
    /// this build cannot decode is still a save on disk, so a game it belongs to is not reported
    /// as never played.
    #[test]
    fn has_save_reports_a_file_without_decoding_it() {
        let def = demo_def();
        let store = temp("has-save");
        assert!(!has_save_in(&store, &def.id, &[]));
        write(&store, &name_for(&def.id), &def, &slot()).unwrap();
        assert!(has_save_in(&store, &def.id, &[]));
        store.write(&name_for(&def.id), b"junk").unwrap();
        assert!(has_save_in(&store, &def.id, &[]), "a broken save is still a save");
        assert!(!has_save_in(&store, "another_game", &[]));
    }

    /// #1187: a package renamed after a save was written names its old id in `previous_ids`.
    /// The client finds the old file, resumes it and moves it to the new id, instead of
    /// silently starting a new game and leaving the old bytes orphaned.
    #[test]
    fn a_renamed_package_resumes_and_moves_the_previous_ids_save() {
        let def = rooms_fixture();
        let store = temp("renamed");
        let mut saved = slot();
        saved.room = RoomId(room_index(&def, "hall"));
        write(&store, &name_for_slot(&def.id, 1), &def, &saved).unwrap();
        let old = def.id.clone();

        let mut renamed = (*def).clone();
        renamed.id = "renamed_game".into();
        renamed.previous_ids = vec![old.clone()];

        // The shelf finds the save under the old id; without it, the renamed game looks new.
        assert!(has_save_in(&store, "renamed_game", std::slice::from_ref(&old)));
        assert!(!has_save_in(&store, "renamed_game", &[]));

        // Practice and Classic both read slot 1 through the same lookup: it resumes there.
        assert_eq!(
            start_from(&store, &renamed),
            StartPoint::FromSave(Checkpoint::from_slot(&renamed, &saved).unwrap())
        );
        // The file moved to the new id, so the old bytes are not orphaned.
        assert_eq!(
            read(&store, &name_for_slot("renamed_game", 1), &renamed).unwrap(),
            Some(saved)
        );
        assert!(store.read(&name_for_slot(&old, 1)).unwrap().is_none());
    }

    #[test]
    fn a_missing_file_is_no_save_and_a_broken_one_is_an_error() {
        let def = demo_def();
        let store = temp("broken");
        assert_eq!(read(&store, NAME, &def).unwrap(), None);
        store.write(NAME, b"junk").unwrap();
        assert!(read(&store, NAME, &def).unwrap_err().contains("not a save file"));
        // A room the game does not have.
        let file = envelope(&def, "nowhere", slot());
        store.write(NAME, &postcard::to_stdvec(&file).unwrap()).unwrap();
        assert!(
            read(&store, NAME, &def)
                .unwrap_err()
                .contains("is not in this version")
        );
        // A format this build does not read.
        let mut file = envelope(&def, "stage", slot());
        file.version = VERSION + 1;
        store.write(NAME, &postcard::to_stdvec(&file).unwrap()).unwrap();
        assert!(read(&store, NAME, &def).unwrap_err().contains("format version"));
    }

    /// #1325: the envelope is a closed field set. Bytes after any envelope version are refused
    /// rather than ignored, so an appended unknown field is never silently accepted.
    #[test]
    fn a_save_with_trailing_bytes_is_refused() {
        let def = demo_def();
        let store = temp("trailing");
        let v5 = postcard::to_stdvec(&envelope(&def, "stage", slot())).unwrap();
        let v4 = envelope_v4(&def, "stage", slot());
        let v3 = envelope_v3(&def, "stage", slot());
        let v2 = postcard::to_stdvec(&SaveFileV2 {
            version: VERSION_SAVE_SLOT,
            package: def.id.clone(),
            engine_rev: def.engine_rev,
            room: "stage".into(),
            slot: slot(),
        })
        .unwrap();
        let v1 = postcard::to_stdvec(&SaveFileV1 {
            version: VERSION_NAMED_ROOM,
            room: "stage".into(),
            slot: slot(),
        })
        .unwrap();
        for (envelope, mut bytes) in [("v5", v5), ("v4", v4), ("v3", v3), ("v2", v2), ("v1", v1)] {
            bytes.push(0);
            store.write(NAME, &bytes).unwrap();
            let error = read(&store, NAME, &def).unwrap_err();
            assert!(error.contains("trailing bytes"), "{envelope}: {error}");
        }
    }

    /// #1384: the version 3 envelope carried a format 1 checkpoint with no progress flags; it
    /// still loads, as a save with no flags.
    #[test]
    fn a_version_3_save_migrates_with_no_flags() {
        let def = demo_def();
        let store = temp("v3-migrate");
        store.write(NAME, &envelope_v3(&def, "stage", slot())).unwrap();
        assert_eq!(read(&store, NAME, &def).unwrap(), Some(slot()));
    }

    /// #1775: the version 4 envelope carried a format 2 checkpoint with no saved package
    /// globals; it still loads, with none.
    #[test]
    fn a_version_4_save_migrates_with_no_saved_globals() {
        let def = demo_def();
        let store = temp("v4-migrate");
        store.write(NAME, &envelope_v4(&def, "stage", slot())).unwrap();
        assert_eq!(read(&store, NAME, &def).unwrap(), Some(slot()));
    }

    /// #1325: the client reads the checkpoint inside its envelope, so `to_slot` must run the
    /// same format validator the replay's `FromSave` path uses. A save with a foreign checkpoint
    /// format is refused instead of resumed.
    #[test]
    fn a_save_with_a_foreign_checkpoint_format_is_refused() {
        let def = demo_def();
        let store = temp("foreign-format");
        let mut file = envelope(&def, "stage", slot());
        file.checkpoint.format = Checkpoint::FORMAT + 1;
        store.write(NAME, &postcard::to_stdvec(&file).unwrap()).unwrap();
        let error = read(&store, NAME, &def).unwrap_err();
        assert!(
            error.contains(&format!("checkpoint format {}", Checkpoint::FORMAT + 1)),
            "{error}"
        );
    }

    /// #1144: the save names its room, so a save in a play room resolves to that room now; a
    /// save in the fixture's boot room (an older build's play-room index) is refused instead
    /// of resuming into an empty room.
    #[test]
    fn a_save_resolves_its_room_by_name_and_refuses_a_non_play_room() {
        let def = rooms_fixture();
        let store = temp("room-name");
        let mut saved = slot();
        saved.room = RoomId(room_index(&def, "hall"));
        write(&store, NAME, &def, &saved).unwrap();
        assert_eq!(read(&store, NAME, &def).unwrap(), Some(saved.clone()));

        // Room 0 is the boot room now; a save that names it cannot be resumed.
        let boot = envelope(&def, "boot", saved);
        store.write(NAME, &postcard::to_stdvec(&boot).unwrap()).unwrap();
        assert!(read(&store, NAME, &def).unwrap_err().contains("is not gameplay"));

        // The write side refuses it too, so this build never writes a save it cannot read.
        let mut in_boot = slot();
        in_boot.room = RoomId(0);
        assert!(
            write(&store, NAME, &def, &in_boot)
                .unwrap_err()
                .contains("not gameplay")
        );
    }

    /// #1019: a save names its room, so a package update that reorders or inserts rooms keeps
    /// resuming in that room even though the numeric index moved.
    #[test]
    fn reordered_and_inserted_rooms_keep_the_saved_room() {
        let def = rooms_fixture();
        let store = temp("reorder");

        // Reorder: hall moves from index 2 to 1.
        let mut reordered = (*def).clone();
        let hall = room_index(&def, "hall") as usize;
        reordered.rooms.swap(0, hall);
        assert_eq!(room_index(&reordered, "hall"), 0);

        let mut saved = slot();
        saved.room = RoomId(u32::try_from(hall).unwrap());
        write(&store, NAME, &def, &saved).unwrap();
        let mut want = saved.clone();
        want.room = RoomId(0);
        assert_eq!(read(&store, NAME, &reordered).unwrap(), Some(want));

        // Insert: a new room pushes hall from index 2 to 3.
        let mut inserted = (*def).clone();
        inserted
            .rooms
            .insert(0, iwbtg_sim::def::RoomDef::new("inserted", 800, 608));
        assert_eq!(room_index(&inserted, "hall"), 3);

        let mut want = saved.clone();
        want.room = RoomId(3);
        assert_eq!(read(&store, NAME, &inserted).unwrap(), Some(want));
        assert_eq!(inserted.rooms[3].name, "hall");
    }

    /// A room the update removed cannot be resumed: one warning and a new game, never a
    /// different room's index.
    #[test]
    fn a_removed_room_is_refused() {
        let def = rooms_fixture();
        let store = temp("removed");
        let mut saved = slot();
        saved.room = RoomId(room_index(&def, "hall"));
        write(&store, NAME, &def, &saved).unwrap();

        let mut removed = (*def).clone();
        removed.rooms.retain(|r| r.name != "hall");
        assert!(
            read(&store, NAME, &removed)
                .unwrap_err()
                .contains("is not in this version")
        );
    }

    /// A save written by another package or another built-in revision is refused rather than
    /// resumed under rules it was not written for.
    #[test]
    fn a_save_from_another_package_or_revision_is_refused() {
        let def = demo_def();
        let store = temp("provenance");
        write(&store, NAME, &def, &slot()).unwrap();

        let mut other_package = (*def).clone();
        other_package.id = "another_game".into();
        let error = read(&store, NAME, &other_package).unwrap_err();
        assert!(
            error.contains(&format!("belongs to package `{}`", def.id)),
            "{error}"
        );

        let mut other_revision = (*def).clone();
        other_revision.engine_rev += 1;
        let error = read(&store, NAME, &other_revision).unwrap_err();
        assert!(error.contains("built-in revision"), "{error}");
    }

    /// A package change that leaves the saved room and the rules alone (a cosmetic or an
    /// unrelated room update) keeps the save: the envelope checks identity, not a whole-package
    /// hash.
    #[test]
    fn an_unrelated_package_change_keeps_the_save() {
        let def = demo_def();
        let store = temp("cosmetic");
        write(&store, NAME, &def, &slot()).unwrap();

        let mut changed = (*def).clone();
        changed.max_ticks += 1;
        changed.rooms[0].width += 1;
        assert_eq!(read(&store, NAME, &changed).unwrap(), Some(slot()));
    }

    /// A save from the #1145 build (version 1, no provenance) migrates on read; its room name
    /// still decides whether it can be resumed.
    #[test]
    fn a_version_1_envelope_migrates() {
        let def = rooms_fixture();
        let store = temp("migrate");
        let mut saved = slot();
        saved.room = RoomId(room_index(&def, "hall"));
        let old = SaveFileV1 {
            version: VERSION_NAMED_ROOM,
            room: "hall".into(),
            slot: saved.clone(),
        };
        store.write(NAME, &postcard::to_stdvec(&old).unwrap()).unwrap();
        assert_eq!(read(&store, NAME, &def).unwrap(), Some(saved));

        // A migrated file that names a room this build no longer has is still refused.
        let old = SaveFileV1 {
            version: VERSION_NAMED_ROOM,
            room: "gone".into(),
            slot: slot(),
        };
        store.write(NAME, &postcard::to_stdvec(&old).unwrap()).unwrap();
        assert!(
            read(&store, NAME, &def)
                .unwrap_err()
                .contains("is not in this version")
        );
    }

    /// The #1019 envelope (version 2) migrates to the shared checkpoint, and its stored room
    /// name, not the old numeric index, still decides the room.
    #[test]
    fn a_version_2_envelope_migrates() {
        let def = rooms_fixture();
        let store = temp("migrate-v2");
        let mut saved = slot();
        saved.room = RoomId(room_index(&def, "hall"));
        let old = SaveFileV2 {
            version: VERSION_SAVE_SLOT,
            package: def.id.clone(),
            engine_rev: def.engine_rev,
            room: "hall".into(),
            slot: saved.clone(),
        };
        store.write(NAME, &postcard::to_stdvec(&old).unwrap()).unwrap();
        assert_eq!(read(&store, NAME, &def).unwrap(), Some(saved.clone()));

        // A reordered package resolves the name, not the stored index.
        let mut reordered = (*def).clone();
        let hall = room_index(&def, "hall") as usize;
        reordered.rooms.swap(0, hall);
        let mut want = saved;
        want.room = RoomId(0);
        assert_eq!(read(&store, NAME, &reordered).unwrap(), Some(want));
    }

    /// A checkpoint whose room is gone or not gameplay starts a new game, keeps the bytes, and
    /// is never resumed: the same refusal path as any other incompatible save (#1019).
    #[test]
    fn an_unresolvable_room_starts_a_new_game_and_keeps_the_file() {
        let def = rooms_fixture();
        for room in ["gone", "boot"] {
            let store = temp(&format!("unresolvable-{room}"));
            let name = name_for(&def.id);
            let mut saved = slot();
            saved.room = RoomId(room_index(&def, "hall"));
            let mut checkpoint = Checkpoint::from_slot(&def, &saved).unwrap();
            checkpoint.room = RoomKey(room.into());
            let file = SaveFile {
                version: VERSION,
                package: def.id.clone(),
                engine_rev: def.engine_rev,
                checkpoint,
            };
            store.write(&name, &postcard::to_stdvec(&file).unwrap()).unwrap();
            assert!(matches!(
                start_from(&store, &def),
                StartPoint::NewGame { difficulty: 0 }
            ));
            assert!(store.read(&format!("{name}.old")).unwrap().is_some());
        }
    }

    /// A checkpoint whose save point moved, was removed or was renamed starts a new game and
    /// keeps the bytes: the identity refusal is the room refusal's path, never a fallback.
    #[test]
    fn a_stale_save_point_starts_a_new_game_and_keeps_the_file() {
        let def = demo_def();
        let store = temp("stale-point");
        let name = name_for(&def.id);
        let mut checkpoint = Checkpoint::from_slot(&def, &slot()).unwrap();
        checkpoint.point = Some("name:gone".into());
        let file = SaveFile {
            version: VERSION,
            package: def.id.clone(),
            engine_rev: def.engine_rev,
            checkpoint,
        };
        store.write(&name, &postcard::to_stdvec(&file).unwrap()).unwrap();
        assert!(matches!(
            start_from(&store, &def),
            StartPoint::NewGame { difficulty: 0 }
        ));
        assert!(store.read(&format!("{name}.old")).unwrap().is_some());
    }

    /// A raw `SaveSlot` (the format before #1145) has no room identity to trust: it starts a
    /// new game, and its bytes are kept beside the save so they can be recovered.
    #[test]
    fn a_legacy_raw_slot_is_refused_and_kept() {
        let def = demo_def();
        let store = temp("legacy");
        let name = name_for(&def.id);
        let bytes = postcard::to_stdvec(&slot()).unwrap();
        store.write(&name, &bytes).unwrap();

        assert!(read(&store, &name, &def).unwrap_err().contains("raw save slot"));
        assert!(matches!(
            start_from(&store, &def),
            StartPoint::NewGame { difficulty: 0 }
        ));
        assert_eq!(store.read(&format!("{name}.old")).unwrap(), Some(bytes));
    }

    #[test]
    fn touching_a_save_and_starting_again_resumes_there() {
        use iwbtg_sim::input::{Action, InputFrame};
        use iwbtg_sim::sim::{Sim, SimOptions};
        use iwbtg_sim::sound::DllMode;

        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/save.pkg");
        let def = crate::package::open(&dir, false).unwrap().def;
        let options = |start| SimOptions {
            start,
            seed: 0,
            dll_mode: DllMode::Model,
            mode: iwbtg_sim::stripped::PlayMode::Original,
            map: None,
        };
        let mut sim = Sim::new(def.clone(), options(StartPoint::NewGame { difficulty: 0 })).unwrap();
        // A new game starts with the first-play slot; walking onto the save point changes it.
        let first = sim.world().save().cloned();
        let right = InputFrame {
            held: Action::Right.bit(),
            pressed: 0,
            released: 0,
            ..InputFrame::EMPTY
        };
        for _ in 0..300 {
            sim.step(right);
            if sim.world().save() != first.as_ref() {
                break;
            }
        }
        let slot = sim
            .world()
            .save()
            .cloned()
            .expect("walking onto the save point saves");
        let store = temp("resume");
        write(&store, NAME, &def, &slot).unwrap();
        let loaded = read(&store, NAME, &def).unwrap().unwrap();
        // The start point carries the checkpoint, not the resolved slot (#1238).
        let checkpoint = Checkpoint::from_slot(&def, &loaded).expect("the loaded save's room");
        let again = Sim::new(def.clone(), options(StartPoint::FromSave(checkpoint))).unwrap();
        let world = again.world();
        let kid = world.get(world.kid(&again.rules().tick).unwrap()).unwrap();
        assert_eq!((kid.m.x(), kid.m.y()), (slot.x, slot.y));
    }

    /// #1763: a Time Attack (stripped) run picked in game select is ranked even without
    /// `--ranked`, so its save points and retries never write the Classic save file. A Classic
    /// (original) run with the same change still writes it.
    #[test]
    fn a_time_attack_run_never_writes_the_save_file() {
        use std::sync::Arc;

        use iwbtg_sim::input::{Action, InputFrame};
        use iwbtg_sim::sim::{Sim, SimOptions};
        use iwbtg_sim::sound::DllMode;
        use iwbtg_sim::stripped::PlayMode;

        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/save.pkg");
        let def = crate::package::open(&dir, false).unwrap().def;
        let store = temp("mode-gate");
        let save_name = name_for(&def.id);
        // A Classic save already on disk, which a Time Attack run must leave alone.
        write(&store, &save_name, &def, &slot()).unwrap();
        let before = store.read(&save_name).unwrap().unwrap();

        // Walks right onto the room's save object, whose touch changes the sim's slot.
        let right = InputFrame {
            held: Action::Right.bit(),
            ..InputFrame::EMPTY
        };
        let walk = |mode| {
            let options = SimOptions {
                start: StartPoint::NewGame { difficulty: 0 },
                seed: 0,
                dll_mode: DllMode::Model,
                mode,
                map: None,
            };
            let mut sim = Sim::new(Arc::clone(&def), options).unwrap();
            let first = sim.world().save().cloned();
            let mut changed = false;
            for _ in 0..300 {
                sim.step(right);
                if sim.world().save() != first.as_ref() {
                    changed = true;
                    break;
                }
            }
            assert!(changed, "the run walks onto the save point in {mode:?}");
            (sim, first)
        };

        // Time Attack: the save point changes the sim's slot, but the file is untouched.
        let (sim, first) = walk(PlayMode::Stripped);
        let mut app = App::new();
        app.insert_resource(Written {
            saves: SaveSlots {
                slots: [first, None, None],
            },
            store: Some(store.clone()),
            started: true,
        })
        .add_systems(Update, persist);
        app.world_mut().insert_non_send(crate::view::Game { sim });
        app.update();
        assert_eq!(
            store.read(&save_name).unwrap().unwrap(),
            before,
            "a Time Attack run must not write the Classic save file"
        );

        // Classic: the same change reaches the file.
        write(&store, &save_name, &def, &slot()).unwrap();
        let (sim, first) = walk(PlayMode::Original);
        let saved = sim.world().save().cloned().expect("the save point saves");
        let mut app = App::new();
        app.insert_resource(Written {
            saves: SaveSlots {
                slots: [first, None, None],
            },
            store: Some(store.clone()),
            started: true,
        })
        .add_systems(Update, persist);
        app.world_mut().insert_non_send(crate::view::Game { sim });
        app.update();
        assert_eq!(
            read(&store, &save_name, &def).unwrap(),
            Some(saved),
            "a Classic run still writes the save file"
        );
    }

    /// #1748: a Classic run starts at the game's own first room with the save file's slot in the
    /// world, so the game's own menu can Continue or delete it. The first frame only records the
    /// slot, so the loaded file is never rewritten; a new game (the slot cleared) deletes it.
    #[test]
    fn a_classic_start_keeps_the_files_save_and_a_new_game_deletes_it() {
        use std::sync::Arc;

        use iwbtg_sim::sim::{Sim, SimOptions};
        use iwbtg_sim::sound::DllMode;

        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/save.pkg");
        let def = crate::package::open(&dir, false).unwrap().def;
        let store = temp("classic-install");
        let name = name_for(&def.id);
        let slot = slot();
        write(&store, &name, &def, &slot).unwrap();
        let before = store.read(&name).unwrap().unwrap();
        let options = |start| SimOptions {
            start,
            seed: 0,
            dll_mode: DllMode::Model,
            mode: iwbtg_sim::stripped::PlayMode::Original,
            map: None,
        };
        let sim = Sim::new(
            Arc::clone(&def),
            options(StartPoint::RoomWithSave {
                room: def.start_room,
                difficulty: 0,
                saves: SaveSlots {
                    slots: [Some(slot.clone()), None, None],
                },
            }),
        )
        .unwrap();
        assert_eq!(
            sim.world().save(),
            Some(&slot),
            "the file's slot is in the run at its own start"
        );

        let mut app = App::new();
        app.insert_resource(Written {
            saves: SaveSlots::default(),
            store: Some(store.clone()),
            started: false,
        })
        .add_systems(Update, persist);
        app.world_mut().insert_non_send(crate::view::Game { sim });
        app.update();
        assert_eq!(
            store.read(&name).unwrap().unwrap(),
            before,
            "the first frame never rewrites the loaded save"
        );

        // The game's own New game drops the old slot (the same reset the warp uses). The fixture
        // saves again at the new game's first spawn, so the file is replaced with that slot; a
        // game that saves nothing new leaves no file at all. Either way the old save is gone.
        let new_game = Sim::new(Arc::clone(&def), options(StartPoint::NewGame { difficulty: 0 })).unwrap();
        assert_ne!(
            new_game.world().save(),
            Some(&slot),
            "a new game never keeps the old save"
        );
        let after = new_game.world().save().cloned();
        app.world_mut().non_send_mut::<crate::view::Game>().sim = new_game;
        app.update();
        assert_eq!(
            read(&store, &name, &def).unwrap(),
            after,
            "the file follows the new game (removed when it saved nothing)"
        );
    }

    /// #100: the client keeps each of the game's three slots in its own file. Slot 1 keeps the
    /// pre-#100 name; a change in slot 2 writes only `.2.save` and leaves slot 1's file alone.
    #[test]
    fn each_slot_persists_to_its_own_file() {
        use std::sync::Arc;

        use iwbtg_sim::sim::{Sim, SimOptions};
        use iwbtg_sim::sound::DllMode;

        assert_eq!(name_for_slot("game", 2), "saves/game.2.save", "slot 2's own file");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/save.pkg");
        let def = crate::package::open(&dir, false).unwrap().def;
        let store = temp("three-slots");
        let first = slot();
        let mut second = slot();
        second.x = iwbtg_sim::num::Real::new(second.x.get() + 64.0);
        write(&store, &name_for(&def.id), &def, &first).unwrap();
        let before = store.read(&name_for(&def.id)).unwrap().unwrap();
        let sim = Sim::new(
            Arc::clone(&def),
            SimOptions {
                start: StartPoint::RoomWithSave {
                    room: def.start_room,
                    difficulty: 0,
                    saves: SaveSlots {
                        slots: [Some(first), Some(second.clone()), None],
                    },
                },
                seed: 0,
                dll_mode: DllMode::Model,
                mode: iwbtg_sim::stripped::PlayMode::Original,
                map: None,
            },
        )
        .unwrap();
        // The run's slot 2 differs from the one last written: persist writes that file only.
        let mut tracked = sim.world().saves.clone();
        tracked.slots[1] = None;
        let mut app = App::new();
        app.insert_resource(Written {
            saves: tracked,
            store: Some(store.clone()),
            started: true,
        })
        .add_systems(Update, persist);
        app.world_mut().insert_non_send(crate::view::Game { sim });
        app.update();
        assert_eq!(
            read(&store, &name_for_slot(&def.id, 2), &def).unwrap(),
            Some(second),
            "slot 2 went to its own file"
        );
        assert_eq!(
            store.read(&name_for(&def.id)).unwrap().unwrap(),
            before,
            "slot 1's file is untouched"
        );
    }

    /// #42: the viewer swaps a replayed sim into `Game`, and that sim's save slot changes when
    /// the replay crosses the room's save object. `persist` must leave the player's file alone
    /// while the viewer is open (at every replay tick, including before the save point), and
    /// resume writing normally once it closes.
    #[test]
    fn the_replay_viewer_never_persists_a_replayed_save() {
        use std::sync::Arc;

        use crate::shell::LoadedPackage;
        use iwbtg_sim::input::{Action, InputFrame};
        use iwbtg_sim::mods::ModSet;
        use iwbtg_sim::num::Real;
        use iwbtg_sim::replay::{Header, MAGIC, REPLAY_FORMAT, Replay, StartMode, Trailer};
        use iwbtg_sim::sim::{Sim, SimOptions};
        use iwbtg_sim::sound::DllMode;
        use iwbtg_sim::stripped::PlayMode;

        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/save.pkg");
        let pkg = crate::package::open(&dir, false).unwrap();
        let def = Arc::clone(&pkg.def);
        let options = SimOptions {
            start: StartPoint::NewGame { difficulty: 0 },
            seed: 0,
            dll_mode: DllMode::Model,
            mode: PlayMode::Original,
            map: None,
        };

        // A run that walks right onto the room's save object: its slot changes partway through.
        let right = InputFrame {
            held: Action::Right.bit(),
            ..InputFrame::EMPTY
        };
        let mut recorded = Sim::new(Arc::clone(&def), options.clone()).unwrap();
        let first = recorded.world().save().cloned();
        let mut inputs = Vec::new();
        let mut touched = None;
        for _ in 0..300 {
            recorded.step(right);
            inputs.push(right);
            if recorded.world().save() != first.as_ref() {
                touched = Some(recorded.world().tick);
                break;
            }
        }
        let touched = touched.expect("the run walks onto the save point");
        let saved = recorded.world().save().cloned().expect("the save point saves");
        let replay = Replay {
            header: Header {
                magic: MAGIC,
                replay_format: REPLAY_FORMAT,
                sim_version: iwbtg_sim::SIM_VERSION,
                package_id: def.id.clone(),
                gameplay_hash: pkg.gameplay_hash,
                engine_rev: def.engine_rev,
                rng_seed: 0,
                start_mode: StartMode::NewGame,
                play_mode: PlayMode::Original,
                map: recorded.map_id().to_owned(),
                mods: ModSet::NONE,
                client_build_id: "test".to_owned(),
            },
            trailer: Trailer {
                total_ticks: inputs.len() as u64,
                splits: Vec::new(),
                ranked_ticks: recorded.ranked_ticks(),
                pauses: Vec::new(),
                checkpoints: Vec::new(),
                final_hash: recorded.state_hash(),
            },
            inputs,
        };
        let store = temp("viewer-save");
        let name = format!("replays/{}/save-persist.iwbr", def.id);
        store.write(&name, &replay.encode().unwrap()).unwrap();

        // The run as it ended: the same inputs, so its slot is the one the save file holds.
        let mut live = Sim::new(Arc::clone(&def), options).unwrap();
        for frame in &replay.inputs {
            live.step(*frame);
        }
        assert_eq!(live.world().save(), Some(&saved));
        let save_name = name_for(&def.id);
        write(&store, &save_name, &def, &saved).unwrap();
        let before = store.read(&save_name).unwrap().unwrap();

        let mut app = App::new();
        app.init_resource::<Time>()
            .insert_resource(crate::audio::Queue::new(0))
            .init_resource::<crate::audio::Shake>()
            .init_resource::<crate::viewer::Viewer>()
            .insert_resource(LoadedPackage {
                pkg,
                path: dir.clone(),
            })
            .insert_resource(Written {
                saves: SaveSlots {
                    slots: [Some(saved.clone()), None, None],
                },
                store: Some(store.clone()),
                started: true,
            })
            .add_systems(Update, (crate::viewer::drive, persist));
        app.world_mut().insert_non_send(crate::view::Game { sim: live });
        crate::viewer::open_for_test(app.world_mut(), &store, &name);
        assert!(app.world().resource::<crate::viewer::Viewer>().is_open());

        // Before the save point the replay's slot is still the first-play slot, unlike the run's:
        // an unguarded persist would write it over the file here.
        let before_save = touched.saturating_sub(1);
        app.world_mut()
            .resource_mut::<crate::viewer::Viewer>()
            .seek_for_test(before_save);
        app.update();
        assert_eq!(
            app.world()
                .resource::<crate::viewer::Viewer>()
                .progress_for_test()
                .0,
            before_save
        );
        assert_eq!(
            store.read(&save_name).unwrap().unwrap(),
            before,
            "persist must not write the replayed sim's slot"
        );

        // Past the save point, the replay's slot changes too; the file still stays put.
        app.world_mut()
            .resource_mut::<crate::viewer::Viewer>()
            .seek_for_test(u64::MAX);
        app.update();
        assert_eq!(
            store.read(&save_name).unwrap().unwrap(),
            before,
            "persist must not write the replay's later slot either"
        );

        // Closing puts the run's own sim back, unchanged.
        crate::viewer::close_for_test(app.world_mut());
        assert_eq!(app.world().non_send::<Game>().sim.world().save(), Some(&saved));

        // And persist works again: a different tracked slot makes it rewrite the file.
        let mut other = saved.clone();
        other.x = Real::new(other.x.get() + 64.0);
        write(&store, &save_name, &def, &other).unwrap();
        app.world_mut().resource_mut::<Written>().saves.slots[0] = Some(other);
        app.update();
        assert_eq!(
            read(&store, &save_name, &def).unwrap(),
            Some(saved),
            "persist writes normally after the viewer closes"
        );
    }
}
