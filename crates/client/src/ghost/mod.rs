//! Ghosts of stored replays (m5 D9/I1, #64): the ranked PB's kid drawn white at 45%, with a
//! short trail, a name tag, an edge tag when it is in another room, and a card in the left HUD
//! column.
//!
//! The ghost is a second [`Sim`] re-simulated from a stored replay's input frames. It is drawn
//! only: its output is never drained into audio, the HUD or the recorder, and it shares the
//! live run's prepared scripts so a run start does not compile them twice. It steps on the fixed
//! clock after the live tick and catches up to `live.world().tick`; a live tick that goes
//! backwards (a quick retry) puts it back at tick 0, and past its last frame it holds.
//!
//! The sim is `!Send` (its script host is `Rc`), so it lives in a non-send resource and only
//! main-thread systems touch it. [`GhostState`] is the `Send` snapshot the draw and the card read.

mod source;

use std::collections::VecDeque;
use std::sync::Arc;

use bevy::prelude::*;
use bevy::sprite::Anchor;
use iwbtg_sim::def::{GameDef, RoomId};
use iwbtg_sim::mods::{Mod, ModSet};
use iwbtg_sim::replay::{CHECKPOINT_INTERVAL, Replay};
use iwbtg_sim::sim::Sim;
use iwbtg_sim::stripped::PlayMode;
use iwbtg_sim::world::SimStatus;

use crate::mods::RunMods;
use crate::pause::Menu;
use crate::settings::Ghost;
use crate::shell::{AppScreen, InRun, LoadedPackage, RUN_ONLY, RunSteps};
use crate::stats::Stats;
use crate::storage::Store;
use crate::view::order;
use crate::view::{Game, Prepared, RoomSize, RunStart, SimTick, Textures, place_sprite};

/// The ghost a stored replay is drawn at: white at 45% (`I1_PbGhost.dc.html`).
const GHOST_ALPHA: f32 = 0.45;
/// How many positions the short trail keeps.
const TRAIL: usize = 5;
/// The preview replay's date, so a scene's golden is stable.
const PREVIEW_DATE: u64 = 1_700_000_000;

/// The ghost's command-line flags (main.rs flattens each module's group, #530).
#[derive(clap::Args, Debug, Default)]
pub struct GhostArgs {
    /// Record a short replay of this package and draw it as the ghost, for the UI scene only.
    #[arg(long, hide = true)]
    pub ghost_preview: bool,
}

/// The ghost's place in the module list (main.rs): its hidden preview flag and its plugin.
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = GhostArgs;

    fn add(app: &mut bevy::prelude::App, args: GhostArgs, _startup: &crate::registration::Startup) {
        app.add_plugins(GhostPlugin {
            preview: args.ghost_preview,
        });
    }
}

/// The replay a scene draws instead of a stored PB (no player data is read).
#[derive(Resource, Default)]
pub(crate) struct GhostPreview(pub(crate) Option<Replay>);

pub struct GhostPlugin {
    pub(crate) preview: bool,
}

impl Plugin for GhostPlugin {
    fn build(&self, app: &mut App) {
        crate::shell::run_resource(app, |_| GhostState::default());
        crate::shell::run_resource(app, |_| Drawn::default());
        if self.preview {
            app.insert_resource(PreviewRecording);
        }
        app.add_systems(OnEnter(AppScreen::Run), open.in_set(RunSteps::Resources))
            .add_systems(FixedUpdate, step.after(crate::view::tick).in_set(SimTick))
            .add_systems(Update, draw.in_set(InRun));
    }
}

/// `--ghost-preview`: record the loaded package's short run on run start.
#[derive(Resource)]
struct PreviewRecording;

/// One room entry, with the timer's time when it happened.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Entry {
    room: RoomId,
    /// Ranked ticks plus the pause ticks counted before this tick.
    time: u64,
}

/// The gap at the last room both runs entered.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Gap {
    /// The live time minus the ghost's, in ticks. Negative when you are ahead.
    pub(crate) ticks: i64,
    pub(crate) room: RoomId,
}

/// The ghost kid's sprite and place, for one tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GhostKid {
    pub(crate) sprite: u32,
    pub(crate) frame: u32,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) xscale: f32,
    pub(crate) yscale: f32,
    pub(crate) angle: f32,
}

/// The edge tag when the ghost is in another room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EdgeTag {
    pub(crate) stage: u32,
    pub(crate) room: String,
    pub(crate) ahead: bool,
}

/// What the draw and the card read. Written once per fixed tick.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub(crate) struct GhostState {
    pub(crate) active: bool,
    /// `Your PB` or the board ghost's name.
    pub(crate) label: String,
    /// `PB` or `#1`.
    pub(crate) badge: String,
    /// The ghost run's final time (ranked ticks plus its pauses).
    pub(crate) time: u64,
    pub(crate) rate: u32,
    /// When the ghost run finished, seconds since 1970.
    pub(crate) finished_at: u64,
    pub(crate) kid: Option<GhostKid>,
    pub(crate) trail: Vec<Vec2>,
    pub(crate) edge: Option<EdgeTag>,
    pub(crate) gap: Option<Gap>,
    /// The name of the room the gap is about.
    pub(crate) gap_room: String,
    /// The last five common room changes: `-1` you are ahead, `0` a tie, `1` behind.
    pub(crate) marks: Vec<i8>,
    /// Bumped when the card's shape changes (shown/hidden, a new mark), never by the text.
    pub(crate) revision: u32,
}

