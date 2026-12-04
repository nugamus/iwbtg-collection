//! The window: a camera on the room and one Bevy sprite per visible sim instance.

use crate::time::{Duration, Instant};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use bevy::app::RunFixedMainLoopSystems;
use bevy::asset::RenderAssetUsages;
use bevy::camera::ScalingMode;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use iwbtg_sim::script::PreparedScripts;
use iwbtg_sim::sim::{Sim, SimOptions};
use iwbtg_sim::world::{InstId, SimStatus};

mod hud;
pub(crate) mod order;
pub(crate) mod output;
pub(crate) mod transition;

use crate::bindings::PadInput;
use crate::input::{Collector, PadReader, key_code};
use crate::package::{Package, SpriteImage};
use crate::shell::{AppScreen, InRun, RUN_ONLY, RunSteps};

/// The running game. Not `Send` (the script host shares state by `Rc`), so it is a non-send
/// resource and only main-thread systems touch it.
pub(crate) struct Game {
    pub(crate) sim: Sim,
}

/// The package's compiled scripts, prepared once at run start and reused by a quick retry
/// (#1093B). `PreparedScripts` is `!Send` (its Rhai ASTs are `Rc`), so it lives beside `Game` as
/// a non-send resource, never in the `Send + Sync` `RunStart`.
pub(crate) struct Prepared(pub(crate) PreparedScripts);

/// How the run started, so a retry can start it again the same way.
#[derive(Resource)]
pub(crate) struct RunStart {
    pub(crate) def: Arc<iwbtg_sim::def::GameDef>,
    pub(crate) options: SimOptions,
    /// Every run draws a new random seed (`replays::fresh_seed`).
    pub(crate) fresh_seed: bool,
}

/// The Bevy image of each sprite strip, by `SpriteId`, with the strip size. It starts as `None`s
/// and [`upload_textures`] fills it a bounded chunk a frame, so a large package never stalls a
/// frame on its GPU upload; systems that draw skip a sprite until its entry is `Some`.
#[derive(Resource)]
pub(crate) struct Textures(pub(crate) Vec<Option<(Handle<Image>, UVec2)>>);

/// The package's decoded sprite strips, from the staged preparation (`shell::stage`) or the
/// synchronous start (`shell::prepare`). [`setup`] takes them and queues the GPU upload.
#[derive(Resource)]
pub(crate) struct RunSprites(pub(crate) Vec<Option<SpriteImage>>);

/// Sprite strips waiting to become Bevy images, uploaded a bounded chunk a frame
/// ([`upload_textures`]).
#[derive(Resource)]
pub(crate) struct SpriteQueue {
    sprites: Vec<Option<SpriteImage>>,
    /// The first strip not uploaded yet.
    next: usize,
    /// The startup measurement's counters (#1489); `None` unless the page asked (`?measure`).
    profile: Option<UploadProfile>,
}

/// How long [`upload_textures`] spent building images and how many frames it spanned (#1489).
struct UploadProfile {
    started: crate::time::Instant,
    /// CPU time inside `upload_textures` (image construction and `Assets<Image>` insertions).
    cpu: crate::time::Duration,
    frames: u32,
}

/// The most sprite bytes [`upload_textures`] uploads in one frame (one sprite can exceed it).
const UPLOAD_BUDGET_BYTES: usize = 8 << 20;

/// Which Bevy entity draws which instance, with the frame (`stamp`) it was last seen in.
///
/// `sync_instances` stamps every instance it draws and then removes the entries a frame did not
/// see: one map, one lookup and no per-frame scratch map (#1524).
#[derive(Resource, Default)]
struct Drawn {
    sprites: HashMap<InstId, (Entity, u64)>,
    /// The black rectangles of the GAMEOVERs that fade them in.
    overlays: HashMap<InstId, (Entity, u64)>,
    stamp: u64,
}

/// The size in pixels of the room the sim is in (kept in step with the sim's room).
#[derive(Resource)]
pub(crate) struct RoomSize(pub(crate) Vec2);

/// The visible instances of each room the run entered, as they were after the room's first tick
/// (#757), by package room id. The results heatmap draws its room picture from this, so
/// instances that room creation code or an object's Create/Room Start spawned are in it. The
/// first entry wins; a room the run never entered has no entry.
#[derive(Resource, Default)]
pub(crate) struct RoomStills {
    rooms: BTreeMap<String, Vec<Still>>,
    /// The room recorded last, so each room is recorded once.
    at: Option<iwbtg_sim::def::RoomId>,
}

/// One instance to draw in a room picture: its sprite, frame and draw values. A room-file
/// placement and a recorded instance share this.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Still {
    pub(crate) sprite: iwbtg_sim::def::SpriteId,
    pub(crate) frame: u32,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) xscale: f32,
    pub(crate) yscale: f32,
    pub(crate) angle: f32,
    pub(crate) alpha: f32,
    pub(crate) depth: f64,
}

impl RoomStills {
    /// Records the sim's room after a tick when the run has just entered it: the instances the
    /// sim draws, with their current frame, position and depth. The kid is left out (the heatmap
    /// is about the room, and its dots already say where the player died).
    pub(crate) fn record(&mut self, sim: &Sim) {
        let world = sim.world();
        if self.at == Some(world.room) {
            return;
        }
        let def = sim.def();
        let Some(room) = def.room(world.room) else {
            return;
        };
        self.at = Some(world.room);
        let kid = def.engine_kind(iwbtg_sim::def::EngineKind::Kid);
        let stills =
            iwbtg_sim::events::draw_order(world, |i| i.img.sprite().is_some() && Some(i.kind) != kid)
                .into_iter()
                .filter_map(|id| {
                    let inst = world.get(id)?;
                    let sprite = inst.img.sprite()?;
                    let frames = def.sprite(sprite)?.frames;
                    Some(Still {
                        sprite,
                        frame: u32::from(inst.img.subimage(frames).unwrap_or(0)),
                        x: inst.m.x().get() as f32,
                        y: inst.m.y().get() as f32,
                        xscale: inst.img.xscale().get() as f32,
                        yscale: inst.img.yscale().get() as f32,
                        angle: inst.img.angle().get() as f32,
                        alpha: inst.img.alpha().get() as f32,
                        depth: inst.depth.get(),
                    })
                })
                .collect();
        self.rooms.entry(room.name.clone()).or_insert(stills);
    }

    /// The still recorded for the room named `room`, if the run entered it.
    pub(crate) fn get(&self, room: &str) -> Option<&[Still]> {
        self.rooms.get(room).map(Vec::as_slice)
    }
}

/// What the screen shows of the room: view 0's rectangle in room pixels (GM coordinates, y down)
/// and its angle in degrees, or the whole room when the room has no enabled, visible view 0.
/// `w` and `h` are the size the game is scaled to fit in the window.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub(crate) struct ViewRect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
    pub(crate) angle: f32,
}

impl ViewRect {
    /// The whole room.
    pub(crate) fn whole(room: Vec2) -> ViewRect {
        ViewRect {
            x: 0.0,
            y: 0.0,
            w: room.x,
            h: room.y,
            angle: 0.0,
        }
    }

    /// The view's centre in the room-centred, y-up world the sprites are placed in.
    fn centre(&self, room: Vec2) -> Vec2 {
        Vec2::new(
            self.x + self.w / 2.0 - room.x / 2.0,
            room.y / 2.0 - (self.y + self.h / 2.0),
        )
    }
}

/// Whether an instance is a screen flash: a 1×1 sprite drawn at `at` (room position, GM y down)
/// and scaled to cover the whole `view`. The ports draw a flash that way; a larger sprite (a
/// backdrop, a fade) is not one, so `[accessibility] flashes` off hides only the flash (#106).
fn is_screen_flash(view: ViewRect, at: Vec2, size: Vec2, scale: Vec2) -> bool {
    if size != Vec2::ONE {
        return false;
    }
    let (w, h) = (scale.x.abs(), scale.y.abs());
    at.x <= view.x && at.y <= view.y && at.x + w >= view.x + view.w && at.y + h >= view.y + view.h
}

/// The fixed-clock systems that advance the sim (the tick and the clock retune). Other modules
/// gate them with a run condition, as Sudden Death does when the run is over (mods.rs).
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct SimTick;

/// The system that places the instances' sprites. The room art fills `order::Ladder` before it.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct DrawInstances;

/// How fast the fixed clock runs against the rate the game asks for: 1 normally, less under Slow
/// motion (practice.rs). It changes only how often a tick runs, never what a tick computes, so
/// it is not in the replay. Sounds play at the same factor (audio.rs) to stay on the tick clock.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub(crate) struct ClockSpeed(pub f64);

