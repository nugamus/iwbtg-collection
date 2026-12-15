//! UI sounds (m5 Section E, `e_sounds`; #488): a short synthesized tone per menu interaction,
//! made in code so the repo gains no audio file. All follow the Sound effects volume, are silent
//! under `--mute`/`IWBTG_MUTE`/an isolated run, and are dropped while the browser audio lock is
//! closed ([`super::unlock`]).
//!
//! Any screen reaches the sounds with [`post`], from any thread and before the app exists, the
//! way [`crate::ui::notice::post`] works. The queue is drained only when Bevy's `AudioPlugin` is
//! present (headless tests and screenshot scenes have no sound device and post harmlessly).

use std::num::NonZero;
use std::time::Duration;

use bevy::audio::{AddAudioSource, AudioPlayer, Decodable, PlaybackSettings, Source, Volume};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use super::unlock::{self, Lock};
use super::{Levels, Muted};

/// One interaction the design gives a sound. The note fixes the shape (rising or falling, higher
/// or lower), not an exact pitch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiSound {
    /// The pointer moves onto a button or a list row (never a row sliding under a still pointer).
    Hover,
    /// Enter, A or a click picks something.
    Select,
    /// Escape or Back steps out.
    Back,
    /// Time Attack picked in the mode switch: two notes rising.
    ModeTimeAttack,
    /// Classic picked: the same two notes falling.
    ModeClassic,
    /// A dropdown opens: two notes rising.
    DropdownOpen,
    /// A dropdown closes: two notes falling.
    DropdownClose,
    /// A switch turns on.
    ToggleOn,
    /// A switch turns off.
    ToggleOff,
    /// A slider crosses another 5 % boundary.
    SliderTick,
    /// A notice arrives.
    Notice,
    /// An error notice arrives (storage, drop, update): lower than [`UiSound::Notice`].
    NoticeError,
    /// A hold-to-confirm starts: a tone that rises until it completes or is released.
    HoldStart,
    /// The hold is let go or completes; [`UiSound::HoldStart`] stops.
    HoldStop,
    /// A leaderboard run is passed (#488, HUD sting).
    HudPass,
    /// The pace flash appears (#488, HUD sting).
    PaceFlash,
    /// A new personal best shows on the results page.
    NewPb,
    /// A key, controller or wheel moves a focus or selection one step: softer than
    /// [`UiSound::Hover`], at most [`MOVE_RATE`] a second while a key repeats (#2099).
    Move,
}

/// The most [`UiSound::Move`] ticks a second.
pub const MOVE_RATE: f64 = 30.0;

/// Every sound, for the tone-table test.
#[cfg(test)]
pub const ALL: [UiSound; 18] = [
    UiSound::Hover,
    UiSound::Select,
    UiSound::Back,
    UiSound::ModeTimeAttack,
    UiSound::ModeClassic,
    UiSound::DropdownOpen,
    UiSound::DropdownClose,
    UiSound::ToggleOn,
    UiSound::ToggleOff,
    UiSound::SliderTick,
    UiSound::Notice,
    UiSound::NoticeError,
    UiSound::HoldStart,
    UiSound::HoldStop,
    UiSound::HudPass,
    UiSound::PaceFlash,
    UiSound::NewPb,
    UiSound::Move,
];

/// One note: a sine gliding from `from` to `to` hertz over `ms`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub from: f32,
    pub to: f32,
    pub ms: u32,
}

/// A sound's notes, played one after another, and its own gain (on top of the volume setting).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub notes: &'static [Note],
    pub gain: f32,
}

const fn n(from: f32, to: f32, ms: u32) -> Note {
    Note { from, to, ms }
}

const fn tone(notes: &'static [Note], gain: f32) -> Tone {
    Tone { notes, gain }
}

