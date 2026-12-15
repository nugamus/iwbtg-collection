//! The immutable game definition (docs/ARCHITECTURE.md, rooms.md; docs/format/game.md).
//!
//! `crates/format` builds a [`GameDef`] from a package; tests build one with
//! [`GameDefBuilder`](super::testing::GameDefBuilder). The sim never changes it.

use std::collections::BTreeMap;

use super::ids::{KindId, MaskId, RoomId, ScriptId, SpriteId, VarId};
use super::kind::{KindDef, KindVariant, Params, RankTable, VariantSel, variant_matches};
use super::particles::PartSystemDef;
use super::path::PathDef;
use super::physics::PhysicsProfile;
use super::room::{RoleSet, RoomDef};
use super::script::ScriptDef;
use super::sound::SoundDef;
use super::sprite::{Mask, SpriteDef};
use super::timeline::TimelineDef;
use crate::num::Real;
use crate::rules::Runner;
use crate::rules::num::FloatModel;
use crate::stripped::{RankedStart, StrippedDef};
use crate::timing::TimingDef;

/// Everything the sim needs to run one game.
#[derive(Clone, PartialEq, Debug)]
pub struct GameDef {
    /// Package id.
    pub id: String,
    /// Ids this package was published under before a rename (`previous_ids` in `game.toml`), in
    /// the order to try them. The client keys the save file on `id`; a save under an old id is
    /// found and moved to the current one (#1187).
    pub previous_ids: Vec<String>,
    /// Ticks per second of the original (`room_speed` of play rooms, usually 50).
    pub tick_rate: u32,
    /// Hard limit on a run's ticks, from `game.toml`.
    pub max_ticks: u64,
    /// The original runner.
    pub runner: Runner,
    /// Built-in behavior revision the package was verified against.
    pub engine_rev: u16,
    /// The `ruleset` the manifest declared, canonicalized (`gm8@0`); `None` when it wrote none.
    /// A checkpoint records it instead of inferring `gm8@<engine_rev>` (#1263).
    pub declared_ruleset: Option<String>,
    /// The `[compat] profile` the manifest declared, canonicalized (`gm8/a1@1`); `None` when it
    /// wrote none. A checkpoint records it instead of inferring the room's family bundle (#1263).
    pub declared_profile: Option<String>,
    /// Runner FPU model, from `game.toml [engine]` (N3); copied into `NumRules::float_model`.
    pub float_model: FloatModel,
    /// GM "treat uninitialized variables as 0" (19 games on, keep-celebrating-for-xia off).
    pub uninit_reads_zero: bool,
    /// The GM8 instance id of the first instance created at run time (`[engine]
    /// first_runtime_id`, #680: the game file's last-instance-id + 1). `None` when the package
    /// does not give one; then the runtime counter starts above the highest placed `gm_id`
    /// (`World::first_runtime_id`, #669).
    pub first_runtime_id: Option<u32>,
    /// Sprites.
    pub sprites: Vec<SpriteDef>,
    /// Sprite package ids by [`SpriteId`] (#1724): `sprite_names[i]` names `sprites[i]`. The
    /// loader fills it from the package's sprite keys; a definition built by hand leaves it empty
    /// (then no sprite has a name). Scripts read and write an instance's sprite by this name
    /// (`sprite_index`).
    pub sprite_names: Vec<String>,
    /// Masks, referenced by sprites and kinds.
    pub masks: Vec<Mask>,
    /// Kinds.
    pub kinds: Vec<KindDef>,
    /// `[defaults.<kind>]` variants, each kind's in `game.toml` order, with the kinds derived
    /// for them: all of them, placed or not, so a script spawn can take one (#701).
    pub variants: Vec<KindVariant>,
    /// Rooms.
    pub rooms: Vec<RoomDef>,
    /// The game's first room as the package names it (title art for game select).
    pub start_room: RoomId,
    /// Where a new game starts (`StartPoint::NewGame`, CR7).
    pub new_game_room: RoomId,
    /// Persistent instances `room::start_game` creates before the first room (the `world`
    /// built-in stands in for rInit).
    pub boot: Vec<KindId>,
    /// Dispatch ranks from `object_order`.
    pub ranks: RankTable,
    /// Kinds the sim spawns by role.
    pub engine_kinds: BTreeMap<EngineKind, KindId>,
    /// Variable names known at load, ids assigned from the sorted list (docs/ARCHITECTURE.md).
    pub var_names: BTreeMap<String, VarId>,
    /// The package globals its save persists (`[save] globals` in `game.toml`), sorted by name
    /// (#1775). A save captures each one's scalar value and a load sets it again, so a port keeps
    /// `global.<name>` names and its scripts read them normally. The names are known at load, so
    /// their [`VarId`]s are part of `var_names`; a name this list does not hold is never saved or
    /// restored. See [`crate::save`].
    pub saved_globals: Vec<String>,
    /// Package globals a room change clears before the new room is built (`[engine]
    /// reset_globals_on_room_change` in `game.toml`, #333), sorted by name. The original's
    /// `roomChanger` (and a retry, which ends in a room request) starts with these buses rebuilt
    /// by the new room's own objects, so their `ensure_*` Create runs again. The names are
    /// interned at load; a name the run never set needs no clearing. See [`crate::room`].
    pub reset_globals_on_room_change: Vec<String>,
    /// Instance names (`NameId` index).
    pub names: Vec<String>,
    /// Instance groups (`GroupId` index).
    pub groups: Vec<String>,
    /// The kid's physics profile: the game's (`game.toml` `physics`), used in every room that
    /// names none of its own. Runtime code reads [`GameDef::physics_in`] instead.
    pub physics: PhysicsProfile,
    /// Room profiles (`physics/<id>.toml`, the room key `physics`, #33), indexed by
    /// [`RoomDef::physics`]: medleys switch physics per room.
    pub room_physics: Vec<PhysicsProfile>,
    /// The retry path (R key).
    pub restart: RestartModel,
    /// The reset path (F2).
    pub reset: ResetModel,
    /// Sounds.
    pub sounds: Vec<SoundDef>,
    /// Timelines.
    pub timelines: Vec<TimelineDef>,
    /// Paths.
    pub paths: Vec<PathDef>,
    /// Particle system definitions (`particles/<id>.toml`), in file path order.
    pub particle_systems: Vec<PartSystemDef>,
    /// Script sources, indexed by `ScriptId` (`KindDef::script`). Compiled by the script host
    /// when the `Sim` is built.
    pub scripts: Vec<ScriptDef>,
    /// Timing triggers (`[timing]`). A run on a map uses that map's chain ([`GameDef::maps`]);
    /// this one is only the fallback when `maps` is empty, as for a definition built by hand.
    /// A loader-built def leaves it at [`TimingDef::default`] and keeps every chain in `maps`
    /// (#1472), so after load there is no duplicate that could fall out of step.
    pub timing: TimingDef,
    /// The package's maps in `[[maps]]` order, one [`DEFAULT_MAP_ID`] map without `[[maps]]`
    /// (docs/format/game.md, Maps). A run picks one (`SimOptions::map`, #505).
    pub maps: Vec<MapDef>,
    /// Ranked (stripped) mode: `[stripped]` resolved (`crate::stripped`). Used only by
    /// `PlayMode::Stripped` runs.
    pub stripped: StrippedDef,
}

