//! Room entry and the room change sequence (docs/ARCHITECTURE.md).
//!
//! The sequence follows the manual's 7 steps (CLONE_SPEC rooms, "Room start sequence",
//! Confirmed), run as one [`RoomTransaction`] with a declared stage order (#1174 A2):
//!
//! 1. Room End for every instance of the old room.
//! 2. Non-persistent instances are removed, with no Destroy event. Deactivated persistent
//!    instances count as non-persistent here: they stay behind (Confirmed, manual 403_06). When
//!    the old room is persistent, everything that stays behind is stored with it.
//! 3. Persistent instances move to the new room with their ids.
//! 4. A new or non-persistent room creates its placed instances in file order, each with its
//!    params (instance creation code) applied before its Create. One with a GM8 id (`gm_id`)
//!    gets that id, and is skipped when an instance with that id is already alive (a carried
//!    persistent one; CLONE_SPEC, Instances, "Placed instance ids", #669) or was destroyed
//!    earlier in the same tick and is still pending removal (#670). A persistent room that was
//!    visited before gets its stored instances back, without Create (Inferred, R18).
//! 5. First room of the game only: Game Start for every instance.
//! 6. The room creation actions run, as data. On a persistent-room revisit only when
//!    [`RoomRules::creation_code_on_revisit`](crate::rules::RoomRules::creation_code_on_revisit)
//!    (rooms UNKNOWN; no persistent room of the 20 games has creation code).
//! 7. Room Start for every instance in the room when this step begins (R10): the room's own
//!    instances, then the carried persistent ones (Confirmed (recorder)).
//!
//! A stripped (ranked) run (`World::mode`, #561, `crate::stripped`) changes three things: every
//! entry of a cut room (a request, `game_restart`'s first room, a start point, a save load)
//! enters its `to` room instead; step 4 skips cut kinds and cut placed instances; step 6 skips
//! `spawn` actions of cut kinds. `StartPoint::NewGame` starts at the ranked start point.
//!
//! `room_restart` and `room_goto` of the current room rebuild a non-persistent room (Inferred).
//! For a persistent room both are UNKNOWN (unused by the 20 games) and give
//! `SimError::Unsupported`.
//!
//! On entry `room_speed` is the room file's speed (Inferred, Confirmed (recorder), R14), the
//! views are reset from the room's view definitions, and the broadphase grid starts empty (every
//! instance marked, so queries answer like brute force until the grid is rebuilt).
//!
//! A request raised during the sequence (room creation code, Create, Room Start) runs before the
//! next tick (R23): the sequence always finishes all 7 steps, then the next change follows at
//! once (at most `max_chained_changes` times, then `SimError`).
//! `Flow::AbortTick` from a handler inside the sequence does not stop the sequence; `Flow::Halt`
//! does.
//!
//! The sequence reaches the event and spawn layer only through [`RoomHost`]. [`EngineHost`] is
//! the real one (`events::dispatch`, `events::dispatch_order`, `Ctx::spawn`, `save::load_into`);
//! tests pass a recording host, so the sequence is testable before those land.
//!
//! **Contract note for the tick loop and the trace sampler.** Steps 1, 5 and 7 are the phases [`Phase::RoomEnd`],
//! [`Phase::GameStart`] and [`Phase::RoomStart`], dispatched by this module one event at a time
//! on an order it computes, not by `events::run_phase`: `events::run_phase(ctx, phase)` takes no
//! order, and the Confirmed (recorder) Room Start order (own instances, then carried ones) and
//! the Room End switch need one. The loop captures a nested request after each event (#1256), so
//! this module calls [`RoomHost::dispatch`] directly.
//! `events::run_phase` therefore never sees these three phases, and a per-phase hook for these
//! steps (the `--stages` sampler) belongs in the dispatch loop here. Unlike R8
//! in the tick, `Flow::AbortTick` does not stop the sequence here (R23: the sequence always
//! finishes).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::collide::Target;
use crate::collide::grid::Grid;
use crate::def::game::RoomStage;
use crate::def::{GameDef, GlobalIndex, KindId, RoomAction, RoomDef, RoomId, RoomRole, RoomWhen, VarId};
use crate::error::SimError;
use crate::events::{self, EventKind, Phase};
use crate::num::Real;
use crate::output::OutputEvent;
use crate::rules::room::NestedRequest;
use crate::save::{self, Checkpoint, SaveSlot};
use crate::stripped::PlayMode;
use crate::view::{View, ViewPort};
use crate::world::{
    Ctx, EngineGlobals, Flow, InstId, Instance, SimStatus, SpawnInit, Value, World, assign_bare, set_element,
};

#[cfg(not(any(test, feature = "test_support")))]
pub(crate) mod host;
#[cfg(any(test, feature = "test_support"))]
pub mod host;

use self::host::RoomHost;

/// How many destroyed instance ids a [`RoomRequest::GotoAfterRemovals`] carries (#670).
///
/// 16 keeps the request a small `Copy` value with no allocation. It is not a claim about the
/// content: [`RemovedInstances::new`] refuses more, and the retry halts with an explicit
/// `Unsupported` error rather than truncating (which would re-create the dropped placed
/// instances and leave extra kids behind).
pub const MAX_REMOVED: usize = 16;

/// The instance ids destroyed earlier in a tick, for the room build's pending-removal check
/// (#670). Fixed-size so [`RoomRequest`] stays `Copy`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct RemovedInstances {
    ids: [InstId; MAX_REMOVED],
    len: u8,
}

impl Default for RemovedInstances {
    fn default() -> RemovedInstances {
        RemovedInstances {
            ids: [InstId(0); MAX_REMOVED],
            len: 0,
        }
    }
}

impl RemovedInstances {
    /// The ids. More than [`MAX_REMOVED`] is a checked error, not a silent truncation: the room
    /// build would otherwise re-create the dropped placed instances and leave extra kids
    /// behind (#670).
    pub fn new(ids: &[InstId]) -> Result<RemovedInstances, SimError> {
        if ids.len() > MAX_REMOVED {
            return Err(SimError::unsupported(format!(
                "a retry destroyed {} instances in one tick; at most {MAX_REMOVED} can be kept \
                 as pending removal (#670)",
                ids.len()
            )));
        }
        let mut out = RemovedInstances::default();
        let n = ids.len();
        out.ids[..n].copy_from_slice(&ids[..n]);
        out.len = u8::try_from(n).unwrap_or(u8::try_from(MAX_REMOVED).unwrap_or(u8::MAX));
        Ok(out)
    }

    /// Whether `id` was destroyed earlier this tick.
    pub fn contains(&self, id: InstId) -> bool {
        self.ids[..usize::from(self.len)].contains(&id)
    }

    /// No instance was destroyed.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// A deferred room change (tick row 15).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum RoomRequest {
    /// `room_goto`.
    Goto(RoomId),
    /// `room_goto_next`.
    Next,
    /// `room_goto_previous`.
    Previous,
    /// `room_restart`.
    Restart,
    /// `game_restart`.
    GameRestart,
    /// `game_end`.
    GameEnd,
    /// A room change requested in the same tick that `removed` instances were destroyed (#670).
    ///
    /// In the original, an instance destroyed earlier in the frame is still pending removal when
    /// the room starts, so a placed instance with the same room-file id is not created again.
    /// The retry that destroys the room's placed kids records their ids here; the new room's
    /// build skips those placed instances. An ordinary request carries no removals.
    GotoAfterRemovals {
        /// The room to enter.
        room: RoomId,
        /// The instance ids destroyed earlier this tick.
        removed: RemovedInstances,
    },
    /// A script `load_game`: enter `room` and load the game's save before the room's Create.
    /// The loaded kid is spawned after the new room's state is installed, so its Create runs
    /// under that room's physics profile (a menu room may have its own).
    LoadSave {
        /// The room to enter.
        room: RoomId,
    },
}

