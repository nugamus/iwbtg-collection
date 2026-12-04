//! Sound and music: plays the sim's `SoundOutput` events, and the script cues `emit` and `shake`.
//! The sim decides what plays and for how long (its sound model); this only makes the noise.
//! The audio offset delays playback only, never the sim.
//! `--mute`, `IWBTG_MUTE=1` and every isolated test run play nothing; the volumes come from the
//! settings file. In a browser the sound waits for the first key or click ([`unlock`]).

pub mod ui;
pub mod unlock;

use crate::time::{Duration, Instant};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use bevy::audio::{
    AudioPlayer, AudioSink, AudioSinkPlayback, AudioSource, GlobalVolume, PlaybackMode, PlaybackSettings,
    Volume,
};
use bevy::prelude::*;
use iwbtg_format::files::PackageFiles;
use iwbtg_sim::def::{GameDef, SoundId, SoundKind};
use iwbtg_sim::output::OutputEvent;
use iwbtg_sim::script::ScriptOutput;
use iwbtg_sim::sound::{SoundOutput, SoundTarget};

use crate::shell::{self, InRun, LoadedPackage, RUN_ONLY};
use crate::view::{Game, GameCamera};

/// Longest audio offset: audio can only be held back, so this is how far behind the picture it
/// may run.
pub const MAX_OFFSET_MS: u32 = 500;

/// The audio command-line flags.
#[derive(clap::Args, Debug, Default)]
pub struct AudioArgs {
    /// Hold the sound back by this many milliseconds (0 to 500) to line it up with the picture on
    /// a slow audio device. It moves playback only, never the sim. Saved in the settings file, so
    /// the next start without the flag keeps it. Default: the saved value, else 0.
    #[arg(long, value_name = "MS", value_parser = clap::value_parser!(u32).range(0..=i64::from(MAX_OFFSET_MS)))]
    pub audio_offset: Option<u32>,
    /// Play no sound or music at all, for this run only (not saved). The `IWBTG_MUTE=1`
    /// environment variable does the same, and an isolated test run is always silent.
    #[arg(long)]
    pub mute: bool,
    /// Overall volume in percent (0 to 100). Saved in the settings file (`[audio]
    /// master_volume`, beside `music_volume` and `sound_volume`), so the next start keeps it.
    /// Default: the saved value, else 100.
    #[arg(long, value_name = "PERCENT", value_parser = clap::value_parser!(u32).range(0..=i64::from(crate::settings::MAX_VOLUME)))]
    pub volume: Option<u32>,
    /// Tests: start with the sound locked, as a browser page does before its first key press or
    /// click; any key or mouse button opens it (audio/unlock.rs).
    #[arg(long, hide = true)]
    pub audio_locked: bool,
}

/// The audio's place in the module list (main.rs): its flags and plugin. The plugin is built in
/// `prepare`, so `--audio-offset` and `--volume` are saved even when the package then fails to open.
pub struct Registration;

static AUDIO: std::sync::OnceLock<AudioPlugin> = std::sync::OnceLock::new();

impl crate::registration::ClientModule for Registration {
    type Args = AudioArgs;

    fn prepare(args: &mut AudioArgs, _startup: &crate::registration::Startup) -> Result<(), String> {
        let _ = AUDIO.set(AudioPlugin::new(args));
        Ok(())
    }

    fn add(app: &mut bevy::prelude::App, _args: AudioArgs, _startup: &crate::registration::Startup) {
        app.add_plugins(AUDIO.get().expect("audio prepare ran").clone());
    }
}

/// The environment variable that mutes every run when set to anything but empty or `0`
/// (agent sessions set it once).
pub const MUTE_ENV: &str = "IWBTG_MUTE";

/// Whether a run is silent: `--mute`, the [`MUTE_ENV`] variable (its value, if set), or an
/// an isolated test run.
pub fn is_muted(flag: bool, env: Option<&str>, isolated: bool) -> bool {
    flag || isolated || env.is_some_and(|v| !v.trim().is_empty() && v.trim() != "0")
}

/// How loud music and sound effects play: linear factors from the settings' percentages
/// (master times music, master times sound), all zero when muted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Levels {
    pub music: f32,
    pub sound: f32,
}

impl Levels {
    pub fn new(s: &crate::settings::Settings, muted: bool) -> Levels {
        if muted {
            return Levels {
                music: 0.0,
                sound: 0.0,
            };
        }
        let pct = |v: u32| v.min(crate::settings::MAX_VOLUME) as f32 / 100.0;
        Levels {
            music: pct(s.master_volume) * pct(s.music_volume),
            sound: pct(s.master_volume) * pct(s.sound_volume),
        }
    }

    /// The factor for a music voice or a sound effect voice.
    pub fn gain(&self, music: bool) -> f32 {
        if music { self.music } else { self.sound }
    }

    pub fn silent(&self) -> bool {
        self.music == 0.0 && self.sound == 0.0
    }
}

/// `--mute`, `IWBTG_MUTE` or an isolated test run: silent whatever the volumes say.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Muted(pub bool);

/// A voice counts as music when it loops or its package sound is a GM MULTIMEDIA (music) sound.
fn is_music(def: &GameDef, sound: SoundId, looping: bool) -> bool {
    looping
        || def
            .sounds
            .get(sound.0 as usize)
            .is_some_and(|d| d.kind == SoundKind::Multimedia)
}

/// Sound, music and screen shake for each run (the loaded package's sounds, `shell`).
#[derive(Clone)]
pub struct AudioPlugin {
    offset_ms: u32,
    levels: Levels,
    /// `--mute`, `IWBTG_MUTE` or an isolated test run: silent whatever the volumes say.
    muted: bool,
    /// The sound waits for the first key or click: always in a browser (unless silent),
    /// natively only under `--audio-locked`.
    locked: bool,
}

impl AudioPlugin {
    /// `--audio-offset` and `--volume`, when given, are saved first; the plugin uses the saved
    /// values. `--mute`, `IWBTG_MUTE` and an isolated test run silence it.
    pub fn new(args: &AudioArgs) -> AudioPlugin {
        if let Some(ms) = args.audio_offset {
            crate::settings::update(|s| s.audio_offset_ms = ms);
        }
        if let Some(v) = args.volume {
            crate::settings::update(|s| s.master_volume = v);
        }
        let muted = is_muted(
            args.mute,
            std::env::var(MUTE_ENV).ok().as_deref(),
            crate::settings::isolated(),
        );
        let settings = crate::settings::get();
        let levels = Levels::new(&settings, muted);
        let web = cfg!(all(target_arch = "wasm32", target_os = "unknown"));
        AudioPlugin {
            offset_ms: settings.audio_offset_ms,
            levels,
            muted,
            locked: args.audio_locked || (web && !levels.silent()),
        }
    }
}

#[cfg(test)]
impl AudioPlugin {
    /// Full volume, no offset, no lock: for headless tests (`shell`).
    pub(crate) fn audible() -> AudioPlugin {
        AudioPlugin {
            offset_ms: 0,
            levels: Levels {
                music: 1.0,
                sound: 1.0,
            },
            muted: false,
            locked: false,
        }
    }
}