/// The re-simulation behind the ghost. `!Send`: kept as a non-send resource.
struct GhostSim {
    sim: Sim,
    /// The sim at tick 0, to reset a retry without rebuilding the scripts.
    initial: Sim,
    replay: Replay,
    /// The next input frame to step.
    next: usize,
    /// Where the ghost has been, by room entry.
    entries: Vec<Entry>,
    /// Where the live run has been, by room entry.
    live_entries: Vec<Entry>,
    last_live_room: RoomId,
    trail: VecDeque<Vec2>,
    active: bool,
    state: GhostState,
}

impl GhostSim {
    fn new(sim: Sim, initial: Sim, picked: source::Picked) -> GhostSim {
        let rate = sim.def().tick_rate.max(1);
        let source::Picked {
            replay,
            who,
            finished_at,
            player,
        } = picked;
        let (label, badge) = match who {
            source::Who::Pb => (
                crate::locale::text("pause_your_pb").to_owned(),
                crate::locale::text("ghost_badge_pb").to_owned(),
            ),
            source::Who::Top => (
                player.unwrap_or_else(|| crate::locale::text("ghost_badge_top").to_owned()),
                crate::locale::text("ghost_badge_top").to_owned(),
            ),
        };
        let state = GhostState {
            active: true,
            label,
            badge,
            time: replay.trailer.ranked_time(),
            rate,
            finished_at,
            ..default()
        };
        GhostSim {
            sim,
            initial,
            replay,
            next: 0,
            entries: Vec::new(),
            live_entries: Vec::new(),
            last_live_room: RoomId(0),
            trail: VecDeque::new(),
            active: true,
            state,
        }
    }

    /// Puts the ghost back at tick 0 with the live run's start room.
    fn reset(&mut self, live: &Sim, pause_ticks: u64) {
        self.sim = self.initial.clone();
        self.next = 0;
        let room = self.sim.world().room;
        self.entries.clear();
        self.entries.push(Entry { room, time: 0 });
        self.trail.clear();
        self.live_entries.clear();
        let live_room = live.world().room;
        self.live_entries.push(Entry {
            room: live_room,
            time: live.ranked_ticks().saturating_add(pause_ticks),
        });
        self.last_live_room = live_room;
    }

    /// Steps recorded frames until the ghost reaches `live`'s tick. `pause_ticks` is the live
    /// run's pause-menu time so far.
    fn catch_up(&mut self, live: &Sim, pause_ticks: u64) -> Result<(), String> {
        if !self.active {
            return Ok(());
        }
        let live_tick = live.world().tick;
        if live_tick < self.sim.world().tick {
            // A quick retry starts the live run again at tick 0.
            self.reset(live, pause_ticks);
        }
        self.observe_live(live, pause_ticks);
        while self.sim.world().tick < live_tick {
            if self.sim.world().status != SimStatus::Running {
                break;
            }
            let Some(&frame) = self.replay.inputs.get(self.next) else {
                break;
            };
            let before = self.sim.world().room;
            self.sim.step(frame);
            self.next += 1;
            let tick = self.sim.world().tick;
            if self.sim.world().room != before {
                let time = self
                    .sim
                    .ranked_ticks()
                    .saturating_add(pause_before(&self.replay, tick));
                self.entries.push(Entry {
                    room: self.sim.world().room,
                    time,
                });
                self.trail.clear();
            }
            if let Some(pos) = self.kid_pos() {
                if self.trail.len() == TRAIL {
                    self.trail.pop_front();
                }
                self.trail.push_back(pos);
            }
            if tick > 0
                && tick.is_multiple_of(CHECKPOINT_INTERVAL)
                && let Some(&(_, want)) = self.replay.trailer.checkpoints.iter().find(|c| c.0 == tick)
            {
                let mut got = [0u8; 16];
                got.copy_from_slice(&self.sim.state_hash()[..16]);
                if got != want {
                    self.active = false;
                    self.state.active = false;
                    self.state.revision = self.state.revision.wrapping_add(1);
                    return Err(format!("checkpoint mismatch at tick {tick}"));
                }
            }
        }
        self.summarize(live);
        Ok(())
    }

    fn observe_live(&mut self, live: &Sim, pause_ticks: u64) {
        let room = live.world().room;
        if room != self.last_live_room {
            self.last_live_room = room;
            self.live_entries.push(Entry {
                room,
                time: live.ranked_ticks().saturating_add(pause_ticks),
            });
        }
    }

    fn kid_pos(&self) -> Option<Vec2> {
        let world = self.sim.world();
        let inst = world.get(world.kid(&self.sim.rules().tick)?)?;
        Some(Vec2::new(inst.m.x().get() as f32, inst.m.y().get() as f32))
    }

    fn kid(&self) -> Option<GhostKid> {
        let def = self.sim.def();
        let world = self.sim.world();
        let inst = world.get(world.kid(&self.sim.rules().tick)?)?;
        let sprite = inst.img.sprite()?;
        let sprite_def = def.sprites.get(sprite.0 as usize)?;
        Some(GhostKid {
            sprite: sprite.0,
            frame: u32::from(inst.img.subimage(sprite_def.frames).unwrap_or(0)),
            x: inst.m.x().get() as f32,
            y: inst.m.y().get() as f32,
            xscale: inst.img.xscale().get() as f32,
            yscale: inst.img.yscale().get() as f32,
            angle: inst.img.angle().get() as f32,
        })
    }