/// Where a run starts.
#[derive(Clone, PartialEq, Debug)]
pub enum StartPoint {
    /// What warpStart does: delete the save, set the difficulty, go to `GameDef::new_game_room`.
    NewGame {
        /// Difficulty index.
        difficulty: u8,
    },
    /// Trace cases: the recorder's `--room` jump.
    Room {
        /// The room.
        room: RoomId,
        /// Difficulty index.
        difficulty: u8,
    },
    /// Classic at the game's own start with the client's save file installed before the first
    /// room's Create (#1748). The slots are on the world, so the game's own menu can Continue
    /// (`rLoad`'s `LoadGame` action reads the one `global.savenum` names) or delete one (New
    /// game); the run itself enters `room` and never resumes at a slot. A run with no saves uses
    /// [`StartPoint::Room`].
    RoomWithSave {
        /// The room to enter (the game's own start).
        room: RoomId,
        /// Difficulty index.
        difficulty: u8,
        /// The game's three slots, installed before any room's Create runs.
        saves: crate::save::SaveSlots,
    },
    /// From a persisted checkpoint (practice, route testing): the save file a client wrote or a
    /// replay's `FromSave` payload. The checkpoint names its room by the package name
    /// ([`Checkpoint::room`]), so [`start_game`] resolves it against the room sequence; no
    /// persisted byte is ever read as a numeric [`RoomId`].
    FromSave(Checkpoint),
}

/// Room changes and transitions for the client. Visual only: the sim never reads them back.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum RoomOutput {
    /// A room was entered (after room change step 3, before any Create of the new room).
    Entered {
        /// The room left, or `None` for the first room of the game (also after game_restart).
        from: Option<RoomId>,
        /// The room entered.
        to: RoomId,
    },
    /// A built-in set `transition_kind` and `transition_steps` for the next room change. The
    /// client plays it at the next [`RoomOutput::Entered`] and then forgets it (the kind resets
    /// to 0 after one change, Confirmed). Transitions spend no ticks (Inferred, R17b).
    Transition {
        /// GM `transition_kind` (21 is "fade out and in").
        kind: u8,
        /// GM `transition_steps`.
        steps: u32,
    },
    /// `game_restart` ran: every instance and persistent room state is gone.
    GameRestarted,
    /// `game_end` ran: the sim status is now `Ended`.
    GameEnded,
}

/// The real event and spawn layer.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct EngineHost;

impl RoomHost for EngineHost {
    fn dispatch_order(&mut self, w: &World, filter: &dyn Fn(&Instance) -> bool) -> Vec<InstId> {
        events::dispatch_order(w, filter)
    }

    fn dispatch(&mut self, ctx: &mut Ctx, me: InstId, ev: &EventKind) -> Flow {
        events::dispatch(ctx, me, ev)
    }

    fn spawn(
        &mut self,
        ctx: &mut Ctx,
        kind: KindId,
        x: Real,
        y: Real,
        init: SpawnInit,
    ) -> Result<InstId, SimError> {
        ctx.spawn(kind, x, y, init)
    }

    fn load_save(&mut self, ctx: &mut Ctx, slot: &SaveSlot) -> Result<InstId, SimError> {
        save::load_into(ctx, slot)
    }
}

/// Creates the boot instances, enters the first room, runs Game Start.
///
/// `GameDef::boot` kinds are created first, as persistent instances (the `world` built-in
/// stands in for rInit, Design). Then the start room is entered as the first room of the game:
/// steps 2 to 7, with Game Start. `NewGame` deletes the save, sets the difficulty and enters
/// `GameDef::new_game_room` (what warpStart does). `Room` sets the difficulty and enters the
/// room (the recorder's `--room` jump); `RoomWithSave` does the same and puts the client's save
/// slot on the world before the room's Create (#1748), so the game's own load room can read it,
/// while the run never resumes at it. `FromSave` resolves the checkpoint's stable room name
/// here ([`checkpoint_slot`]), stores the runtime slot, sets the difficulty, loads it (the kid
/// is created before the room, so he is carried in) and enters the saved room.
/// Before the load, `room`, `room_speed` (the saved room's file speed, R14) and the views are
/// already the saved room's, so the kid's Create (alarm[0] = room_speed, room-role checks) sees
/// that room (Design: the original loads in its boot room after world's Room Start; FromSave
/// has no boot room).
///
/// An error halts the sim (`SimStatus::Halted`) and is returned.
pub fn start_game(ctx: &mut Ctx, start: &StartPoint) -> Result<(), SimError> {
    start_game_with(ctx, start, &mut EngineHost)
}

/// The manual's 7-step room change (Confirmed), plus nested requests (R23).
///
/// Called only by tick row 15, which passes the pending request; handlers never change
/// rooms themselves, they call `Ctx::request_room`. `World::pending` is cleared first, so any
/// request found afterwards was raised during the sequence. A halted sim returns its error and
/// does nothing; an ended sim does nothing. An error halts the sim and is returned.
pub fn perform_change(ctx: &mut Ctx, req: RoomRequest) -> Result<(), SimError> {
    perform_change_with(ctx, req, &mut EngineHost)
}

/// [`start_game`] on an explicit host (the tests' recording host).
pub(crate) fn start_game_with<H: RoomHost + ?Sized>(
    ctx: &mut Ctx,
    start: &StartPoint,
    host: &mut H,
) -> Result<(), SimError> {
    let result = start_inner(ctx, start, host);
    halt_on_err(ctx, result)
}

/// [`perform_change`] on an explicit host (the tests' recording host).
pub(crate) fn perform_change_with<H: RoomHost + ?Sized>(
    ctx: &mut Ctx,
    req: RoomRequest,
    host: &mut H,
) -> Result<(), SimError> {
    let result = change_inner(ctx, req, host);
    halt_on_err(ctx, result)
}

/// Halts the sim on an error (the first error wins) and passes the result on.
fn halt_on_err(ctx: &mut Ctx, result: Result<(), SimError>) -> Result<(), SimError> {
    if let Err(e) = &result {
        ctx.halt(e.clone());
    }
    result
}

/// `Err` with the halting error when the sim is halted.
fn stop_if_halted(ctx: &Ctx) -> Result<(), SimError> {
    match &ctx.w.status {
        SimStatus::Halted(e) => Err(e.clone()),
        SimStatus::Running | SimStatus::Ended => Ok(()),
    }
}

/// The error behind a `Flow::Halt`.
fn halted_error(ctx: &Ctx) -> SimError {
    match &ctx.w.status {
        SimStatus::Halted(e) => e.clone(),
        SimStatus::Running | SimStatus::Ended => {
            SimError::invariant("a handler returned Flow::Halt but the world is not halted")
        }
    }
}

fn start_inner<H: RoomHost + ?Sized>(
    ctx: &mut Ctx,
    start: &StartPoint,
    host: &mut H,
) -> Result<(), SimError> {
    stop_if_halted(ctx)?;
    ctx.w.pending.clear();
    create_boot(ctx, host)?;
    if matches!(start, StartPoint::Room { .. } | StartPoint::RoomWithSave { .. }) {
        age_boot(ctx)?;
    }
    let target = match start {
        StartPoint::NewGame { difficulty } => {
            // `new_game` (0005, #1149): reset scope `run` drops the save and the run counters;
            // the spawn policy is `room_start`, and the definition names that room.
            let new_game = ctx.def.lifecycle().new_game;
            if new_game.reset_scope == crate::def::game::ResetScope::Run {
                ctx.w.set_save(None)?;
            }
            ctx.w.engine.run.difficulty = *difficulty;
            match ctx.w.mode {
                PlayMode::Original => ctx.def.new_game_room,
                PlayMode::Stripped => ranked_start(ctx),
            }
        }
        StartPoint::Room { room, difficulty } => {
            ctx.w.engine.run.difficulty = *difficulty;
            redirect(ctx, *room)
        }
        StartPoint::RoomWithSave {
            room,
            difficulty,
            saves,
        } => {
            // The client's saves are on the world before the start room's Create, but the run
            // still starts at the room: nothing resumes at a slot (#1748). The game's own
            // load room reads them; its New game deletes one through the normal reset path.
            ctx.w.saves = saves.clone();
            ctx.w.engine.run.difficulty = *difficulty;
            redirect(ctx, *room)
        }
        StartPoint::FromSave(checkpoint) => {
            // The stable room name resolves here, inside the room sequence: no byte of the
            // checkpoint is ever a `RoomId` before this lookup (#1238).
            let slot = checkpoint_slot(ctx.def, checkpoint)?;
            ctx.w.set_save(Some(slot.clone()))?;
            let target = redirect(ctx, slot.room);
            let room = room_def(ctx, target)?;
            set_room_state(ctx, target, room);
            load_slot(ctx, host, &slot)?;
            // The saved room is entered right below; a request the load made for it is that
            // same entry.
            ctx.w.pending.clear();
            target
        }
    };
    room_def(ctx, target)?;
    enter(ctx, host, None, target, RemovedInstances::default(), false)?;
    after_sequence(ctx, host)
}