impl Plugin for AudioPlugin {
    fn build(&self, app: &mut App) {
        if self.offset_ms > 0 {
            info!("audio offset {} ms", self.offset_ms);
        }
        if self.levels.silent() {
            info!("audio muted");
            // Belt and braces: nothing else may make a sound either.
            app.insert_resource(GlobalVolume::from(Volume::SILENT));
        }
        let (levels, muted) = (self.levels, self.muted);
        app.insert_resource(Muted(muted));
        // The setting may have changed since the plugin was built (the calibration page): the
        // queue starts from the value saved now.
        shell::run_resource(app, |_| Queue::new(crate::settings::audio_offset_ms()));
        shell::run_resource(app, move |w| {
            let mut sounds = Sounds::new(&w.resource::<LoadedPackage>().pkg, levels);
            sounds.muted = muted;
            sounds
        });
        shell::run_resource(app, |_| Shake::default());
        app.add_systems(
            Update,
            (
                // Shake adds its offset on top of the view centre `follow_view` just set.
                apply_shake.after(crate::view::follow_view),
                play,
                sync_music.after(play),
            )
                .in_set(InRun),
        );
        unlock::plugin(app, self.locked);
        ui::plugin(app);
    }
}

/// What the client acts on from one tick's output.
#[derive(Clone, PartialEq, Debug)]
pub enum Cue {
    Sound(SoundOutput),
    /// A script `emit(name)`: plays the package sound of that name, if there is one.
    Emit(String),
}

/// The cues in an output list, in order.
pub fn cues(output: &[OutputEvent]) -> Vec<Cue> {
    output
        .iter()
        .filter_map(|e| match e {
            OutputEvent::Sound(s) => Some(Cue::Sound(s.clone())),
            OutputEvent::Script(ScriptOutput::Emit { name }) => Some(Cue::Emit(name.clone())),
            _ => None,
        })
        .collect()
}

/// A thing for the player to do with the speakers.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cmd {
    Start {
        target: SoundTarget,
        sound: SoundId,
        looping: bool,
        /// The sound's length in ticks from the sim event (0 = unknown), for music sync.
        length_ticks: u32,
        /// The track tick the voice starts from and loops from (0 for the start).
        from_ticks: u32,
        volume: f32,
        speed: f32,
    },
    Stop(SoundTarget),
    /// Every built-in voice, or every DLL voice.
    StopAll {
        adapter: bool,
    },
    Pause {
        target: SoundTarget,
        paused: bool,
    },
    Volume {
        target: SoundTarget,
        volume: f32,
    },
    Speed {
        target: SoundTarget,
        speed: f32,
    },
}

/// Which sound each DLL handle loaded, and the volume and pitch last set per target. Pure: the
/// Bevy side only carries out the commands.
#[derive(Default)]
pub struct Mixer {
    loaded: Table<SoundId>,
    volume: Table<f32>,
    speed: Table<f32>,
    /// The GMFMODSimple group of each DLL sound (`FMODSoundSetGroup`); 0 is master only.
    group: Table<u8>,
}

/// A few values by target. `SoundTarget` has no `Hash`, and a game holds only a handful.
struct Table<V>(Vec<(SoundTarget, V)>);

impl<V> Default for Table<V> {
    fn default() -> Self {
        Table(Vec::new())
    }
}

impl<V: Copy> Table<V> {
    fn get(&self, t: &SoundTarget) -> Option<V> {
        self.0.iter().find(|(k, _)| k == t).map(|(_, v)| *v)
    }

    fn insert(&mut self, t: SoundTarget, v: V) {
        match self.0.iter_mut().find(|(k, _)| *k == t) {
            Some(slot) => slot.1 = v,
            None => self.0.push((t, v)),
        }
    }
}

/// A sound's key in the loaded table: a SuperSound handle or an FMOD sound; an FMOD instance
/// plays the sound it came from.
fn source_key(target: SoundTarget) -> SoundTarget {
    match target {
        SoundTarget::FmodInstance { sound, .. } => SoundTarget::FmodSound(sound),
        t => t,
    }
}

/// The package sound a DLL file name stands for: its stem names a package sound id, compared
/// without regard to case (the same rule as `GameDef::dll_sound_length`).
fn sound_for_file(def: &GameDef, file: &str) -> Option<SoundId> {
    let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    def.sounds
        .iter()
        .position(|s| s.name.eq_ignore_ascii_case(stem))
        .map(|i| SoundId(i as u32))
}

/// SuperSound volumes are hundredths of a dB (-10000 to 0); the others are linear factors.
fn linear(target: SoundTarget, value: f64) -> f32 {
    match target {
        SoundTarget::Super(_) => 10f64.powf(value / 2000.0) as f32,
        _ => value.max(0.0) as f32,
    }
}

/// A built-in sound starts at the volume its package gives it; anything else at 1.
fn start_volume(def: &GameDef, target: SoundTarget) -> f32 {
    match target {
        SoundTarget::Builtin(id) => def
            .sounds
            .get(id.0 as usize)
            .map_or(1.0, |d| d.volume.get() as f32),
        _ => 1.0,
    }
}

impl Mixer {
    /// The group a GMFMODSimple sound plays in (0 is master only).
    fn group_of(&self, sound: u32) -> u8 {
        self.group.get(&SoundTarget::FmodSound(sound)).unwrap_or(0)
    }

    /// A whole GMFMOD group's gain or pitch: the master group's times its own (0 is master).
    fn group_factor(&self, table: &Table<f32>, sound: u32) -> f32 {
        let group = self.group_of(sound);
        let master = table.get(&SoundTarget::FmodGroup(0)).unwrap_or(1.0);
        let own = if group == 0 {
            1.0
        } else {
            table.get(&SoundTarget::FmodGroup(group)).unwrap_or(1.0)
        };
        master * own
    }

    /// A voice's gain: the volume last set for it (or `default`), times its group's.
    fn voice_gain(&self, target: SoundTarget, default: f32) -> f32 {
        let own = self.volume.get(&target).unwrap_or(default);
        match target {
            SoundTarget::FmodInstance { sound, .. } => own * self.group_factor(&self.volume, sound),
            _ => own,
        }
    }

    /// A voice's pitch: the speed last set for it (or `default`), times its group's.
    fn voice_speed(&self, target: SoundTarget, default: f32) -> f32 {
        let own = self.speed.get(&target).unwrap_or(default);
        match target {
            SoundTarget::FmodInstance { sound, .. } => own * self.group_factor(&self.speed, sound),
            _ => own,
        }
    }

    pub fn handle(&mut self, def: &GameDef, cue: &Cue) -> Vec<Cmd> {
        match cue {
            Cue::Emit(name) => def
                .sounds
                .iter()
                .position(|s| s.name == *name)
                .map(|i| Cmd::Start {
                    target: SoundTarget::Builtin(SoundId(i as u32)),
                    sound: SoundId(i as u32),
                    looping: false,
                    // A script `emit` is a one-shot; it never carries music sync.
                    length_ticks: 0,
                    from_ticks: 0,
                    volume: 1.0,
                    speed: 1.0,
                })
                .into_iter()
                .collect(),
            Cue::Sound(s) => self.sound(def, s),
        }
    }

