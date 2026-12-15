//! Audio offset calibration (m5 C7, #464), from Settings → Audio → Audio offset.
//!
//! A click track plays at 120 BPM ([`ClickTrack`], made here: no sound file). You tap Space, Z
//! or A on each click you hear; each tap lands on the strip, early left and late right, by how
//! far it is from the nearest beat of the picture's clock (the ring pulses on that beat). The
//! suggestion is the median of the last [`KEEP`] taps. Enter uses it as the saved audio offset,
//! R starts over, Escape goes back. The offset only holds sound back (0 to 500 ms), so early taps
//! cannot be matched: the page then says so instead of suggesting a value. The offset never
//! changes timing or records: music sync and replays count ticks.

use std::num::NonZero;
use std::time::Duration;

use bevy::audio::{AddAudioSource, Decodable, PlaybackSettings, Source, Volume};
use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use crate::locale;
use crate::settings;
use crate::ui::fonts::Type;
use crate::ui::shape::Shape;
use crate::ui::tokens;
use crate::ui::widgets::{ButtonKind, button_with, text};

/// The click's tempo: a beat every 500 ms (120 BPM).
pub const BEAT_SECONDS: f64 = 0.5;
/// The taps the suggestion reads: the last 16.
pub const KEEP: usize = 16;
/// The strip's reach either side of the beat, in ms.
const STRIP_MS: f32 = 100.0;
/// The click track's sample rate.
const RATE: u32 = 44_100;

/// An endless click track: a short 1.5 kHz blip at the start of every beat.
#[derive(Asset, TypePath, Clone, Copy, Debug, Default)]
pub struct ClickTrack;

/// The click track's samples.
pub struct Clicks {
    i: u64,
}

impl Iterator for Clicks {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let period = (f64::from(RATE) * BEAT_SECONDS) as u64;
        let at = self.i % period;
        self.i += 1;
        // 30 ms, fading out.
        let len = u64::from(RATE) * 30 / 1000;
        if at >= len {
            return Some(0.0);
        }
        let t = at as f32 / RATE as f32;
        let fade = 1.0 - at as f32 / len as f32;
        Some((t * 1500.0 * std::f32::consts::TAU).sin() * fade * 0.6)
    }
}

impl Source for Clicks {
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
        None
    }
}

impl Decodable for ClickTrack {
    type Decoder = Clicks;

    fn decoder(&self) -> Clicks {
        Clicks { i: 0 }
    }
}

/// The page's state.
#[derive(Resource, Debug, Default)]
pub struct Calibrate {
    pub open: bool,
    /// When the click track started, in real seconds (`Time<Real>` elapsed): beat `k` is at
    /// `start + k * BEAT_SECONDS`.
    start: Option<f64>,
    /// Each tap's distance to the nearest beat, ms (negative: early), the last [`KEEP`].
    pub taps: Vec<f32>,
    /// The `settings.calibrate` scene: sample taps, no clock.
    preview: bool,
}

impl Calibrate {
    /// Opens it with no taps; the click track starts on the next frame.
    pub fn open(&mut self) {
        self.open = true;
        self.start = None;
        self.taps.clear();
    }

    /// Notes a tap at real time `now`.
    pub fn tap(&mut self, now: f64) {
        let Some(start) = self.start else {
            return;
        };
        self.taps.push(nearest_beat_ms(now - start));
        if self.taps.len() > KEEP {
            self.taps.remove(0);
        }
    }
}

/// How far `since` (seconds from the first beat) is from the nearest beat, in ms: negative when
/// before it.
pub fn nearest_beat_ms(since: f64) -> f32 {
    let beat = BEAT_SECONDS;
    let phase = since.rem_euclid(beat);
    let d = if phase > beat / 2.0 { phase - beat } else { phase };
    (d * 1000.0) as f32
}

/// The median of the taps and their spread (half the range of the middle half), ms.
pub fn median(taps: &[f32]) -> Option<(f32, f32)> {
    if taps.is_empty() {
        return None;
    }
    let mut v = taps.to_vec();
    v.sort_by(f32::total_cmp);
    let n = v.len();
    let m = if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    };
    let (lo, hi) = (v[n / 4], v[(3 * n / 4).min(n - 1)]);
    Some((m, (hi - lo) / 2.0))
}

/// The offset to use for a median: the median rounded, when the taps are late and it fits the
/// setting's range; `None` when they are early (the offset cannot bring sound forward).
pub fn suggestion(median: f32) -> Option<u32> {
    (median >= 0.0).then(|| (median.round() as u32).min(settings::MAX_AUDIO_OFFSET_MS))
}