const HOVER: Tone = tone(&[n(1800.0, 1800.0, 16)], 0.12);
const SELECT: Tone = tone(&[n(1200.0, 1500.0, 30)], 0.22);
const BACK: Tone = tone(&[n(800.0, 800.0, 35)], 0.22);
const MODE_TIME_ATTACK: Tone = tone(&[n(700.0, 700.0, 70), n(1050.0, 1050.0, 90)], 0.25);
const MODE_CLASSIC: Tone = tone(&[n(1050.0, 1050.0, 70), n(700.0, 700.0, 90)], 0.25);
const DROPDOWN_OPEN: Tone = tone(&[n(900.0, 900.0, 45), n(1300.0, 1300.0, 55)], 0.2);
const DROPDOWN_CLOSE: Tone = tone(&[n(1300.0, 1300.0, 45), n(900.0, 900.0, 55)], 0.2);
const TOGGLE_ON: Tone = tone(&[n(800.0, 800.0, 45), n(1300.0, 1300.0, 55)], 0.2);
const TOGGLE_OFF: Tone = tone(&[n(1300.0, 1300.0, 45), n(800.0, 800.0, 55)], 0.2);
const MOVE: Tone = tone(&[n(1500.0, 1500.0, 14)], 0.09);
const SLIDER_TICK: Tone = tone(&[n(2000.0, 2000.0, 12)], 0.1);
const NOTICE: Tone = tone(&[n(1400.0, 1400.0, 80), n(1850.0, 1850.0, 110)], 0.22);
const NOTICE_ERROR: Tone = tone(&[n(700.0, 700.0, 90), n(520.0, 520.0, 130)], 0.25);
const HOLD_START: Tone = tone(&[n(500.0, 1100.0, 700)], 0.2);
const HOLD_STOP: Tone = tone(&[n(700.0, 700.0, 35)], 0.15);
const HUD_PASS: Tone = tone(&[n(1100.0, 1100.0, 60), n(1700.0, 1700.0, 80)], 0.22);
const PACE_FLASH: Tone = tone(&[n(1700.0, 1700.0, 60), n(1100.0, 1100.0, 80)], 0.22);
const NEW_PB: Tone = tone(
    &[n(784.0, 784.0, 110), n(988.0, 988.0, 110), n(1319.0, 1319.0, 160)],
    0.25,
);

impl UiSound {
    /// The sound for picking a play mode: rising for Time Attack, falling for Classic.
    pub fn mode(mode: crate::ui::mode::Mode) -> UiSound {
        match mode {
            crate::ui::mode::Mode::TimeAttack => UiSound::ModeTimeAttack,
            crate::ui::mode::Mode::Classic => UiSound::ModeClassic,
        }
    }

    /// The sound's notes and gain.
    pub fn tone(self) -> Tone {
        match self {
            UiSound::Hover => HOVER,
            UiSound::Select => SELECT,
            UiSound::Back => BACK,
            UiSound::ModeTimeAttack => MODE_TIME_ATTACK,
            UiSound::ModeClassic => MODE_CLASSIC,
            UiSound::DropdownOpen => DROPDOWN_OPEN,
            UiSound::DropdownClose => DROPDOWN_CLOSE,
            UiSound::ToggleOn => TOGGLE_ON,
            UiSound::ToggleOff => TOGGLE_OFF,
            UiSound::SliderTick => SLIDER_TICK,
            UiSound::Notice => NOTICE,
            UiSound::NoticeError => NOTICE_ERROR,
            UiSound::HoldStart => HOLD_START,
            UiSound::HoldStop => HOLD_STOP,
            UiSound::HudPass => HUD_PASS,
            UiSound::PaceFlash => PACE_FLASH,
            UiSound::NewPb => NEW_PB,
            UiSound::Move => MOVE,
        }
    }
}

/// Posts a sound. Played on the next frame when a sound device is present; harmless otherwise.
pub fn post(sound: UiSound) {
    if let Ok(mut q) = QUEUE.lock() {
        q.push(sound);
    }
}

static QUEUE: std::sync::Mutex<Vec<UiSound>> = std::sync::Mutex::new(Vec::new());

fn take() -> Vec<UiSound> {
    QUEUE
        .lock()
        .map(|mut q| std::mem::take(&mut *q))
        .unwrap_or_default()
}

/// Empties the queue between headless scenes, like `ui::notice::clear_queue_for_tests`.
#[cfg(test)]
pub(crate) fn clear_queue_for_tests() {
    let _ = take();
}

/// The sounds posted since the last take (the wiring tests).
#[cfg(test)]
pub(crate) fn take_for_tests() -> Vec<UiSound> {
    take()
}

/// The volume a UI sound plays at: master × sound effects, zero when muted.
pub fn gain(settings: &crate::settings::Settings, muted: bool) -> f32 {
    Levels::new(settings, muted).gain(false) * settings.interface_volume as f32
        / crate::settings::MAX_VOLUME as f32
}

/// The UI sound's asset: its [`UiSound`], decoded into samples on demand.
#[derive(Asset, TypePath, Clone, Copy, Debug)]
pub struct UiTone(pub UiSound);

/// The sample rate of every UI tone.
const RATE: u32 = 44_100;

/// A tone's samples.
pub struct Samples {
    sound: UiSound,
    at: u32,
}