    fn sound(&mut self, def: &GameDef, s: &SoundOutput) -> Vec<Cmd> {
        match s {
            SoundOutput::Load { target, file, .. } => {
                if let Some(id) = sound_for_file(def, file) {
                    self.loaded.insert(source_key(*target), id);
                }
                vec![]
            }
            SoundOutput::Play {
                target,
                looping,
                length_ticks,
                from_ticks,
                ..
            } => {
                let sound = match target {
                    SoundTarget::Builtin(id) => Some(*id),
                    SoundTarget::FmodGroup(_) => None,
                    t => self.loaded.get(&source_key(*t)),
                };
                let Some(sound) = sound else { return vec![] };
                let default_volume = start_volume(def, *target);
                vec![Cmd::Start {
                    target: *target,
                    sound,
                    looping: *looping,
                    // The sim sends the duration with the event; the client never reads it back
                    // out of the package's sound table.
                    length_ticks: *length_ticks,
                    from_ticks: *from_ticks,
                    volume: self.voice_gain(*target, default_volume),
                    speed: self.voice_speed(*target, 1.0),
                }]
            }
            SoundOutput::Group { sound, group, .. } => {
                self.group.insert(SoundTarget::FmodSound(*sound), *group);
                vec![]
            }
            SoundOutput::Stop { target, .. } => vec![Cmd::Stop(*target)],
            SoundOutput::StopAll { adapter, .. } => vec![Cmd::StopAll { adapter: *adapter }],
            SoundOutput::Pause { target, paused, .. } => vec![Cmd::Pause {
                target: *target,
                paused: *paused,
            }],
            SoundOutput::Volume { target, value, .. } => {
                let volume = linear(*target, value.get());
                self.volume.insert(*target, volume);
                vec![Cmd::Volume {
                    target: *target,
                    volume,
                }]
            }
            SoundOutput::Pitch { target, value, .. } => {
                let speed = value.get().max(0.01) as f32;
                self.speed.insert(*target, speed);
                vec![Cmd::Speed {
                    target: *target,
                    speed,
                }]
            }
        }
    }
}

/// Every sound file of the package by sound name: `sounds/<id>.ogg`, `music/<id>.ogg`, and the
/// engine pack's `engine/<pack>/...` as `engine:<pack>/<id>`.
///
/// Runs once when the package opens (`package::Package::sound_bytes`): the `Vec<u8>` the format
/// crate owns is copied into an `Arc<[u8]>` here, and each run's [`Sounds`] clones those handles.
pub fn sound_bytes(files: &PackageFiles) -> HashMap<String, Arc<[u8]>> {
    let mut out = HashMap::new();
    for (path, bytes) in files.iter() {
        let name = ["sounds", "music"].into_iter().find_map(|folder| {
            if let Some((pack, id)) = iwbtg_format::engine_pack::asset_file(path, folder, ".ogg") {
                return Some(format!("{}{pack}/{id}", iwbtg_format::ids::ENGINE_PREFIX));
            }
            path.strip_prefix(folder)?
                .strip_prefix('/')?
                .strip_suffix(".ogg")
                .filter(|id| !id.contains('/'))
                .map(String::from)
        });
        if let Some(name) = name {
            out.insert(name, Arc::from(bytes));
        }
    }
    out
}

/// Cues waiting for their time. The offset holds each back by the same amount.
#[derive(Resource)]
pub struct Queue {
    pending: VecDeque<(Instant, Cue)>,
    offset: Duration,
}

impl Queue {
    pub fn new(offset_ms: u32) -> Queue {
        Queue {
            pending: VecDeque::new(),
            offset: Duration::from_millis(u64::from(offset_ms.min(MAX_OFFSET_MS))),
        }
    }

    /// Changes the delay for cues pushed from now on (the calibration page saves a new value).
    pub fn set_offset(&mut self, offset_ms: u32) {
        self.offset = Duration::from_millis(u64::from(offset_ms.min(MAX_OFFSET_MS)));
    }

    pub fn push(&mut self, now: Instant, output: &[OutputEvent]) {
        self.pending
            .extend(cues(output).into_iter().map(|c| (now + self.offset, c)));
    }

    /// Drops every waiting cue (a retry starts the run again).
    pub fn clear(&mut self) {
        self.pending.clear();
    }

    /// The cues whose time has come.
    pub fn due(&mut self, now: Instant) -> Vec<Cue> {
        let mut out = Vec::new();
        while self.pending.front().is_some_and(|(at, _)| *at <= now) {
            out.extend(self.pending.pop_front().map(|(_, c)| c));
        }
        out
    }
}

/// The sound files and the mixer's memory.
#[derive(Resource)]
pub struct Sounds {
    /// The package's shared handles, cloned per run (`Package::sound_bytes`), never re-copied.
    bytes: HashMap<String, Arc<[u8]>>,
    handles: HashMap<SoundId, Handle<AudioSource>>,
    mixer: Mixer,
    levels: Levels,
    /// The run is silent whatever the volumes say ([`AudioPlugin`]'s `muted`).
    muted: bool,
}

impl Sounds {
    pub fn new(pkg: &crate::package::Package, levels: Levels) -> Sounds {
        Sounds {
            bytes: pkg.sound_bytes.clone(),
            handles: HashMap::new(),
            mixer: Mixer::default(),
            levels,
            muted: false,
        }
    }
}

/// Applies the settings' volumes now, to the voices playing and the ones to come (the pause
/// menu's Options, #1654). A muted run stays silent, and a voice that was not started because
/// its kind was at zero stays unstarted until the game plays it again.
pub fn apply_levels(world: &mut World) {
    let s = crate::settings::get();
    let Some(mut sounds) = world.get_resource_mut::<Sounds>() else {
        return;
    };
    if sounds.muted {
        return;
    }
    let levels = Levels::new(&s, false);
    sounds.levels = levels;
    let mut voices = world.query::<(&mut Voice, Option<&mut AudioSink>, Option<&mut PlaybackSettings>)>();
    for (mut v, sink, settings) in voices.iter_mut(world) {
        let gain = levels.gain(v.2);
        if (gain - v.1).abs() < 1e-6 {
            continue;
        }
        // The mixer's own volume for this voice, without the old gain.
        let rescale = |current: f32| if v.1 > 0.0 { current / v.1 * gain } else { 0.0 };
        if let Some(mut sink) = sink {
            let now = rescale(sink.volume().to_linear());
            sink.set_volume(Volume::Linear(now));
        } else if let Some(mut settings) = settings {
            settings.volume = Volume::Linear(rescale(settings.volume.to_linear()));
        }
        v.1 = gain;
    }
}

/// Silences the run for a retry: every voice stops, waiting cues and the mixer's memory go, and
/// a running shake ends. The new run's room start then plays from a clean slate.
pub fn reset(world: &mut World) {
    let voices: Vec<Entity> = world
        .query_filtered::<Entity, With<Voice>>()
        .iter(world)
        .collect();
    for voice in voices {
        world.despawn(voice);
    }
    if let Some(mut queue) = world.get_resource_mut::<Queue>() {
        queue.clear();
    }
    if let Some(mut sounds) = world.get_resource_mut::<Sounds>() {
        sounds.mixer = Mixer::default();
    }
    if let Some(mut shake) = world.get_resource_mut::<Shake>() {
        *shake = Shake::default();
    }
}

/// A playing copy, by what it plays, the volume factor of its kind ([`Levels`]) and whether
/// that kind is music.
#[derive(Component)]
pub struct Voice(SoundTarget, f32, bool);

/// Seeks a looping tune back when it drifts more than this many ticks from the tick clock
/// (docs/decisions/0006-product.md, Music sync).
pub const MAX_DRIFT_TICKS: f64 = 2.0;

/// Ticks to leave a tune alone after it starts or is seeked: its position takes a moment to settle.
const SETTLE_TICKS: f64 = 10.0;