impl Default for ClockSpeed {
    fn default() -> ClockSpeed {
        ClockSpeed(1.0)
    }
}

/// Marks the camera that draws the game.
#[derive(Component)]
pub(crate) struct GameCamera;

/// How many frames per second the window draws at most. The sim ticks at the game's rate
/// whatever this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameCap {
    /// In step with the display's refresh (vsync).
    Display,
    /// At most this many frames per second.
    Fps(u32),
    /// No limit.
    Unlimited,
}

impl FrameCap {
    /// The cap a `[display] frame_limit` setting asks for (#1664).
    pub fn from_setting(limit: crate::settings::FrameLimit) -> FrameCap {
        match limit {
            crate::settings::FrameLimit::Display => FrameCap::Display,
            crate::settings::FrameLimit::Fps(n) => FrameCap::Fps(n),
            crate::settings::FrameLimit::Unlimited => FrameCap::Unlimited,
        }
    }

    /// The window's present mode for this cap: vsync only for `Display`; the others pace
    /// themselves ([`limit_frames`]).
    pub fn present_mode(self) -> bevy::window::PresentMode {
        match self {
            FrameCap::Display => bevy::window::PresentMode::AutoVsync,
            FrameCap::Fps(_) | FrameCap::Unlimited => bevy::window::PresentMode::AutoNoVsync,
        }
    }
}

impl Default for FrameCap {
    /// The browser build's frame cap, the value clap gives when `--fps` is absent.
    fn default() -> FrameCap {
        FrameCap::Fps(60)
    }
}

impl std::str::FromStr for FrameCap {
    type Err = String;

    fn from_str(s: &str) -> Result<FrameCap, String> {
        if s.eq_ignore_ascii_case("unlimited") {
            return Ok(FrameCap::Unlimited);
        }
        if s.eq_ignore_ascii_case("display") || s.eq_ignore_ascii_case("vsync") {
            return Ok(FrameCap::Display);
        }
        match s.parse::<u32>() {
            Ok(n) if n >= 1 => Ok(FrameCap::Fps(n)),
            _ => Err(format!(
                "`{s}`: expected a number of frames per second (1 or more), `display` or `unlimited`"
            )),
        }
    }
}

/// Frames blend between the last two ticks when the render option is on (`[display] interpolate`
/// or `--interpolate`). Off by default: the originals draw every step, so a blended frame shows
/// positions the game never had. `pos` is where each instance was before the last tick.
#[derive(Resource, Default)]
pub(crate) struct Previous {
    on: bool,
    /// How far the fixed clock is into the next tick, 0 to 1.
    alpha: f64,
    room: Option<iwbtg_sim::def::RoomId>,
    pos: BTreeMap<InstId, (f64, f64)>,
    /// View 0 before the last tick.
    view: Option<ViewRect>,
}

/// An instance that moves farther than this in one tick (a warp, a teleport) is drawn at its
/// new place at once instead of sliding across the room.
const MAX_BLEND_DISTANCE: f64 = 32.0;

/// The drawn position `alpha` (0 to 1) of the way from `prev` to `cur`. No blend without a
/// previous position or after a jump.
fn blend(prev: Option<(f64, f64)>, cur: (f64, f64), alpha: f64) -> (f64, f64) {
    match prev {
        Some((px, py))
            if (cur.0 - px).abs() <= MAX_BLEND_DISTANCE && (cur.1 - py).abs() <= MAX_BLEND_DISTANCE =>
        {
            (px + (cur.0 - px) * alpha, py + (cur.1 - py) * alpha)
        }
        _ => cur,
    }
}

/// The room position of every live instance, the render state interpolation starts from.
fn positions(world: &iwbtg_sim::world::World) -> BTreeMap<InstId, (f64, f64)> {
    world
        .instances()
        .iter()
        .filter(|i| i.alive)
        .map(|i| (i.id, (i.m.x().get(), i.m.y().get())))
        .collect()
}

/// The drawn position of an instance this frame: its place after the tick, or `alpha` of the way
/// from where it was before it when interpolation is on. Off draws the tick exactly.
fn drawn_position(previous: &Previous, id: InstId, cur: (f64, f64), same_room: bool) -> (f64, f64) {
    if previous.on {
        blend(
            previous.pos.get(&id).copied().filter(|_| same_room),
            cur,
            previous.alpha,
        )
    } else {
        cur
    }
}

/// Blends the view `alpha` of the way from where it was before the last tick to where it is.
/// No blend without a previous view, when the size changed, or after a jump (a room change, a
/// snap to the kid, a turn of more than 45 degrees in one tick).
fn blend_view(prev: Option<ViewRect>, cur: ViewRect, alpha: f64) -> ViewRect {
    let Some(p) = prev else { return cur };
    let near = |a: f32, b: f32, max: f64| f64::from((a - b).abs()) <= max;
    let same_size = near(p.w, cur.w, 0.0) && near(p.h, cur.h, 0.0);
    if !same_size
        || !near(p.x, cur.x, MAX_BLEND_DISTANCE)
        || !near(p.y, cur.y, MAX_BLEND_DISTANCE)
        || !near(p.angle, cur.angle, 45.0)
    {
        return cur;
    }
    let mix = |a: f32, b: f32| a + (b - a) * alpha as f32;
    ViewRect {
        x: mix(p.x, cur.x),
        y: mix(p.y, cur.y),
        angle: mix(p.angle, cur.angle),
        ..cur
    }
}

/// View 0 of the sim's current room as drawn: enabled and visible, else the whole room.
fn view_of(world: &iwbtg_sim::world::World, size: Vec2) -> ViewRect {
    match world.views.first() {
        Some(v) if v.enabled && v.visible && v.w.get() >= 1.0 && v.h.get() >= 1.0 => ViewRect {
            x: v.x.get() as f32,
            y: v.y.get() as f32,
            w: v.w.get() as f32,
            h: v.h.get() as f32,
            angle: v.angle.get() as f32,
        },
        _ => ViewRect::whole(size),
    }
}

/// The part of the image holding frame `frame`. The image is a grid read row by row; the frames
/// per row follow from the image width (the sim does not carry `columns`), so a plain strip is
/// one row.
fn frame_rect(frame: u32, (w, h): (f32, f32), image: Vec2) -> Rect {
    let columns = ((image.x / w).round() as u32).max(1);
    let (x, y) = ((frame % columns) as f32 * w, (frame / columns) as f32 * h);
    Rect::new(x, y, x + w, y + h)
}

/// The frame cap in force; the settings' Frame limit row changes it at once (#1664).
#[derive(Resource)]
pub(crate) struct Cap(pub(crate) FrameCap);

/// Ticks and frames counted over the last full second of wall time, for the overlay.
#[derive(Resource)]
pub(crate) struct Stats {
    pub(crate) window_start: Instant,
    pub(crate) ticks: u32,
    pub(crate) frames: u32,
    pub(crate) ticks_per_second: f64,
    pub(crate) frames_per_second: f64,
}

/// The view's command-line flags (main.rs flattens each module's group, #530).
#[derive(clap::Args, Debug, Clone, Default)]
pub struct ViewArgs {
    /// Frame cap for this run: `display` (vsync), a number of frames per second, or
    /// `unlimited`. Without it the settings' frame limit holds (`display` by default). The sim
    /// ticks at the game's rate either way.
    #[arg(long, value_name = "FPS")]
    pub fps: Option<FrameCap>,
    /// Blend frames between the last two ticks for smoother motion on fast displays, as if
    /// `[display] interpolate` in the settings file were on for this run. Off by default: the
    /// originals draw every step, so a blended frame shows positions the game never had.
    #[arg(long)]
    pub interpolate: bool,
    /// Play Time Attack (the stripped, ranked mode): always a new game, never the save file
    /// (docs/decisions/0006-product.md, Two ways to play each game). The default is Classic.
    #[arg(long)]
    pub ranked: bool,
}

/// The view's place in the module list (main.rs): its flags. `view::run` builds the app itself.
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = ViewArgs;
}

/// How runs start: from the view's flags, the same for every package opened.
#[derive(Resource, Clone, Copy)]
struct RunConfig {
    ranked: bool,
    /// Every run draws a new random seed (`replays::fresh_seed`).
    fresh_seed: bool,
    interpolate: bool,
}

/// The play mode a run that does not name one gets: the command line's (`--ranked` or Play
/// original). [`new_run`] resolves `None` to it; a dropped package (`shell::start_drop`) asks for
/// it before staging, as `start_map` needs a mode.
pub(crate) fn default_play_mode(world: &World) -> iwbtg_sim::stripped::PlayMode {
    let config = *world.resource::<RunConfig>();
    if config.ranked {
        iwbtg_sim::stripped::PlayMode::Stripped
    } else {
        iwbtg_sim::stripped::PlayMode::Original
    }
}

