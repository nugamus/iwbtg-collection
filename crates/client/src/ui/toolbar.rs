//! The toolbar on every screen outside a run (m5 `Toolbar.dc.html`, states in `B8_Toolbar`): 56 px
//! across the top. Left to right: the mode switch (Time Attack, Classic) with the accent line
//! under the picked mode, then at the right the clock and session time, notifications, settings
//! and you. There is no Home button: Back or Escape steps towards the main menu on every screen
//! (docs/decisions/0006-product.md, Look and screen). The run screens hide it.
//!
//! A screen spawns [`toolbar`] at its top; the kit keeps it in step with [`Mode`] and the clock.
//! A click, Enter or Space on a mode sets [`Mode`]. Until the parts behind them exist, the right
//! end is what we have: no "now playing" without menu music, no badge on the bell until
//! notifications (m5 D2), and Sign in until accounts (#159).

use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};
use bevy::window::PrimaryWindow;

use super::fonts::Type;
use super::icons::{Icon, icon};
use super::mode::Mode;
use super::shape::{Ink, Shape};
use super::tokens;
use super::widgets::text;

/// The toolbar's height, logical px (40 of 768 in osu!, 56 of 1080 here).
pub const HEIGHT: f32 = 56.0;
/// The clock shows from this window width up (logical px), as on the artboard.
const CLOCK_FROM: f32 = 1600.0;
/// The now-playing item shows from this window width up, and caps at the wide/narrow width
/// (`Toolbar.dc.html`: 1280, 360 and 230 px).
const NP_FROM: f32 = 1280.0;
const NP_WIDE: f32 = 360.0;
const NP_NARROW: f32 = 230.0;
/// The mode labels: 17 px, 700 when picked, 500 when not.
const MODE_ON: Type = Type::barlow(17.0, 700);
const MODE_OFF: Type = Type::barlow(17.0, 500);
/// The save line beside the switch (#1732): 13 px, muted.
const SAVE_LINE: Type = Type::barlow(13.0, 500);
/// Under the picked mode: 3 px, 12 px in from each side.
const LINE: f32 = 3.0;

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<Mode>()
        .init_resource::<NowPlaying>()
        .add_systems(Update, (tabs, save_line_follows, clock, wide.after(clock)))
        .add_observer(on_activate);
}

/// The toolbar's root.
#[derive(Component)]
pub struct Toolbar;

/// A tab of the mode switch.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModeTab(pub Mode);

/// The parts of a mode tab that follow the pick.
#[derive(Component, Clone, Copy)]
enum TabPart {
    Icon(Mode),
    Label(Mode),
    Line(Mode),
}

/// The line beside the mode switch that says what the picked mode does with the save file
/// (#1732), so a first-time player need not know that Time Attack means no saves.
#[derive(Component)]
pub struct ModeSaveLine;

/// The buttons at the right end.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarButton {
    /// A newer build is ready (#1606, #1675): hidden until the updater shows it.
    Update,
    Notifications,
    Settings,
}

/// The now-playing item: `<game> · <track>` while game select previews a picked game's music
/// (#49). Game select sets it; the toolbar shows the item only while there is one.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct NowPlaying(pub Option<String>);

/// The now-playing item's slot, its detail line and its bars icon.
#[derive(Component)]
struct NowPlayingSlot;
#[derive(Component)]
struct NowPlayingDetail;
#[derive(Component)]
struct NowPlayingIcon;

/// The clock and the session time under it.
#[derive(Component)]
struct Clock;
#[derive(Component)]
struct ClockTime;
#[derive(Component)]
struct SessionTime;

/// The toolbar, full width, for the picked `mode`.
pub fn toolbar(mode: Mode) -> impl Bundle {
    toolbar_with(mode, None)
}