/// The id of a package's only map when it has no `[[maps]]`.
pub const DEFAULT_MAP_ID: &str = "main";

/// One map of a package, resolved (docs/format/game.md, Maps): what a run on it times and where
/// a ranked run on it starts.
#[derive(Clone, PartialEq, Debug)]
pub struct MapDef {
    /// The map id, unique in the package.
    pub id: String,
    /// The map's chain: its `start`, `end` and `stages` over `[timing]`'s.
    pub timing: TimingDef,
    /// The map's ranked start: its `stripped_start` merged over `[stripped].start`.
    pub start: RankedStart,
}

impl GameDef {
    /// The index of the map a run on `id` plays; `None` is the first map. `None` when the
    /// package has no such map. Without [`GameDef::maps`] the only map is [`DEFAULT_MAP_ID`].
    pub fn map_index(&self, id: Option<&str>) -> Option<u16> {
        match id {
            None => Some(0),
            Some(id) if self.maps.is_empty() => (id == DEFAULT_MAP_ID).then_some(0),
            Some(id) => self
                .maps
                .iter()
                .position(|m| m.id == id)
                .and_then(|i| u16::try_from(i).ok()),
        }
    }

    /// The id of map `map`.
    pub fn map_id(&self, map: u16) -> &str {
        self.maps
            .get(usize::from(map))
            .map_or(DEFAULT_MAP_ID, |m| m.id.as_str())
    }