    fn edge(&self, live: &Sim) -> Option<EdgeTag> {
        let live_room = live.world().room;
        let ghost_room = self.sim.world().room;
        if live_room == ghost_room {
            return None;
        }
        let stage = u32::from(self.sim.world().timing.stages_done) + 1;
        let live_stage = u32::from(live.world().timing.stages_done) + 1;
        Some(EdgeTag {
            stage,
            room: self
                .sim
                .def()
                .room(ghost_room)
                .map_or_else(String::new, |r| r.name.clone()),
            ahead: stage > live_stage,
        })
    }

    fn summarize(&mut self, live: &Sim) {
        let same_room = live.world().room == self.sim.world().room;
        let kid = if same_room { self.kid() } else { None };
        let edge = self.edge(live);
        let gap = last_common(&self.live_entries, &self.entries);
        let marks = last_five(&self.live_entries, &self.entries);
        let changed =
            self.state.kid.is_some() != kid.is_some() || self.state.edge != edge || self.state.marks != marks;
        let revision = self.state.revision + if changed { 1 } else { 0 };
        self.state.active = self.active;
        self.state.kid = kid;
        self.state.trail = self.trail.iter().copied().collect();
        self.state.edge = edge;
        self.state.gap = gap;
        self.state.gap_room = gap
            .and_then(|g| self.sim.def().room(g.room))
            .map_or_else(String::new, |r| r.name.clone());
        self.state.marks = marks;
        self.state.revision = revision;
    }
}

/// Pause ticks the ghost's trailer counted before sim `tick`.
fn pause_before(replay: &Replay, tick: u64) -> u64 {
    replay
        .trailer
        .pauses
        .iter()
        .filter(|p| p.0 < tick)
        .fold(0u64, |sum, p| sum.saturating_add(p.1))
}

/// The gap at the most recent room the live run entered that the ghost also entered. `None`
/// before the first room change (the start room alone is not a change).
fn last_common(live: &[Entry], ghost: &[Entry]) -> Option<Gap> {
    if live.len() < 2 {
        return None;
    }
    for l in live.iter().rev() {
        if let Some(g) = ghost.iter().rev().find(|g| g.room == l.room) {
            return Some(Gap {
                ticks: l.time as i64 - g.time as i64,
                room: l.room,
            });
        }
    }
    None
}

/// The last five room changes both runs have, live ahead (`-1`), tied (`0`) or behind (`1`).
fn last_five(live: &[Entry], ghost: &[Entry]) -> Vec<i8> {
    let mut marks = Vec::new();
    for l in live {
        if let Some(g) = ghost.iter().find(|g| g.room == l.room) {
            marks.push(match (l.time as i64 - g.time as i64).signum() {
                n if n < 0 => -1,
                0 => 0,
                _ => 1,
            });
        }
    }
    let keep = marks.len().saturating_sub(5);
    marks.drain(..keep);
    marks
}

/// Opens the ghost for the run that just started, from the settings' pick (or the scene's
/// preview replay). One log line says why a selected ghost is not drawn.
fn open(world: &mut World) {
    world.remove_non_send::<GhostSim>();
    let pick = crate::settings::get().ghost;
    let preview = world.get_resource::<GhostPreview>().and_then(|p| p.0.clone());
    let recording = world.contains_resource::<PreviewRecording>();
    if pick == Ghost::Off && preview.is_none() && !recording {
        return;
    }
    let Some(start) = world
        .get_resource::<RunStart>()
        .map(|s| (Arc::clone(&s.def), s.options.clone()))
    else {
        return;
    };
    let (def, live_options) = start;
    let mods = RunMods::of(world);
    if preview.is_none()
        && !recording
        && (live_options.mode != PlayMode::Stripped
            || !matches!(&live_options.start, iwbtg_sim::room::StartPoint::NewGame { .. })
            || mods.contains(Mod::SaveStates))
    {
        return;
    }
    let Some(pkg) = world.get_resource::<LoadedPackage>() else {
        return;
    };
    let hash = pkg.pkg.gameplay_hash;
    let map = world.non_send::<Game>().sim.map_id().to_owned();
    let picked = if let Some(replay) = preview {
        source::Picked {
            replay,
            who: source::Who::Pb,
            finished_at: PREVIEW_DATE,
            player: None,
        }
    } else if recording {
        match preview_replay(&pkg.pkg.def, pkg.pkg.gameplay_hash) {
            Some(replay) => source::Picked {
                replay,
                who: source::Who::Pb,
                finished_at: PREVIEW_DATE,
                player: None,
            },
            None => return,
        }
    } else {
        let Some(store) = Store::data() else {
            return;
        };
        let Some(stats) = world.get_resource::<Stats>() else {
            return;
        };
        match source::pick(pick, &stats.book, &store, &def, hash, &map, mods) {
            Ok(Some(picked)) => picked,
            Ok(None) => {
                if pick == Ghost::Top {
                    eprintln!("ghost: board #1 is not cached yet");
                }
                return;
            }
            Err(why) => {
                eprintln!("ghost: {why}");
                return;
            }
        }
    };
    let options = match crate::viewer::replay_options(&picked.replay, &def) {
        Ok(options) => options,
        Err(why) => {
            eprintln!("ghost: {why}");
            return;
        }
    };
    // The run's prepared scripts, so the ghost does not compile them again.
    let sim = {
        let prepared = &world.non_send::<Prepared>().0;
        Sim::new_or_halted_prepared(Arc::clone(&def), options, prepared)
    };
    let sim = match sim {
        Ok(sim) if sim.world().status == SimStatus::Running => sim,
        Ok(_) => {
            eprintln!("ghost: the ghost did not start");
            return;
        }
        Err(why) => {
            eprintln!("ghost: the ghost did not start: {why}");
            return;
        }
    };
    let initial = sim.clone();
    let mut ghost = GhostSim::new(sim, initial, picked);
    let pause = pause_ticks(world);
    ghost.reset(&world.non_send::<Game>().sim, pause);
    world.insert_non_send(ghost);
}