/// A stripped run's start (#561): sets `[stripped].start`'s globals (and the engine difficulty
/// from a `difficulty` global) after the boot instances, in place of what the cut menus set, and
/// returns its room (default `GameDef::new_game_room`).
fn ranked_start(ctx: &mut Ctx) -> RoomId {
    let start = ctx.def.map_start(ctx.w.map);
    for (var, value) in &start.globals {
        // A global gets its own value: an array is copied (GML 8 rule).
        ctx.w.globals.insert(*var, value.assigned());
    }
    if let Some(d) = start.difficulty {
        ctx.w.engine.run.difficulty = d;
    }
    start.room.unwrap_or(ctx.def.new_game_room)
}

/// Where an entry of `room` goes: a stripped run's cut room goes to its `to` room (#561).
fn redirect(ctx: &Ctx, room: RoomId) -> RoomId {
    ctx.def.stripped.redirect(ctx.w.mode, room)
}

/// The room requests waiting to run, in raise order (R13/R23, docs/ARCHITECTURE.md).
///
/// One store for every policy: [`NestedRequest::LastWins`](crate::rules::room::NestedRequest)
/// replaces its contents, so it holds at most the request raised last (gm8), while `Queue` and
/// `QueueNextTick` append and keep raise order (#1294). It lives in the world rather than in the
/// tick because a request can outlive the tick that raised it.
///
/// The serialized form is the postcard sequence of the requests: with zero or one element it
/// encodes exactly like the `Option<RoomRequest>` it replaced, so the state hash does not move.
#[derive(Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RoomRequests(VecDeque<RoomRequest>);

impl RoomRequests {
    /// The next request, taken out of the queue.
    pub fn take(&mut self) -> Option<RoomRequest> {
        self.0.pop_front()
    }

    /// The request that will run next, without taking it.
    pub fn first(&self) -> Option<RoomRequest> {
        self.0.front().copied()
    }

    /// Appends a request (`NestedRequest::Queue` and `QueueNextTick`).
    pub fn push(&mut self, req: RoomRequest) {
        self.0.push_back(req);
    }

    /// Makes `req` the only waiting request (`NestedRequest::LastWins`).
    pub fn replace(&mut self, req: RoomRequest) {
        self.0.clear();
        self.0.push_back(req);
    }

    /// Drops every waiting request.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// No request is waiting.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// How many requests are waiting.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// The waiting requests, in raise order.
    pub fn iter(&self) -> impl Iterator<Item = RoomRequest> + '_ {
        self.0.iter().copied()
    }
}

/// The one-slot reading of the store (gm8 and the tests written before the queue, #1294): equal
/// when at most one request waits and it is `other`.
impl PartialEq<Option<RoomRequest>> for RoomRequests {
    fn eq(&self, other: &Option<RoomRequest>) -> bool {
        match (self.0.len(), other) {
            (0, None) => true,
            (1, Some(req)) => self.0.front() == Some(req),
            _ => false,
        }
    }
}

fn change_inner<H: RoomHost + ?Sized>(ctx: &mut Ctx, req: RoomRequest, host: &mut H) -> Result<(), SimError> {
    stop_if_halted(ctx)?;
    if ctx.w.status == SimStatus::Ended {
        return Ok(());
    }
    // The queue keeps the requests raised before this change (`Queue` raises several in a tick);
    // `req` itself is already out of it.
    run_request(ctx, host, req)?;
    after_sequence(ctx, host)
}

/// R23: a request raised during the sequence runs before the next tick (bounded, FIFO under
/// [`NestedRequest::Queue`]). Under [`NestedRequest::QueueNextTick`] the queue is left for the
/// following ticks instead: one request per tick, at row 15.
fn after_sequence<H: RoomHost + ?Sized>(ctx: &mut Ctx, host: &mut H) -> Result<(), SimError> {
    if ctx.rules.room.nested_request == NestedRequest::QueueNextTick {
        return Ok(());
    }
    let max = ctx.rules.room.max_chained_changes;
    let mut chained: u8 = 0;
    while ctx.w.status == SimStatus::Running {
        let Some(req) = ctx.w.pending.take() else {
            break;
        };
        if chained >= max {
            return Err(SimError::unsupported(format!(
                "more than {max} chained room changes in one tick (R23); last request {req:?}"
            )));
        }
        chained = chained.saturating_add(1);
        run_request(ctx, host, req)?;
    }
    Ok(())
}

/// Runs one request: a room change, game_restart or game_end.
fn run_request<H: RoomHost + ?Sized>(ctx: &mut Ctx, host: &mut H, req: RoomRequest) -> Result<(), SimError> {
    match req {
        RoomRequest::GameEnd => {
            ctx.w.status = SimStatus::Ended;
            emit(ctx, RoomOutput::GameEnded);
            Ok(())
        }
        RoomRequest::GameRestart => game_restart(ctx, host),
        RoomRequest::Goto(_)
        | RoomRequest::Next
        | RoomRequest::Previous
        | RoomRequest::Restart
        | RoomRequest::GotoAfterRemovals { .. }
        | RoomRequest::LoadSave { .. } => {
            let removed = match &req {
                RoomRequest::GotoAfterRemovals { removed, .. } => *removed,
                _ => RemovedInstances::default(),
            };
            let load = matches!(req, RoomRequest::LoadSave { .. });
            // The load runs at the transaction's Commit, when the new room's profile is current.
            let target = resolve(ctx, req)?;
            let from = ctx.w.room;
            enter(ctx, host, Some(from), target, removed, load)
        }
    }
}

/// The runtime slot a checkpoint resolves to, or the halting error when this package no longer
/// has its room or save point. Shared with [`crate::setup`], which needs the room before the
/// world exists.
pub(crate) fn checkpoint_slot(def: &GameDef, checkpoint: &Checkpoint) -> Result<SaveSlot, SimError> {
    checkpoint
        .to_slot(def)
        .map_err(|e| SimError::unsupported(format!("save: {e}")))
}

/// Loads `slot` as loadGame does: the saved difficulty (kaenbyou tr-room-12 row 137: 0 from the
/// save, 1 before), then the kid at the saved spot (`RoomHost::load_save`).
fn load_slot<H: RoomHost + ?Sized>(ctx: &mut Ctx, host: &mut H, slot: &SaveSlot) -> Result<(), SimError> {
    ctx.w.engine.run.difficulty = slot.difficulty;
    host.load_save(ctx, slot)?;
    stop_if_halted(ctx)
}

/// A script `load_game` at the room transaction's Commit: the target room's state (and profile)
/// is already installed, so the loaded kid's Create runs under that room, as the original's
/// `game_restart` recreates it in the saved room.
fn load_the_save<H: RoomHost + ?Sized>(ctx: &mut Ctx, host: &mut H) -> Result<(), SimError> {
    let slot =
        ctx.w.save().cloned().ok_or_else(|| {
            SimError::unsupported("load_game: the run has no save (check save_exists first)")
        })?;
    load_slot(ctx, host, &slot)
}

/// The room a request goes to.
fn resolve(ctx: &Ctx, req: RoomRequest) -> Result<RoomId, SimError> {
    let current = ctx.w.room;
    let target = match req {
        RoomRequest::Goto(room)
        | RoomRequest::GotoAfterRemovals { room, .. }
        | RoomRequest::LoadSave { room } => room,
        RoomRequest::Next => neighbour(ctx, current, true)?,
        RoomRequest::Previous => neighbour(ctx, current, false)?,
        RoomRequest::Restart => current,
        RoomRequest::GameRestart | RoomRequest::GameEnd => {
            return Err(SimError::invariant(format!("{req:?} is not a room change")));
        }
    };
    let target = redirect(ctx, target);
    // room_restart and room_goto(current) rebuild a non-persistent room (Inferred); for a
    // persistent one both are UNKNOWN.
    if room_def(ctx, target)?.persistent && target == current {
        return Err(SimError::unsupported(format!(
            "{req:?} of the current persistent room {} (rooms UNKNOWN; unused by the 20 games)",
            current.0
        )));
    }
    Ok(target)
}