/// The page's parts that follow the clock and the taps.
#[derive(Component)]
struct Root;
#[derive(Component)]
struct Ring;
#[derive(Component)]
struct BeatDot(usize);
#[derive(Component)]
struct TapDots;
#[derive(Component)]
struct MedianLine;
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Line {
    Land,
    LandNote,
    Now,
    NowNote,
    Use,
}
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Press {
    Use,
    Again,
}
/// The click track's player.
#[derive(Component)]
struct Player;

pub fn plugin(app: &mut App, preview: bool) {
    let mut state = Calibrate::default();
    if preview {
        state.open = true;
        state.preview = true;
        state.taps = vec![
            31.0, 22.0, 27.0, 35.0, 18.0, 29.0, 26.0, 24.0, 33.0, 27.0, 20.0, 30.0, 28.0, 25.0, 36.0, 23.0,
        ];
    }
    if app.is_plugin_added::<bevy::audio::AudioPlugin>() {
        app.add_audio_source::<ClickTrack>();
    }
    app.insert_resource(state)
        .add_observer(on_press)
        .add_systems(Update, (keys, show, looks).chain().in_set(Systems));
}

/// The page's systems: the settings overlay's run before them, so the key that opened or closed
/// the page is read once.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Systems;

/// Whether the page is closed (the settings overlay's keys wait while it is open).
pub fn closed(c: Option<Res<Calibrate>>) -> bool {
    !c.is_some_and(|c| c.open)
}

fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    pads: Option<Res<ButtonInput<GamepadButton>>>,
    time: Res<Time<Real>>,
    mut cal: ResMut<Calibrate>,
) {
    if !cal.open {
        return;
    }
    let now = time.elapsed_secs_f64();
    let pad_tap = pads.is_some_and(|p| p.just_pressed(GamepadButton::South));
    if keys.any_just_pressed([KeyCode::Space, KeyCode::KeyZ, KeyCode::KeyA]) || pad_tap {
        cal.tap(now);
    }
    if keys.just_pressed(KeyCode::KeyR) {
        cal.taps.clear();
    }
    if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) {
        use_suggestion(&mut cal);
    }
    if keys.just_pressed(KeyCode::Escape) {
        cal.open = false;
    }
}

/// Saves the suggestion as the audio offset and closes the page.
fn use_suggestion(cal: &mut Calibrate) {
    if let Some(ms) = median(&cal.taps).and_then(|(m, _)| suggestion(m)) {
        settings::update(|s| s.audio_offset_ms = ms);
        cal.open = false;
    }
}

fn on_press(activate: On<Activate>, presses: Query<&Press>, mut cal: ResMut<Calibrate>) {
    match presses.get(activate.entity) {
        Ok(Press::Use) => use_suggestion(&mut cal),
        Ok(Press::Again) => cal.taps.clear(),
        Err(_) => {}
    }
}

/// Builds the page on open and takes it and the click track away on close.
fn show(
    mut commands: Commands,
    mut cal: ResMut<Calibrate>,
    time: Res<Time<Real>>,
    roots: Query<Entity, With<Root>>,
    players: Query<Entity, With<Player>>,
    mut clicks: Option<ResMut<Assets<ClickTrack>>>,
    mut images: ResMut<Assets<Image>>,
) {
    if !cal.open {
        for e in roots.iter().chain(&players) {
            commands.entity(e).despawn();
        }
        return;
    }
    if cal.start.is_none() && !cal.preview {
        cal.start = Some(time.elapsed_secs_f64());
        if let Some(clicks) = clicks.as_deref_mut() {
            let s = settings::get();
            let volume = s.master_volume as f32 / 100.0 * s.sound_volume as f32 / 100.0;
            commands.spawn((
                AudioPlayer(clicks.add(ClickTrack)),
                PlaybackSettings::DESPAWN.with_volume(Volume::Linear(volume)),
                Player,
            ));
        }
    }
    if !roots.is_empty() {
        return;
    }
    let fruit = images.add(crate::pause::to_bevy(&crate::pause::bundled_fruit()));
    commands.spawn(page(fruit));
}

fn caps(s: &str) -> impl Bundle + use<> {
    text(s, Type::LABEL, tokens::MUTED)
}