/// The live run's pause ticks, or 0 when the pause menu is not there.
fn pause_ticks(world: &World) -> u64 {
    world.get_resource::<Menu>().map_or(0, Menu::paused_ticks)
}

/// A short ranked run for `--ghost-preview`: the live run's pattern (right held, a jump every
/// 40 ticks) with 40 ticks standing still, so the live reaches the warp first and the card has a
/// signed gap while both still clear.
fn preview_replay(def: &Arc<GameDef>, hash: [u8; 32]) -> Option<Replay> {
    use iwbtg_sim::replay::{Header, MAGIC, REPLAY_FORMAT, StartMode, Trailer};
    let options = iwbtg_sim::sim::SimOptions {
        start: iwbtg_sim::room::StartPoint::NewGame { difficulty: 0 },
        seed: 0,
        sound_model: None,
        mode: PlayMode::Stripped,
        map: None,
    };
    let mut sim = Sim::new(Arc::clone(def), options).ok()?;
    let mut inputs = Vec::new();
    let mut checkpoints = Vec::new();
    for t in 0..4000u64 {
        let frame = if (20..60).contains(&t) {
            iwbtg_sim::input::InputFrame::EMPTY
        } else {
            live_frame(t)
        };
        let step = sim.step(frame);
        inputs.push(frame);
        if step.tick > 0
            && step.tick.is_multiple_of(CHECKPOINT_INTERVAL)
            && checkpoints.last().map(|c: &(u64, [u8; 16])| c.0) != Some(step.tick)
        {
            let mut checkpoint = [0u8; 16];
            checkpoint.copy_from_slice(&sim.state_hash()[..16]);
            checkpoints.push((step.tick, checkpoint));
        }
        if step.status != SimStatus::Running {
            break;
        }
    }
    Some(Replay {
        header: Header {
            magic: MAGIC,
            replay_format: REPLAY_FORMAT,
            sim_version: iwbtg_sim::SIM_VERSION,
            package_id: def.id.clone(),
            gameplay_hash: hash,
            engine_rev: def.engine_rev,
            rng_seed: 0,
            start_mode: StartMode::NewGame,
            play_mode: PlayMode::Stripped,
            map: sim.map_id().to_owned(),
            mods: ModSet::NONE,
            client_build_id: "test".to_owned(),
        },
        trailer: Trailer {
            total_ticks: inputs.len() as u64,
            splits: Vec::new(),
            ranked_ticks: sim.ranked_ticks(),
            pauses: Vec::new(),
            checkpoints,
            final_hash: sim.state_hash(),
        },
        inputs,
    })
}

/// The live run's input for tick `t`: right held and a jump pressed every tick, so the fixture's
/// block and spike never stop it from reaching the warp.
fn live_frame(_t: u64) -> iwbtg_sim::input::InputFrame {
    use iwbtg_sim::input::{Action, InputFrame};
    InputFrame {
        held: Action::Right.bit() | Action::Jump.bit(),
        pressed: Action::Jump.bit(),
        ..InputFrame::EMPTY
    }
}

/// One fixed tick: step the ghost after the live tick and publish its snapshot.
fn step(
    live: NonSend<Game>,
    ghost: Option<NonSendMut<GhostSim>>,
    mut state: ResMut<GhostState>,
    menu: Option<Res<Menu>>,
) {
    let Some(mut ghost) = ghost else {
        return;
    };
    let pause = menu.as_deref().map_or(0, Menu::paused_ticks);
    if let Err(why) = ghost.catch_up(&live.sim, pause) {
        eprintln!("ghost: hidden: {why}");
        ghost.active = false;
        ghost.state.active = false;
    }
    *state = ghost.state.clone();
}

/// The entities the ghost owns this run.
#[derive(Resource, Default)]
struct Drawn {
    kid: Option<Entity>,
    trail: Vec<Entity>,
    tag: Option<Entity>,
    edge: Option<Entity>,
}

#[derive(Component)]
struct GhostSprite;
#[derive(Component)]
struct GhostTrail;
#[derive(Component)]
struct GhostTag;
#[derive(Component)]
struct GhostEdge;

/// A drawable entity: a sprite or a text.
type Show<'a> = (
    &'a mut Transform,
    Option<&'a mut Sprite>,
    Option<&'a mut Text2d>,
    &'a mut Visibility,
);