/// The next or previous room in room order. Skips the Boot-role room when the lifecycle's
/// enter-room policy says so (#1149): the Boot room is engine init, not a stage, so
/// `room_goto_next` and `room_goto_previous` never land on it.
fn neighbour(ctx: &Ctx, current: RoomId, forward: bool) -> Result<RoomId, SimError> {
    let skip_boot = ctx.def.lifecycle().enter_room.skip_boot_rooms;
    let step = if forward { 1 } else { -1 };
    let mut next = i64::from(current.0) + step;
    while let Ok(raw) = u32::try_from(next) {
        let Ok(index) = usize::try_from(raw) else {
            break;
        };
        let Some(room) = ctx.def.rooms.get(index) else {
            break;
        };
        if !(skip_boot && room.role == RoomRole::Boot) {
            return Ok(RoomId(raw));
        }
        next += step;
    }
    Err(SimError::Script {
        message: if forward {
            format!("room_goto_next: no room after room {}", current.0)
        } else {
            format!("room_goto_previous: no room before room {}", current.0)
        },
    })
}

/// The definition of `room`; an unknown id is an invariant break (the loader checks rooms).
fn room_def<'d>(ctx: &Ctx<'d>, room: RoomId) -> Result<&'d RoomDef, SimError> {
    let def = ctx.def;
    def.room(room)
        .ok_or_else(|| SimError::invariant(format!("room {} does not exist", room.0)))
}

/// The recorder's `--room` jump happens on frame 1, so the boot instances (rInit's world) have
/// already had one animation update when the first sampled tick (frame 2) runs: the world, which
/// has no sprite, reads `image_index` 2.0 on frame 2 (traces/kaenbyou/t5-input-restart-latch-b.csv
/// and audio-supersound-deathfade-c.csv; rely-the-needle-4-2/t-room-1.csv: 0.0 on frame 0, then
/// one per tick). `StartPoint::Room` gives the boot instances that one update.
fn age_boot(ctx: &mut Ctx) -> Result<(), SimError> {
    let ids: Vec<_> = ctx
        .w
        .iter_alive()
        .filter(|i| i.persistent)
        .map(|i| i.id)
        .collect();
    for id in ids {
        let frames = ctx.w.get(id).and_then(|i| i.img.sprite()).map_or(0, |s| {
            s.index()
                .and_then(|n| ctx.def.sprites.get(n))
                .map_or(0, |d| d.frames)
        });
        if let Some(inst) = ctx.w.get_mut(id) {
            crate::anim::advance(&mut inst.img, frames, &ctx.rules.tick)?;
        }
    }
    Ok(())
}

/// Creates the `GameDef::boot` kinds at (0, 0), as persistent instances.
fn create_boot<H: RoomHost + ?Sized>(ctx: &mut Ctx, host: &mut H) -> Result<(), SimError> {
    let def = ctx.def;
    for &kind in &def.boot {
        let id = host.spawn(ctx, kind, Real::ZERO, Real::ZERO, SpawnInit::default())?;
        stop_if_halted(ctx)?;
        if let Some(inst) = ctx.w.get_mut(id) {
            inst.persistent = true;
        }
    }
    Ok(())
}

/// The room `game_restart` enters: the Boot-role room (engine init), else room order index 0.
///
/// The loader marks the engine init room with `RoomRole::Boot`; packages that predate that role
/// keep the gm8 shape where rInit is the first room, so index 0 is the fallback (#1149). The id
/// is an implementation detail of the profile, never a save or replay identity.
pub(crate) fn restart_room(def: &crate::def::GameDef) -> RoomId {
    def.rooms
        .iter()
        .position(|r| r.role == RoomRole::Boot)
        .and_then(|i| u32::try_from(i).ok())
        .map_or(RoomId(0), RoomId)
}

/// game_restart (Inferred; R16): optionally Room End, remove every instance (persistent ones
/// too) without events, forget the persistent rooms, clear the globals unless
/// `globals_survive_restart`, then boot again and enter the Boot-role room ([`restart_room`];
/// rInit in 19 of the 20 games) as the first room. The save (a file) and the sounds (Inferred,
/// S4: `SoundRules::keep_on_restart`) are kept.
fn game_restart<H: RoomHost + ?Sized>(ctx: &mut Ctx, host: &mut H) -> Result<(), SimError> {
    if ctx.rules.room.restart_events {
        room_end(ctx, host)?;
    }
    let ids: Vec<InstId> = ctx.w.instances().iter().map(|i| i.id).collect();
    for id in ids {
        if let Some(inst) = ctx.w.get_mut(id) {
            inst.alive = false;
        }
    }
    ctx.w.sweep();
    ctx.w.grid = Grid::default();
    ctx.w.persistent_rooms.clear();
    ctx.w.pending.clear();
    if !ctx.rules.sound.keep_on_restart {
        crate::sound::stop_all(ctx);
    }
    if !ctx.rules.room.globals_survive_restart {
        ctx.w.globals.clear();
        // The temp-file marker of a retry survives: it is a file, not a global.
        let boot_load = ctx.w.engine.run.boot_load;
        ctx.w.engine = EngineGlobals::default();
        ctx.w.engine.run.boot_load = boot_load;
    }
    emit(ctx, RoomOutput::GameRestarted);
    create_boot(ctx, host)?;
    let first = redirect(ctx, restart_room(ctx.def));
    room_def(ctx, first)?;
    enter(ctx, host, None, first, RemovedInstances::default(), false)
}

/// Step 1: Room End for every alive, active instance that handles it.
fn room_end<H: RoomHost + ?Sized>(ctx: &mut Ctx, host: &mut H) -> Result<(), SimError> {
    let def = ctx.def;
    let handles = |i: &Instance| i.alive && i.active && def.kind(i.kind).is_some_and(|k| k.events.room_end);
    let order = host.dispatch_order(ctx.w, &handles);
    run_room_phase(ctx, host, Phase::RoomEnd, &order)
}

/// Runs a room sequence phase on `order`, one event at a time. A request an event raises is
/// already in `World::pending`, in raise order. `Halt` becomes the halting error; an `AbortTick`
/// does not stop the phase (R23). This is [`RoomHost::run_phase`]'s loop with the queue capture
/// removed (#1294).
fn run_room_phase<H: RoomHost + ?Sized>(
    ctx: &mut Ctx,
    host: &mut H,
    phase: Phase,
    order: &[InstId],
) -> Result<(), SimError> {
    let ev = match phase {
        Phase::RoomEnd => EventKind::RoomEnd,
        Phase::GameStart => EventKind::GameStart,
        Phase::RoomStart => EventKind::RoomStart,
        _ => {
            return Err(SimError::invariant(format!(
                "{phase:?} is not a room sequence phase"
            )));
        }
    };
    for &id in order {
        if !ctx.w.exists(id) {
            continue;
        }
        if host.dispatch(ctx, id, &ev) == Flow::Halt {
            return Err(halted_error(ctx));
        }
    }
    Ok(())
}

/// The room state on entry: room, room tick, `room_speed` = the file speed (R14), the views and
/// the background layers at their file offsets (#570).
fn set_room_state(ctx: &mut Ctx, to: RoomId, room: &RoomDef) {
    ctx.w.room = to;
    ctx.w.room_tick = 0;
    ctx.w.room_speed = Real::new(f64::from(room.file_speed));
    ctx.w.views = views_of(room);
    ctx.w.backgrounds = room.backgrounds.clone();
    // GM 8 rooms always have 8 slots (ROOM-042): code may write one the file left empty (animus's
    // player zeroes `background_hspeed` in every room), so the rest are invisible blanks.
    let slots = ctx.w.backgrounds.len().max(crate::background::SLOTS);
    ctx.w
        .backgrounds
        .resize(slots, crate::background::Background::default());
}

/// Steps 2 to 7: leave `from` (if any) and enter `to` as one room transaction. `from = None` is
/// the first room of the game, which gets Game Start.
fn enter<H: RoomHost + ?Sized>(
    ctx: &mut Ctx,
    host: &mut H,
    from: Option<RoomId>,
    to: RoomId,
    removed: RemovedInstances,
    load: bool,
) -> Result<(), SimError> {
    if from.is_some() {
        clear_reset_globals(ctx);
    }
    RoomTransaction::new(ctx, from, to, removed, load)?.run(ctx, host)
}