    /// The timing chain of map `map`, or [`GameDef::timing`] for a def with no maps. This is
    /// the only correct reader of a def's chain: a loaded def keeps each map's chain in
    /// [`GameDef::maps`] and leaves `timing` at its default (#1472).
    pub fn map_timing(&self, map: u16) -> &TimingDef {
        debug_assert!(
            self.maps.is_empty() || self.timing == TimingDef::default(),
            "a def with maps keeps its chain in maps[i].timing; GameDef::timing is only the \
             map-less fallback"
        );
        self.maps
            .get(usize::from(map))
            .map_or(&self.timing, |m| &m.timing)
    }

    /// The ranked start of map `map` (`[stripped].start` without maps).
    pub fn map_start(&self, map: u16) -> &RankedStart {
        self.maps
            .get(usize::from(map))
            .map_or(&self.stripped.start, |m| &m.start)
    }

    /// The kind with this id.
    pub fn kind(&self, id: KindId) -> Option<&KindDef> {
        self.kinds.get(id.index()?)
    }

    /// Whether `kind` is `base` or a kind the loader derived from it, `<base>[<params>]` (a
    /// `[defaults.<base>]` variant, or a placed instance whose params pick other classes, #659),
    /// as a GM object index covers its children. Probe kind targets and the script `instances`
    /// use it.
    pub fn kind_covers(&self, base: KindId, kind: KindId) -> bool {
        if kind == base {
            return true;
        }
        match (self.kind(kind), self.kind(base)) {
            (Some(k), Some(b)) => k
                .name
                .strip_prefix(b.name.as_str())
                .is_some_and(|rest| rest.starts_with('[')),
            _ => false,
        }
    }

    /// Whether `kind` belongs to the family of `base`: a kind [`kind_covers`] covers, or one
    /// named `<base>_<suffix>` (a hand-worked package's colour variants of one original object,
    /// such as `@boss_bullet_violet` under `@boss_bullet`). Probe family targets use it.
    ///
    /// [`kind_covers`]: GameDef::kind_covers
    pub fn kind_family_covers(&self, base: KindId, kind: KindId) -> bool {
        if self.kind_covers(base, kind) {
            return true;
        }
        match (self.kind(base), self.kind(kind)) {
            (Some(b), Some(k)) => k
                .name
                .strip_prefix(b.name.as_str())
                .is_some_and(|rest| rest.starts_with('_')),
            _ => false,
        }
    }

    /// The kind an instance of `kind` with `params` uses: the first `[defaults.<kind>]` variant
    /// whose params it matches (the instance's params, else the kind's), else `kind` (#701).
    pub fn variant_kind(&self, kind: KindId, params: &Params) -> KindId {
        let Some(kd) = self.kind(kind) else {
            return kind;
        };
        self.variants
            .iter()
            .find(|v| v.kind == kind && variant_matches(&v.when, params, &kd.params))
            .map_or(kind, |v| v.variant)
    }

    /// The room with this id.
    pub fn room(&self, id: RoomId) -> Option<&RoomDef> {
        self.rooms.get(id.index()?)
    }

    /// The physics profile of `room`: the room's own (`RoomDef::physics`), else the game's. The
    /// kid reads it each time, so its profile switches when the room changes (#33).
    pub fn physics_in(&self, room: RoomId) -> &PhysicsProfile {
        self.room(room)
            .and_then(|r| r.physics)
            .and_then(|i| self.room_physics.get(usize::from(i)))
            .unwrap_or(&self.physics)
    }

    /// The sprite with this id.
    pub fn sprite(&self, id: SpriteId) -> Option<&SpriteDef> {
        self.sprites.get(id.index()?)
    }

    /// The package id of the sprite with this id (#1724), or `None` when it has none (a
    /// hand-built def's unnamed sprites).
    pub fn sprite_name(&self, id: SpriteId) -> Option<&str> {
        self.sprite_names
            .get(id.index()?)
            .filter(|name| !name.is_empty())
            .map(String::as_str)
    }

    /// The sprite with this package id, as a script's `sprite_index` names it; the first in
    /// [`GameDef::sprite_names`] order. `None` for an unknown (or empty) name, which a script
    /// reports as an error.
    pub fn sprite_by_name(&self, name: &str) -> Option<SpriteId> {
        if name.is_empty() {
            return None;
        }
        let index = self.sprite_names.iter().position(|n| n == name)?;
        u32::try_from(index).ok().map(SpriteId)
    }