/// Where the tick clock says one looping tune should be. The sim's tick count is the authority:
/// the tune is expected at the time it has been playing in ticks (pitch speeds it up, a pause
/// holds it), wrapped to its length. Pure, so it is tested without a sound device.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct MusicSync {
    /// The tick (with its fraction) the position below belongs to.
    anchor_tick: f64,
    /// The tune position in seconds at the anchor.
    anchor_pos: f64,
    speed: f64,
    paused: bool,
    /// Length of one loop in seconds.
    length: f64,
    /// No checks before this tick.
    settle_until: f64,
    /// A fresh voice is being started (a web restart) at this track position; its sink reports
    /// from zero, so this is what zero means. Cleared when the sink appears.
    restart_at: Option<f64>,
}

impl MusicSync {
    /// A tune that starts now, at `tick` (counting the fraction of the tick the clock is into),
    /// `pos` seconds into its loop, `length` seconds long.
    pub fn new(tick: f64, pos: f64, speed: f64, length: f64) -> MusicSync {
        MusicSync {
            anchor_tick: tick,
            anchor_pos: pos,
            speed,
            paused: false,
            length,
            settle_until: tick + SETTLE_TICKS,
            restart_at: None,
        }
    }

    /// Where the tune should be at `tick`, in seconds into the loop.
    pub fn expected(&self, tick: f64, tick_rate: f64) -> f64 {
        let played = if self.paused {
            0.0
        } else {
            (tick - self.anchor_tick).max(0.0) / tick_rate * self.speed
        };
        (self.anchor_pos + played).rem_euclid(self.length)
    }

    fn reanchor(&mut self, tick: f64, tick_rate: f64) {
        self.anchor_pos = self.expected(tick, tick_rate);
        self.anchor_tick = tick;
    }

    /// Leaves the tune alone for a moment from `tick` (it has just started playing).
    pub fn settle(&mut self, tick: f64) {
        self.settle_until = tick + SETTLE_TICKS;
    }

    /// A fresh voice is about to play the loop from `at` track seconds (#1650).
    #[cfg_attr(
        not(all(target_arch = "wasm32", target_os = "unknown")),
        allow(dead_code, reason = "used by the browser build and a test")
    )]
    fn restart(&mut self, at: f64) {
        self.restart_at = Some(at);
    }

    /// The fresh voice is here, reading `actual` seconds into the loop (a new sink reports from
    /// zero): the tune is at the start position it was given plus `actual`. Re-anchor there so
    /// the stall spent decoding is not read back as drift.
    #[cfg_attr(
        not(all(target_arch = "wasm32", target_os = "unknown")),
        allow(dead_code, reason = "used by the browser build and a test")
    )]
    fn restarted(&mut self, tick: f64, actual: f64) {
        self.anchor_pos = self.restart_at.take().unwrap_or(0.0) + actual;
        self.anchor_tick = tick;
        self.settle_until = tick + SETTLE_TICKS;
    }

    /// The pitch changed: later time counts at the new speed.
    pub fn set_speed(&mut self, tick: f64, tick_rate: f64, speed: f64) {
        self.reanchor(tick, tick_rate);
        self.speed = speed;
    }

    /// Pausing holds the expected position; resuming continues from it.
    pub fn set_paused(&mut self, tick: f64, tick_rate: f64, paused: bool) {
        if paused != self.paused {
            self.reanchor(tick, tick_rate);
            self.paused = paused;
            self.settle_until = tick + SETTLE_TICKS;
        }
    }

    /// The position to seek to when the tune is at `actual` seconds and has drifted more than
    /// [`MAX_DRIFT_TICKS`] from the tick clock; `None` when it is close enough (or settling,
    /// or paused). The drift is the short way round the loop.
    pub fn correction(&mut self, tick: f64, tick_rate: f64, actual: f64) -> Option<f64> {
        if self.paused || tick < self.settle_until {
            return None;
        }
        let expected = self.expected(tick, tick_rate);
        let mut drift = (actual.rem_euclid(self.length) - expected).abs();
        drift = drift.min(self.length - drift);
        if drift <= MAX_DRIFT_TICKS / tick_rate {
            return None;
        }
        self.settle_until = tick + SETTLE_TICKS;
        Some(expected)
    }
}

fn is_adapter(t: SoundTarget) -> bool {
    !matches!(t, SoundTarget::Builtin(_))
}

/// Whether a command for `target` reaches the voice playing `voice`: a GMFMOD group reaches
/// every instance in it (group 0 is master, which reaches all), anything else only its own target.
fn reaches(mixer: &Mixer, target: SoundTarget, voice: SoundTarget) -> bool {
    match target {
        SoundTarget::FmodGroup(g) => matches!(
            voice,
            SoundTarget::FmodInstance { sound, .. } if g == 0 || mixer.group_of(sound) == g
        ),
        t => voice == t,
    }
}

/// Whether a stop of `target` ends the voice playing `voice`: a group its instances, a sound its
/// instances, anything else only the same target.
fn stops(mixer: &Mixer, target: SoundTarget, voice: SoundTarget) -> bool {
    match target {
        SoundTarget::FmodSound(s) => {
            voice == target || matches!(voice, SoundTarget::FmodInstance { sound, .. } if s == sound)
        }
        t => reaches(mixer, t, voice),
    }
}

/// A voice as `play` changes it: its sound voice once Bevy has made one, its tune position, and
/// its settings (all a held tune has, `unlock::Held`).
type VoiceParts = (
    Entity,
    &'static Voice,
    Option<&'static mut AudioSink>,
    Option<&'static mut MusicSync>,
    Option<&'static mut PlaybackSettings>,
);