/// The toolbar with a crumb in place of the mode switch (m5 `Toolbar.dc.html`, Browse): a screen
/// that is not one of the two modes names itself here instead of offering the switch.
pub fn toolbar_with(mode: Mode, label: Option<&str>) -> impl Bundle {
    let crumb_text = label.map(str::to_owned);
    let modes_shown = crumb_text.is_none();
    let mode_display = if modes_shown { Display::Flex } else { Display::None };
    (
        Toolbar,
        Node {
            width: Val::Percent(100.0),
            height: Val::Px(HEIGHT),
            flex_shrink: 0.0,
            align_items: AlignItems::Stretch,
            border: UiRect::bottom(Val::Px(1.0)),
            ..default()
        },
        BorderColor::all(tokens::white(0.06)),
        // `linear-gradient(180deg, rgba(6,7,11,.92), rgba(6,7,11,.62))`.
        BackgroundGradient::from(LinearGradient::to_bottom(vec![
            tokens::dark(SHADE, 0.92).into(),
            tokens::dark(SHADE, 0.62).into(),
        ])),
        children![
            (
                Node {
                    display: mode_display,
                    align_items: AlignItems::Stretch,
                    column_gap: Val::Px(4.0),
                    padding: UiRect::left(Val::Px(20.0)),
                    ..default()
                },
                Children::spawn(SpawnIter(Mode::ALL.into_iter().map(move |m| tab(m, m == mode)))),
            ),
            (
                Node {
                    display: mode_display,
                    align_items: AlignItems::Stretch,
                    ..default()
                },
                Children::spawn(Spawn(save_line(mode))),
            ),
            crumb(crumb_text),
            Node {
                flex_grow: 1.0,
                ..default()
            },
            update_button(),
            now_playing(),
            clock_block(),
            (
                square(ToolbarButton::Notifications, Icon::Bell),
                super::tooltip::Tooltip("toolbar_notifications")
            ),
            (
                square(ToolbarButton::Settings, Icon::Gear),
                super::tooltip::Tooltip("toolbar_settings")
            ),
        ],
    )
}

/// The toolbar's crumb: the screen's name where the mode switch would be (m5 `Toolbar.dc.html`).
fn crumb(label: Option<String>) -> impl Bundle {
    (
        Node {
            display: if label.is_some() {
                Display::Flex
            } else {
                Display::None
            },
            align_items: AlignItems::Center,
            padding: UiRect::left(Val::Px(28.0)),
            ..default()
        },
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            if let Some(label) = &label {
                c.spawn(text(label, Type::barlow(17.0, 700), tokens::INK));
            }
        })),
    )
}

/// The toolbar's shade: `#06070b`.
const SHADE: Color = Color::srgb_u8(0x06, 0x07, 0x0b);

fn tab_ink(on: bool) -> Color {
    if on { tokens::INK } else { tokens::MUTED }
}

fn tab(mode: Mode, on: bool) -> impl Bundle {
    let icon_ink = if on { mode.accent() } else { tokens::MUTED };
    (
        ModeTab(mode),
        Button,
        Hovered::default(),
        TabIndex(0),
        Node {
            align_items: AlignItems::Center,
            column_gap: Val::Px(10.0),
            padding: UiRect::horizontal(Val::Px(16.0)),
            ..default()
        },
        children![
            (
                icon(mode.small_icon(), 20.0, icon_ink),
                Ink(icon_ink),
                TabPart::Icon(mode)
            ),
            (
                text(mode.label(), if on { MODE_ON } else { MODE_OFF }, tab_ink(on)),
                TabPart::Label(mode)
            ),
            (
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(12.0),
                    right: Val::Px(12.0),
                    bottom: Val::Px(0.0),
                    height: Val::Px(LINE),
                    border_radius: BorderRadius::top(Val::Px(2.0)),
                    ..default()
                },
                BackgroundColor(if on { mode.accent() } else { Color::NONE }),
                TabPart::Line(mode)
            ),
        ],
    )
}

/// The line beside the mode switch: what the picked mode does with the save file (#1732).
fn save_line(mode: Mode) -> impl Bundle {
    (
        Node {
            align_items: AlignItems::Center,
            padding: UiRect::left(Val::Px(12.0)),
            ..default()
        },
        children![(text(mode.save_line(), SAVE_LINE, tokens::MUTED), ModeSaveLine)],
    )
}