    /// The mask with this id.
    pub fn mask(&self, id: MaskId) -> Option<&Mask> {
        self.masks.get(id.index()?)
    }

    /// The script with this id.
    pub fn script(&self, id: ScriptId) -> Option<&ScriptDef> {
        self.scripts.get(id.index()?)
    }

    /// Dispatch rank for an instance of `kind` spawned at run time (docs/ARCHITECTURE.md).
    pub fn rank_for(&self, kind: KindId, variant: Option<&VariantSel>) -> Option<u16> {
        self.ranks.rank_for(kind, variant)
    }

    /// The kind the sim spawns for an engine role, so built-ins never hard-code kind ids.
    pub fn engine_kind(&self, k: EngineKind) -> Option<KindId> {
        self.engine_kinds.get(&k).copied()
    }

    /// The engine's one lifecycle model over this definition (decision 0005, #1149).
    ///
    /// The retry and reset policies are the stored profile data; the rest is what the
    /// definition already implies. Runtime code reads this view rather than the individual
    /// fields.
    pub fn lifecycle(&self) -> Lifecycle {
        Lifecycle {
            new_game: NewGamePolicy::default(),
            enter_room: EnterRoomPolicy::default(),
            death: DeathPolicy {
                counters: DeathCounters::RunGlobals,
                save: DeathSave::OnDeath,
                sound: self.engine_kind(EngineKind::DeathSound),
                auto_retry: AutoRetry::Client,
                game_over: self.engine_kind(EngineKind::GameOver),
            },
            retry: self.restart.clone(),
            quit: QuitPolicy,
            reset: self.reset.clone(),
        }
    }
}

/// Engine kinds the sim spawns by role.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum EngineKind {
    /// The engine controller.
    World,
    /// The kid.
    Kid,
    /// The flipped kid object (games that flip by object swap).
    KidFlipped,
    /// The kid's bullet.
    KidBullet,
    /// The bow.
    Bow,
    /// Blood drop.
    Blood,
    /// Blood emitter.
    BloodEmitter,
    /// GAMEOVER.
    GameOver,
    /// Playerface.
    Playerface,
    /// Kaenbyou engine `objDeathSound` (the `death_sound` death step creates it).
    DeathSound,
}

/// The sim's one lifecycle (decision 0005; #1149): the five events and the F2 reset, each with
/// explicit policy.
///
/// `retry` and `reset` are stored on the definition (the format layer's `[engine] restart` and
/// `[engine] reset`, the gm8 compatibility profile's shape); the other entries are the policies
/// the definition already implies. Runtime code reads this view, so a lifecycle event's
/// behavior has one description rather than one per implementation path.
///
/// [`RestartModel`] and [`ResetModel`] remain the names the format layer uses for the two
/// stored policies. They are aliases of [`RetryPolicy`] and [`ResetPolicy`], not parallel models.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Lifecycle {
    /// Start a run from the package's new-game room and `[stripped].start`.
    pub new_game: NewGamePolicy,
    /// Change room and run the room sequence.
    pub enter_room: EnterRoomPolicy,
    /// The kid dies. Not a transition: it sets the dead state and counts.
    pub death: DeathPolicy,
    /// R, or the client's quick retry.
    pub retry: RetryPolicy,
    /// The client leaves the run (client-only; the sim keeps no state).
    pub quit: QuitPolicy,
    /// F2.
    pub reset: ResetPolicy,
}

/// Where a lifecycle event puts the Kid.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Spawn {
    /// The room's own start (its `kid_start` or start marker).
    RoomStart,
    /// The checkpoint: its room and position.
    Checkpoint,
    /// The kid's start marker in the current room.
    KidStart,
}

/// What a lifecycle event resets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ResetScope {
    /// The room and its placed instances.
    Room,
    /// The last checkpoint: room, position and the counters it holds.
    Save,
    /// A new run: the run counters and the save.
    Run,
}

/// The save file's fate at a lifecycle event.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SavePolicy {
    /// The file survives.
    Keep,
    /// The event deletes it (a new game).
    Delete,
}