/// Clears the package globals a room change resets (#333), before the new room's Create builds
/// its own state (a trigger array's `ensure_*` then runs again). The run's first room and
/// `game_restart`'s boot room pass `from = None`; a restart clears every global already.
fn clear_reset_globals(ctx: &mut Ctx) {
    let def = ctx.def;
    for name in &def.reset_globals_on_room_change {
        if let Some(var) = known_var(def, ctx.w, name) {
            ctx.w.globals.remove(&var);
        }
    }
}

/// One engine-owned room transaction (decision 0005; #1174 A2).
///
/// A room change is prepared, committed once and then built in the order
/// [`EnterRoomPolicy::stages`](crate::def::game::EnterRoomPolicy::stages) declares. `prepare`
/// only reads (the two rooms and the carried instance set); `commit` is the single point that
/// changes the instance store and the room state and reports the entry; the build stages then
/// create and start the new room. A nested request raised in any stage still goes to
/// `World::pending` and is chained or deferred by [`after_sequence`] (R23), so the transaction
/// always finishes before the next change is resolved.
struct RoomTransaction {
    /// The room left, or `None` for the first room of the game.
    from: Option<RoomId>,
    /// The room entered.
    to: RoomId,
    /// The declared stage order ([`RoomStage`]).
    stages: [RoomStage; 7],
    /// Persistent, active instances that move to the new room; staged by `Prepare`.
    carried: Vec<Instance>,
    /// Instances the old persistent room keeps; staged by `Prepare`.
    left: Vec<Instance>,
    /// The carried ids, for the Room Start order.
    carried_ids: BTreeSet<InstId>,
    /// The target room had stored instances: the build restores them instead of creating
    /// placed ones.
    restoring: bool,
    /// The placed instances this transaction created, in file order. The creation code's
    /// `DestroySelf` names it explicitly (there is no calling instance; R24, #1256).
    built: Vec<InstId>,
    /// Load the game's save after `Commit` (a script `load_game`), so the kid is spawned in the
    /// new room and its Create reads that room's profile.
    load: bool,
    /// Instances destroyed earlier this tick, from a [`RoomRequest::GotoAfterRemovals`]: their
    /// room-file ids are still pending removal, so a placed instance with one is not created
    /// again (#670).
    removed: RemovedInstances,
    /// The old room's instance list ranks, taken by `Commit` before the store is rebuilt, so
    /// the carried persistent instances keep their old order after the placed ones
    /// (research#142).
    previous: BTreeMap<InstId, u64>,
    /// `Prepare` ran.
    prepared: bool,
}

impl RoomTransaction {
    fn new(
        ctx: &Ctx,
        from: Option<RoomId>,
        to: RoomId,
        removed: RemovedInstances,
        load: bool,
    ) -> Result<RoomTransaction, SimError> {
        room_def(ctx, to)?;
        Ok(RoomTransaction {
            from,
            to,
            stages: ctx.def.lifecycle().enter_room.stages,
            carried: Vec::new(),
            left: Vec::new(),
            carried_ids: BTreeSet::new(),
            restoring: false,
            built: Vec::new(),
            load,
            removed,
            previous: BTreeMap::new(),
            prepared: false,
        })
    }

    fn run<H: RoomHost + ?Sized>(mut self, ctx: &mut Ctx, host: &mut H) -> Result<(), SimError> {
        for stage in self.stages {
            match stage {
                RoomStage::RoomEnd => {
                    if self.from.is_some() {
                        room_end(ctx, host)?;
                    }
                }
                RoomStage::Prepare => self.prepare(ctx)?,
                RoomStage::Commit => {
                    self.commit(ctx)?;
                    if self.load {
                        load_the_save(ctx, host)?;
                    }
                }
                RoomStage::Placed => {
                    self.build_placed(ctx, host)?;
                    // The GM instance list order (research#142): this room's placed instances
                    // in file order, then the carried persistent ones in their old order, then
                    // everything created since (Create events of the placed ones included).
                    ctx.w.set_room_entry(&self.built, &self.previous);
                }
                RoomStage::GameStart => self.game_start(ctx, host)?,
                RoomStage::CreationCode => self.creation_code(ctx, host)?,
                RoomStage::RoomStart => self.room_start(ctx, host)?,
            }
        }
        Ok(())
    }

    /// Steps 2 and 3, read-only: split the old room's instances into carried (persistent and
    /// active) and left behind, and note whether the target room has stored instances to
    /// restore. No world state changes here.
    fn prepare(&mut self, ctx: &Ctx) -> Result<(), SimError> {
        let room = room_def(ctx, self.to)?;
        let (carried, left): (Vec<Instance>, Vec<Instance>) = ctx
            .w
            .instances()
            .iter()
            .filter(|i| i.alive)
            .cloned()
            .partition(|i| i.persistent && i.active);
        self.carried_ids = carried.iter().map(|i| i.id).collect();
        self.restoring = room.persistent && ctx.w.persistent_rooms.contains_key(&self.to);
        self.carried = carried;
        self.left = left;
        self.prepared = true;
        Ok(())
    }

    /// The transaction's single commit point: store the old persistent room's instances,
    /// take the target room's stored ones, rebuild the instance store (carried plus restored,
    /// sorted by id), set the room state and report the entry.
    fn commit(&mut self, ctx: &mut Ctx) -> Result<(), SimError> {
        if !self.prepared {
            return Err(SimError::invariant(
                "room transaction committed before it was prepared",
            ));
        }
        let room = room_def(ctx, self.to)?;
        self.previous = ctx.w.take_room_entry();
        if let Some(old) = self.from
            && ctx.def.room(old).is_some_and(|r| r.persistent)
        {
            ctx.w.persistent_rooms.insert(old, std::mem::take(&mut self.left));
        }
        let restored = if room.persistent {
            ctx.w.persistent_rooms.remove(&self.to)
        } else {
            None
        };
        // Rebuild the store: carried plus restored, sorted by id (both lists already are), as
        // the store keeps them. Every instance is re-inserted, which marks it in the new,
        // empty grid.
        let ids: Vec<InstId> = ctx.w.instances().iter().map(|i| i.id).collect();
        for id in ids {
            if let Some(inst) = ctx.w.get_mut(id) {
                inst.alive = false;
            }
        }
        ctx.w.sweep();
        ctx.w.grid = Grid::default();
        let mut merged = std::mem::take(&mut self.carried);
        merged.extend(restored.unwrap_or_default());
        merged.sort_by_key(|i| i.id);
        for inst in merged {
            ctx.w.insert(inst)?;
        }

        // Room state on entry (R14, views, output).
        set_room_state(ctx, self.to, room);
        emit(
            ctx,
            RoomOutput::Entered {
                from: self.from,
                to: self.to,
            },
        );
        Ok(())
    }

    /// Step 4: placed instances in file order, params before Create (inside spawn).
    fn build_placed<H: RoomHost + ?Sized>(&mut self, ctx: &mut Ctx, host: &mut H) -> Result<(), SimError> {
        let policy = ctx.def.lifecycle().enter_room;
        if self.restoring || !policy.rebuild_placed {
            return Ok(());
        }
        let room = room_def(ctx, self.to)?;
        let stripped = &ctx.def.stripped;
        for p in &room.instances {
            if stripped.kind_cut(ctx.w.mode, p.kind) || stripped.instance_cut(ctx.w.mode, self.to, p.name) {
                continue;
            }
            // A placed instance whose GM8 id is already in use (a persistent instance carried
            // in, possibly from another room that shares ids) is not created again (CLONE_SPEC,
            // Instances, "Placed instance ids"). An instance destroyed earlier this tick is still
            // pending removal in the original, so its id counts too (#670; the retry records
            // those ids in `removed`).
            let gm_id = p.gm_id.map(|id| InstId(u64::from(id)));
            if gm_id.is_some_and(|id| ctx.w.get(id).is_some() || self.removed.contains(id)) {
                continue;
            }
            let init = SpawnInit {
                params: p.params.clone(),
                sprite: None,
                variant: None,
                rank: Some(p.rank),
                xscale: p.xscale,
                yscale: p.yscale,
                angle: p.angle,
                visible: p.visible,
                depth: p.depth,
                name: p.name,
                group: p.group,
                run_create: true,
                gm_id,
            };
            let id = host.spawn(ctx, p.kind, p.x, p.y, init)?;
            self.built.push(id);
            stop_if_halted(ctx)?;
        }
        Ok(())
    }