fn page(fruit: Handle<Image>) -> impl Bundle {
    let big = Type::barlow(34.0, 700);
    let note = Type::barlow(14.0, 400);
    (
        Root,
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            padding: UiRect::top(Val::Px(64.0)),
            ..default()
        },
        BackgroundColor(tokens::GROUND),
        GlobalZIndex(70),
        crate::pause::OverPause,
        children![
            (
                text(
                    locale::text("calibrate_title"),
                    Type::condensed(56.0, 700).italic(),
                    tokens::INK
                ),
                TextLayout::no_wrap(),
            ),
            (
                Node {
                    margin: UiRect::top(Val::Px(10.0)),
                    ..default()
                },
                children![text(
                    locale::text("calibrate_how"),
                    Type::barlow(18.0, 400),
                    tokens::SOFT
                )],
            ),
            // The ring and the fruit.
            (
                Node {
                    width: Val::Px(300.0),
                    height: Val::Px(300.0),
                    margin: UiRect::top(Val::Px(50.0)),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
                children![
                    (
                        Ring,
                        Node {
                            position_type: PositionType::Absolute,
                            width: Val::Percent(100.0),
                            height: Val::Percent(100.0),
                            border: UiRect::all(Val::Px(6.0)),
                            border_radius: BorderRadius::MAX,
                            ..default()
                        },
                        BorderColor::all(tokens::ACCENT),
                        UiTransform::default(),
                    ),
                    (
                        Node {
                            width: Val::Px(180.0),
                            height: Val::Px(180.0),
                            border_radius: BorderRadius::MAX,
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            ..default()
                        },
                        BackgroundColor(tokens::ACCENT.with_alpha(0.2)),
                        children![(
                            Node {
                                width: Val::Px(84.0),
                                height: Val::Px(96.0),
                                ..default()
                            },
                            ImageNode {
                                image: fruit,
                                rect: Some(Rect::new(
                                    0.0,
                                    0.0,
                                    crate::pause::FRUIT.x as f32,
                                    crate::pause::FRUIT.y as f32
                                )),
                                ..default()
                            },
                        )],
                    ),
                ],
            ),
            // Eight beats, the current one lit.
            (
                Node {
                    column_gap: Val::Px(14.0),
                    margin: UiRect::top(Val::Px(20.0)),
                    ..default()
                },
                Children::spawn(bevy::ecs::spawn::SpawnIter((0..8).map(|i| (
                    BeatDot(i),
                    Node {
                        width: Val::Px(16.0),
                        height: Val::Px(16.0),
                        ..default()
                    },
                    Shape {
                        radius: 4.0,
                        ..Shape::fill(tokens::white(0.14))
                    },
                )))),
            ),
            // The tap strip.
            (
                Node {
                    width: Val::Px(1000.0),
                    margin: UiRect::top(Val::Px(56.0)),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(10.0),
                    ..default()
                },
                children![
                    (
                        Node {
                            height: Val::Px(80.0),
                            border_radius: BorderRadius::all(Val::Px(10.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(12.0 / 255.0, 14.0 / 255.0, 22.0 / 255.0, 0.7)),
                        children![
                            (
                                Node {
                                    position_type: PositionType::Absolute,
                                    left: Val::Percent(50.0),
                                    top: Val::Px(10.0),
                                    bottom: Val::Px(10.0),
                                    width: Val::Px(2.0),
                                    ..default()
                                },
                                BackgroundColor(Color::WHITE),
                            ),
                            (
                                MedianLine,
                                Node {
                                    position_type: PositionType::Absolute,
                                    left: Val::Percent(50.0),
                                    top: Val::Px(4.0),
                                    bottom: Val::Px(4.0),
                                    width: Val::Px(3.0),
                                    margin: UiRect::left(Val::Px(-1.0)),
                                    display: Display::None,
                                    ..default()
                                },
                                BackgroundColor(tokens::ACCENT),
                            ),
                            (
                                TapDots,
                                Node {
                                    position_type: PositionType::Absolute,
                                    width: Val::Percent(100.0),
                                    height: Val::Percent(100.0),
                                    ..default()
                                },
                            ),
                        ],
                    ),
                    (
                        Node {
                            justify_content: JustifyContent::SpaceBetween,
                            ..default()
                        },
                        children![
                            text(locale::text("calibrate_early"), note, tokens::MUTED),
                            text(locale::text("calibrate_on_beat"), note, tokens::MUTED),
                            text(locale::text("calibrate_late"), note, tokens::MUTED),
                        ],
                    ),
                ],
            ),
            // The numbers and the buttons.
            (
                Node {
                    width: Val::Px(1000.0),
                    margin: UiRect::top(Val::Px(40.0)),
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(30.0),
                    ..default()
                },
                children![
                    (
                        Node {
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(2.0),
                            ..default()
                        },
                        children![
                            caps(locale::text("calibrate_land")),
                            (text("", big, tokens::INK), Line::Land),
                            (text("", note, tokens::MUTED), Line::LandNote),
                        ],
                    ),
                    (
                        Node {
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(2.0),
                            ..default()
                        },
                        children![
                            caps(locale::text("calibrate_now")),
                            (text("", big, tokens::SOFT), Line::Now),
                            (text("", note, tokens::MUTED), Line::NowNote),
                        ],
                    ),
                    (Node {
                        flex_grow: 1.0,
                        ..default()
                    },),
                    (
                        button_with(
                            ButtonKind::Primary,
                            56.0,
                            30.0,
                            (text("", Type::barlow(19.0, 700), tokens::INK), Line::Use),
                        ),
                        Press::Use,
                    ),
                    (
                        button_with(
                            ButtonKind::Secondary,
                            56.0,
                            22.0,
                            text(
                                locale::text("calibrate_again"),
                                Type::barlow(17.0, 700),
                                tokens::INK
                            ),
                        ),
                        Press::Again,
                    ),
                ],
            ),
            (
                Node {
                    width: Val::Px(1000.0),
                    margin: UiRect::top(Val::Px(30.0)),
                    ..default()
                },
                children![text(
                    locale::text("calibrate_note"),
                    Type::barlow(15.0, 400),
                    tokens::MUTED
                )],
            ),
            (
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(64.0),
                    bottom: Val::Px(26.0),
                    ..default()
                },
                children![crate::ui::hints::hints(&[
                    (crate::ui::hints::SPACE, locale::text("calibrate_hint_tap")),
                    (crate::ui::hints::ENTER, locale::text("calibrate_hint_use")),
                    (
                        crate::ui::hints::key_of(KeyCode::KeyR).as_str(),
                        locale::text("calibrate_again")
                    ),
                    (crate::ui::hints::ESC, locale::text("pause_hint_back")),
                ])],
            ),
        ],
    )
}

/// The ring pulses on the picture's beat; the beat dots step; the taps, the median and the
/// numbers follow the taps.
#[allow(clippy::too_many_arguments, reason = "the page's live parts")]
#[allow(clippy::type_complexity, reason = "the page's live parts")]
fn looks(
    mut commands: Commands,
    cal: Res<Calibrate>,
    time: Res<Time<Real>>,
    mut ring: Query<(&mut UiTransform, &mut BorderColor), With<Ring>>,
    mut dots: Query<(&BeatDot, &mut Shape)>,
    strip: Query<(Entity, Option<&Children>), With<TapDots>>,
    mut median_line: Query<&mut Node, (With<MedianLine>, Without<TapDots>)>,
    mut lines: Query<(&Line, &mut Text)>,
    mut seen: Local<Option<Vec<f32>>>,
) {
    if !cal.open {
        *seen = None;
        return;
    }
    // The beat as the picture sees it.
    let since = cal
        .start
        .map_or(BEAT_SECONDS * 5.2, |s| time.elapsed_secs_f64() - s)
        .max(0.0);
    let phase = (since / BEAT_SECONDS).fract() as f32;
    let beat = (since / BEAT_SECONDS) as usize % 8;
    for (mut t, mut border) in &mut ring {
        t.scale = Vec2::splat(1.0 + 0.5 * (phase / 0.7).min(1.0));
        let a = (1.0 - phase / 0.7).max(0.0);
        *border = BorderColor::all(tokens::ACCENT.with_alpha(a));
    }
    for (d, mut shape) in &mut dots {
        let fill = if d.0 == beat {
            tokens::ACCENT
        } else if d.0 < beat {
            tokens::white(0.5)
        } else {
            tokens::white(0.14)
        };
        if shape.fill != fill {
            shape.fill = fill;
        }
    }
    if seen.as_ref() == Some(&cal.taps) {
        return;
    }
    *seen = Some(cal.taps.clone());
    let at = |ms: f32| 50.0 + (ms / STRIP_MS * 50.0).clamp(-50.0, 50.0);
    for (strip, children) in &strip {
        for c in children.into_iter().flatten() {
            commands.entity(*c).despawn();
        }
        let n = cal.taps.len();
        commands.entity(strip).with_children(|s| {
            for (i, ms) in cal.taps.iter().enumerate() {
                s.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Percent(at(*ms)),
                        top: Val::Px(14.0 + (i % 4) as f32 * 14.0),
                        width: Val::Px(12.0),
                        height: Val::Px(12.0),
                        margin: UiRect::left(Val::Px(-6.0)),
                        border_radius: BorderRadius::MAX,
                        ..default()
                    },
                    BackgroundColor(Color::WHITE.with_alpha(0.35 + 0.65 * i as f32 / n.max(1) as f32)),
                ));
            }
        });
    }
    let med = median(&cal.taps);
    for mut node in &mut median_line {
        match med {
            Some((m, _)) => {
                node.display = Display::Flex;
                node.left = Val::Percent(at(m));
            }
            None => node.display = Display::None,
        }
    }
    let now = settings::get().audio_offset_ms;
    let suggested = med.and_then(|(m, _)| suggestion(m));
    for (line, mut t) in &mut lines {
        let s = match (line, med) {
            (Line::Land, None) => locale::text("calibrate_no_taps").to_owned(),
            (Line::Land, Some((m, _))) if m < 0.0 => {
                locale::format("calibrate_ms_early", &[("ms", &(-m).round())])
            }
            (Line::Land, Some((m, _))) => locale::format("calibrate_ms_late", &[("ms", &m.round())]),
            (Line::LandNote, None) => String::new(),
            (Line::LandNote, Some((_, spread))) => locale::format(
                "calibrate_median_of",
                &[("n", &cal.taps.len()), ("spread", &spread.round())],
            ),
            (Line::Now, _) => format!("+{now} ms"),
            (Line::NowNote, _) => match (med, suggested) {
                (Some(_), Some(ms)) => locale::format("calibrate_suggested", &[("ms", &ms)]),
                (Some(_), None) => locale::text("calibrate_early_note").to_owned(),
                (None, _) => String::new(),
            },
            (Line::Use, _) => match suggested {
                Some(ms) => locale::format("calibrate_use", &[("ms", &ms)]),
                None => locale::text("calibrate_use_none").to_owned(),
            },
        };
        if t.0 != s {
            t.0 = s;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tap is measured to the nearest beat: just after a beat is late, just before is early.
    #[test]
    fn taps_measure_to_the_nearest_beat() {
        assert_eq!(nearest_beat_ms(0.0), 0.0);
        assert!((nearest_beat_ms(1.027) - 27.0).abs() < 0.01);
        assert!((nearest_beat_ms(0.98) + 20.0).abs() < 0.01);
        assert!(
            (nearest_beat_ms(10.26) + 240.0).abs() < 0.01,
            "260 ms after is 240 before the next"
        );
    }

    /// The median of the artboard's sixteen taps is 27 ms late, and that is the suggestion; early
    /// taps suggest nothing; the suggestion stays in the setting's range.
    #[test]
    fn the_suggestion_is_the_median_of_late_taps() {
        let taps = [
            31.0, 22.0, 27.0, 35.0, 18.0, 29.0, 26.0, 24.0, 33.0, 27.0, 20.0, 30.0, 28.0, 25.0, 36.0, 23.0,
        ];
        let (m, spread) = median(&taps).unwrap();
        assert_eq!(m, 27.0);
        assert!(spread > 0.0 && spread < 10.0, "{spread}");
        assert_eq!(suggestion(m), Some(27));
        assert_eq!(suggestion(-12.0), None);
        assert_eq!(suggestion(900.0), Some(settings::MAX_AUDIO_OFFSET_MS));
        assert!(median(&[]).is_none());
    }

    /// Only the last sixteen taps count; a page not started takes no tap.
    #[test]
    fn it_keeps_the_last_sixteen_taps() {
        let mut c = Calibrate::default();
        c.tap(1.0);
        assert!(c.taps.is_empty(), "no clock yet");
        c.start = Some(0.0);
        for i in 0..20 {
            c.tap(f64::from(i) * BEAT_SECONDS + 0.01);
        }
        assert_eq!(c.taps.len(), KEEP);
    }

    /// The click track blips at the start of each beat and is silent between.
    #[test]
    fn the_click_track_clicks_on_the_beat() {
        let mut clicks = ClickTrack.decoder();
        let first: Vec<f32> = clicks.by_ref().take(200).collect();
        assert!(first.iter().any(|s| s.abs() > 0.1));
        let mut quiet = clicks.by_ref().skip(RATE as usize / 10).take(100);
        assert!(quiet.all(|s| s == 0.0));
    }
}