/// A run's sim and how it started, built but not yet in the world.
pub(crate) struct NewRun {
    game: Game,
    start: RunStart,
    prepared: Prepared,
    /// The package's decoded sprite strips, ready for [`setup`].
    sprites: Vec<Option<SpriteImage>>,
}

impl NewRun {
    /// Puts the sim, its prepared scripts, how it started and its decoded sprites in `world`.
    pub(crate) fn install(self, world: &mut World) {
        world.insert_non_send(self.game);
        world.insert_non_send(self.prepared);
        world.insert_resource(self.start);
        world.insert_resource(RunSprites(self.sprites));
    }
}

/// Where a run opens: an explicit point (game select's practice pickers, #39) wins.
///
/// Time Attack (stripped) is always a new game at the ranked start. Classic opens the game as it
/// starts (#1620, m5; docs/decisions/0006-product.md, Two ways to play each game): the package's first room
/// (`GameDef::start_room`), so a game that keeps its title, file select and difficulty select
/// runs them, and one without them just starts, as the original did. The client never reads its
/// save file to choose a start; the game's own menu (New game, Continue) owns the saves. When a
/// save exists it is installed in the start room's world (#1748), so that menu can Continue or
/// delete it, but the run still starts at `start_room` and never resumes at the slot.
fn run_start(
    def: &iwbtg_sim::def::GameDef,
    mode: iwbtg_sim::stripped::PlayMode,
    explicit: Option<iwbtg_sim::room::StartPoint>,
) -> iwbtg_sim::room::StartPoint {
    use iwbtg_sim::room::StartPoint;
    if let Some(start) = explicit {
        return start;
    }
    if mode == iwbtg_sim::stripped::PlayMode::Stripped {
        StartPoint::NewGame { difficulty: 0 }
    } else {
        let saves = crate::savefile::classic_slots(def);
        if saves.is_empty() {
            StartPoint::Room {
                room: def.start_room,
                difficulty: 0,
            }
        } else {
            StartPoint::RoomWithSave {
                room: def.start_room,
                difficulty: 0,
                saves,
            }
        }
    }
}

/// Builds the sim for `pkg` (`shell::load` calls this before the run opens, so a game that cannot
/// be set up never opens; nothing in `world` changes). A start that halts is not an error here.
/// `map` is the map id, `None` the first; `mode` is the run's play mode, `None` the command
/// line's default (`--ranked` or Play original); `start` is an explicit start point (game
/// select's practice pickers, #39), `None` the mode's own ([`run_start`]). `sprites` are `pkg`'s
/// decoded strips (`package::sprite_images`), decoded by the caller off the UI thread when it can.
pub(crate) fn new_run(
    world: &World,
    pkg: &Package,
    map: Option<&str>,
    mode: Option<iwbtg_sim::stripped::PlayMode>,
    start: Option<iwbtg_sim::room::StartPoint>,
    sprites: Vec<Option<SpriteImage>>,
) -> Result<NewRun, String> {
    let config = *world.resource::<RunConfig>();
    let mode = mode.unwrap_or_else(|| default_play_mode(world));
    let def = Arc::clone(&pkg.def);
    let options = SimOptions {
        // Classic opens the game as it starts; Ranked is always a new game at the ranked start;
        // an explicit `start` (practice) wins over both ([`run_start`]).
        start: run_start(&def, mode, start),
        // Every run draws a random seed, as the originals do (docs/decisions/0006-product.md; the replay keeps
        // it).
        seed: if config.fresh_seed {
            crate::replays::fresh_seed()
        } else {
            0
        },
        sound_model: None,
        mode,
        map: map.map(str::to_owned),
    };
    // The sim constructors report a map error before compiling scripts. Keep that precedence:
    // when the map is not there, let the unprepared constructor produce the error (it cannot
    // succeed without a map).
    if def.map_index(options.map.as_deref()).is_none() {
        return Err(Sim::new_or_halted(Arc::clone(&def), options).err().map_or_else(
            || "the game did not start: the map is missing".to_owned(),
            |e| format!("the game did not start: {e}"),
        ));
    }
    // Compile the scripts once and keep the artifact for the run, so a quick retry does not
    // compile them again (#1093B).
    let clock = crate::startup_profile::start();
    let prepared = Sim::prepare(&def).map_err(|e| format!("the game did not start: {e}"))?;
    crate::startup_profile::mark("script prepare", clock);
    // A start that halts (a script error in a start-room Create, #946) is a run whose sim is
    // halted from tick 0: it opens on the script error screen (`script_error/`), as a halt in
    // play does. Only a sim that cannot be set up is an error.
    let clock = crate::startup_profile::start();
    let sim = Sim::new_or_halted_prepared(Arc::clone(&def), options.clone(), &prepared)
        .map_err(|e| format!("the game did not start: {e}"))?;
    def.room(sim.world().room).ok_or("the start room is missing")?;
    crate::startup_profile::mark("first room", clock);
    Ok(NewRun {
        game: Game { sim },
        start: RunStart {
            def,
            options,
            fresh_seed: config.fresh_seed,
        },
        prepared: Prepared(prepared),
        sprites,
    })
}

/// The size of the sim's room, in pixels.
fn room_size(game: &Game) -> Vec2 {
    let sim = &game.sim;
    sim.def()
        .room(sim.world().room)
        .map_or(Vec2::new(800.0, 608.0), |r| {
            Vec2::new(r.width as f32, r.height as f32)
        })
}

/// The view's run: the resources and systems that draw and tick the sim while the shell is in
/// `AppScreen::Run` (`shell`, #782). The window is `run`'s.
pub(crate) struct ViewPlugin {
    pub(crate) ranked: bool,
    pub(crate) fresh_seed: bool,
    pub(crate) interpolate: bool,
}

impl ViewPlugin {
    fn config(&self) -> RunConfig {
        RunConfig {
            ranked: self.ranked,
            fresh_seed: self.fresh_seed,
            interpolate: self.interpolate,
        }
    }
}

impl Plugin for ViewPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.config())
            .insert_resource(Stats {
                window_start: Instant::now(),
                ticks: 0,
                frames: 0,
                ticks_per_second: 0.0,
                frames_per_second: 0.0,
            })
            .add_systems(OnEnter(AppScreen::Run), enter.in_set(RunSteps::Core))
            .add_systems(OnEnter(AppScreen::Run), (setup, hud::setup).in_set(InRun))
            .add_systems(OnExit(AppScreen::Run), leave.in_set(RunSteps::Core))
            .add_systems(
                RunFixedMainLoop,
                (collect_input, collect_pad, collect_mouse)
                    .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop)
                    .run_if(in_state(AppScreen::Run)),
            )
            .add_systems(FixedUpdate, (tick, follow_room_speed).chain().in_set(SimTick))
            .add_systems(
                Update,
                (
                    follow_view,
                    upload_textures.before(DrawInstances),
                    (set_alpha, sync_instances.in_set(DrawInstances))
                        .chain()
                        .after(follow_view),
                    hud::show_sign,
                    hud::show_countdown,
                )
                    .in_set(InRun),
            );
    }
}

/// Opens the run's view: the room size, the fixed clock at the game's rate, what is drawn, the
/// window title. The sim is already there (`new_run`).
fn enter(world: &mut World) {
    let config = *world.resource::<RunConfig>();
    let size = room_size(world.non_send::<Game>());
    let def = Arc::clone(&world.resource::<RunStart>().def);
    let speed = world.get_resource::<ClockSpeed>().copied().unwrap_or_default();
    world.insert_resource(RoomSize(size));
    world.insert_resource(ViewRect::whole(size));
    world.init_resource::<RoomStills>();
    world.init_resource::<Drawn>();
    world.insert_resource(Previous {
        on: config.interpolate,
        ..default()
    });
    world.init_resource::<hud::SignText>();
    world.init_resource::<transition::Transition>();
    // The sim ticks at the game's rate on a fixed clock; frames only draw what the last tick
    // left. Slow motion (practice.rs) runs the first tick slow already; `follow_room_speed`
    // keeps it so after every tick.
    world.insert_resource(Time::<Fixed>::from_hz(f64::from(def.tick_rate.max(1)) * speed.0));
    let mut windows = world.query_filtered::<&mut Window, With<bevy::window::PrimaryWindow>>();
    for mut window in windows.iter_mut(world) {
        window.title = format!("IWBTG Collection: {}", def.id);
    }
}