/// What a lifecycle event writes into the checkpoint.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CheckpointWrite {
    /// Nothing.
    None,
    /// The run counters (a death-only save).
    Counters,
    /// The full checkpoint, through the game's save point or first-play save.
    Full,
}

/// Whether music or effects survive a lifecycle event.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Persistence {
    /// They keep playing.
    Keep,
    /// The event stops them.
    Stop,
}

/// What `new_game` does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NewGamePolicy {
    /// A new run clears the run counters and drops the save.
    pub reset_scope: ResetScope,
    /// A new game starts at the room's own start.
    pub spawn: Spawn,
    /// The save file is deleted.
    pub save: SavePolicy,
    /// The first checkpoint is the game's own save point or first-play save.
    pub checkpoint: CheckpointWrite,
}

impl Default for NewGamePolicy {
    fn default() -> NewGamePolicy {
        NewGamePolicy {
            reset_scope: ResetScope::Run,
            spawn: Spawn::RoomStart,
            save: SavePolicy::Delete,
            checkpoint: CheckpointWrite::Full,
        }
    }
}

/// One stage of the engine's room transaction, in the order [`EnterRoomPolicy::stages`] names
/// (decision 0005; #1174 A2).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RoomStage {
    /// Room End for the old room's instances. Skipped when the transaction is the first room
    /// of the game (`from` is `None`).
    RoomEnd,
    /// Read the old and new room and stage the carried instance set. The stage changes no
    /// world state.
    Prepare,
    /// The transaction's single commit point: install the carried and restored instances,
    /// set the new room's state and report the entry.
    Commit,
    /// Create the new room's placed instances, in room-file order on `gm8`.
    Placed,
    /// Game Start for the first room of the game.
    GameStart,
    /// The room's creation actions.
    CreationCode,
    /// Room Start for the new room's instances.
    RoomStart,
}

/// The `gm8` room transaction order (CLONE_SPEC rooms, Confirmed): Room End, prepare, one
/// commit, then the new room's build. `prepare` and `commit` split the old steps 2-3 so the
/// instance store changes at exactly one point; the events still run in the recorded order.
pub const GM8_ROOM_STAGES: [RoomStage; 7] = [
    RoomStage::RoomEnd,
    RoomStage::Prepare,
    RoomStage::Commit,
    RoomStage::Placed,
    RoomStage::GameStart,
    RoomStage::CreationCode,
    RoomStage::RoomStart,
];

/// What `enter_room` does: the manual's 7-step room sequence (docs/ARCHITECTURE.md),
/// run as one transaction.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EnterRoomPolicy {
    /// `room_goto_next` and `room_goto_previous` skip a Boot-role room: that room is engine
    /// init, not a stage (#1149).
    pub skip_boot_rooms: bool,
    /// The event rebuilds a non-persistent room's placed instances.
    pub rebuild_placed: bool,
    /// The event rebuilds the room.
    pub reset_scope: ResetScope,
    /// The declared stage order the transaction runs. `gm8` uses [`GM8_ROOM_STAGES`]; a
    /// `standard` profile can name another order when the profile layer lands (#1160).
    pub stages: [RoomStage; 7],
}

impl Default for EnterRoomPolicy {
    fn default() -> EnterRoomPolicy {
        EnterRoomPolicy {
            skip_boot_rooms: true,
            rebuild_placed: true,
            reset_scope: ResetScope::Room,
            stages: GM8_ROOM_STAGES,
        }
    }
}

/// How `death` counts, saves and reports. The steps are the kid profile's (`physics.death`);
/// these are the engine values that the steps and the client act on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DeathPolicy {
    /// The death counter (`global.death`) the death step adds to.
    pub counters: DeathCounters,
    /// The checkpoint write the death step performs.
    pub save: DeathSave,
    /// The `death_sound` engine kind, when the game has one.
    pub sound: Option<KindId>,
    /// Who retries: in `standard`, the client (0005, the input contract).
    pub auto_retry: AutoRetry,
    /// The GAMEOVER engine kind, when the game has one.
    pub game_over: Option<KindId>,
}

/// What a death counts.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeathCounters {
    /// The run counter `RunGlobals::deaths`.
    RunGlobals,
}

/// What a death writes into the checkpoint.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DeathSave {
    /// The death-only save of the counters (`saveDeathTime`).
    OnDeath,
}

/// Who owns auto-retry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AutoRetry {
    /// The client, not the sim (0005: the client owns auto-retry).
    Client,
}