/// Keeps the save line on the picked mode's words (#1732).
fn save_line_follows(
    mode: Res<Mode>,
    added: Query<(), Added<ModeSaveLine>>,
    mut lines: Query<&mut Text, With<ModeSaveLine>>,
) {
    if !mode.is_changed() && added.is_empty() {
        return;
    }
    let styled = SAVE_LINE.set(mode.save_line());
    for mut line in &mut lines {
        line.0 = styled.clone();
    }
}

/// The now-playing item (`Toolbar.dc.html`): the music bars in the mode's accent, `NOW PLAYING`
/// and the game and track. Hidden until game select sets [`NowPlaying`], and on a narrow window.
fn now_playing() -> impl Bundle {
    (
        NowPlayingSlot,
        Node {
            display: Display::None,
            flex_shrink: 0.0,
            align_items: AlignItems::Center,
            column_gap: Val::Px(12.0),
            padding: UiRect::horizontal(Val::Px(16.0)),
            max_width: Val::Px(NP_NARROW),
            overflow: Overflow::clip_x(),
            ..default()
        },
        children![
            (icon(Icon::MusicBars, 18.0, tokens::MUTED), NowPlayingIcon),
            (
                Node {
                    flex_direction: FlexDirection::Column,
                    min_width: Val::Px(0.0),
                    ..default()
                },
                children![
                    (
                        text(crate::locale::text("now_playing"), Type::LABEL, tokens::MUTED),
                        TextLayout::no_wrap()
                    ),
                    (
                        text("", Type::barlow(14.0, 600), tokens::INK),
                        NowPlayingDetail,
                        TextLayout::no_wrap()
                    ),
                ],
            ),
        ],
    )
}

fn clock_block() -> impl Bundle {
    (
        Clock,
        Node {
            // `wide` shows it, in the frame it is spawned, on a wide enough window.
            display: Display::None,
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::FlexEnd,
            padding: UiRect::horizontal(Val::Px(16.0)),
            ..default()
        },
        children![
            (text("", Type::barlow(16.0, 700), tokens::INK), ClockTime),
            (text("", Type::barlow(12.0, 400), tokens::MUTED), SessionTime),
        ],
    )
}

/// The update button, osu!lazer's top-right one: a blue sheared pill, `Display::None` until the
/// updater has a verified build ([`ToolbarButton::Update`]; `updater::toolbar_button`). A click
/// opens the update dialog.
fn update_button() -> impl Bundle {
    (
        Node {
            align_items: AlignItems::Center,
            padding: UiRect::horizontal(Val::Px(8.0)),
            display: Display::None,
            ..default()
        },
        UpdateSlot,
        children![(
            ToolbarButton::Update,
            Button,
            Hovered::default(),
            TabIndex(0),
            Node {
                height: Val::Px(36.0),
                padding: UiRect::horizontal(Val::Px(16.0)),
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                ..default()
            },
            Shape::fill(tokens::over(tokens::RANKED, 0.35, SHADE)).with_ring(1.5, tokens::RANKED),
            children![
                icon(Icon::Update, 18.0, tokens::INK),
                text(
                    crate::locale::text("toolbar_update"),
                    Type::barlow(15.0, 700),
                    tokens::INK
                ),
            ],
        )],
    )
}

/// The update button's slot: the updater sets its `display`.
#[derive(Component)]
pub struct UpdateSlot;