/// Closes the run's view; the sim goes last, after every module's own exit systems.
fn leave(world: &mut World) {
    world.remove_resource::<Textures>();
    world.remove_resource::<SpriteQueue>();
    world.remove_resource::<RunSprites>();
    world.remove_resource::<Drawn>();
    world.remove_resource::<RoomSize>();
    world.remove_resource::<ViewRect>();
    world.remove_resource::<RoomStills>();
    world.remove_resource::<Previous>();
    world.remove_resource::<hud::SignText>();
    world.remove_resource::<transition::Transition>();
    world.remove_resource::<RunStart>();
    world.remove_non_send::<Prepared>();
    world.remove_non_send::<Game>();
}

/// The first package a client starts with: a path natively, or the browser's fetched files.
pub(crate) enum First<'a> {
    Path(&'a std::path::Path),
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    Package(crate::package::Package, std::path::PathBuf),
}

/// Opens the window and runs until it closes. `first` is the package from the command line,
/// played at once (the window takes its first room's size); without it the shell starts on the
/// select screen. `plugins` adds the other modules' plugins (main.rs lists them).
pub fn run(
    first: Option<&std::path::Path>,
    args: ViewArgs,
    trace_mode: bool,
    plugins: impl FnOnce(&mut App),
) -> Result<(), String> {
    let mut app = build(first.map(First::Path), args, trace_mode, plugins)?;
    shot_result(app.run())
}

/// [`run`] with the first package already in memory: the browser fetched an `.iwbz`
/// (docs/ARCHITECTURE.md, #29). `source` names it in messages, its URL.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub fn run_package(
    first: Option<(crate::package::Package, std::path::PathBuf)>,
    args: ViewArgs,
    plugins: impl FnOnce(&mut App),
) -> Result<(), String> {
    let mut app = build(
        first.map(|(pkg, source)| First::Package(pkg, source)),
        args,
        false,
        plugins,
    )?;
    shot_result(app.run())
}

/// The app [`run`] would run, built but not run: the window, the view's own plugin, the other
/// modules' plugins. `run` is `build(...)?.run()`.
pub(crate) fn build(
    first: Option<First>,
    args: ViewArgs,
    trace_mode: bool,
    plugins: impl FnOnce(&mut App),
) -> Result<App, String> {
    let ViewArgs {
        fps: cap,
        interpolate,
        ranked,
    } = args;
    // `--fps` for this run, else the settings' frame limit (#1664).
    let cap = cap.unwrap_or_else(|| FrameCap::from_setting(crate::settings::get().frame_limit));
    // The flag forces interpolation on for one run; the declared option is the default (#1194).
    let interpolate = interpolate || crate::settings::get().interpolate;
    let view = ViewPlugin {
        ranked,
        fresh_seed: true,
        interpolate,
    };
    let mut app = App::new();
    // `shell::load` builds the first sim with it, before the plugins are in.
    app.insert_resource(view.config());
    let (title, (width, height)) = match first {
        Some(First::Path(path)) => {
            crate::shell::load(app.world_mut(), path, trace_mode).map_err(|e| e.to_string())?;
            first_title(app.world())
        }
        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        Some(First::Package(pkg, source)) => {
            crate::shell::load_package(app.world_mut(), pkg, source).map_err(|e| e.to_string())?;
            first_title(app.world())
        }
        None => (
            crate::shell::select::TITLE.to_owned(),
            crate::screen::DEFAULT_WINDOW,
        ),
    };
    let clock = crate::startup_profile::start();
    app.add_plugins(
        DefaultPlugins
            // Drops the ICU4X segmentation notice (logging.rs, #734).
            .set(crate::logging::log_plugin())
            .set(ImagePlugin::default_nearest())
            .set(WindowPlugin {
                primary_window: Some(Window {
                    title,
                    resolution: (width, height).into(),
                    // Vsync for the `display` limit; a numeric cap paces itself.
                    present_mode: cap.present_mode(),
                    ..default()
                }),
                ..default()
            }),
    )
    .add_plugins((crate::render_fix::plugin, view))
    .insert_resource(ClearColor(Color::BLACK))
    .insert_resource(Cap(cap))
    .add_systems(Last, (present_mode, limit_frames).chain());
    plugins(&mut app);
    crate::startup_profile::mark("bevy init", clock);
    Ok(app)
}

/// The window title and size of the first package, which is already the loaded one.
fn first_title(world: &World) -> (String, (u32, u32)) {
    let size = room_size(world.non_send::<Game>());
    let id = world.resource::<RunStart>().def.id.clone();
    (format!("IWBTG Collection: {id}"), (size.x as u32, size.y as u32))
}

/// The game camera and the sprite images' place. The strips were decoded before the run opened
/// (`RunSprites`); [`upload_textures`] moves them into `Assets<Image>` a chunk a frame.
fn setup(mut commands: Commands, room: Res<RoomSize>, mut sprites: ResMut<RunSprites>) {
    // The room always fits the window, whatever its size: letterboxed, never cropped.
    commands.spawn((
        Camera2d,
        GameCamera,
        // The backdrop's own camera draws first; this one draws the game over it.
        Camera {
            clear_color: ClearColorConfig::None,
            ..default()
        },
        Projection::from(OrthographicProjection {
            scaling_mode: ScalingMode::AutoMin {
                min_width: room.0.x,
                min_height: room.0.y,
            },
            ..OrthographicProjection::default_2d()
        }),
        RUN_ONLY,
    ));
    let sprites = std::mem::take(&mut sprites.0);
    commands.insert_resource(Textures(vec![None; sprites.len()]));
    commands.insert_resource(SpriteQueue {
        sprites,
        next: 0,
        profile: crate::startup_profile::enabled().then(|| UploadProfile {
            started: crate::time::Instant::now(),
            cpu: crate::time::Duration::ZERO,
            frames: 0,
        }),
    });
}

/// Moves queued sprite strips into `Assets<Image>`, at most [`UPLOAD_BUDGET_BYTES`] a frame, so
/// a package with many big sprites never stalls the first frame of its run. Removes the queue when
/// the last strip is in; the loading card waits for it before it starts [playing](crate::loading).
fn upload_textures(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut queue: Option<ResMut<SpriteQueue>>,
    mut textures: ResMut<Textures>,
) {
    let Some(queue) = queue.as_deref_mut() else {
        return;
    };
    let clock = queue.profile.as_ref().map(|_| crate::time::Instant::now());
    let mut bytes = 0usize;
    while queue.next < queue.sprites.len() {
        let i = queue.next;
        if let Some(s) = queue.sprites[i].take() {
            bytes += s.rgba.len();
            let size = UVec2::new(s.size.0, s.size.1);
            let image = Image::new(
                Extent3d {
                    width: s.size.0,
                    height: s.size.1,
                    depth_or_array_layers: 1,
                },
                TextureDimension::D2,
                s.rgba,
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::RENDER_WORLD,
            );
            textures.0[i] = Some((images.add(image), size));
        }
        queue.next += 1;
        if bytes >= UPLOAD_BUDGET_BYTES && queue.next < queue.sprites.len() {
            note_upload_frame(queue, clock);
            return;
        }
    }
    note_upload_frame(queue, clock);
    // The GPU transfer itself happens in the renderer, not here; this is the CPU image build and
    // the frame span it took (docs/ARCHITECTURE.md, Measuring startup).
    if let Some(profile) = queue.profile.as_ref() {
        crate::startup_profile::log(&format!(
            "startup phase sprite build (cpu): {:.3} ms over {} frames",
            profile.cpu.as_secs_f64() * 1000.0,
            profile.frames
        ));
        crate::startup_profile::log(&format!(
            "startup phase sprite queue (wall): {:.3} ms",
            profile.started.elapsed().as_secs_f64() * 1000.0
        ));
        crate::startup_profile::total("sprites ready");
    }
    commands.remove_resource::<SpriteQueue>();
}

/// Adds one `upload_textures` call to the queue's startup counters (#1489).
fn note_upload_frame(queue: &mut SpriteQueue, clock: Option<crate::time::Instant>) {
    if let (Some(clock), Some(profile)) = (clock, queue.profile.as_mut()) {
        profile.cpu += clock.elapsed();
        profile.frames += 1;
    }
}