/// Starts, stops and mixes what the cues ask for.
#[allow(
    clippy::too_many_arguments,
    reason = "a Bevy system: one parameter per resource"
)]
pub fn play(
    mut commands: Commands,
    game: NonSend<Game>,
    mut queue: ResMut<Queue>,
    mut sounds: ResMut<Sounds>,
    mut assets: ResMut<Assets<AudioSource>>,
    mut voices: Query<VoiceParts>,
    fixed: Res<Time<Fixed>>,
    clock: Option<Res<crate::view::ClockSpeed>>,
    lock: Option<Res<unlock::Lock>>,
    held: Query<(), With<unlock::Held>>,
) {
    let def = game.sim.def();
    let tick_rate = f64::from(def.tick_rate.max(1));
    // Slow motion (practice.rs) slows every voice with the clock; the tune's tick-clock position
    // (`MusicSync`) is in ticks, so it keeps the game's own speed.
    let clock = clock.map_or(1.0, |c| c.0 as f32);
    // The tick count with the part of the next tick the fixed clock is already into.
    let now_tick = game.sim.world().tick as f64 + f64::from(fixed.overstep_fraction());
    // A calibration saved during this session changes the delay from now on.
    queue.set_offset(crate::settings::audio_offset_ms());
    for cue in queue.due(Instant::now()) {
        for cmd in sounds.mixer.handle(def, &cue) {
            match cmd {
                Cmd::Start {
                    target,
                    sound,
                    looping,
                    length_ticks,
                    from_ticks,
                    volume,
                    speed,
                } => {
                    let music = is_music(def, sound, looping);
                    let gain = sounds.levels.gain(music);
                    if gain <= 0.0 {
                        // Muted (or turned all the way down): no voice at all.
                        continue;
                    }
                    let mode = unlock::start(lock.as_deref(), looping);
                    if mode == unlock::Start::Drop {
                        // The sound is locked: a one-shot sound is over by the time it opens.
                        continue;
                    }
                    let handle = match sounds.handles.get(&sound) {
                        Some(h) => h.clone(),
                        None => {
                            let Some(bytes) = def
                                .sounds
                                .get(sound.0 as usize)
                                .and_then(|d| sounds.bytes.get(&d.name))
                            else {
                                continue;
                            };
                            let h = assets.add(AudioSource { bytes: bytes.clone() });
                            sounds.handles.insert(sound, h.clone());
                            h
                        }
                    };
                    // A looping tune with a known length follows the tick clock. The length comes
                    // with the sim's event, not from the package's sound table. The start offset
                    // is the track tick a `play_music` call asked for, which Loop repeats each
                    // turn.
                    let length = f64::from(length_ticks) / tick_rate;
                    let start = f64::from(from_ticks) / tick_rate;
                    let settings = PlaybackSettings {
                        mode: if looping {
                            PlaybackMode::Loop
                        } else {
                            PlaybackMode::Despawn
                        },
                        volume: Volume::Linear(volume * gain),
                        speed: speed * clock,
                        start_position: (from_ticks > 0).then(|| Duration::from_secs_f64(start)),
                        ..default()
                    };
                    let mut voice = if mode == unlock::Start::Hold {
                        // No sound voice yet: the game's pitch is kept and the clock speed
                        // applied when the lock opens (`unlock::start_held`).
                        commands.spawn((
                            unlock::Held(handle),
                            PlaybackSettings { speed, ..settings },
                            Voice(target, gain, music),
                            RUN_ONLY,
                        ))
                    } else {
                        commands.spawn((
                            AudioPlayer::new(handle),
                            settings,
                            Voice(target, gain, music),
                            RUN_ONLY,
                        ))
                    };
                    if looping && length > 0.0 {
                        voice.insert(MusicSync::new(now_tick, start, f64::from(speed), length));
                    }
                }
                Cmd::Stop(t) => {
                    for (e, v, _, _, _) in &voices {
                        if stops(&sounds.mixer, t, v.0) {
                            commands.entity(e).despawn();
                        }
                    }
                }
                Cmd::StopAll { adapter } => {
                    for (e, v, _, _, _) in &voices {
                        if is_adapter(v.0) == adapter {
                            commands.entity(e).despawn();
                        }
                    }
                }
                Cmd::Pause { target, paused } => {
                    for (_, v, sink, sync, settings) in &mut voices {
                        if v.0 != target {
                            continue;
                        }
                        if let Some(mut sync) = sync {
                            sync.set_paused(now_tick, tick_rate, paused);
                        }
                        if let Some(sink) = sink {
                            if paused { sink.pause() } else { sink.play() }
                        } else if let Some(mut settings) = settings {
                            // Held (or not playing yet): it starts the way it was left.
                            settings.paused = paused;
                        }
                    }
                }
                Cmd::Volume { target, .. } => {
                    for (_, v, sink, _, settings) in &mut voices {
                        if !reaches(&sounds.mixer, target, v.0) {
                            continue;
                        }
                        let volume = sounds.mixer.voice_gain(v.0, 1.0);
                        if let Some(mut sink) = sink {
                            sink.set_volume(Volume::Linear(volume * v.1));
                        } else if let Some(mut settings) = settings {
                            settings.volume = Volume::Linear(volume * v.1);
                        }
                    }
                }
                Cmd::Speed { target, .. } => {
                    for (entity, v, sink, sync, settings) in &mut voices {
                        if !reaches(&sounds.mixer, target, v.0) {
                            continue;
                        }
                        let speed = sounds.mixer.voice_speed(v.0, 1.0);
                        if let Some(mut sync) = sync {
                            sync.set_speed(now_tick, tick_rate, f64::from(speed));
                        }
                        if let Some(sink) = sink {
                            sink.set_speed(speed * clock);
                        } else if let Some(mut settings) = settings {
                            // A held tune keeps the game's pitch until the lock opens; one about
                            // to play takes the clock's.
                            settings.speed = if held.contains(entity) {
                                speed
                            } else {
                                speed * clock
                            };
                        }
                    }
                }
            }
        }
    }
}

/// Whether a tune may follow `Game.sim`'s tick. While the replay viewer shows, that sim is the
/// replayed run (#1463): syncing would seek the music around as the player scrubs, so leave it.
fn follows_live_tick(viewer: Option<&crate::viewer::Viewer>) -> bool {
    !viewer.is_some_and(crate::viewer::Viewer::is_open)
}

/// The settings a fresh voice needs to play a looping tune again at `to` seconds, keeping the
/// volume and pitch the mixer last set, at `clock` times the game's speed.
#[cfg_attr(
    not(all(target_arch = "wasm32", target_os = "unknown")),
    allow(dead_code, reason = "used by the browser build and a test")
)]
fn restart_settings(
    voice: &Voice,
    mixer: &Mixer,
    default_volume: f32,
    clock: f32,
    to: f64,
) -> PlaybackSettings {
    PlaybackSettings {
        mode: PlaybackMode::Loop,
        volume: Volume::Linear(mixer.voice_gain(voice.0, default_volume) * voice.1),
        speed: mixer.voice_speed(voice.0, 1.0) * clock,
        start_position: Some(Duration::from_secs_f64(to)),
        ..default()
    }
}

/// Keeps looping tunes on the tick clock: a tune that has drifted more than two ticks (40 ms at
/// 50 Hz) from where the sim tick count says it should be is seeked back to that position;
/// smaller drift is left alone, so normal play has no audible skips.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub fn sync_music(
    game: NonSend<Game>,
    viewer: Option<Res<crate::viewer::Viewer>>,
    fixed: Res<Time<Fixed>>,
    mut tunes: Query<(&AudioSink, &mut MusicSync)>,
) {
    if !follows_live_tick(viewer.as_deref()) {
        return;
    }
    let tick_rate = f64::from(game.sim.def().tick_rate.max(1));
    let now_tick = game.sim.world().tick as f64 + f64::from(fixed.overstep_fraction());
    for (sink, mut sync) in &mut tunes {
        if let Some(to) = sync.correction(now_tick, tick_rate, sink.position().as_secs_f64()) {
            // A source that cannot seek stays where it is; the next check tries again.
            let _ = sink.try_seek(Duration::from_secs_f64(to));
        }
    }
}

