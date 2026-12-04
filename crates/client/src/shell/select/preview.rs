//! The picked game's music preview (#49): the toolbar's now-playing item, and the porter's
//! `[preview]` track looping from its start while that game is selected. A pick's Ogg is read on
//! a worker (`iwbtg-track`), never on the UI thread; a new pick or leaving select stops the old
//! one.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::Duration;

use bevy::audio::{AudioPlayer, AudioSource, PlaybackMode, PlaybackSettings, Volume};
use bevy::prelude::*;
use iwbtg_format::engine_pack;
use iwbtg_format::ids::EngineRef;

use super::library::Library;
use super::list::Selection;
use crate::audio::Levels;
use crate::ui::toolbar::NowPlaying;

/// The entity looping the preview's track.
#[derive(Component)]
struct Voice;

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
        }
    }
}

/// Adds the preview worker and its systems to the select screen.
pub(super) fn plugin(app: &mut App) {
    app.insert_resource(Tracks::start())
        .init_resource::<NowPlaying>()
        .add_systems(
            Update,
            (follow, poll)
                .chain()
                .run_if(in_state(crate::shell::AppScreen::Select)),
        )
        .add_systems(OnExit(crate::shell::AppScreen::Select), stop);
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
    for voice in &voices {
        commands.entity(voice).despawn();
    }
    tracks.generation = tracks.generation.wrapping_add(1);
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
    if let Some(jobs) = &tracks.jobs {
        let _ = jobs.send(Job {
            generation: tracks.generation,
            path: key.0,
            track: key.1,
        });
    }
}

/// Plays a worker's answer: the newest request's bytes become one looping voice at the music
/// level. Answers for a pick already replaced are dropped.
fn poll(
    tracks: Res<Tracks>,
    mut commands: Commands,
    mut assets: Option<ResMut<Assets<AudioSource>>>,
    levels: Option<Res<Levels>>,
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
                for voice in &voices {
                    commands.entity(voice).despawn();
                }
                let volume = levels.as_ref().map_or(1.0, |l| l.music);
                commands.spawn((
                    AudioPlayer::new(assets.add(AudioSource { bytes: bytes.into() })),
                    PlaybackSettings {
                        mode: PlaybackMode::Loop,
                        volume: Volume::Linear(volume),
                        start_position: (tracks.start > 0.0).then(|| Duration::from_secs_f64(tracks.start)),
                        ..default()
                    },
                    Voice,
                ));
            }
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
        }
    }
}

/// Leaving select stops the preview and clears the toolbar's item.
fn stop(
    mut tracks: ResMut<Tracks>,
    mut now: ResMut<NowPlaying>,
    mut commands: Commands,
    voices: Query<Entity, With<Voice>>,
) {
    tracks.generation = tracks.generation.wrapping_add(1);
    tracks.picked = None;
    now.0 = None;
    for voice in &voices {
        commands.entity(voice).despawn();
    }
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