    /// Step 5: Game Start, first room only. No kind declares it (no game in the 20 uses it),
    /// so every instance gets it.
    fn game_start<H: RoomHost + ?Sized>(&self, ctx: &mut Ctx, host: &mut H) -> Result<(), SimError> {
        if self.from.is_some() {
            return Ok(());
        }
        let order = host.dispatch_order(ctx.w, &|i: &Instance| i.alive && i.active);
        run_room_phase(ctx, host, Phase::GameStart, &order)
    }

    /// Step 6: room creation actions; on a revisit per the switch (rooms UNKNOWN).
    fn creation_code<H: RoomHost + ?Sized>(&self, ctx: &mut Ctx, host: &mut H) -> Result<(), SimError> {
        let room = room_def(ctx, self.to)?;
        if self.restoring && !ctx.rules.room.creation_code_on_revisit {
            return Ok(());
        }
        let context = CreationContext {
            room: self.to,
            built: &self.built,
        };
        for action in &room.on_create {
            run_action(ctx, host, action, &context)?;
        }
        Ok(())
    }

    /// Step 7: Room Start, snapshot taken now (R10).
    fn room_start<H: RoomHost + ?Sized>(&self, ctx: &mut Ctx, host: &mut H) -> Result<(), SimError> {
        let def = ctx.def;
        let handles =
            |i: &Instance| i.alive && i.active && def.kind(i.kind).is_some_and(|k| k.events.room_start);
        let in_room = ctx.w.instances().iter().filter(|i| handles(i));
        let (carried, own): (Vec<InstId>, Vec<InstId>) = in_room
            .map(|i| i.id)
            .partition(|id| self.carried_ids.contains(id));
        let order: Vec<InstId> = own.into_iter().chain(carried).collect();
        run_room_phase(ctx, host, Phase::RoomStart, &order)
    }
}

/// What a room creation action can act on (#1256).
///
/// Room creation code belongs to the room, not to an instance, so `instance_destroy()` has no
/// calling instance to destroy: the original's recorder confirms it destroys nothing (R24).
/// `built` names the placed instances this transaction created, in build order, so a standard
/// model can replace the bare `instance_destroy()` with an explicit target once A1's identity
/// predicate lands (#1174).
struct CreationContext<'a> {
    room: RoomId,
    built: &'a [InstId],
}

/// One room creation action (step 6).
fn run_action<H: RoomHost + ?Sized>(
    ctx: &mut Ctx,
    host: &mut H,
    action: &RoomAction,
    context: &CreationContext<'_>,
) -> Result<(), SimError> {
    match action {
        RoomAction::SetGlobal {
            var,
            value,
            difficulty,
        } => {
            assign_bare(&mut ctx.w.globals, *var, value.assigned());
            if let Some(d) = difficulty {
                ctx.w.engine.run.difficulty = *d;
            }
        }
        RoomAction::Spawn { kind, .. } if ctx.def.stripped.kind_cut(ctx.w.mode, *kind) => {}
        RoomAction::Spawn { kind, x, y, params } => {
            let init = SpawnInit {
                params: params.clone(),
                ..SpawnInit::default()
            };
            host.spawn(ctx, *kind, *x, *y, init)?;
            stop_if_halted(ctx)?;
        }
        RoomAction::LoadGame => {
            // kaenbyou and eat-the-lemon rLoad: loadGame creates the kid at the saved spot and
            // requests the saved room (rooms Confirmed); R23 decides when that change happens.
            let slot =
                ctx.w.save().cloned().ok_or_else(|| {
                    SimError::unsupported("LoadGame in room creation code with no save (R23)")
                })?;
            load_slot(ctx, host, &slot)?;
            // Through the policy (no R8 counter: this is creation code, not a handler).
            ctx.request(RoomRequest::Goto(slot.room));
        }
        // R24 (Confirmed, recorder): instance_destroy() in room creation code destroys nothing
        // and the rest of the code runs (showdown a3-t18-a rows 42-43, a3-t20, tr-room-14).
        // There is no calling instance: `context` names the room and the instances this
        // transaction built, which is the explicit target a standard model would use (A1).
        RoomAction::DestroySelf => {
            let _ = (context.room, context.built);
        }
        RoomAction::SetGlobalIndexed { var, index, value } => {
            let i = index_value(ctx, *index)?;
            set_global_element(ctx, var, i, value)?;
        }
        RoomAction::SaveGame => save_game(ctx)?,
        RoomAction::SaveDeathTime => save::save_counters(ctx)?,
        // Confirmed (recorder, creation-code.md): moves the kid when one exists (showdown
        // a3-t18-a rows 42-43), no visible effect without one (a3-t20-a).
        RoomAction::MoveKid { x, y } => {
            if let Some(kid) = ctx.w.kid(&ctx.rules.tick)
                && let Some(inst) = ctx.w.get_mut(kid)
            {
                inst.m.set_x(*x)?;
                inst.m.set_y(*y)?;
            }
        }
        RoomAction::Destroy { kind } => {
            // Event order, as a snapshot (Inferred: the order of `with` is not in the spec; it
            // only decides the order of the Destroy events).
            let mut ids: Vec<(u16, InstId)> = ctx
                .w
                .iter_alive()
                .filter(|i| i.active && i.kind == *kind)
                .map(|i| (i.rank, i.id))
                .collect();
            ids.sort_unstable();
            for (_, id) in ids {
                if ctx.destroy(id).is_halt() {
                    return Err(halted_error(ctx));
                }
            }
        }
        RoomAction::PlaySound { sound, looping } => crate::sound::play(ctx, *sound, *looping, 0)?,
        RoomAction::StopSound { sound } => crate::sound::stop(ctx, *sound),
        RoomAction::When { when, action } => {
            if holds(ctx, when) {
                run_action(ctx, host, action, context)?;
            }
        }
    }
    Ok(())
}

/// Whether a row's `when` holds now (#629).
fn holds(ctx: &Ctx, when: &RoomWhen) -> bool {
    let below = when.difficulty_below.is_none_or(|n| {
        crate::num::gm_lt(
            Real::new(f64::from(ctx.w.engine.run.difficulty)),
            n,
            &ctx.rules.num,
        )
    });
    let kid = when
        .kid_exists
        .is_none_or(|want| ctx.w.kid(&ctx.rules.tick).is_some() == want);
    let absent = when
        .kind_absent
        .is_none_or(|k| !ctx.w.iter_alive().any(|i| i.active && i.kind == k));
    below && kid && absent
}

/// Writes `value` to element `index` of the global `var` (#998, research#130).
///
/// A variable and its element 0 are one storage, so an index-0 write is the bare assignment
/// ([`assign_bare`]: an array keeps its other elements, #1133) and no `<var>[0]` variable exists. A higher index makes the global a dense array: the scalar
/// already stored becomes element 0, the skipped slots are unset ([`set_element`], the same rule
/// the script setter uses, #1382), and the `MAX_ARRAY_SIZE` cap holds.
fn set_global_element(ctx: &mut Ctx, var: &str, index: u32, value: &Value) -> Result<(), SimError> {
    let id = run_time_var(ctx.def, ctx.w, var)?;
    let index = usize::try_from(index)
        .map_err(|_| SimError::unsupported(format!("set_global index {index}: too large for an array")))?;
    if index == 0 {
        assign_bare(&mut ctx.w.globals, id, value.assigned());
        return Ok(());
    }
    // Element 0 is the variable itself: keep the array, or carry the scalar into a new one. An
    // unset global leaves element 0 unset too, like every other slot the write skips (#1382);
    // under `gm8` it reads 0, under `standard` it is a script error.
    let first = match ctx.w.globals.get(&id) {
        Some(Value::Array(_)) => None,
        Some(v) => Some(v.assigned()),
        None => Some(Value::None),
    };
    let entry = ctx
        .w
        .globals
        .entry(id)
        .or_insert_with(|| Value::Array(Vec::new()));
    if let Some(first) = first {
        *entry = Value::Array(vec![first]);
    }
    #[allow(clippy::expect_used, reason = "the entry was made an array just above")]
    let items = entry.as_array_mut().expect("an array made just above");
    set_element(items, index, value.assigned())
}