/// Draws the ghost's kid, trail, name tag and edge tag from [`GhostState`]. Sprites are spawned
/// once and reused; the next tick replaces their image and place.
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system: one value per resource it reads"
)]
fn draw(
    state: Res<GhostState>,
    live: NonSend<Game>,
    textures: Option<Res<Textures>>,
    room: Res<RoomSize>,
    ladder: Option<Res<order::Ladder>>,
    mut drawn: ResMut<Drawn>,
    mut commands: Commands,
    mut shown: Query<Show<'static>>,
) {
    let room_size = room.0;
    if !state.active {
        hide_all(&mut drawn, &mut shown, &mut commands);
        return;
    }
    let z = ghost_z(&live, ladder.as_deref());
    match state.kid {
        Some(kid) => {
            show_kid(
                &mut drawn,
                &mut shown,
                &mut commands,
                textures.as_deref(),
                &live.sim.def().sprites,
                kid,
                z,
                room_size,
            );
            show_tag(
                &mut drawn,
                &mut shown,
                &mut commands,
                &state.label,
                kid,
                z,
                room_size,
            );
            hide_edge(&mut drawn, &mut shown, &mut commands);
        }
        None => {
            hide_kid(&mut drawn, &mut shown, &mut commands);
            if let Some(edge) = &state.edge {
                let text = crate::locale::format(
                    "ghost_edge_tag",
                    &[
                        ("stage", &edge.stage),
                        ("room", &edge.room),
                        (
                            "side",
                            &crate::locale::text(if edge.ahead {
                                "ghost_side_ahead"
                            } else {
                                "ghost_side_behind"
                            }),
                        ),
                    ],
                );
                show_edge(&mut drawn, &mut shown, &mut commands, text, room_size);
            } else {
                hide_edge(&mut drawn, &mut shown, &mut commands);
            }
        }
    }
    let trail: &[Vec2] = if state.kid.is_some() { &state.trail } else { &[] };
    show_trail(&mut drawn, &mut shown, &mut commands, trail, z, room_size);
}

/// The ghost's z in the world band: the live kid's depth rung, just behind it.
fn ghost_z(live: &Game, ladder: Option<&order::Ladder>) -> f32 {
    let fallback = order::WORLD_Z.0 + (order::WORLD_Z.1 - order::WORLD_Z.0) * 0.5;
    let Some(ladder) = ladder else {
        return fallback;
    };
    let world = live.sim.world();
    let Some(kid) = world.kid(&live.sim.rules().tick) else {
        return fallback;
    };
    let Some(inst) = world.get(kid) else {
        return fallback;
    };
    ladder
        .z_in_order(&[inst.depth.get()])
        .first()
        .map_or(fallback, |z| z - 0.001)
}

#[allow(
    clippy::too_many_arguments,
    reason = "one value per sprite resource and per slot"
)]
fn show_kid(
    drawn: &mut Drawn,
    shown: &mut Query<Show<'static>>,
    commands: &mut Commands,
    textures: Option<&Textures>,
    sprites: &[iwbtg_sim::def::SpriteDef],
    kid: GhostKid,
    z: f32,
    room: Vec2,
) {
    let Some(textures) = textures else { return };
    let Some(sprite_def) = sprites.get(kid.sprite as usize) else {
        return;
    };
    let Some(Some((handle, strip))) = textures.0.get(kid.sprite as usize) else {
        return;
    };
    let (rect, transform) = place_sprite(
        sprite_def,
        kid.frame,
        strip.as_vec2(),
        Vec2::new(kid.x, kid.y),
        Vec2::new(kid.xscale, kid.yscale),
        kid.angle,
        z,
        room,
    );
    let color = Color::srgba(1.0, 1.0, 1.0, GHOST_ALPHA);
    if let Some(entity) = drawn.kid
        && let Ok((mut t, sprite, _, mut vis)) = shown.get_mut(entity)
    {
        if let Some(mut sprite) = sprite {
            sprite.image = handle.clone();
            sprite.rect = Some(rect);
            sprite.color = color;
        }
        *t = transform;
        *vis = Visibility::Inherited;
        return;
    }
    let entity = commands
        .spawn((
            Sprite {
                image: handle.clone(),
                rect: Some(rect),
                color,
                ..default()
            },
            transform,
            Visibility::Inherited,
            GhostSprite,
            RUN_ONLY,
        ))
        .id();
    drawn.kid = Some(entity);
}

fn hide_kid(drawn: &mut Drawn, shown: &mut Query<Show<'static>>, commands: &mut Commands) {
    if let Some(entity) = drawn.kid.take() {
        let _ = shown.get_mut(entity);
        commands.entity(entity).despawn();
    }
    if let Some(entity) = drawn.tag.take() {
        commands.entity(entity).despawn();
    }
}

#[allow(clippy::too_many_arguments, reason = "a drawable's state and its place")]
fn show_tag(
    drawn: &mut Drawn,
    shown: &mut Query<Show<'static>>,
    commands: &mut Commands,
    label: &str,
    kid: GhostKid,
    z: f32,
    room: Vec2,
) {
    let at = room_to_world(room, kid.x, kid.y - 26.0);
    if let Some(entity) = drawn.tag
        && let Ok((mut t, _, text, mut vis)) = shown.get_mut(entity)
    {
        if let Some(mut text) = text
            && text.0 != label
        {
            text.0 = label.to_owned();
        }
        t.translation = Vec3::new(at.x, at.y, z + 0.05);
        *vis = Visibility::Inherited;
        return;
    }
    let entity = commands
        .spawn((
            Text2d::new(label.to_owned()),
            TextFont {
                font_size: bevy::text::FontSize::Px(13.0),
                ..default()
            },
            TextColor(Color::srgba(1.0, 1.0, 1.0, 0.9)),
            Anchor::BOTTOM_CENTER,
            Transform::from_xyz(at.x, at.y, z + 0.05),
            Visibility::Inherited,
            GhostTag,
            RUN_ONLY,
        ))
        .id();
    drawn.tag = Some(entity);
}

