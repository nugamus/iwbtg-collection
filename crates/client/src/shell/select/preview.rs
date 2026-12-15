//! The picked game's music preview (#49): the toolbar's now-playing item, and the porter's
//! `[preview]` track looping from its start while that game is selected. A pick's Ogg is read on
//! a worker (`iwbtg-track`), never on the UI thread, and only once the pick has rested for
//! [`DWELL`] (#2100): holding Down through the list reads nothing on the way. A new voice fades
//! in over [`FADE`]; a replaced one, or the one playing when select is left, fades out. The main
//! menu plays [`MenuMusic`], the game its backdrop art comes from, through the same pipeline.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::Duration;

use bevy::audio::{
    AudioPlayer, AudioSink, AudioSinkPlayback, AudioSource, PlaybackMode, PlaybackSettings, Volume,
};
use bevy::prelude::*;
use iwbtg_format::engine_pack;
use iwbtg_format::ids::EngineRef;

use super::library::Library;
use super::list::Selection;
use crate::audio::Levels;
use crate::ui::toolbar::NowPlaying;

/// How long a pick rests before its track is read, seconds.
pub const DWELL: f32 = 0.25;
/// A preview's fade in and out, seconds (`motion::SCREEN`).
pub const FADE: f32 = crate::ui::tokens::motion::SCREEN;

/// The entity looping the preview's track.
#[derive(Component)]
struct Voice;

/// A voice's fade: `t` from 0 to 1, in or out. A faded-out voice is despawned.
#[derive(Component)]
struct Fade {
    t: f32,
    out: bool,
}

/// The gain of a fade at `t`.
fn gain(fade: &Fade) -> f32 {
    let t = fade.t.clamp(0.0, 1.0);
    if fade.out { 1.0 - t } else { t }
}

/// A job that waits for the pick to rest.
#[derive(Default)]
struct Dwell {
    job: Option<Job>,
    rested: f32,
}

impl Dwell {
    /// A new pick replaces the waiting one and starts the wait again.
    fn pick(&mut self, job: Job) {
        self.job = Some(job);
        self.rested = 0.0;
    }

    /// The job to send once it has waited [`DWELL`].
    fn tick(&mut self, dt: f32) -> Option<Job> {
        self.job.as_ref()?;
        self.rested += dt;
        if self.rested >= DWELL {
            self.job.take()
        } else {
            None
        }
    }
}

/// A track for the worker to read.
struct Job {
    generation: u64,
    path: PathBuf,
    track: String,
}

/// The worker's answer: the request it serves, and the Ogg bytes when the package has them.
type Answer = (u64, Option<Vec<u8>>);

/// The preview worker, and what the pick is playing.
#[derive(Resource)]
pub(super) struct Tracks {
    jobs: Option<Sender<Job>>,
    done: Mutex<Receiver<Answer>>,
    /// The newest request; an answer for an older one is dropped.
    generation: u64,
    /// The game and track the pick asked for, so a repeat does not read again.
    picked: Option<(PathBuf, String)>,
    /// Where the current track starts.
    start: f64,
    /// The newest pick's read, until the pick rests.
    dwell: Dwell,
}

impl Tracks {
    /// Starts the `iwbtg-track` worker. Without threads (the browser) there is no preview; the
    /// item stays hidden rather than naming a silent track.
    fn start() -> Tracks {
        let (job_tx, job_rx) = mpsc::channel::<Job>();
        let (done_tx, done_rx) = mpsc::channel::<Answer>();
        let spawned = std::thread::Builder::new()
            .name("iwbtg-track".to_owned())
            .spawn(move || {
                for job in job_rx {
                    let bytes = read(&job.path, &job.track);
                    if done_tx.send((job.generation, bytes)).is_err() {
                        break;
                    }
                }
            })
            .is_ok();
        Tracks {
            jobs: spawned.then_some(job_tx),
            done: Mutex::new(done_rx),
            generation: 0,
            picked: None,
            start: 0.0,
            dwell: Dwell::default(),
        }
    }
}

/// The main menu's game: its track plays behind the menu, as its key art does.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct MenuMusic {
    pub path: PathBuf,
    pub track: String,
    pub start: f64,
    /// What the toolbar's now-playing item says.
    pub text: String,
}