/// Points the camera at view 0 of the sim's room (the runner's view follow already moved it this
/// tick): the camera centres on the view and turns with its angle. Rooms without an enabled,
/// visible view 0 show the whole room. Also keeps `RoomSize` equal to the current room, so rooms
/// of different sizes place their sprites right.
///
/// With `--interpolate` the view is blended between its place before the last tick and its place
/// now, like the instances, so a scrolling room does not jitter against moving sprites.
///
/// OPEN: the direction of `view_angle` is taken as counter-clockwise on screen, as the room's
/// angle column in the gravity-flip trace only logs the value
/// (nugamus/iwbtg-collection-research#94).
pub(crate) fn follow_view(
    game: NonSend<Game>,
    previous: Res<Previous>,
    fixed: Res<Time<Fixed>>,
    mut room: ResMut<RoomSize>,
    mut rect: ResMut<ViewRect>,
    mut camera: Single<&mut Transform, With<GameCamera>>,
) {
    let world = game.sim.world();
    let Some(def) = game.sim.def().room(world.room) else {
        return;
    };
    let size = Vec2::new(def.width as f32, def.height as f32);
    if room.0 != size {
        room.0 = size;
    }
    let mut next = view_of(world, size);
    if previous.on && previous.room == Some(world.room) {
        next = blend_view(previous.view, next, f64::from(fixed.overstep_fraction()));
    }
    if *rect != next {
        *rect = next;
    }
    let turn = Quat::from_rotation_z(next.angle.to_radians());
    let centre = next.centre(size);
    camera.translation.x = centre.x;
    camera.translation.y = centre.y;
    camera.rotation = turn;
}

/// Remembers how far the fixed clock is into the next tick, for `--interpolate`.
fn set_alpha(fixed: Res<Time<Fixed>>, mut previous: ResMut<Previous>) {
    previous.alpha = f64::from(fixed.overstep_fraction());
}

/// Adds this frame's key events to the collector.
fn collect_input(keys: Res<ButtonInput<KeyCode>>, mut collector: ResMut<Collector>) {
    for key in keys.get_just_pressed().filter_map(|k| key_code(*k)) {
        collector.press(key);
    }
    for key in keys.get_just_released().filter_map(|k| key_code(*k)) {
        collector.release(key);
    }
}

/// Feeds the cursor and the mouse buttons to the collector (#1954). The cursor is mapped through
/// the game camera into room pixels, the space the sim's `mouse_x`/`mouse_y` use. A cursor outside
/// the window keeps its last room position.
fn collect_mouse(
    window: Single<&Window, With<bevy::window::PrimaryWindow>>,
    camera: Single<(&Camera, &GlobalTransform), With<GameCamera>>,
    room: Res<RoomSize>,
    buttons: Res<ButtonInput<bevy::input::mouse::MouseButton>>,
    mut collector: ResMut<Collector>,
) {
    let (camera, transform) = *camera;
    if let Some(cursor) = window.cursor_position()
        && let Ok(world) = camera.viewport_to_world_2d(transform, cursor)
    {
        let x = world.x + room.0.x / 2.0;
        let y = room.0.y / 2.0 - world.y;
        collector.set_mouse_position(x.round() as i32, y.round() as i32);
    }
    use bevy::input::mouse::MouseButton as BevyButton;
    for (button, sim_button) in [
        (BevyButton::Left, iwbtg_sim::input::MouseButton::Left),
        (BevyButton::Right, iwbtg_sim::input::MouseButton::Right),
    ] {
        collector.set_mouse_button(
            sim_button,
            buttons.pressed(button),
            buttons.just_pressed(button),
            buttons.just_released(button),
        );
    }
}

/// Feeds the active controller's state to the collector (`PadReader`, the same on native and web).
fn collect_pad(
    pads: Query<(Entity, &Gamepad)>,
    mut collector: ResMut<Collector>,
    mut reader: Local<PadReader>,
) {
    let pads: Vec<(Entity, &Gamepad)> = pads.iter().collect();
    let down = reader.read(&pads);
    for input in PadInput::ALL {
        collector.set_pad(input, down[input as usize]);
    }
}

/// Starts the run again from where it started (quick-retry and auto-retry, `retry.rs`): a new
/// sim with the same options (and a new random seed), every drawn sprite gone, no pending input edges, no sign. The new sim's
/// room-start output stays in `output` for its first step (#466). The fixed clock keeps its rate until the next
/// tick's `follow_room_speed`.
/// Where the next [`restart_run`] starts (the room check's room jumps).
pub(crate) fn set_run_start(world: &mut World, start: iwbtg_sim::room::StartPoint) {
    if let Some(mut run) = world.get_resource_mut::<RunStart>() {
        run.options.start = start;
    }
}

pub(crate) fn restart_run(world: &mut World) -> Result<(), String> {
    let start = world.resource::<RunStart>();
    // The scripts were prepared at run start; a retry reuses that artifact (#1093B).
    let prepared = world.non_send::<Prepared>();
    let mut options = start.options.clone();
    if start.fresh_seed {
        options.seed = crate::replays::fresh_seed();
    }
    // A start that halts comes back halted, so the script error screen opens again (#946).
    let sim = Sim::new_or_halted_prepared(Arc::clone(&start.def), options, &prepared.0)
        .map_err(|e| format!("the game did not start: {e}"))?;
    world.non_send_mut::<Game>().sim = sim;
    let drawn = std::mem::take(&mut *world.resource_mut::<Drawn>());
    for (entity, _) in drawn.sprites.into_values() {
        world.despawn(entity);
    }
    {
        let mut previous = world.resource_mut::<Previous>();
        previous.room = None;
        previous.pos.clear();
    }
    // Keys held through the retry stay held; edges from before it are dropped.
    world.resource_mut::<Collector>().take_frame();
    world.resource_mut::<hud::SignText>().clear();
    Ok(())
}

/// The view's run resources without a window, for tests of the systems that use them.
#[cfg(test)]
pub(crate) fn test_world(pkg: &Package) -> World {
    test_world_in(pkg, iwbtg_sim::stripped::PlayMode::Original)
}

/// The `RunConfig` a headless scene needs when it builds a run without `ViewPlugin` (testkit,
/// #1834): `ranked` is Time Attack, else Classic.
#[cfg(test)]
pub(crate) fn insert_test_run_config_in(world: &mut World, ranked: bool) {
    world.insert_resource(RunConfig {
        ranked,
        fresh_seed: false,
        interpolate: true,
    });
}

/// [`test_world`] in a play mode: `Stripped` is Time Attack.
#[cfg(test)]
pub(crate) fn test_world_in(pkg: &Package, mode: iwbtg_sim::stripped::PlayMode) -> World {
    let options = SimOptions {
        start: iwbtg_sim::room::StartPoint::NewGame { difficulty: 0 },
        seed: 0,
        sound_model: None,
        mode,
        map: None,
    };
    let prepared = Sim::prepare(&pkg.def).unwrap();
    let sim = Sim::new_prepared(Arc::clone(&pkg.def), options.clone(), &prepared).unwrap();
    let mut world = World::new();
    world.insert_non_send(Game { sim });
    world.insert_non_send(Prepared(prepared));
    world.insert_resource(RunStart {
        def: Arc::clone(&pkg.def),
        options,
        fresh_seed: false,
    });
    world.init_resource::<Drawn>();
    world.init_resource::<Previous>();
    world.insert_resource(Collector::new(crate::bindings::Bindings::default()));
    world.init_resource::<hud::SignText>();
    world.init_resource::<transition::Transition>();
    world
}

/// One sim tick: runs on the fixed clock, as many times per frame as the clock is behind.
/// `pub(crate)` so other modules can order against it (skip.rs runs first).
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system: one parameter per resource"
)]
pub(crate) fn tick(
    mut game: NonSendMut<Game>,
    mut collector: ResMut<Collector>,
    mut stats: ResMut<Stats>,
    mut audio: ResMut<crate::audio::Queue>,
    mut shake: ResMut<crate::audio::Shake>,
    mut previous: ResMut<Previous>,
    mut sign: ResMut<hud::SignText>,
    mut transition: ResMut<transition::Transition>,
    mut replay: Option<ResMut<crate::replays::Recorder>>,
    mut phases: Option<ResMut<crate::perf::Phases>>,
    mut stills: ResMut<RoomStills>,
) {
    if previous.on {
        let clock = phases.is_some().then(Instant::now);
        let world = game.sim.world();
        previous.room = Some(world.room);
        previous.view = game
            .sim
            .def()
            .room(world.room)
            .map(|d| view_of(world, Vec2::new(d.width as f32, d.height as f32)));
        previous.pos = positions(world);
        if let (Some(draw), Some(clock)) = (phases.as_deref_mut(), clock) {
            draw.snapshot += clock.elapsed().as_secs_f64();
        }
    }
    let frame = collector.take_frame();
    let was_running = game.sim.world().status == SimStatus::Running;
    let step = game.sim.step(frame);
    if was_running && let Some(replay) = replay.as_deref_mut() {
        replay.record(&game.sim, frame, &step.splits);
    }
    if step.status == SimStatus::Running {
        stats.ticks += 1;
        let output = &game.sim.world().output;
        output::drain(
            output,
            &mut sign,
            &mut audio,
            &mut shake,
            Some(&mut transition),
            true,
        );
    }
    // After the tick the room is in, its creation code and its instances' Create/Room Start have
    // run: record it once for the results heatmap (#757).
    stills.record(&game.sim);
}