/// `quit` is client-only: the client drops the run. The sim has no quit state and no
/// transition, so this policy carries no values.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct QuitPolicy;

/// How the game retries after R (docs/ARCHITECTURE.md). Behavior in `restart.rs`;
/// the `world` built-in runs it at the world's rank, in the phase `trigger` names.
///
/// This is [`Lifecycle::retry`]. The format layer still names the type `RestartModel` and fills
/// the serialized format-0 keys; see [`RestartModel`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RetryPolicy {
    /// Where the retry runs (R27).
    pub trigger: RestartTrigger,
    /// The gm8 compatibility path the retry takes.
    pub kind: RestartKind,
    /// Room roles where R does nothing (menus).
    pub excluded_roles: RoleSet,
    /// Ticks of the engine-owned init phase before the player controls the checkpoint Kid
    /// (R17, TR-ROOM-01). The serialized key stays `boot_ticks` for the format-0 profile. `0` is
    /// permanently `Unsupported`: no game in the 20 sets it and R17 leaves the init tick's
    /// existence UNKNOWN, so only a trace can change it (#225).
    pub boot_ticks: u8,
    /// Added to the loaded y when the saved kid was flipped (+4 in 10 Group A games).
    pub flipped_load_dy: Real,
    /// What a retry counts and writes (the checkpoint-write policy).
    pub death_on_restart: DeathOnRestart,
    /// The kid-side steps of the retry (Kaenbyou engine, showdown).
    pub kid_steps: RetryKidSteps,
    /// Music keeps playing across a retry (S4).
    pub music: Persistence,
    /// Effects keep running across a retry.
    pub effects: Persistence,
}

impl RetryPolicy {
    /// The retry's control delay in ticks: the engine-owned init phase. `boot_ticks` is the
    /// format-0 name the profile serializes.
    pub fn delay_ticks(&self) -> u8 {
        self.boot_ticks
    }

    /// Where the retried Kid appears: the checkpoint when one exists, else the room start.
    pub fn spawn(&self, has_checkpoint: bool) -> Spawn {
        if has_checkpoint {
            Spawn::Checkpoint
        } else {
            Spawn::RoomStart
        }
    }

    /// A retry returns to the checkpoint: its room, position and counters.
    pub fn reset_scope(&self) -> ResetScope {
        ResetScope::Save
    }

    /// What a retry writes into the checkpoint.
    pub fn checkpoint_write(&self) -> CheckpointWrite {
        match self.death_on_restart {
            DeathOnRestart::Nothing => CheckpointWrite::None,
            DeathOnRestart::SaveCounters | DeathOnRestart::SaveCountersPerKid => CheckpointWrite::Counters,
        }
    }
}

/// The format layer's name for [`RetryPolicy`] (`[engine] restart` in `game.toml`).
pub type RestartModel = RetryPolicy;

/// The kid-side steps of a retry that only some games have (kid/kaenbyou.md "Restart", kid/yuutu-showdown.md
/// showdown "Restart"). All off by default.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct RetryKidSteps {
    /// Ticks added to the play timer before the retry (B: 2, then `save_death_time`).
    pub add_time: u32,
    /// Write the death-only save (saveDeathTime) after `add_time`, before the kid is destroyed.
    pub save_death_time: bool,
    /// Clear `frozen` and `frozen2` (the globals and every kid's own flags) before the kid is
    /// destroyed (B, showdown).
    pub clear_frozen: bool,
    /// After the new kid exists: reset its jump values, speeds and jump flags
    /// (`kid::api::reset_jump_values`, showdown's loadGame).
    pub reset_jump_values: bool,
    /// Before the retry destroys anything: every `death_sound` stops its sound, restores the music
    /// volume and is destroyed (B, kid/kaenbyou.md Restart 2).
    pub release_death_sound: bool,
    /// After the new kid exists: clear every trigger array and `global.triggered`
    /// (`MechGlobals::clear_triggers`, showdown's loadGame).
    pub clear_triggers: bool,
}