impl Iterator for Samples {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let tone = self.sound.tone();
        let total: u32 = tone.notes.iter().map(|n| n.ms).sum();
        let len = total * RATE / 1000;
        let index = self.at;
        self.at += 1;
        if index >= len {
            return None;
        }
        // The note under this sample and how far into it the sample is.
        let at_ms = index as f32 * 1000.0 / RATE as f32;
        let mut start = 0.0;
        for note in tone.notes {
            let end = start + note.ms as f32;
            if at_ms < end {
                let k = (at_ms - start) / note.ms.max(1) as f32;
                let hz = note.from + (note.to - note.from) * k;
                let t = at_ms / 1000.0;
                let full = total as f32 / 1000.0;
                // A short fade in and out so a blip starts and ends without a click.
                let fade = 0.003;
                let env = (t / fade).min(1.0).min(((full - t) / fade).min(1.0)).max(0.0);
                return Some((t * hz * std::f32::consts::TAU).sin() * env * tone.gain);
            }
            start = end;
        }
        Some(0.0)
    }
}

impl Source for Samples {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> NonZero<u16> {
        NonZero::new(1).expect("one channel")
    }

    fn sample_rate(&self) -> NonZero<u32> {
        NonZero::new(RATE).expect("a sample rate")
    }

    fn total_duration(&self) -> Option<Duration> {
        let total: u32 = self.sound.tone().notes.iter().map(|n| n.ms).sum();
        Some(Duration::from_millis(u64::from(total)))
    }
}

impl Decodable for UiTone {
    type Decoder = Samples;

    fn decoder(&self) -> Samples {
        Samples { sound: self.0, at: 0 }
    }
}

/// The rising hold tone's voice, stopped when the hold ends.
#[derive(Component)]
struct HoldTone;

/// Adds the tone source and the systems, only when a sound device exists.
pub(super) fn plugin(app: &mut App) {
    if !app.is_plugin_added::<bevy::audio::AudioPlugin>() {
        return;
    }
    app.add_message::<bevy::window::CursorMoved>()
        .add_audio_source::<UiTone>()
        .add_systems(Update, (hover_ticks, play))
        .add_observer(select_on_activate);
}

/// A tick when the pointer moves onto a button or a list row (the only nodes given `Hovered`).
/// The change filter means a held hover ticks once, not every frame. A row that slides under a
/// still pointer (game select's list after Down) does not tick: the pointer must have moved this
/// frame or the one before (#2099).
fn hover_ticks(
    hovers: Query<&Hovered, Changed<Hovered>>,
    mut moved: MessageReader<bevy::window::CursorMoved>,
    mut recent: Local<u8>,
) {
    if moved.read().count() > 0 {
        *recent = 2;
    } else {
        *recent = recent.saturating_sub(1);
    }
    if *recent > 0 && hovers.iter().any(Hovered::get) {
        post(UiSound::Hover);
    }
}

/// Enter, A or a click picks a control: one select click. The controls with a sound of their own
/// (a switch, a mode tab, a band button, a dropdown) are skipped.
#[allow(clippy::type_complexity, reason = "the controls with a sound of their own")]
fn select_on_activate(
    activate: On<Activate>,
    parts: Query<(
        Has<crate::ui::widgets::Switch>,
        Has<crate::ui::toolbar::ModeTab>,
        Has<crate::shell::menu::BandButton>,
        Has<crate::shell::select::controls::Dropdown>,
        Has<crate::settings_screen::Hit>,
        Option<&ChildOf>,
    )>,
    parents: Query<Has<crate::shell::select::controls::Dropdown>>,
) {
    let Ok((switch, tab, band, drop, hit, parent)) = parts.get(activate.entity) else {
        return;
    };
    // A dropdown's control is the button under its `Dropdown` holder.
    let in_dropdown = drop || parent.is_some_and(|p| parents.get(p.parent()).is_ok_and(|holder| holder));
    if !switch && !tab && !band && !hit && !in_dropdown {
        post(UiSound::Select);
    }
}

/// Keeps at most one [`UiSound::Move`] a frame and [`MOVE_RATE`] a second (`last`: when the last
/// one played).
fn limit_moves(posted: &mut Vec<UiSound>, now: f64, last: &mut Option<f64>) {
    let mut moved = false;
    posted.retain(|s| {
        if *s != UiSound::Move {
            return true;
        }
        let keep = !moved && last.is_none_or(|t| now - t >= 1.0 / MOVE_RATE - 1e-6);
        moved |= keep;
        keep
    });
    if moved {
        *last = Some(now);
    }
}