/// The bell and the gear: 56 px squares with a 22 px icon.
fn square(button: ToolbarButton, glyph: Icon) -> impl Bundle {
    (
        button,
        Button,
        Hovered::default(),
        TabIndex(0),
        Node {
            width: Val::Px(HEIGHT),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
        children![icon(glyph, 22.0, tokens::INK)],
    )
}

/// A click, Enter or Space on a mode tab picks it.
fn on_activate(activate: On<Activate>, tabs: Query<&ModeTab>, mode: Option<ResMut<Mode>>) {
    if let (Ok(tab), Some(mut mode)) = (tabs.get(activate.entity), mode)
        && *mode != tab.0
    {
        *mode = tab.0;
        crate::audio::ui::post(crate::audio::ui::UiSound::mode(tab.0));
    }
}

/// A mode tab's part and what of it can follow the pick.
type TabParts = (
    &'static TabPart,
    Option<&'static mut Ink>,
    Option<&'static mut TextFont>,
    Option<&'static mut BackgroundColor>,
);

/// The mode switch follows [`Mode`]: the picked tab in ink at 700 with its accent icon and line.
fn tabs(mode: Res<Mode>, added: Query<(), Added<TabPart>>, mut parts: Query<TabParts>) {
    if !mode.is_changed() && added.is_empty() {
        return;
    }
    for (part, ink, font, background) in &mut parts {
        match *part {
            TabPart::Icon(m) => {
                if let Some(mut ink) = ink {
                    ink.0 = if m == *mode { m.accent() } else { tokens::MUTED };
                }
            }
            TabPart::Label(m) => {
                if let Some(mut ink) = ink {
                    ink.0 = tab_ink(m == *mode);
                }
                if let Some(mut font) = font {
                    *font = if m == *mode { MODE_ON } else { MODE_OFF }.font();
                }
            }
            TabPart::Line(m) => {
                if let Some(mut bg) = background {
                    bg.0 = if m == *mode { m.accent() } else { Color::NONE };
                }
            }
        }
    }
}

/// The local time (`21:14`) and how long the client has been open (`Session 1:12:05`).
fn clock(
    time: Res<Time<Real>>,
    mut last: Local<Option<(String, u64)>>,
    mut clock: Query<&mut Text, (With<ClockTime>, Without<SessionTime>)>,
    mut session: Query<&mut Text, (With<SessionTime>, Without<ClockTime>)>,
    added: Query<(), Added<Clock>>,
) {
    let now = chrono::Local::now().format("%H:%M").to_string();
    let secs = time.elapsed().as_secs();
    let fresh = !added.is_empty();
    if !fresh && last.as_ref().is_some_and(|(n, s)| *n == now && *s == secs) {
        return;
    }
    *last = Some((now.clone(), secs));
    let session_line = crate::locale::format("toolbar_session", &[("time", &session_time(secs))]);
    for mut t in &mut clock {
        t.0 = Type::barlow(16.0, 700).set(&now);
    }
    for mut t in &mut session {
        t.0 = Type::barlow(12.0, 400).set(&session_line);
    }
}

/// `h:mm:ss`.
fn session_time(secs: u64) -> String {
    format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

/// The clock shows only on a wide toolbar; the now-playing item shows only on a wide enough
/// window, and its cap follows the mockup's breakpoints (`Toolbar.dc.html`).
/// The clock reads the window's logical width over [`UiScale`] (the bar spans it), not the
/// laid-out bar, so a toolbar spawned on a screen change is right on its first frame (#2076).
#[allow(clippy::too_many_arguments, reason = "the toolbar's parts")]
fn wide(
    windows: Query<&Window, With<PrimaryWindow>>,
    scale: Option<Res<UiScale>>,
    np: Res<NowPlaying>,
    mode: Option<Res<Mode>>,
    mut clocks: Query<&mut Node, (With<Clock>, Without<NowPlayingSlot>)>,
    mut slots: Query<&mut Node, (With<NowPlayingSlot>, Without<Clock>)>,
    mut details: Query<&mut Text, With<NowPlayingDetail>>,
    mut icons: Query<&mut ImageNode, With<NowPlayingIcon>>,
) {
    let Some(window) = windows.iter().next() else {
        return;
    };
    let width = window.size().x;
    let bar = width / scale.map_or(1.0, |s| s.0).max(0.01);
    let clock = if bar >= CLOCK_FROM {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut clocks {
        if node.display != clock {
            node.display = clock;
        }
    }
    let show = np.0.is_some() && width >= NP_FROM;
    let display = if show { Display::Flex } else { Display::None };
    let cap = Val::Px(if width >= CLOCK_FROM { NP_WIDE } else { NP_NARROW });
    for mut node in &mut slots {
        if node.display != display {
            node.display = display;
        }
        if node.max_width != cap {
            node.max_width = cap;
        }
    }
    let detail = np.0.as_deref().unwrap_or_default();
    for mut text in &mut details {
        if text.0 != detail {
            text.0 = detail.to_owned();
        }
    }
    let ink = super::mode::accent(mode.as_deref());
    for mut image in &mut icons {
        if image.color != ink {
            image.color = ink;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_time_reads_hours_minutes_seconds() {
        assert_eq!(session_time(0), "0:00:00");
        assert_eq!(session_time(4325), "1:12:05");
    }

    /// A toolbar is settled on its first frame: the clock hidden on a 1280 px window, shown on a
    /// 1920 px one, and its texts filled (#2076).
    #[test]
    fn the_clock_is_settled_on_the_first_frame() {
        for (width, shown) in [(1280.0, false), (1920.0, true)] {
            let mut app = App::new();
            app.add_plugins(MinimalPlugins).add_plugins(plugin);
            let mut window = Window::default();
            window.resolution.set(width, 720.0);
            app.world_mut().spawn((window, PrimaryWindow));
            app.world_mut().spawn(toolbar(Mode::TimeAttack));
            app.update();
            let display = app
                .world_mut()
                .query_filtered::<&Node, With<Clock>>()
                .single(app.world())
                .unwrap()
                .display;
            assert_eq!(display == Display::Flex, shown, "{width}");
            let time = app
                .world_mut()
                .query_filtered::<&Text, With<ClockTime>>()
                .single(app.world())
                .unwrap()
                .0
                .clone();
            assert!(!time.is_empty());
        }
    }

    /// A click on a mode tab picks the mode, and the tabs follow.
    #[test]
    fn a_mode_tab_picks_its_mode() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).add_plugins(plugin);
        app.world_mut().spawn(toolbar(Mode::TimeAttack));
        app.update();
        let classic = app
            .world_mut()
            .query::<(Entity, &ModeTab)>()
            .iter(app.world())
            .find(|(_, t)| t.0 == Mode::Classic)
            .map(|(e, _)| e)
            .unwrap();
        app.world_mut().trigger(Activate { entity: classic });
        app.update();
        assert_eq!(*app.world().resource::<Mode>(), Mode::Classic);
        let lines: Vec<(Mode, Color)> = app
            .world_mut()
            .query::<(&TabPart, &BackgroundColor)>()
            .iter(app.world())
            .filter_map(|(p, bg)| match p {
                TabPart::Line(m) => Some((*m, bg.0)),
                _ => None,
            })
            .collect();
        assert!(lines.contains(&(Mode::Classic, tokens::CLASSIC)));
        assert!(lines.contains(&(Mode::TimeAttack, Color::NONE)));
    }

    /// The line beside the switch says what the picked mode does with the save file, and follows
    /// a pick (#1732).
    #[test]
    fn the_save_line_says_what_the_picked_mode_does_with_saves() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).add_plugins(plugin);
        app.world_mut().spawn(toolbar(Mode::TimeAttack));
        app.update();
        let line = |app: &mut App| {
            let world = app.world_mut();
            world
                .query_filtered::<&Text, With<ModeSaveLine>>()
                .single(world)
                .unwrap()
                .0
                .clone()
        };
        assert_eq!(line(&mut app), Mode::TimeAttack.save_line());
        assert!(
            line(&mut app).to_lowercase().contains("save"),
            "the line names saves"
        );

        let classic = app
            .world_mut()
            .query::<(Entity, &ModeTab)>()
            .iter(app.world())
            .find(|(_, t)| t.0 == Mode::Classic)
            .map(|(e, _)| e)
            .unwrap();
        app.world_mut().trigger(Activate { entity: classic });
        app.update();
        assert_eq!(line(&mut app), Mode::Classic.save_line());
    }
}