/// The browser build's [`sync_music`]: rodio's `Player::try_seek` waits on a channel for the
/// audio callback to answer, and cpal's WebAudio backend runs that callback on this same main
/// thread (a `setTimeout`/"ended" pull loop), so a seek would deadlock the page (#1127).
///
/// A drifted tune restarts instead: removing the sink makes Bevy start the voice again with
/// [`restart_settings`], whose `start_position` skips to the position while the source decodes,
/// never waiting on the callback. The fresh sink reports its position from zero, so the next
/// check re-anchors [`MusicSync`] to it and the skip's stall does not read back as drift.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub fn sync_music(
    mut commands: Commands,
    game: NonSend<Game>,
    viewer: Option<Res<crate::viewer::Viewer>>,
    fixed: Res<Time<Fixed>>,
    sounds: Res<Sounds>,
    clock: Option<Res<crate::view::ClockSpeed>>,
    mut tunes: Query<(Entity, &AudioSink, &Voice, &mut PlaybackSettings, &mut MusicSync)>,
) {
    if !follows_live_tick(viewer.as_deref()) {
        return;
    }
    let tick_rate = f64::from(game.sim.def().tick_rate.max(1));
    let now_tick = game.sim.world().tick as f64 + f64::from(fixed.overstep_fraction());
    let clock = clock.map_or(1.0, |c| c.0 as f32);
    let def = game.sim.def();
    for (entity, sink, voice, mut settings, mut sync) in &mut tunes {
        // The fresh voice shows up a frame later: anchor the sync to the position it was given
        // plus what it has played, which absorbs the time the skip spent decoding.
        if sync.restart_at.is_some() {
            sync.restarted(now_tick, sink.position().as_secs_f64());
            continue;
        }
        // A paused voice cannot drift; it is checked again once it plays.
        if sink.is_paused() {
            continue;
        }
        let Some(to) = sync.correction(now_tick, tick_rate, sink.position().as_secs_f64()) else {
            continue;
        };
        let default_volume = start_volume(def, voice.0);
        *settings = restart_settings(voice, &sounds.mixer, default_volume, clock, to);
        sync.restart(to);
        commands.entity(entity).remove::<AudioSink>();
        // The smoke check reads this line: a drifted tune was re-synced without a seek (#1650).
        info!(
            "web music resync: {:.2}s at tick {now_tick:.0} -> {to:.2}s",
            sink.position().as_secs_f64()
        );
    }
}

/// A screen shake still running: ticks left and its strength in pixels.
#[derive(Resource, Default)]
pub struct Shake {
    ticks: u32,
    strength: f32,
    tick: u32,
}

impl Shake {
    /// Takes a tick's `shake` calls and counts the running one down. A stronger new shake wins.
    /// With `show` off (`[accessibility] shake`, #106), a new shake is ignored and one already
    /// running stops at once.
    pub fn tick(&mut self, output: &[OutputEvent], show: bool) {
        self.tick = self.tick.wrapping_add(1);
        self.ticks = self.ticks.saturating_sub(1);
        if !show {
            self.ticks = 0;
            return;
        }
        for e in output {
            if let OutputEvent::Script(ScriptOutput::Shake { ticks, strength }) = e {
                let strength = strength.get() as f32;
                if *ticks > 0 && (self.ticks == 0 || strength >= self.strength) {
                    self.ticks = *ticks;
                    self.strength = strength;
                }
            }
        }
    }

    /// The camera's offset this frame, in pixels. A client effect: it has no say in the sim, so
    /// it does not use the sim's random numbers.
    pub fn offset(&self) -> Vec2 {
        if self.ticks == 0 {
            return Vec2::ZERO;
        }
        // A cheap deterministic wobble, alternating sign so it always moves.
        let n = self.tick;
        let (a, b) = (
            n.wrapping_mul(2_654_435_761) >> 16 & 0xff,
            n.wrapping_mul(40_503) >> 8 & 0xff,
        );
        let unit = |v: u32| (v as f32 / 255.0) * 2.0 - 1.0;
        Vec2::new(unit(a), unit(b)) * self.strength
    }
}

/// Moves the camera by the shake.
pub fn apply_shake(shake: Res<Shake>, mut camera: Single<&mut Transform, With<GameCamera>>) {
    let o = shake.offset();
    // Added to the centre `view::follow_view` sets every frame, so it never builds up.
    camera.translation.x += o.x;
    camera.translation.y += o.y;
}

#[cfg(test)]
mod tests {
    use super::*;
    use iwbtg_sim::num::Real;

    fn out(s: SoundOutput) -> Vec<OutputEvent> {
        vec![OutputEvent::Sound(s)]
    }

    /// #1463: music follows the live run's tick normally and is left alone while the replay
    /// viewer shows, so scrubbing does not seek it.
    #[test]
    fn music_sync_follows_the_live_run_but_not_the_viewer() {
        assert!(follows_live_tick(None));
        assert!(follows_live_tick(Some(&crate::viewer::Viewer::default())));
        let opened = crate::viewer::opened_for_test();
        assert!(!follows_live_tick(Some(&opened)));
    }

    #[test]
    fn only_sound_and_emit_events_are_cues() {
        let mut o = out(SoundOutput::StopAll {
            adapter: false,
            tick: 0,
        });
        o.push(OutputEvent::Script(ScriptOutput::Emit { name: "ding".into() }));
        o.push(OutputEvent::Script(ScriptOutput::Shake {
            ticks: 3,
            strength: Real::new(2.0),
        }));
        assert_eq!(cues(&o).len(), 2);
    }

    #[test]
    fn the_offset_holds_cues_back_and_keeps_their_order() {
        let mut q = Queue::new(100);
        let t0 = Instant::now();
        q.push(
            t0,
            &out(SoundOutput::StopAll {
                adapter: false,
                tick: 0,
            }),
        );
        q.push(
            t0 + Duration::from_millis(20),
            &out(SoundOutput::StopAll {
                adapter: true,
                tick: 0,
            }),
        );
        assert!(q.due(t0 + Duration::from_millis(99)).is_empty());
        assert_eq!(q.due(t0 + Duration::from_millis(100)).len(), 1);
        assert_eq!(q.due(t0 + Duration::from_millis(500)).len(), 1);
        assert_eq!(
            Queue::new(9999).offset,
            Duration::from_millis(u64::from(MAX_OFFSET_MS))
        );
    }

    /// The calibration page's new value reaches the queue already in use: cues pushed after it
    /// are held by the new delay, no new queue.
    #[test]
    fn a_new_offset_moves_cues_pushed_later_without_a_new_queue() {
        let mut q = Queue::new(0);
        let t0 = Instant::now();
        let cue = || {
            out(SoundOutput::StopAll {
                adapter: false,
                tick: 0,
            })
        };
        q.push(t0, &cue());
        assert_eq!(q.due(t0 + Duration::from_millis(10)).len(), 1);
        q.set_offset(200);
        q.push(t0, &cue());
        assert!(q.due(t0 + Duration::from_millis(150)).is_empty());
        assert_eq!(q.due(t0 + Duration::from_millis(200)).len(), 1);
        q.set_offset(9999);
        assert_eq!(q.offset, Duration::from_millis(u64::from(MAX_OFFSET_MS)));
    }

    #[test]
    fn mute_comes_from_the_flag_the_environment_or_a_screenshot_run() {
        assert!(!is_muted(false, None, false));
        assert!(is_muted(true, None, false));
        assert!(is_muted(false, None, true), "an isolated test run is silent");
        assert!(is_muted(false, Some("1"), false));
        assert!(is_muted(false, Some("yes"), false));
        assert!(!is_muted(false, Some("0"), false));
        assert!(!is_muted(false, Some(""), false));
    }

    #[test]
    fn levels_multiply_master_and_channel_and_mute_silences_all() {
        use crate::settings::Settings;
        let full = Levels::new(&Settings::default(), false);
        assert_eq!((full.music, full.sound), (1.0, 1.0));
        assert!(!full.silent());
        let s = Settings {
            master_volume: 50,
            music_volume: 40,
            sound_volume: 100,
            ..Settings::default()
        };
        let l = Levels::new(&s, false);
        assert!((l.gain(true) - 0.2).abs() < 1e-6);
        assert!((l.gain(false) - 0.5).abs() < 1e-6);
        assert!(Levels::new(&s, true).silent());
        let off = Settings {
            master_volume: 0,
            ..Settings::default()
        };
        assert!(Levels::new(&off, false).silent());
    }