/// The index of an indexed `set_global`: a whole number from 0 (OPEN: what GM does with a
/// fractional or negative index is not in the spec, so the sim stops there).
fn index_value(ctx: &Ctx, index: GlobalIndex) -> Result<u32, SimError> {
    let v = match index {
        GlobalIndex::Const(i) => return Ok(i),
        GlobalIndex::Savenum => return Ok(u32::from(ctx.w.engine.run.slot)),
        GlobalIndex::Global(var) => match ctx.w.globals.get(&var) {
            Some(Value::Real(r)) => r.get(),
            other => {
                return Err(SimError::unsupported(format!(
                    "set_global index: the index global holds {other:?}, not a number"
                )));
            }
        },
    };
    if v.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(&v) {
        // Checked just above: a whole number in 0..=u32::MAX.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        return Ok(v as u32);
    }
    Err(SimError::unsupported(format!(
        "set_global index {v}: not a whole number from 0 (OPEN)"
    )))
}

/// The id of a variable name first seen at run time (docs/ARCHITECTURE.md): the load-time id if the
/// package has one, else the world's, else a new one after every id in use. Room creation code
/// and a script's `global.<name>` write share it (#997).
pub(crate) fn run_time_var(
    def: &crate::def::GameDef,
    w: &mut crate::world::World,
    name: &str,
) -> Result<VarId, SimError> {
    if let Some(v) = known_var(def, w, name) {
        return Ok(v);
    }
    let next = def
        .var_names
        .values()
        .chain(w.var_names.values())
        .map(|v| v.0)
        .max()
        .map_or(Some(0), |m| m.checked_add(1))
        .ok_or_else(|| SimError::invariant("run-time variable ids overflow"))?;
    w.var_names.insert(name.to_owned(), VarId(next));
    Ok(VarId(next))
}

/// The id of `name` when the package or the run already knows it, without making one.
pub(crate) fn known_var(def: &crate::def::GameDef, w: &crate::world::World, name: &str) -> Option<VarId> {
    def.var_names.get(name).or_else(|| w.var_names.get(name)).copied()
}

/// `save_game` in room creation code: the save point's save from the first kid with the
/// game's `[save]` model; with no kid, x 0 and y 0 and no error (Confirmed (recorder),
/// kid/yuutu-showdown.md "Saves", showdown a3-t20-a f3-4).
fn save_game(ctx: &mut Ctx) -> Result<(), SimError> {
    let rules = &ctx.physics().save;
    let model = rules.position.model();
    let fixed = rules.fixed.map(|[x, y]| (x, y));
    match ctx.w.kid(&ctx.rules.tick) {
        Some(kid) => save::save_now(ctx, kid, model, fixed),
        None => save::save_without_kid(ctx),
    }
}

/// The views of a room as its file sets them.
fn views_of(room: &RoomDef) -> [View; 8] {
    room.views.each_ref().map(|d| View {
        enabled: room.views_enabled,
        visible: d.visible,
        x: d.view.0,
        y: d.view.1,
        w: d.view.2,
        h: d.view.3,
        port: ViewPort {
            x: d.port.0,
            y: d.port.1,
            w: d.port.2,
            h: d.port.3,
        },
        follow: d.follow.map(Target::Kind),
        hborder: d.hborder,
        vborder: d.vborder,
        hspeed: d.hspeed,
        vspeed: d.vspeed,
        angle: Real::ZERO,
    })
}