/// Adds the preview worker and its systems to the select screen and the main menu.
pub(super) fn plugin(app: &mut App) {
    use crate::shell::AppScreen;
    app.insert_resource(Tracks::start())
        .init_resource::<NowPlaying>()
        .add_systems(
            Update,
            (
                (follow, send, poll).chain().run_if(in_state(AppScreen::Select)),
                (menu, send, poll).chain().run_if(in_state(AppScreen::Menu)),
                fade,
            ),
        )
        .add_systems(OnExit(AppScreen::Select), stop)
        .add_systems(OnExit(AppScreen::Menu), stop);
}

/// The menu plays its game's track once it is known (it arrives with the menu's key art).
fn menu(
    music: Option<Res<MenuMusic>>,
    mut tracks: ResMut<Tracks>,
    mut now: ResMut<NowPlaying>,
    mut commands: Commands,
    voices: Query<Entity, With<Voice>>,
) {
    let Some(music) = music else {
        return;
    };
    let key = (music.path.clone(), music.track.clone());
    if tracks.picked.as_ref() == Some(&key) {
        return;
    }
    pick(
        &mut tracks,
        &mut now,
        &mut commands,
        &voices,
        Some((key, (music.text.clone(), music.start))),
    );
}

/// Follows the pick: stops the old track and asks the worker for the new one's bytes. The item
/// names the pick at once, even while the bytes are on their way.
fn follow(
    sel: Res<Selection>,
    lib: Option<Res<Library>>,
    mut tracks: ResMut<Tracks>,
    mut now: ResMut<NowPlaying>,
    mut commands: Commands,
    voices: Query<Entity, With<Voice>>,
) {
    if !sel.is_changed() {
        return;
    }
    let Some(lib) = lib else {
        return;
    };
    let Some(game) = lib.games.get(sel.game) else {
        return;
    };
    let picked = game.preview.as_ref().map(|p| {
        (
            (game.path.clone(), p.track.clone()),
            (format!("{} · {}", game.title, p.track), p.start_seconds),
        )
    });
    if picked.as_ref().map(|(key, _)| key) == tracks.picked.as_ref() {
        return;
    }
    pick(&mut tracks, &mut now, &mut commands, &voices, picked);
}

/// A game and track (and what the item says, and where it starts) to play, or none: the old
/// voice fades, the new read waits for [`DWELL`].
type Pick = Option<((PathBuf, String), (String, f64))>;

fn pick(
    tracks: &mut Tracks,
    now: &mut NowPlaying,
    commands: &mut Commands,
    voices: &Query<Entity, With<Voice>>,
    picked: Pick,
) {
    fade_out(commands, voices);
    tracks.generation = tracks.generation.wrapping_add(1);
    tracks.dwell = Dwell::default();
    let Some((key, (text, start))) = picked else {
        tracks.picked = None;
        now.0 = None;
        return;
    };
    // Without a worker the track cannot be read off the UI thread: leave it silent.
    if tracks.jobs.is_none() {
        tracks.picked = None;
        now.0 = None;
        return;
    }
    tracks.picked = Some(key.clone());
    tracks.start = start;
    now.0 = Some(text);
    let generation = tracks.generation;
    tracks.dwell.pick(Job {
        generation,
        path: key.0,
        track: key.1,
    });
}

/// Sends the pick's read once it has rested.
fn send(time: Res<Time<Real>>, mut tracks: ResMut<Tracks>) {
    if let Some(job) = tracks.dwell.tick(time.delta_secs())
        && let Some(jobs) = &tracks.jobs
    {
        let _ = jobs.send(job);
    }
}

/// Starts fading the playing voices out; they stop being the preview at once.
fn fade_out(commands: &mut Commands, voices: &Query<Entity, With<Voice>>) {
    for voice in voices {
        commands
            .entity(voice)
            .remove::<Voice>()
            .insert(Fade { t: 0.0, out: true });
    }
}

/// Moves the fades on, at the music level; a faded-out voice goes.
fn fade(
    time: Res<Time<Real>>,
    levels: Option<Res<Levels>>,
    mut commands: Commands,
    mut fades: Query<(Entity, &mut Fade, Option<&mut AudioSink>)>,
) {
    let music = levels.as_ref().map_or(1.0, |l| l.music);
    for (e, mut f, sink) in &mut fades {
        f.t += time.delta_secs() / FADE;
        if let Some(mut sink) = sink {
            sink.set_volume(Volume::Linear(music * gain(&f)));
        }
        if f.t >= 1.0 {
            if f.out {
                commands.entity(e).despawn();
            } else {
                commands.entity(e).remove::<Fade>();
            }
        }
    }
}