/// The ticks per second the sim's current room speed asks for: `room_speed` as the room file or
/// the game set it, at least 1 (a game that sets 0 or less would stop the clock) and at most 1000.
fn room_hz(room_speed: f64) -> f64 {
    if room_speed.is_finite() {
        room_speed.clamp(1.0, 1000.0)
    } else {
        1.0
    }
}

/// Sets the fixed clock to the rate `room_speed` asks for, times the clock speed, when it is not
/// already that.
fn retune(fixed: &mut Time<Fixed>, room_speed: f64, speed: ClockSpeed) {
    let hz = room_hz(room_speed) * speed.0;
    if (fixed.timestep().as_secs_f64().recip() - hz).abs() > 1e-6 {
        fixed.set_timestep_hz(hz);
    }
}

/// Retunes the fixed clock when the sim's `room_speed` changes (a room's file speed on entry, or a
/// game setting it), so the game ticks at the rate it asks for. Runs after the sim's tick, so the
/// next tick already uses the new rate.
fn follow_room_speed(game: NonSend<Game>, speed: Option<Res<ClockSpeed>>, mut fixed: ResMut<Time<Fixed>>) {
    let speed = speed.map_or_else(ClockSpeed::default, |s| *s);
    retune(&mut fixed, game.sim.world().room_speed.get(), speed);
}

/// The window follows the cap's present mode (vsync for `Display`).
fn present_mode(cap: Res<Cap>, mut windows: Query<&mut Window, With<bevy::window::PrimaryWindow>>) {
    if !cap.is_changed() {
        return;
    }
    let want = cap.0.present_mode();
    for mut w in &mut windows {
        if w.present_mode != want {
            w.present_mode = want;
        }
    }
}

/// Holds the frame back to the cap: sleeps most of the wait, spins the last stretch.
fn limit_frames(cap: Res<Cap>, last: Local<Option<Instant>>) {
    // A browser paces the window with animation frames, and `std::thread::sleep` panics on
    // wasm32-unknown-unknown; the sim's fixed clock does not depend on the frame rate anyway.
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        let _ = (cap, last);
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        let mut last = last;
        let FrameCap::Fps(fps) = cap.0 else {
            // Vsync paces `Display`; `Unlimited` does not wait.
            *last = None;
            return;
        };
        let target = Duration::from_secs_f64(1.0 / f64::from(fps));
        let start = *last.get_or_insert_with(Instant::now);
        let spin = Duration::from_micros(1500);
        loop {
            let spent = start.elapsed();
            if spent >= target {
                break;
            }
            let left = target - spent;
            if left > spin {
                std::thread::sleep(left - spin);
            } else {
                std::hint::spin_loop();
            }
        }
        *last = Some(Instant::now());
    }
}

/// The GAMEOVER overlay's size and transform: the whole view at `z`, just under the text (rely's
/// Draw paints the black rectangle, then the sprite).
fn overlay_place(view: ViewRect, room: Vec2, z: f32) -> (Vec2, Transform) {
    let centre = view.centre(room);
    let size = Vec2::new(view.w, view.h);
    let transform = Transform::from_xyz(centre.x, centre.y, z.next_down())
        .with_rotation(Quat::from_rotation_z(view.angle.to_radians()));
    (size, transform)
}

/// Makes the entities match the sim's instances: spawn, move, frame, remove. Each one's z is its
/// place in the sim's draw order among the room's tile layers (`order`, #789).
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system: each is one resource it reads"
)]
fn sync_instances(
    mut commands: Commands,
    game: NonSend<Game>,
    textures: Option<Res<Textures>>,
    room: Res<RoomSize>,
    view: Res<ViewRect>,
    mut drawn: ResMut<Drawn>,
    previous: Res<Previous>,
    ladder: Option<Res<order::Ladder>>,
    mut phases: Option<ResMut<crate::perf::Phases>>,
    mut query: Query<(&mut Sprite, &mut Transform)>,
) {
    let Some(textures) = textures else { return };
    let def = game.sim.def();
    let world = game.sim.world();
    let same_room = previous.room == Some(world.room);
    let stamp = drawn.stamp.wrapping_add(1);
    drawn.stamp = stamp;
    let none = order::Ladder::default();
    let ladder = ladder.as_deref().unwrap_or(&none);
    // `[accessibility] flashes` off hides the ports' screen flash (#106).
    let flashes = crate::settings::get().flashes();
    // `--perf`: time the draw order and, below, the loop (with the interpolation lookups inside
    // it) and the removal pass (#1524).
    let clock = phases.is_some().then(Instant::now);
    let order = order::instance_z(world, ladder, |i| i.img.sprite().is_some());
    if let (Some(draw), Some(clock)) = (phases.as_deref_mut(), clock) {
        draw.order += clock.elapsed().as_secs_f64();
    }
    let clock = phases.is_some().then(Instant::now);
    let (mut spawned, mut updated) = (0u32, 0u32);
    for (id, z) in order {
        let Some(inst) = world.get(id) else { continue };
        let Some(sprite_id) = inst.img.sprite() else {
            continue;
        };
        let Some(sprite_def) = def.sprites.get(sprite_id.0 as usize) else {
            continue;
        };
        let Some(Some((handle, strip))) = textures.0.get(sprite_id.0 as usize) else {
            continue;
        };
        let frame = u32::from(inst.img.subimage(sprite_def.frames).unwrap_or(0));
        let cur = (inst.m.x().get(), inst.m.y().get());
        let blend_clock = (previous.on && phases.is_some()).then(Instant::now);
        let (px, py) = drawn_position(&previous, inst.id, cur, same_room);
        if let (Some(draw), Some(clock)) = (phases.as_deref_mut(), blend_clock) {
            draw.blend += clock.elapsed().as_secs_f64();
        }
        let scale = Vec2::new(inst.img.xscale().get() as f32, inst.img.yscale().get() as f32);
        if !flashes
            && is_screen_flash(
                *view,
                Vec2::new(px as f32, py as f32),
                Vec2::new(sprite_def.size.0 as f32, sprite_def.size.1 as f32),
                scale,
            )
        {
            // Skipped before the stamp: the removal pass despawns last frame's sprite.
            continue;
        }
        let (rect, transform) = place_sprite(
            sprite_def,
            frame,
            strip.as_vec2(),
            Vec2::new(px as f32, py as f32),
            scale,
            inst.img.angle().get() as f32,
            z,
            room.0,
        );
        let color = Color::srgba(1.0, 1.0, 1.0, inst.img.alpha().get() as f32);
        let entity = match drawn.sprites.get(&inst.id).map(|(entity, _)| *entity) {
            Some(entity) => {
                if let Ok((mut sprite, mut t)) = query.get_mut(entity) {
                    sprite.image = handle.clone();
                    sprite.rect = Some(rect);
                    sprite.color = color;
                    *t = transform;
                }
                updated += 1;
                entity
            }
            None => {
                spawned += 1;
                commands
                    .spawn((
                        Sprite {
                            image: handle.clone(),
                            rect: Some(rect),
                            color,
                            ..default()
                        },
                        transform,
                        RUN_ONLY,
                    ))
                    .id()
            }
        };
        drawn.sprites.insert(inst.id, (entity, stamp));
        // The GAMEOVER's darkening: a black rectangle over the whole view at its depth, just
        // under its text (rely's Draw draws the rectangle, then the sprite).
        let overlay = iwbtg_sim::builtins::game_over::overlay_alpha(world, inst.id).get();
        if overlay > 0.0 {
            let (size, transform) = overlay_place(*view, room.0, z);
            let color = Color::srgba(0.0, 0.0, 0.0, overlay as f32);
            let entity = match drawn.overlays.get(&inst.id).map(|(entity, _)| *entity) {
                Some(entity) => {
                    if let Ok((mut sprite, mut t)) = query.get_mut(entity) {
                        sprite.custom_size = Some(size);
                        sprite.color = color;
                        *t = transform;
                    }
                    entity
                }
                None => commands
                    .spawn((Sprite::from_color(color, size), transform, RUN_ONLY))
                    .id(),
            };
            drawn.overlays.insert(inst.id, (entity, stamp));
        }
    }
    if let (Some(draw), Some(clock)) = (phases.as_deref_mut(), clock) {
        draw.sync += clock.elapsed().as_secs_f64();
    }
    let clock = phases.is_some().then(Instant::now);
    let mut removed = 0u32;
    drawn.sprites.retain(|_, (entity, seen)| {
        if *seen == stamp {
            return true;
        }
        commands.entity(*entity).despawn();
        removed += 1;
        false
    });
    drawn.overlays.retain(|_, (entity, seen)| {
        if *seen == stamp {
            return true;
        }
        commands.entity(*entity).despawn();
        false
    });
    if let (Some(draw), Some(clock)) = (phases.as_deref_mut(), clock) {
        draw.despawn += clock.elapsed().as_secs_f64();
        draw.spawned += spawned;
        draw.updated += updated;
        draw.removed += removed;
    }
}