fn show_edge(
    drawn: &mut Drawn,
    shown: &mut Query<Show<'static>>,
    commands: &mut Commands,
    text: String,
    room: Vec2,
) {
    let at = Vec3::new(room.x / 2.0 - 16.0, 0.0, order::Hud::Countdown.z());
    if let Some(entity) = drawn.edge
        && let Ok((mut t, _, label, mut vis)) = shown.get_mut(entity)
    {
        if let Some(mut label) = label
            && label.0 != text
        {
            label.0 = text.clone();
        }
        t.translation = at;
        *vis = Visibility::Inherited;
        return;
    }
    let entity = commands
        .spawn((
            Text2d::new(text.clone()),
            TextFont {
                font_size: bevy::text::FontSize::Px(16.0),
                ..default()
            },
            TextColor(Color::srgba(1.0, 1.0, 1.0, 0.9)),
            Anchor::CENTER_RIGHT,
            Transform::from_translation(at),
            Visibility::Inherited,
            GhostEdge,
            RUN_ONLY,
        ))
        .id();
    drawn.edge = Some(entity);
}

fn hide_edge(drawn: &mut Drawn, shown: &mut Query<Show<'static>>, commands: &mut Commands) {
    if let Some(entity) = drawn.edge.take() {
        let _ = shown.get_mut(entity);
        commands.entity(entity).despawn();
    }
}

fn show_trail(
    drawn: &mut Drawn,
    shown: &mut Query<Show<'static>>,
    commands: &mut Commands,
    trail: &[Vec2],
    z: f32,
    room: Vec2,
) {
    for (i, &pos) in trail.iter().enumerate() {
        let at = room_to_world(room, pos.x, pos.y);
        let alpha = 0.08 + 0.05 * (i as f32 + 1.0);
        let color = Color::srgba(1.0, 1.0, 1.0, alpha);
        let transform = Transform::from_xyz(at.x, at.y, z - 0.02 - i as f32 * 0.001);
        if let Some(entity) = drawn.trail.get(i).copied()
            && let Ok((mut t, sprite, _, mut vis)) = shown.get_mut(entity)
        {
            if let Some(mut sprite) = sprite {
                sprite.color = color;
            }
            *t = transform;
            *vis = Visibility::Inherited;
            continue;
        }
        let entity = commands
            .spawn((
                Sprite::from_color(color, Vec2::splat(6.0)),
                transform,
                Visibility::Inherited,
                GhostTrail,
                RUN_ONLY,
            ))
            .id();
        if let Some(slot) = drawn.trail.get_mut(i) {
            *slot = entity;
        } else {
            drawn.trail.push(entity);
        }
    }
    while drawn.trail.len() > trail.len() {
        if let Some(entity) = drawn.trail.pop() {
            commands.entity(entity).despawn();
        }
    }
}

fn hide_all(drawn: &mut Drawn, shown: &mut Query<Show<'static>>, commands: &mut Commands) {
    hide_kid(drawn, shown, commands);
    hide_edge(drawn, shown, commands);
    for entity in drawn.trail.drain(..) {
        commands.entity(entity).despawn();
    }
}

/// Room position (GM: y down from the corner) to the room-centred, y-up space the game camera
/// sees.
fn room_to_world(room: Vec2, x: f32, y: f32) -> Vec2 {
    Vec2::new(x - room.x / 2.0, room.y / 2.0 - y)
}

/// Steps the ghost to the live tick and publishes the snapshot without a fixed tick. The UI
/// scene uses it to reach the warp in one builder.
#[cfg(test)]
pub(crate) fn advance_for_test(world: &mut World) {
    let live = world.non_send::<Game>().sim.clone();
    let pause = pause_ticks(world);
    let mut state = world.resource::<GhostState>().clone();
    if let Some(mut ghost) = world.get_non_send_mut::<GhostSim>() {
        if ghost.catch_up(&live, pause).is_err() {
            ghost.active = false;
            ghost.state.active = false;
        }
        state = ghost.state.clone();
    }
    *world.resource_mut::<GhostState>() = state;
}

/// Builds the `--ghost-preview` replay from the loaded package for the `hud.ghost` scene, with
/// no store and no player data.
#[cfg(test)]
pub(crate) fn preview_for_tests(world: &mut World) {
    let Some((def, hash)) = world
        .get_resource::<LoadedPackage>()
        .map(|pkg| (Arc::clone(&pkg.pkg.def), pkg.pkg.gameplay_hash))
    else {
        return;
    };
    if let Some(replay) = preview_replay(&def, hash) {
        world.insert_resource(GhostPreview(Some(replay)));
    }
}