impl Default for RetryPolicy {
    /// Group A: R key press event, game_restart through one init tick, no flipped offset,
    /// music and effects kept.
    fn default() -> RetryPolicy {
        RetryPolicy {
            trigger: RestartTrigger::KeyPressEvent,
            kind: RestartKind::GameRestartViaBoot,
            excluded_roles: RoleSet::default(),
            boot_ticks: 1,
            flipped_load_dy: Real::ZERO,
            death_on_restart: DeathOnRestart::Nothing,
            kid_steps: RetryKidSteps::default(),
            music: Persistence::Keep,
            effects: Persistence::Keep,
        }
    }
}

/// Where the retry (R27) or the reset runs. The key is `Action::Restart` for [`RestartModel`]
/// and `Action::Reset` for [`ResetModel`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RestartTrigger {
    /// The world's Key press event for the key (keyboard phase).
    KeyPressEvent,
    /// The world's Step, every tick while held (wanna, A3 I7).
    StepHeld,
    /// The world's Step, on the press.
    StepPressed {
        /// Skip while the game is paused (keep-celebrating-for-xia).
        skip_while_paused: bool,
    },
}

/// What the retry does (docs/ARCHITECTURE.md table).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RestartKind {
    /// Groups A (minus showdown), B, C: game_restart through the boot room.
    GameRestartViaBoot,
    /// kaenbyou, eat-the-lemon, go-the-spook-house: recreate the kid, go to the saved room.
    RoomGotoSaved,
    /// showdown: loadGame without game_restart (kid/yuutu-showdown.md; R26, settled).
    ShowdownLoad,
    /// keep-celebrating-for-xia: recreate the kid in place, then go to the saved room.
    RecreateInPlace,
}

/// What a retry counts besides restarting.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DeathOnRestart {
    /// Nothing.
    #[default]
    Nothing,
    /// A death-only save of the counters (little-runner, wanna saveDeathTime).
    SaveCounters,
    /// One death for each live kid (both kid kinds) and then the death-only save, and nothing
    /// when no kid lives (showdown, kid/yuutu-showdown.md Restart step 2: "if a player exists, add a death
    /// ... do the same for playerGradhiusu"; trace a3-t18-a, one kid, +1).
    SaveCountersPerKid,
}

/// How the game resets after F2 (docs/ARCHITECTURE.md). This is
/// [`Lifecycle::reset`]: the `world` built-in runs it at the world's rank, in the phase
/// `trigger` names. Behavior in `restart.rs`.
///
/// The format layer still names the type `ResetModel`; see [`ResetModel`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ResetPolicy {
    /// Where the reset runs.
    pub trigger: RestartTrigger,
    /// What the reset does.
    pub kind: ResetKind,
    /// Room roles where F2 does nothing.
    pub excluded_roles: RoleSet,
}

impl ResetPolicy {
    /// What the reset rebuilds.
    pub fn reset_scope(&self) -> ResetScope {
        match self.kind {
            ResetKind::DeleteTempAndRestart => ResetScope::Room,
            ResetKind::GameReset => ResetScope::Run,
        }
    }

    /// Whether the reset stops every sound before it changes room (F2 feedback).
    ///
    /// The F2 handlers of Groups A, B and C, and go-the-spook-house's, delete the temp file,
    /// stop all sounds and call `game_restart` (CLONE_SPEC rooms; kid/yuutu-machinary.md "F2 pressed"). The
    /// kaenbyou / eat-the-lemon `gameReset` handler is recorded only as "resets globals and calls
    /// room_goto(rInit)", so it keeps the sounds until a trace says otherwise (#225).
    pub fn sounds(&self) -> Persistence {
        match self.kind {
            ResetKind::DeleteTempAndRestart => Persistence::Stop,
            ResetKind::GameReset => Persistence::Keep,
        }
    }
}

/// The format layer's name for [`ResetPolicy`] (`[engine] reset` in `game.toml`).
pub type ResetModel = ResetPolicy;

impl Default for ResetPolicy {
    /// The world's "Key F2 pressed" event (global keys are Key press events on world, CLONE_SPEC
    /// input), delete the temp marker and game_restart, in every room.
    fn default() -> ResetPolicy {
        ResetPolicy {
            trigger: RestartTrigger::KeyPressEvent,
            kind: ResetKind::default(),
            excluded_roles: RoleSet::default(),
        }
    }
}

/// What F2 does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ResetKind {
    /// Groups A, B, C: delete the save's temp marker and game_restart.
    #[default]
    DeleteTempAndRestart,
    /// kaenbyou, eat-the-lemon gameReset: reset globals and go to the boot room.
    GameReset,
}