/// Where frame `frame` of a sprite drawn at room position `at` (GM: y down from the room corner)
/// with `scale`, `angle` (degrees, counter-clockwise) and `z` goes: the part of its image `strip`
/// and the transform in the room-centred space the game camera sees.
#[allow(
    clippy::too_many_arguments,
    reason = "each is one of the sprite's draw values"
)]
pub(crate) fn place_sprite(
    sprite_def: &iwbtg_sim::def::SpriteDef,
    frame: u32,
    strip: Vec2,
    at: Vec2,
    scale: Vec2,
    angle: f32,
    z: f32,
    room: Vec2,
) -> (Rect, Transform) {
    let (w, h) = (sprite_def.size.0 as f32, sprite_def.size.1 as f32);
    let angle = angle.to_radians();
    // The sprite's centre relative to its origin, scaled and turned like the sprite.
    let off = Vec2::new(
        (w / 2.0 - sprite_def.origin.0 as f32) * scale.x,
        (h / 2.0 - sprite_def.origin.1 as f32) * scale.y,
    );
    let (sin, cos) = angle.sin_cos();
    let off = Vec2::new(off.x * cos + off.y * sin, -off.x * sin + off.y * cos);
    // GM: y grows downward from the room corner. Bevy: y up from the centre.
    let x = at.x + off.x - room.x / 2.0;
    let y = room.y / 2.0 - (at.y + off.y);
    let transform = Transform::from_xyz(x, y, z)
        .with_rotation(Quat::from_rotation_z(angle))
        .with_scale(scale.extend(1.0));
    (frame_rect(frame, (w, h), strip), transform)
}