/// Steps the live run with the preview's own input until the ghost has entered the same warp
/// room, observing each tick so both runs' room-entry times are the ones their timers showed.
#[cfg(test)]
pub(crate) fn drive_live_into_warp(world: &mut World) {
    let start = world.non_send::<Game>().sim.world().room;
    for t in 0..4000u64 {
        let live = {
            let mut game = world.non_send_mut::<Game>();
            if game.sim.world().status != SimStatus::Running {
                break;
            }
            game.sim.step(live_frame(t));
            game.sim.clone()
        };
        let pause = pause_ticks(world);
        let mut both_entered = false;
        if let Some(mut ghost) = world.get_non_send_mut::<GhostSim>() {
            let _ = ghost.catch_up(&live, pause);
            both_entered = live.world().room != start
                && live.world().room == ghost.sim.world().room
                && ghost.entries.iter().any(|e| e.room == live.world().room);
        }
        if both_entered {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use iwbtg_sim::input::{Action, InputFrame};
    use iwbtg_sim::mods::ModSet;
    use iwbtg_sim::replay::{Header, MAGIC, REPLAY_FORMAT, StartMode, Trailer};
    use iwbtg_sim::room::StartPoint;
    use iwbtg_sim::sim::SimOptions;

    use super::*;
    use crate::stats::{Book, Run, board_key, map_key};

    fn demo() -> crate::package::Package {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/input.pkg");
        crate::package::open(&dir, false).unwrap()
    }

    fn options() -> SimOptions {
        SimOptions {
            start: StartPoint::NewGame { difficulty: 0 },
            seed: 7,
            sound_model: None,
            mode: PlayMode::Stripped,
            map: None,
        }
    }

    /// A ranked run recorded the way `replays.rs` records one: 600 ticks, right held with a jump
    /// every 40.
    fn recorded(pkg: &crate::package::Package) -> Replay {
        let mut sim = Sim::new(Arc::clone(&pkg.def), options()).unwrap();
        let mut inputs = Vec::new();
        let mut checkpoints = Vec::new();
        for t in 0..600u64 {
            let jump = t % 40 == 5;
            let frame = InputFrame {
                held: Action::Right.bit() | if jump { Action::Jump.bit() } else { 0 },
                pressed: if jump { Action::Jump.bit() } else { 0 },
                released: if t % 40 == 6 { Action::Jump.bit() } else { 0 },
                ..InputFrame::EMPTY
            };
            let step = sim.step(frame);
            inputs.push(frame);
            if step.tick > 0
                && step.tick.is_multiple_of(CHECKPOINT_INTERVAL)
                && checkpoints.last().map(|c: &(u64, [u8; 16])| c.0) != Some(step.tick)
            {
                let mut checkpoint = [0u8; 16];
                checkpoint.copy_from_slice(&sim.state_hash()[..16]);
                checkpoints.push((step.tick, checkpoint));
            }
        }
        Replay {
            header: Header {
                magic: MAGIC,
                replay_format: REPLAY_FORMAT,
                sim_version: iwbtg_sim::SIM_VERSION,
                package_id: pkg.def.id.clone(),
                gameplay_hash: pkg.gameplay_hash,
                engine_rev: pkg.def.engine_rev,
                rng_seed: 7,
                start_mode: StartMode::NewGame,
                play_mode: PlayMode::Stripped,
                map: sim.map_id().to_owned(),
                mods: ModSet::NONE,
                client_build_id: "test".to_owned(),
            },
            trailer: Trailer {
                total_ticks: inputs.len() as u64,
                splits: Vec::new(),
                ranked_ticks: sim.ranked_ticks(),
                pauses: Vec::new(),
                checkpoints,
                final_hash: sim.state_hash(),
            },
            inputs,
        }
    }

    fn ghost(pkg: &crate::package::Package, replay: Replay) -> GhostSim {
        let options = crate::viewer::replay_options(&replay, &pkg.def).unwrap();
        let sim = Sim::new(Arc::clone(&pkg.def), options).unwrap();
        let initial = sim.clone();
        let picked = source::Picked {
            replay,
            who: source::Who::Pb,
            finished_at: 0,
            player: None,
        };
        GhostSim::new(sim, initial, picked)
    }

    /// The ghost from tick 0 reaches the replay's recorded final hash.
    #[test]
    fn a_ghost_reaches_the_recorded_hash() {
        let pkg = demo();
        let replay = recorded(&pkg);
        let mut ghost = ghost(&pkg, replay.clone());
        // A live sim at tick 0 does nothing; step the ghost frame by frame to the end.
        let mut expected = Sim::new(Arc::clone(&pkg.def), options()).unwrap();
        for &frame in &replay.inputs {
            ghost.sim.step(frame);
            expected.step(frame);
        }
        assert_eq!(ghost.sim.state_hash(), replay.trailer.final_hash);
        assert_eq!(ghost.sim.state_hash(), expected.state_hash());
    }

    /// Catching up after a skip of several ticks lands on the same state as one tick at a time.
    #[test]
    fn catching_up_after_a_skip_matches_stepping_one_tick_at_a_time() {
        let pkg = demo();
        let replay = recorded(&pkg);
        let mut one = ghost(&pkg, replay.clone());
        let mut many = ghost(&pkg, replay.clone());
        let mut live = Sim::new(Arc::clone(&pkg.def), options()).unwrap();
        for (i, &frame) in replay.inputs.iter().take(200).enumerate() {
            one.sim.step(frame);
            live.step(frame);
            if i % 20 == 19 {
                many.catch_up(&live, 0).unwrap();
            }
        }
        assert_eq!(one.sim.state_hash(), many.sim.state_hash());
    }

    /// A live tick that goes backwards puts the ghost back at tick 0.
    #[test]
    fn a_backward_live_tick_resets_the_ghost() {
        let pkg = demo();
        let replay = recorded(&pkg);
        let mut ghost = ghost(&pkg, replay.clone());
        let mut live = Sim::new(Arc::clone(&pkg.def), options()).unwrap();
        for &frame in replay.inputs.iter().take(120) {
            live.step(frame);
        }
        ghost.catch_up(&live, 0).unwrap();
        assert_eq!(ghost.sim.world().tick, 120);
        let restarted = Sim::new(Arc::clone(&pkg.def), options()).unwrap();
        ghost.catch_up(&restarted, 0).unwrap();
        assert_eq!(ghost.sim.world().tick, 0);
        assert_eq!(ghost.next, 0);
    }

    /// Stepping a ghost never touches the live sim's hash.
    #[test]
    fn the_live_run_is_unchanged_by_a_ghost() {
        let pkg = demo();
        let replay = recorded(&pkg);
        let mut ghost = ghost(&pkg, replay.clone());
        let mut live = Sim::new(Arc::clone(&pkg.def), options()).unwrap();
        let mut alone = Sim::new(Arc::clone(&pkg.def), options()).unwrap();
        for &frame in replay.inputs.iter().take(600) {
            live.step(frame);
            alone.step(frame);
            ghost.catch_up(&live, 0).unwrap();
        }
        assert_eq!(live.state_hash(), alone.state_hash());
    }

    fn book_with(pkg: &crate::package::Package, name: &str) -> Book {
        let mut book = Book::default();
        let map = map_key(&pkg.def.id, "main");
        let entry = book.map_mut(&map, &pkg.def.id, pkg.def.tick_rate);
        entry.boards.entry(board_key(true, "NM")).or_default().add(Run {
            ticks: 600,
            deaths: 0,
            splits: Vec::new(),
            segment_deaths: Vec::new(),
            finished_at: 1_700_000_000,
            replay: Some(name.to_owned()),
            death_log: Default::default(),
        });
        book
    }

    fn temp_store(tag: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("iwbtg-ghost-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Store::at(dir)
    }

    #[test]
    fn the_pb_replay_resolves_and_a_missing_one_does_not() {
        let pkg = demo();
        let replay = recorded(&pkg);
        let store = temp_store("pb");
        let name = "replays/demo/pb.iwbr";
        store.write(name, &replay.encode().unwrap()).unwrap();
        let book = book_with(&pkg, name);
        let picked = source::pb(&book, &store, &pkg.def, pkg.gameplay_hash, "main", ModSet::NONE)
            .expect("the PB replay resolves");
        assert_eq!(picked.who, source::Who::Pb);
        assert_eq!(picked.replay.trailer.final_hash, replay.trailer.final_hash);

        let empty = Book::default();
        assert!(source::pb(&empty, &store, &pkg.def, pkg.gameplay_hash, "main", ModSet::NONE).is_err());
        let no_replay = book_with(&pkg, "replays/demo/gone.iwbr");
        assert!(
            source::pb(
                &no_replay,
                &store,
                &pkg.def,
                pkg.gameplay_hash,
                "main",
                ModSet::NONE
            )
            .is_err()
        );
    }

    #[test]
    fn another_package_or_build_is_refused() {
        let pkg = demo();
        let replay = recorded(&pkg);
        let store = temp_store("refuse");
        let name = "replays/demo/pb.iwbr";
        store.write(name, &replay.encode().unwrap()).unwrap();
        let book = book_with(&pkg, name);
        let mut wrong_hash = pkg.gameplay_hash;
        wrong_hash[0] ^= 0xff;
        assert!(source::pb(&book, &store, &pkg.def, wrong_hash, "main", ModSet::NONE).is_err());
        let mut other = (*pkg.def).clone();
        other.id = "another".to_owned();
        assert!(source::pb(&book, &store, &other, pkg.gameplay_hash, "main", ModSet::NONE).is_err());
    }

    #[test]
    fn the_gap_is_negative_when_you_are_ahead_and_keeps_the_last_five() {
        let live = vec![
            Entry {
                room: RoomId(0),
                time: 0,
            },
            Entry {
                room: RoomId(1),
                time: 100,
            },
            Entry {
                room: RoomId(2),
                time: 200,
            },
        ];
        let ghost = vec![
            Entry {
                room: RoomId(0),
                time: 0,
            },
            Entry {
                room: RoomId(1),
                time: 120,
            },
            Entry {
                room: RoomId(2),
                time: 180,
            },
        ];
        let gap = last_common(&live, &ghost).unwrap();
        assert_eq!(gap.ticks, 20, "you entered room 2 later");
        assert_eq!(last_five(&live, &ghost), vec![0, -1, 1]);
    }

    #[test]
    fn the_preview_input_reaches_the_goal_room() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clear.pkg");
        let pkg = crate::package::open(&dir, false).unwrap();
        let options = SimOptions {
            start: StartPoint::NewGame { difficulty: 0 },
            seed: 0,
            sound_model: None,
            mode: PlayMode::Stripped,
            map: None,
        };
        let mut sim = Sim::new(Arc::clone(&pkg.def), options).unwrap();
        let start = sim.world().room;
        let mut reached = false;
        for t in 0..4000u64 {
            if sim.world().status != SimStatus::Running {
                break;
            }
            sim.step(live_frame(t));
            if sim.world().room != start {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "stuck in room {} at tick {} status {:?}",
            sim.world().room.0,
            sim.world().tick,
            sim.world().status
        );
    }

    #[test]
    fn the_cache_name_is_per_board() {
        let pkg = demo();
        assert_eq!(
            source::cache_name(&pkg.def, "main", ModSet::NONE),
            "online/ghosts/demo/main/NM.iwbr"
        );
        assert!(source::cache_name(&pkg.def, "main", ModSet::parse("SD").unwrap()).ends_with("/SD.iwbr"));
    }
}