/// Queues a room output for the client (what `Ctx::emit` does).
fn emit(ctx: &mut Ctx, out: RoomOutput) {
    ctx.w.output.push(OutputEvent::Room(out));
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::Sim;
    use crate::SimOptions;
    use crate::def::testing::GameDefBuilder;
    use crate::def::{Builtin, KindDef, KindId};
    use crate::rules::room::NestedRequest;
    use crate::rules::sound::SoundModel;

    /// A one-room game whose creation code is `rows`, with `stage` interned at load as id 0.
    fn alias_sim(rows: Vec<RoomAction>) -> Sim {
        let mut b = GameDefBuilder::new("alias");
        let mut room = RoomDef::new("stage", 800, 608);
        room.on_create = rows;
        let stage = b.room(room);
        b.start_room(stage);
        let mut def = b.build().unwrap();
        def.var_names.insert("stage".to_owned(), VarId(0));
        Sim::new(
            Arc::new(def),
            SimOptions {
                start: StartPoint::Room {
                    room: stage,
                    difficulty: 0,
                },
                seed: 0,
                sound_model: None,
                mode: PlayMode::Original,
                map: None,
            },
        )
        .unwrap()
    }

    fn indexed(index: u32, value: f64) -> RoomAction {
        RoomAction::SetGlobalIndexed {
            var: "stage".to_owned(),
            index: GlobalIndex::Const(index),
            value: Value::Real(Real::new(value)),
        }
    }

    fn bare(value: f64) -> RoomAction {
        RoomAction::SetGlobal {
            var: VarId(0),
            value: Value::Real(Real::new(value)),
            difficulty: None,
        }
    }

    /// An index-0 write is the bare assignment (research#130): the global stays a scalar and no
    /// `stage[0]` variable appears.
    #[test]
    fn writing_index_zero_writes_the_global() {
        let sim = alias_sim(vec![indexed(0, 7.0)]);
        let w = sim.world();
        assert_eq!(w.globals.get(&VarId(0)), Some(&Value::Real(Real::new(7.0))));
        assert!(!w.var_names.contains_key("stage[0]"), "{:?}", w.var_names);
    }

    /// The bare write and index 0 target the same variable; a higher index then makes the
    /// global the array, with the value the scalar held as element 0.
    #[test]
    fn a_bare_write_and_index_zero_target_the_same_variable() {
        let sim = alias_sim(vec![bare(5.0), indexed(0, 9.0), indexed(1, 8.0)]);
        let w = sim.world();
        assert_eq!(
            w.globals.get(&VarId(0)),
            Some(&Value::Array(vec![
                Value::Real(Real::new(9.0)),
                Value::Real(Real::new(8.0))
            ]))
        );
        assert!(!w.var_names.contains_key("stage[0]"), "{:?}", w.var_names);
        assert!(!w.var_names.contains_key("stage[1]"), "{:?}", w.var_names);
    }

    /// The array is dense: the slots an index past its end skips are unset, the same rule a
    /// script write follows (#1382).
    #[test]
    fn an_indexed_write_leaves_the_skipped_slots_unset() {
        let sim = alias_sim(vec![indexed(2, 7.0)]);
        let w = sim.world();
        assert_eq!(
            w.globals.get(&VarId(0)),
            Some(&Value::Array(vec![
                Value::None,
                Value::None,
                Value::Real(Real::new(7.0))
            ]))
        );
    }

    /// A room write past the cap is the same `array cap exceeded` error a script write gives
    /// (the shared helper enforces it, #1382).
    #[test]
    fn an_indexed_write_past_the_cap_is_the_array_cap_error() {
        let mut b = GameDefBuilder::new("alias");
        let mut room = RoomDef::new("stage", 800, 608);
        let past_cap = u32::try_from(crate::world::MAX_ARRAY_SIZE).expect("the cap fits a u32");
        room.on_create = vec![indexed(past_cap, 1.0)];
        let stage = b.room(room);
        b.start_room(stage);
        let mut def = b.build().unwrap();
        def.var_names.insert("stage".to_owned(), VarId(0));
        let err = Sim::new(
            Arc::new(def),
            SimOptions {
                start: StartPoint::Room {
                    room: stage,
                    difficulty: 0,
                },
                seed: 0,
                sound_model: None,
                mode: PlayMode::Original,
                map: None,
            },
        )
        .expect_err("a room write past the cap halts");
        assert!(err.to_string().contains("array cap exceeded"), "{err}");
    }

    /// A scalar already in the variable is element 0 of the array the first higher index makes;
    /// only the slots the write skips are unset.
    #[test]
    fn a_higher_index_keeps_the_scalar_as_element_zero() {
        let sim = alias_sim(vec![bare(5.0), indexed(2, 7.0)]);
        let w = sim.world();
        assert_eq!(
            w.globals.get(&VarId(0)),
            Some(&Value::Array(vec![
                Value::Real(Real::new(5.0)),
                Value::None,
                Value::Real(Real::new(7.0))
            ]))
        );
    }

    /// Contract `script/global-array-bare-write` (#1133, research `creation-code.md`, Global
    /// arrays, Confirmed by recorder): a bare write to a global that holds an array writes element
    /// 0 and keeps the other elements, and so does the index-0 row (one behaviour).
    #[test]
    fn a_bare_write_to_an_array_keeps_the_other_elements() {
        let expect = |first: f64| {
            Value::Array(vec![
                Value::Real(Real::new(first)),
                Value::Real(Real::new(2.0)),
                Value::Real(Real::new(3.0)),
            ])
        };
        let setup = || vec![indexed(0, 1.0), indexed(1, 2.0), indexed(2, 3.0)];
        let mut rows = setup();
        rows.push(bare(9.0));
        let sim = alias_sim(rows);
        assert_eq!(sim.world().globals.get(&VarId(0)), Some(&expect(9.0)));
        let mut rows = setup();
        rows.push(indexed(0, 9.0));
        let sim = alias_sim(rows);
        assert_eq!(sim.world().globals.get(&VarId(0)), Some(&expect(9.0)));
    }

    // ---- Nested room requests and the creation-code destroy context (#1256) ----

    /// A host that raises a room request when a named kind is built (after its Create) or
    /// reaches Room Start.
    #[derive(Default)]
    struct RequestingHost {
        on_create: Vec<(&'static str, RoomRequest)>,
        on_room_start: Vec<(&'static str, RoomRequest)>,
    }

    fn request_in(list: &[(&'static str, RoomRequest)], ctx: &Ctx, me: InstId) -> Option<RoomRequest> {
        let name = ctx
            .w
            .get(me)
            .and_then(|i| ctx.def.kind(i.kind))
            .map(|k| k.name.as_str())?;
        list.iter().find(|(n, _)| *n == name).map(|(_, req)| *req)
    }

    impl RoomHost for RequestingHost {
        fn dispatch_order(&mut self, w: &World, filter: &dyn Fn(&Instance) -> bool) -> Vec<InstId> {
            let mut v: Vec<(u16, InstId)> = w
                .instances()
                .iter()
                .filter(|i| filter(i))
                .map(|i| (i.rank, i.id))
                .collect();
            v.sort();
            v.into_iter().map(|(_, id)| id).collect()
        }

        fn dispatch(&mut self, ctx: &mut Ctx, me: InstId, ev: &EventKind) -> Flow {
            let request = matches!(ev, EventKind::RoomStart)
                .then(|| request_in(&self.on_room_start, ctx, me))
                .flatten();
            if let Some(req) = request {
                ctx.request_room(req);
            }
            Flow::Continue
        }

        fn spawn(
            &mut self,
            ctx: &mut Ctx,
            kind: KindId,
            x: Real,
            y: Real,
            init: SpawnInit,
        ) -> Result<InstId, SimError> {
            let id = ctx.spawn(kind, x, y, init)?;
            let request = request_in(&self.on_create, ctx, id);
            if let Some(req) = request {
                ctx.request_room(req);
            }
            Ok(id)
        }

        fn load_save(&mut self, ctx: &mut Ctx, slot: &SaveSlot) -> Result<InstId, SimError> {
            crate::save::load_into(ctx, slot)
        }
    }

    fn with_ctx<T>(
        def: &crate::def::GameDef,
        rules: &crate::rules::RunnerRules,
        w: &mut World,
        f: impl FnOnce(&mut Ctx) -> T,
    ) -> T {
        let scripts = crate::script::ScriptRuntime::default();
        let mut ctx = Ctx {
            def,
            rules,
            w,
            scripts: &scripts,
            sound_model: Some(SoundModel::Stub),
        };
        f(&mut ctx)
    }

    /// The rooms entered this tick, in order.
    fn entered(w: &World) -> Vec<RoomId> {
        w.output
            .iter()
            .filter_map(|e| match e {
                OutputEvent::Room(RoomOutput::Entered { to, .. }) => Some(*to),
                _ => None,
            })
            .collect()
    }

    /// A neutral start room, then `from`, `b` and `c`. `from` places `first`, which requests
    /// `b` in Create, and `second`, which requests `c` in Room Start.
    fn request_game() -> (crate::def::GameDef, [RoomId; 4], crate::rules::RunnerRules) {
        let mut b = GameDefBuilder::new("nested");
        let first = b.kind(KindDef::new("first", Builtin::Inert));
        let mut second = KindDef::new("second", Builtin::Inert);
        second.events.room_start = true;
        let second = b.kind(second);
        let start = b.room(RoomDef::new("start", 800, 608));
        let from = b.room(RoomDef::new("from", 800, 608));
        let to_b = b.room(RoomDef::new("b", 800, 608));
        let to_c = b.room(RoomDef::new("c", 800, 608));
        b.start_room(start);
        b.place(from, first, 0.0, 0.0).unwrap();
        b.place(from, second, 2.0, 0.0).unwrap();
        (
            b.build().unwrap(),
            [start, from, to_b, to_c],
            crate::rules::RunnerRules::default(),
        )
    }

    fn run_change(
        def: &crate::def::GameDef,
        rules: &crate::rules::RunnerRules,
        w: &mut World,
        rooms: [RoomId; 4],
        host: &mut RequestingHost,
    ) {
        let [start, from, _, _] = rooms;
        with_ctx(def, rules, w, |ctx| {
            start_game_with(
                ctx,
                &StartPoint::Room {
                    room: start,
                    difficulty: 0,
                },
                host,
            )
            .unwrap();
        });
        w.output.clear();
        with_ctx(def, rules, w, |ctx| {
            change_inner(ctx, RoomRequest::Goto(from), host).unwrap();
        });
    }

    /// `Queue`: the request from `first`'s Create and the one from `second`'s Room Start both
    /// run, in raise order.
    #[test]
    fn queued_nested_requests_run_in_raise_order() {
        let (def, rooms, mut rules) = request_game();
        rules.room.nested_request = NestedRequest::Queue;
        let [_, from, to_b, to_c] = rooms;
        let mut w = World::new(rooms[0], 1);
        let mut host = RequestingHost {
            on_create: vec![("first", RoomRequest::Goto(to_b))],
            on_room_start: vec![("second", RoomRequest::Goto(to_c))],
        };
        run_change(&def, &rules, &mut w, rooms, &mut host);
        assert_eq!(entered(&w), [from, to_b, to_c]);
    }

    /// `LastWins` (gm8): the world's one pending slot holds the last request, so only `c` runs.
    #[test]
    fn last_wins_runs_only_the_last_request() {
        let (def, rooms, rules) = request_game();
        let [_, from, _, to_c] = rooms;
        let mut w = World::new(rooms[0], 1);
        let mut host = RequestingHost {
            on_create: vec![("first", RoomRequest::Goto(rooms[2]))],
            on_room_start: vec![("second", RoomRequest::Goto(to_c))],
        };
        run_change(&def, &rules, &mut w, rooms, &mut host);
        assert_eq!(entered(&w), [from, to_c]);
    }

    /// The creation code's `instance_destroy()` has no calling instance, so the explicit context
    /// still destroys nothing (R24); the room's placed instance survives.
    #[test]
    fn creation_code_destroy_has_no_target() {
        let mut b = GameDefBuilder::new("destroy-self");
        let keep = b.kind(KindDef::new("keep", Builtin::Inert));
        let mut room = RoomDef::new("r", 800, 608);
        room.on_create = vec![RoomAction::DestroySelf];
        let room = b.room(room);
        b.start_room(room);
        b.place(room, keep, 0.0, 0.0).unwrap();
        let def = b.build().unwrap();
        let rules = crate::rules::RunnerRules::default();
        let mut w = World::new(room, 1);
        let mut host = RequestingHost::default();
        with_ctx(&def, &rules, &mut w, |ctx| {
            start_game_with(ctx, &StartPoint::Room { room, difficulty: 0 }, &mut host).unwrap();
        });
        assert_eq!(
            w.instances().iter().filter(|i| i.alive).count(),
            1,
            "no calling instance, no target (R24)"
        );
    }
}