/// The run's outcome.
pub(crate) fn shot_result(exit: AppExit) -> Result<(), String> {
    match exit {
        AppExit::Success => Ok(()),
        AppExit::Error(_) => Err("the client exited with an error".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #1620 (m5): Classic opens the game as it starts, its own first room, and never reads the
    /// save file to resume a run. Time Attack still starts a new game at the ranked start, and an
    /// explicit start (practice) wins. The package's `start_room` is the title/menu room when it
    /// keeps one, so this proves the client does not pick `new_game_room` or a save instead.
    #[test]
    fn a_classic_run_opens_the_games_first_room_and_never_resumes_a_save() {
        use iwbtg_sim::stripped::PlayMode;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clear.pkg");
        let opened = crate::package::open(&dir, false).unwrap();
        let mut def = (*opened.def).clone();
        let room = |d: &iwbtg_sim::def::GameDef, name: &str| {
            iwbtg_sim::def::RoomId(
                u32::try_from(d.rooms.iter().position(|r| r.name == name).unwrap()).unwrap(),
            )
        };
        // A game whose own start is its title room and whose new game (after the menu) is another.
        def.start_room = room(&def, "goal");
        def.new_game_room = room(&def, "stage");
        let first = room(&def, "goal");
        let new_game = room(&def, "stage");
        let pkg = Package {
            files: Arc::clone(&opened.files),
            def: Arc::new(def),
            gameplay_hash: opened.gameplay_hash,
            sound_bytes: opened.sound_bytes.clone(),
            text: opened.text,
        };
        let mut world = World::new();
        world.insert_resource(RunConfig {
            ranked: false,
            fresh_seed: false,
            interpolate: false,
        });

        let classic = new_run(&world, &pkg, None, Some(PlayMode::Original), None, Vec::new()).unwrap();
        assert_eq!(
            classic.game.sim.world().room,
            first,
            "Classic opens the game's own first room"
        );
        match &classic.start.options.start {
            // A save file may be installed (#1748); the room is the game's own start either way.
            iwbtg_sim::room::StartPoint::Room { room, difficulty }
            | iwbtg_sim::room::StartPoint::RoomWithSave { room, difficulty, .. } => assert_eq!(
                (*room, *difficulty),
                (first, 0),
                "Classic opens the game's own first room"
            ),
            other => panic!("Classic must start at its own room, got {other:?}"),
        }

        let ranked = new_run(&world, &pkg, None, Some(PlayMode::Stripped), None, Vec::new()).unwrap();
        assert_eq!(
            ranked.game.sim.world().room,
            new_game,
            "Time Attack's start is unchanged"
        );

        let practice = iwbtg_sim::room::StartPoint::Room {
            room: new_game,
            difficulty: 2,
        };
        let run = new_run(
            &world,
            &pkg,
            None,
            Some(PlayMode::Original),
            Some(practice.clone()),
            Vec::new(),
        )
        .unwrap();
        assert_eq!(run.start.options.start, practice, "an explicit start wins");
    }

    #[test]
    fn a_failed_run_exits_with_an_error() {
        assert_eq!(shot_result(AppExit::Success), Ok(()));
        assert!(shot_result(AppExit::error()).is_err());
    }

    #[test]
    fn the_frame_cap_parses() {
        assert_eq!("60".parse(), Ok(FrameCap::Fps(60)));
        assert_eq!("Unlimited".parse(), Ok(FrameCap::Unlimited));
        assert!("0".parse::<FrameCap>().is_err());
        assert!("fast".parse::<FrameCap>().is_err());
    }

    #[test]
    fn blend_moves_part_of_the_way_and_never_across_a_jump() {
        assert_eq!(blend(Some((0.0, 0.0)), (10.0, 20.0), 0.5), (5.0, 10.0));
        assert_eq!(blend(Some((0.0, 0.0)), (10.0, 20.0), 1.0), (10.0, 20.0));
        assert_eq!(blend(Some((0.0, 0.0)), (10.0, 20.0), 0.0), (0.0, 0.0));
        assert_eq!(blend(None, (10.0, 20.0), 0.5), (10.0, 20.0));
        assert_eq!(blend(Some((0.0, 0.0)), (300.0, 0.0), 0.5), (300.0, 0.0));
    }

    /// Off draws the tick exactly; on blends by the fixed clock's overstep fraction (#1194).
    #[test]
    fn interpolation_off_draws_the_tick_exactly_and_on_blends_by_the_clock_fraction() {
        use bevy::ecs::system::RunSystemOnce;
        let id = InstId(1);
        let cur = (20.0, 8.0);
        let mut fixed = Time::<Fixed>::from_hz(50.0);
        fixed.accumulate_overstep(Duration::from_millis(5));
        let mut world = World::new();
        world.insert_resource(fixed);
        world.init_resource::<Previous>();
        world.resource_mut::<Previous>().on = true;
        world.resource_mut::<Previous>().pos.insert(id, (0.0, 0.0));
        world.run_system_once(set_alpha).unwrap();
        let previous = world.resource::<Previous>();
        assert_eq!(previous.alpha, 0.25, "5 ms into a 20 ms tick");
        assert_eq!(
            drawn_position(previous, id, cur, true),
            (5.0, 2.0),
            "a quarter of the way there"
        );
        world.resource_mut::<Previous>().on = false;
        assert_eq!(
            drawn_position(world.resource::<Previous>(), id, cur, true),
            cur,
            "off draws the last tick exactly"
        );
    }

    /// Snapshotting the positions for interpolation reads the sim and writes nothing, so the
    /// state hash of a run that remembers them is the same as one that does not (#1194).
    #[test]
    fn interpolation_leaves_the_state_hash_unchanged() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clear.pkg");
        let pkg = crate::package::open(&dir, false).unwrap();
        let run = |remember: bool| {
            let options = SimOptions {
                start: iwbtg_sim::room::StartPoint::NewGame { difficulty: 0 },
                seed: 0,
                sound_model: None,
                mode: iwbtg_sim::stripped::PlayMode::Original,
                map: None,
            };
            let prepared = Sim::prepare(&pkg.def).unwrap();
            let mut sim = Sim::new_prepared(Arc::clone(&pkg.def), options, &prepared).unwrap();
            let mut remembered = 0;
            for _ in 0..30 {
                if remember {
                    remembered = positions(sim.world()).len();
                }
                sim.step(iwbtg_sim::input::InputFrame::EMPTY);
            }
            (remembered, sim.state_hash())
        };
        let (remembered, on) = run(true);
        let (_, off) = run(false);
        assert!(remembered > 0, "there were instances to remember");
        assert_eq!(on, off);
    }

    #[test]
    fn frames_come_from_the_grid_row_by_row() {
        let strip = Vec2::new(40.0, 10.0);
        assert_eq!(
            frame_rect(3, (10.0, 10.0), strip),
            Rect::new(30.0, 0.0, 40.0, 10.0)
        );
        let grid = Vec2::new(30.0, 20.0);
        assert_eq!(
            frame_rect(4, (10.0, 10.0), grid),
            Rect::new(10.0, 10.0, 20.0, 20.0)
        );
    }

    #[test]
    fn the_clock_follows_room_speed_within_sane_bounds() {
        assert_eq!(room_hz(50.0), 50.0);
        assert_eq!(room_hz(25.0), 25.0);
        // A game that sets 0 or a negative speed must not stop or reverse the clock.
        assert_eq!(room_hz(0.0), 1.0);
        assert_eq!(room_hz(-30.0), 1.0);
        assert_eq!(room_hz(1e9), 1000.0);
        assert_eq!(room_hz(f64::NAN), 1.0);
    }

    #[test]
    fn the_fixed_clock_is_retuned_when_room_speed_changes_and_left_alone_otherwise() {
        let mut fixed = Time::<Fixed>::from_hz(50.0);
        let normal = ClockSpeed::default();
        retune(&mut fixed, 50.0, normal);
        assert_eq!(fixed.timestep(), Duration::from_millis(20));
        // A room at 25 steps per second: 40 ms per tick.
        retune(&mut fixed, 25.0, normal);
        assert_eq!(fixed.timestep(), Duration::from_millis(40));
        // Back to the game's rate on the next room.
        retune(&mut fixed, 50.0, normal);
        assert_eq!(fixed.timestep(), Duration::from_millis(20));
        // A game that sets a silly speed gets the clamped one.
        retune(&mut fixed, 0.0, normal);
        assert_eq!(fixed.timestep(), Duration::from_secs(1));
    }

    #[test]
    fn slow_motion_stretches_every_tick() {
        let mut fixed = Time::<Fixed>::from_hz(50.0);
        retune(&mut fixed, 50.0, ClockSpeed(0.5));
        assert_eq!(fixed.timestep(), Duration::from_millis(40));
        retune(&mut fixed, 50.0, ClockSpeed(0.75));
        assert!((fixed.timestep().as_secs_f64().recip() - 37.5).abs() < 1e-6);
        // A room at 25 steps per second, at half speed: 80 ms per tick.
        retune(&mut fixed, 25.0, ClockSpeed(0.5));
        assert_eq!(fixed.timestep(), Duration::from_millis(80));
    }

    #[test]
    fn a_view_centres_the_camera_in_the_room_centred_world() {
        let room = Vec2::new(2400.0, 608.0);
        // The whole room: the world's origin.
        assert_eq!(ViewRect::whole(room).centre(room), Vec2::ZERO);
        // An 800 x 608 view at the room's left edge is 800 px left of the room's centre.
        let v = ViewRect {
            x: 0.0,
            y: 0.0,
            w: 800.0,
            h: 608.0,
            angle: 0.0,
        };
        assert_eq!(v.centre(room), Vec2::new(-800.0, 0.0));
        // Scrolled 100 px right and 50 px down: right and down in GM, so +x and -y here.
        let v = ViewRect {
            x: 100.0,
            y: 50.0,
            ..v
        };
        assert_eq!(v.centre(room), Vec2::new(-700.0, -50.0));
    }

    /// The GAMEOVER overlay fills the view, turns with it and sits just under the text's z.
    #[test]
    fn the_game_over_overlay_covers_the_view_at_its_own_depth() {
        let room = Vec2::new(2400.0, 608.0);
        let (size, t) = overlay_place(view(100.0, 50.0), room, 5.0);
        assert_eq!(size, Vec2::new(800.0, 608.0));
        assert_eq!((t.translation.x, t.translation.y), (-700.0, -50.0));
        assert_eq!(t.translation.z, 5.0f32.next_down());
        assert!(t.translation.z < 5.0, "under the text");
        let turned = ViewRect {
            angle: 12.0,
            ..view(0.0, 0.0)
        };
        let (_, t) = overlay_place(turned, room, 5.0);
        assert_eq!(t.rotation, Quat::from_rotation_z(12f32.to_radians()));
    }

    fn view(x: f32, y: f32) -> ViewRect {
        ViewRect {
            x,
            y,
            w: 800.0,
            h: 608.0,
            angle: 0.0,
        }
    }

    /// The ports' screen flash is a 1×1 sprite scaled over the view; a smaller one, a larger
    /// sprite covering the view (a backdrop, a fade) and a flash elsewhere are all drawn (#106).
    #[test]
    fn only_a_one_by_one_sprite_scaled_over_the_view_is_a_flash() {
        let room = view(0.0, 0.0);
        let whole = ViewRect::whole(Vec2::new(room.w, room.h));
        let one = Vec2::ONE;
        assert!(is_screen_flash(
            whole,
            Vec2::ZERO,
            one,
            Vec2::new(whole.w, whole.h)
        ));
        assert!(!is_screen_flash(
            whole,
            Vec2::ZERO,
            one,
            Vec2::new(whole.w / 2.0, whole.h)
        ));
        // A room-sized backdrop or fade, not a flash.
        assert!(!is_screen_flash(
            whole,
            Vec2::ZERO,
            Vec2::new(800.0, 608.0),
            Vec2::ONE
        ));
        // A view scrolled into the room: the flash starts at the view, not the room.
        let scrolled = view(100.0, 50.0);
        assert!(is_screen_flash(
            scrolled,
            Vec2::new(100.0, 50.0),
            one,
            Vec2::new(scrolled.w, scrolled.h)
        ));
        assert!(!is_screen_flash(
            scrolled,
            Vec2::ZERO,
            one,
            Vec2::new(scrolled.w, scrolled.h)
        ));
    }

    #[test]
    fn the_view_moves_part_of_the_way_between_ticks() {
        let mid = blend_view(Some(view(100.0, 0.0)), view(108.0, 4.0), 0.5);
        assert_eq!((mid.x, mid.y), (104.0, 2.0));
        assert_eq!(
            blend_view(Some(view(100.0, 0.0)), view(108.0, 4.0), 1.0),
            view(108.0, 4.0)
        );
        assert_eq!(
            blend_view(Some(view(100.0, 0.0)), view(108.0, 4.0), 0.0),
            view(100.0, 0.0)
        );
        // The turn is blended too.
        let turned = ViewRect {
            angle: 12.0,
            ..view(0.0, 0.0)
        };
        assert_eq!(blend_view(Some(view(0.0, 0.0)), turned, 0.5).angle, 6.0);
    }

    #[test]
    fn the_view_never_slides_across_a_jump_or_a_resize() {
        // No previous view, a snap of the view, a resize and a half turn all land at once.
        assert_eq!(blend_view(None, view(500.0, 0.0), 0.5), view(500.0, 0.0));
        assert_eq!(
            blend_view(Some(view(0.0, 0.0)), view(500.0, 0.0), 0.5),
            view(500.0, 0.0)
        );
        let small = ViewRect {
            w: 400.0,
            ..view(0.0, 0.0)
        };
        assert_eq!(blend_view(Some(view(0.0, 0.0)), small, 0.5), small);
        let flipped = ViewRect {
            angle: 180.0,
            ..view(0.0, 0.0)
        };
        assert_eq!(blend_view(Some(view(0.0, 0.0)), flipped, 0.5), flipped);
    }

    /// A quick retry keeps the artifact prepared at run start instead of compiling the scripts
    /// again (#1093B). A rewrite that returned to `Sim::new_or_halted` would replace it.
    #[test]
    fn a_retry_keeps_the_prepared_scripts() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/input.pkg");
        let pkg = crate::package::open(&dir, false).unwrap();
        let mut world = test_world(&pkg);
        let before: *const Prepared = world.non_send::<Prepared>();
        // Step the run so the retry has something to reset.
        world
            .non_send_mut::<Game>()
            .sim
            .step(iwbtg_sim::input::InputFrame::EMPTY);
        restart_run(&mut world).unwrap();
        let after: *const Prepared = world.non_send::<Prepared>();
        assert!(
            std::ptr::eq(before, after),
            "the prepared artifact is kept, not rebuilt"
        );
        assert_eq!(world.non_send::<Game>().sim.world().tick, 0);
    }
}