/// One sound per kind a frame, and a Back takes the place of a Select (#2099): the kit posts
/// Select for every button it activates, and a screen that also posts for the same press (Select,
/// or Back for a button that goes back) must not sound twice.
fn settle(posted: &mut Vec<UiSound>) {
    let back = posted.contains(&UiSound::Back);
    let mut seen = Vec::new();
    posted.retain(|s| {
        if (back && *s == UiSound::Select) || seen.contains(s) {
            return false;
        }
        seen.push(*s);
        true
    });
}

/// Plays what was posted, at the settings' sound volume, unless muted or still locked.
fn play(
    mut commands: Commands,
    mut tones: ResMut<Assets<UiTone>>,
    holds: Query<Entity, With<HoldTone>>,
    mute: Option<Res<Muted>>,
    lock: Option<Res<Lock>>,
    time: Res<Time<Real>>,
    mut last_move: Local<Option<f64>>,
) {
    let mut posted = take();
    if posted.is_empty() {
        return;
    }
    limit_moves(&mut posted, time.elapsed_secs_f64(), &mut last_move);
    settle(&mut posted);
    let muted = mute.is_some_and(|m| m.0) || crate::settings::isolated();
    let gain = gain(&crate::settings::get(), muted);
    for sound in posted {
        if sound == UiSound::HoldStop {
            for voice in &holds {
                commands.entity(voice).despawn();
            }
        }
        if gain <= 0.0 {
            continue;
        }
        if unlock::start(lock.as_deref(), false) == unlock::Start::Drop {
            // The browser's first key or click has not opened the audio yet.
            continue;
        }
        let tone = sound.tone();
        let mut voice = commands.spawn((
            AudioPlayer(tones.add(UiTone(sound))),
            PlaybackSettings::DESPAWN.with_volume(Volume::Linear(gain * tone.gain)),
        ));
        if sound == UiSound::HoldStart {
            voice.insert(HoldTone);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    /// The first and last note of a tone, for the rising/falling pairs.
    fn rise(t: Tone) -> f32 {
        t.notes.last().expect("a note").to - t.notes.first().expect("a note").from
    }

    /// Interface volume scales the UI sounds only: 0 mutes them, game sound keeps its level
    /// (#2098).
    #[test]
    fn interface_volume_scales_only_ui_sounds() {
        let full = Settings::default();
        let quiet = Settings {
            interface_volume: 0,
            ..Settings::default()
        };
        assert!(gain(&full, false) > 0.0);
        assert_eq!(gain(&quiet, false), 0.0);
        assert_eq!(
            Levels::new(&quiet, false).gain(false),
            Levels::new(&full, false).gain(false)
        );
    }

    /// A press the kit and the screen both sound plays once; going back sounds Back only.
    #[test]
    fn a_press_sounds_once() {
        let mut posted = vec![UiSound::Select, UiSound::Select, UiSound::ToggleOn];
        settle(&mut posted);
        assert_eq!(posted, [UiSound::Select, UiSound::ToggleOn]);
        let mut posted = vec![UiSound::Select, UiSound::Back];
        settle(&mut posted);
        assert_eq!(posted, [UiSound::Back]);
    }

    /// Move ticks: one a frame, at most `MOVE_RATE` a second, whatever else plays (#2099).
    #[test]
    fn move_ticks_are_rate_limited() {
        let mut last = None;
        let mut posted = vec![UiSound::Move, UiSound::Move, UiSound::Select];
        limit_moves(&mut posted, 1.0, &mut last);
        assert_eq!(posted, [UiSound::Move, UiSound::Select]);
        let mut posted = vec![UiSound::Move];
        limit_moves(&mut posted, 1.01, &mut last);
        assert!(posted.is_empty(), "10 ms later: too soon");
        let mut posted = vec![UiSound::Move];
        limit_moves(&mut posted, 1.0 + 1.0 / MOVE_RATE, &mut last);
        assert_eq!(posted, [UiSound::Move]);
    }

    /// A row that slides under a still pointer does not tick; moving onto one does (#2099).
    #[test]
    fn hover_ticks_only_when_the_pointer_moved() {
        let mut app = App::new();
        app.add_message::<bevy::window::CursorMoved>()
            .add_systems(Update, hover_ticks);
        clear_queue_for_tests();
        let row = app.world_mut().spawn(Hovered(false)).id();
        app.update();
        for _ in 0..5 {
            app.world_mut().entity_mut(row).insert(Hovered(false));
            app.update();
            app.world_mut().entity_mut(row).insert(Hovered(true));
            app.update();
        }
        assert!(!take_for_tests().contains(&UiSound::Hover), "a still pointer");
        app.world_mut().entity_mut(row).insert(Hovered(false));
        app.update();
        app.world_mut().write_message(bevy::window::CursorMoved {
            window: Entity::PLACEHOLDER,
            position: Vec2::ZERO,
            delta: None,
        });
        app.world_mut().entity_mut(row).insert(Hovered(true));
        app.update();
        assert!(
            take_for_tests().contains(&UiSound::Hover),
            "the pointer moved onto it"
        );
    }

    /// Every interaction maps to a non-empty tone, and the pairs the note names rise or fall.
    #[test]
    fn each_interaction_has_its_tone() {
        for sound in ALL {
            let tone = sound.tone();
            assert!(!tone.notes.is_empty(), "{sound:?} has no tone");
            assert!(
                tone.notes.iter().all(|n| n.ms > 0 && n.from > 0.0 && n.to > 0.0),
                "{sound:?} has an empty note"
            );
            assert!(tone.gain > 0.0, "{sound:?} is silent");
        }
        assert!(rise(UiSound::ModeTimeAttack.tone()) > 0.0, "Time Attack rises");
        assert!(rise(UiSound::ModeClassic.tone()) < 0.0, "Classic falls");
        assert!(rise(UiSound::DropdownOpen.tone()) > 0.0);
        assert!(rise(UiSound::DropdownClose.tone()) < 0.0);
        assert!(rise(UiSound::ToggleOn.tone()) > 0.0);
        assert!(rise(UiSound::ToggleOff.tone()) < 0.0);
        assert!(rise(UiSound::HudPass.tone()) > 0.0);
        assert!(rise(UiSound::PaceFlash.tone()) < 0.0);
        assert!(
            UiSound::Notice.tone().notes[0].from > UiSound::NoticeError.tone().notes[0].from,
            "the error chime is lower"
        );
    }

    /// The gain is master × sound effects, and mute silences every sound.
    #[test]
    fn ui_sounds_follow_master_times_sound_effects_and_mute() {
        let s = Settings {
            master_volume: 50,
            sound_volume: 40,
            music_volume: 100,
            ..Settings::default()
        };
        assert!((gain(&s, false) - 0.2).abs() < 1e-6);
        assert_eq!(gain(&s, true), 0.0);
        let off = Settings {
            master_volume: 0,
            ..Settings::default()
        };
        assert_eq!(gain(&off, false), 0.0);
        assert_eq!(gain(&Settings::default(), true), 0.0);
    }

    /// A one-shot is dropped, not held, while the browser audio lock is closed.
    #[test]
    fn one_shots_are_dropped_while_the_web_lock_is_closed() {
        let locked = Lock::new(true);
        assert_eq!(unlock::start(Some(&locked), false), unlock::Start::Drop);
        assert_eq!(unlock::start(Some(&Lock::new(false)), false), unlock::Start::Play);
    }

    /// The HUD sting is a file-only setting, off by default.
    #[test]
    fn the_hud_sting_is_off_by_default() {
        assert!(!Settings::default().hud_sting);
    }

    /// A tone is a short, bounded blip: no sample leaves ±1 and it lasts tens of milliseconds.
    #[test]
    fn a_tone_is_bounded_and_short() {
        let samples: Vec<f32> = Samples {
            sound: UiSound::Hover,
            at: 0,
        }
        .collect();
        assert!(samples.len() >= RATE as usize / 100, "a sample or two");
        assert!(samples.len() <= RATE as usize / 10, "under 100 ms");
        assert!(samples.iter().all(|s| s.abs() <= 1.0));
        assert!(samples.iter().any(|s| s.abs() > 0.05), "it is audible");
    }

    /// A tone's duration is the sum of its notes.
    #[test]
    fn a_tones_duration_is_its_notes() {
        let samples = Samples {
            sound: UiSound::NewPb,
            at: 0,
        };
        let expected: u32 = NEW_PB.notes.iter().map(|n| n.ms).sum();
        assert_eq!(
            samples.total_duration(),
            Some(Duration::from_millis(u64::from(expected)))
        );
        assert_eq!(samples.count(), (expected * RATE / 1000) as usize);
    }

    /// The queue keeps the posts in order and empties when taken.
    #[test]
    fn posts_queue_in_order() {
        clear_queue_for_tests();
        post(UiSound::Back);
        post(UiSound::Select);
        assert_eq!(take_for_tests(), vec![UiSound::Back, UiSound::Select]);
        assert!(take_for_tests().is_empty());
    }
}