    #[test]
    fn super_sound_volume_is_decibels_and_the_rest_linear() {
        assert!((linear(SoundTarget::Super(1), 0.0) - 1.0).abs() < 1e-6);
        assert!((linear(SoundTarget::Super(1), -2000.0) - 0.1).abs() < 1e-6);
        assert_eq!(linear(SoundTarget::Builtin(SoundId(0)), 0.5), 0.5);
        assert_eq!(linear(SoundTarget::FmodGroup(1), -1.0), 0.0);
    }

    /// A group's volume and pitch scale only its own voices (group 0 is master: all of them), and
    /// a group stop ends only that group's voices. The instance's own volume still applies.
    #[test]
    fn group_volume_pitch_and_stop_reach_only_that_groups_voices() {
        use iwbtg_sim::def::RoomDef;
        use iwbtg_sim::def::testing::GameDefBuilder;
        let mut b = GameDefBuilder::new("audio-groups");
        let room = b.room(RoomDef::new("r", 800, 608));
        b.start_room(room);
        let def = b.build().expect("a def");
        let mut mixer = Mixer::default();
        // The DLL loaded two sounds; sound 1 joins group 1, sound 2 stays in master only.
        mixer.loaded.insert(SoundTarget::FmodSound(1), SoundId(0));
        mixer.loaded.insert(SoundTarget::FmodSound(2), SoundId(0));
        mixer.handle(
            &def,
            &Cue::Sound(SoundOutput::Group {
                sound: 1,
                group: 1,
                tick: 0,
            }),
        );
        let one = SoundTarget::FmodInstance {
            instance: 7,
            sound: 1,
        };
        let two = SoundTarget::FmodInstance {
            instance: 8,
            sound: 2,
        };
        for target in [one, two] {
            let cmds = mixer.handle(
                &def,
                &Cue::Sound(SoundOutput::Play {
                    target,
                    looping: true,
                    length_ticks: 100,
                    from_ticks: 0,
                    tick: 0,
                }),
            );
            assert!(matches!(cmds.as_slice(), [Cmd::Start { .. }]), "{cmds:?}");
        }
        let set = |mixer: &mut Mixer, target, value: f64| {
            mixer.handle(
                &def,
                &Cue::Sound(SoundOutput::Volume {
                    target,
                    value: Real::new(value),
                    tick: 0,
                }),
            );
        };
        set(&mut mixer, SoundTarget::FmodGroup(1), 0.5);
        mixer.handle(
            &def,
            &Cue::Sound(SoundOutput::Pitch {
                target: SoundTarget::FmodGroup(1),
                value: Real::new(2.0),
                tick: 0,
            }),
        );
        assert!((mixer.voice_gain(one, 1.0) - 0.5).abs() < 1e-6);
        assert!((mixer.voice_speed(one, 1.0) - 2.0).abs() < 1e-6);
        assert_eq!(mixer.voice_gain(two, 1.0), 1.0, "another group is untouched");
        assert_eq!(mixer.voice_speed(two, 1.0), 1.0);
        // The master group scales every DLL voice, on top of its own group.
        set(&mut mixer, SoundTarget::FmodGroup(0), 0.5);
        assert!((mixer.voice_gain(one, 1.0) - 0.25).abs() < 1e-6);
        assert!((mixer.voice_gain(two, 1.0) - 0.5).abs() < 1e-6);
        // The instance's own volume still applies.
        set(&mut mixer, one, 0.5);
        assert!((mixer.voice_gain(one, 1.0) - 0.125).abs() < 1e-6);
        // A group stop reaches only its own voices; master reaches all.
        assert!(stops(&mixer, SoundTarget::FmodGroup(1), one));
        assert!(!stops(&mixer, SoundTarget::FmodGroup(1), two));
        assert!(stops(&mixer, SoundTarget::FmodGroup(0), two));
        assert!(stops(&mixer, SoundTarget::FmodSound(2), two));
        assert!(stops(&mixer, two, two));
    }

    #[test]
    fn a_play_takes_its_duration_from_the_sim_event() {
        use iwbtg_sim::def::RoomDef;
        use iwbtg_sim::def::testing::GameDefBuilder;
        let mut b = GameDefBuilder::new("audio-duration");
        let room = b.room(RoomDef::new("r", 800, 608));
        b.start_room(room);
        let def = b.build().expect("a def");
        let mut mixer = Mixer::default();
        let cmds = mixer.handle(
            &def,
            &Cue::Sound(SoundOutput::Play {
                target: SoundTarget::Builtin(SoundId(0)),
                looping: true,
                length_ticks: 250,
                from_ticks: 100,
                tick: 9,
            }),
        );
        assert!(
            matches!(
                cmds.as_slice(),
                [Cmd::Start {
                    length_ticks: 250,
                    from_ticks: 100,
                    ..
                }]
            ),
            "{cmds:?}"
        );
    }

    const RATE: f64 = 50.0;

    #[test]
    fn a_tune_with_a_start_offset_is_expected_there() {
        // `play_music(#{ from_tick: 100 })` on a 50 Hz track starts the voice 2 s in, and the
        // tick clock expects it there on the tick it starts and again after a whole loop.
        let start = 100.0 / RATE;
        let m = MusicSync::new(500.0, start, 1.0, 10.0);
        assert!((m.expected(500.0, RATE) - 2.0).abs() < 1e-9);
        assert!((m.expected(500.0 + 10.0 * RATE, RATE) - 2.0).abs() < 1e-9);
    }

    #[test]
    fn a_tune_on_the_beat_is_left_alone() {
        // A 10 s loop started at tick 100; at tick 400 (6 s in) the sink reads 6.01 s.
        let mut m = MusicSync::new(100.0, 0.0, 1.0, 10.0);
        assert!((m.expected(400.0, RATE) - 6.0).abs() < 1e-9);
        assert_eq!(m.correction(400.0, RATE, 6.01), None);
        // One tick (20 ms) of drift is fine, and so are two ticks.
        assert_eq!(m.correction(400.0, RATE, 6.02), None);
        assert_eq!(m.correction(400.0, RATE, 6.039), None);
    }

    #[test]
    fn a_lag_spike_is_seeked_back_to_the_tick_clock() {
        // The sim stalled for 0.5 s while the sound device kept playing: the tick clock is at
        // 6.0 s, the sink at 6.5 s.
        let mut m = MusicSync::new(100.0, 0.0, 1.0, 10.0);
        let to = m.correction(400.0, RATE, 6.5).expect("seeks");
        assert!((to - 6.0).abs() < 1e-9);
        // It is left alone right after (the seek takes a moment to show).
        assert_eq!(m.correction(401.0, RATE, 6.5), None);
        // And checked again once it has settled.
        assert!(m.correction(420.0, RATE, 9.0).is_some());
    }

    #[test]
    fn the_drift_is_measured_round_the_loop() {
        // Expected 0.01 s into the loop, the sink 0.01 s before the end of the last one: 20 ms off.
        let mut m = MusicSync::new(0.0, 0.0, 1.0, 10.0);
        assert_eq!(m.correction(500.5, RATE, 9.99), None);
        // The other way round: expected 9.99, sink 0.01.
        let mut m = MusicSync::new(0.0, 0.0, 1.0, 10.0);
        assert_eq!(m.correction(499.5, RATE, 0.0), None);
    }