/// Plays a worker's answer: the newest request's bytes become one looping voice at the music
/// level. Answers for a pick already replaced are dropped.
fn poll(
    tracks: Res<Tracks>,
    mut commands: Commands,
    mut assets: Option<ResMut<Assets<AudioSource>>>,
    voices: Query<Entity, With<Voice>>,
) {
    loop {
        let next = {
            let rx = tracks
                .done
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            rx.try_recv()
        };
        match next {
            Ok((generation, bytes)) => {
                if generation != tracks.generation {
                    continue;
                }
                let Some(bytes) = bytes else {
                    continue;
                };
                let Some(assets) = assets.as_mut() else {
                    continue;
                };
                fade_out(&mut commands, &voices);
                commands.spawn((
                    AudioPlayer::new(assets.add(AudioSource { bytes: bytes.into() })),
                    PlaybackSettings {
                        mode: PlaybackMode::Loop,
                        // `fade` brings it up to the music level.
                        volume: Volume::Linear(0.0),
                        start_position: (tracks.start > 0.0).then(|| Duration::from_secs_f64(tracks.start)),
                        ..default()
                    },
                    Voice,
                    Fade { t: 0.0, out: false },
                ));
            }
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
        }
    }
}

/// Leaving select fades the preview out and clears the toolbar's item.
fn stop(
    mut tracks: ResMut<Tracks>,
    mut now: ResMut<NowPlaying>,
    mut commands: Commands,
    voices: Query<Entity, With<Voice>>,
) {
    tracks.generation = tracks.generation.wrapping_add(1);
    tracks.picked = None;
    tracks.dwell = Dwell::default();
    now.0 = None;
    fade_out(&mut commands, &voices);
}

/// The Ogg bytes of `track` in the package at `path`, read on the worker.
fn read(path: &Path, track: &str) -> Option<Vec<u8>> {
    let file = track_file(track)?;
    if crate::package::is_iwbz(path) {
        let handle = std::fs::File::open(path).ok()?;
        let mut archive = iwbtg_format::iwbz::Archive::open(handle).ok()?;
        let files = archive.read_selected(|name| name == file.as_str()).ok()?;
        return files.get(&file).map(|b| b.to_vec());
    }
    if let Ok(bytes) = std::fs::read(path.join(&file)) {
        return Some(bytes);
    }
    // A folder need not have bundled its engine pack yet: read it from the sibling `_engines`.
    let r = EngineRef::parse(track)?.ok()?;
    let sibling = path
        .parent()?
        .join("_engines")
        .join(r.pack)
        .join("music")
        .join(format!("{}.ogg", r.id));
    std::fs::read(sibling).ok()
}

/// The package path of `track`: `music/<id>.ogg`, or `engine/<pack>/music/<id>.ogg`.
fn track_file(track: &str) -> Option<String> {
    match EngineRef::parse(track) {
        Some(Ok(r)) => Some(format!("{}music/{}.ogg", engine_pack::pack_dir(r.pack), r.id)),
        Some(Err(_)) => None,
        None => Some(format!("music/{track}.ogg")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(i: u64) -> Job {
        Job {
            generation: i,
            path: PathBuf::from(format!("g{i}")),
            track: "t".to_owned(),
        }
    }

    /// Holding Down through 20 games, a pick every 50 ms, reads only where it stops.
    #[test]
    fn a_held_key_reads_only_where_it_stops() {
        let mut dwell = Dwell::default();
        let mut sent = Vec::new();
        for i in 0..20 {
            dwell.pick(job(i));
            sent.extend(dwell.tick(0.05).map(|j| j.generation));
        }
        for _ in 0..10 {
            sent.extend(dwell.tick(0.05).map(|j| j.generation));
        }
        assert_eq!(sent, vec![19]);
    }

    /// A fade goes from silence to full, or back, and never past either end.
    #[test]
    fn fades_run_between_silence_and_full() {
        let at = |t: f32, out: bool| gain(&Fade { t, out });
        assert_eq!((at(0.0, false), at(1.0, false), at(2.0, false)), (0.0, 1.0, 1.0));
        assert_eq!((at(0.0, true), at(1.0, true)), (1.0, 0.0));
    }
}