    /// A restarted tune is re-anchored when its fresh sink appears, at the start position it was
    /// given plus what the sink has played: the decode stall is absorbed and the tune keeps its
    /// absolute position for the next correction (#1650).
    #[test]
    fn a_restarted_tune_is_re_anchored_to_its_fresh_sink() {
        let mut m = MusicSync::new(100.0, 2.0, 1.0, 10.0);
        assert!((m.expected(400.0, RATE) - 8.0).abs() < 1e-9);
        m.restart(8.0);
        assert_eq!(m.restart_at, Some(8.0));
        // The new sink shows up one tick later, a hair into the loop.
        m.restarted(401.0, 0.01);
        assert!(m.restart_at.is_none());
        assert!((m.expected(401.0, RATE) - 8.01).abs() < 1e-9);
        assert_eq!(
            m.correction(402.0, RATE, 0.01),
            None,
            "settling after the restart"
        );
        assert!((m.expected(451.0, RATE) - 9.01).abs() < 1e-9);
        // A later correction still names the tune's absolute position, not the sink's zero.
        m.restart(9.01);
        m.restarted(452.0, 0.02);
        assert!((m.expected(452.0, RATE) - 9.03).abs() < 1e-9);
    }

    /// The browser's restart keeps the voice's gain and pitch and starts it at the expected
    /// position (#1650).
    #[test]
    fn a_web_resync_restarts_the_voice_at_the_expected_position() {
        let mut mixer = Mixer::default();
        let target = SoundTarget::Builtin(SoundId(3));
        mixer.volume.insert(target, 0.5);
        mixer.speed.insert(target, 2.0);
        let settings = restart_settings(&Voice(target, 0.8, true), &mixer, 1.0, 0.5, 3.5);
        assert!(matches!(settings.mode, PlaybackMode::Loop));
        assert!((settings.volume.to_linear() - 0.4).abs() < 1e-6);
        assert!((settings.speed - 1.0).abs() < 1e-6);
        assert_eq!(settings.start_position, Some(Duration::from_secs_f64(3.5)));
        // Without a mixer volume, the package's own volume is the fallback.
        let other = SoundTarget::Builtin(SoundId(4));
        let kept = restart_settings(&Voice(other, 1.0, true), &mixer, 0.6, 1.0, 2.0);
        assert!((kept.volume.to_linear() - 0.6).abs() < 1e-6);
    }

    #[test]
    fn pitch_speeds_the_expected_position_and_a_pause_holds_it() {
        let mut m = MusicSync::new(0.0, 0.0, 1.0, 100.0);
        // 2 s at normal speed, then double speed for 2 s of ticks: 2 + 4 = 6 s.
        m.set_speed(100.0, RATE, 2.0);
        assert!((m.expected(200.0, RATE) - 6.0).abs() < 1e-9);
        // Paused at tick 200: still 6 s at tick 300; resumed at 300, 1 s of ticks at 2x later.
        m.set_paused(200.0, RATE, true);
        assert!((m.expected(300.0, RATE) - 6.0).abs() < 1e-9);
        assert_eq!(m.correction(300.0, RATE, 99.0), None);
        m.set_paused(300.0, RATE, false);
        assert!((m.expected(350.0, RATE) - 8.0).abs() < 1e-9);
    }

    #[test]
    fn a_shake_runs_its_ticks_and_then_stops() {
        let mut s = Shake::default();
        assert_eq!(s.offset(), Vec2::ZERO);
        s.tick(
            &[OutputEvent::Script(ScriptOutput::Shake {
                ticks: 2,
                strength: Real::new(4.0),
            })],
            true,
        );
        assert!(s.offset().length() <= 4.0 * 2f32.sqrt());
        assert_ne!(s.offset(), Vec2::ZERO);
        s.tick(&[], true);
        s.tick(&[], true);
        assert_eq!(s.offset(), Vec2::ZERO);
    }

    /// With `[accessibility] shake` off, a script `shake` moves nothing, and flipping it off
    /// stops a shake already running (#106).
    #[test]
    fn a_shake_is_ignored_when_the_setting_is_off() {
        let mut s = Shake::default();
        s.tick(
            &[OutputEvent::Script(ScriptOutput::Shake {
                ticks: 2,
                strength: Real::new(4.0),
            })],
            false,
        );
        assert_eq!(s.offset(), Vec2::ZERO, "off ignores a new shake");
        s.tick(
            &[OutputEvent::Script(ScriptOutput::Shake {
                ticks: 2,
                strength: Real::new(4.0),
            })],
            true,
        );
        assert_ne!(s.offset(), Vec2::ZERO, "on shakes");
        s.tick(&[], false);
        assert_eq!(s.offset(), Vec2::ZERO, "off stops a running shake");
    }

    /// Two runs of one package clone the same sound handles: the OGG bytes are copied once when
    /// the package opens, never per run.
    #[test]
    fn two_runs_sounds_share_the_packages_handles() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/audio.pkg");
        let pkg = crate::package::open(&dir, false).unwrap();
        assert!(!pkg.sound_bytes.is_empty(), "the fixture has sound files");
        let levels = Levels {
            music: 1.0,
            sound: 1.0,
        };
        let a = Sounds::new(&pkg, levels);
        let b = Sounds::new(&pkg, levels);
        assert_eq!(a.bytes.len(), pkg.sound_bytes.len());
        assert_eq!(b.bytes.len(), pkg.sound_bytes.len());
        for (name, bytes) in &pkg.sound_bytes {
            assert!(Arc::ptr_eq(bytes, a.bytes.get(name).unwrap()), "{name}");
            assert!(Arc::ptr_eq(bytes, b.bytes.get(name).unwrap()), "{name}");
        }
    }

    #[test]
    fn the_demo_package_starts_its_music_and_has_every_sound_file() {
        use iwbtg_sim::input::InputFrame;
        use iwbtg_sim::room::StartPoint;
        use iwbtg_sim::sim::{Sim, SimOptions};
        use iwbtg_sim::sound::DllMode;

        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/audio.pkg");
        let pkg = crate::package::open(&dir, false).unwrap();
        for s in &pkg.def.sounds {
            assert!(pkg.sound_bytes.contains_key(&s.name), "no file for {}", s.name);
        }
        let options = SimOptions {
            start: StartPoint::NewGame { difficulty: 0 },
            seed: 0,
            dll_mode: DllMode::Model,
            mode: iwbtg_sim::stripped::PlayMode::Original,
            map: None,
        };
        let mut sim = Sim::new(pkg.def.clone(), options).unwrap();
        let mut mixer = Mixer::default();
        let mut cmds = Vec::new();
        // The room start of the first room happens in `Sim::new`, before the first step.
        for cue in cues(&sim.world().output) {
            cmds.extend(mixer.handle(&pkg.def, &cue));
        }
        for _ in 0..3 {
            sim.step(InputFrame::EMPTY);
            for cue in cues(&sim.world().output) {
                cmds.extend(mixer.handle(&pkg.def, &cue));
            }
        }
        let theme = pkg.def.sounds.iter().position(|s| s.name == "theme").unwrap();
        let theme_length = pkg.def.sounds[theme].length_ticks;
        assert!(
            cmds.iter().any(|c| matches!(
                c,
                Cmd::Start { sound, looping: true, length_ticks, .. }
                    if sound.0 as usize == theme && *length_ticks == theme_length
            )),
            "the music start carries the sim event's duration: {cmds:?}"
        );
    }
}
