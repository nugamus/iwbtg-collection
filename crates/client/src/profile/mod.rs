//! The profile overlay (m5 C16; #60): the player's history from the local stats book.
//!
//! It opens over the current screen from the player card in game select, a Ranking row or the
//! results card, and Escape closes it with the screen underneath unchanged. Everything it shows
//! comes from [`crate::stats::Book`]: the collection ring, deaths and play time, the three most
//! recently played games' PBs, the Time Attack and Classic panels, recent activity and milestone
//! facts. Slots that need an account stay empty: pp and the global rank show `—`, and rank
//! history and global placements are hidden until they exist (#84, #484).
//!
//! `profile.overlay` is the headless scene: `ProfileArgs::profile_preview` opens it on the
//! artboard's sample data.

use bevy::camera::visibility::RenderLayers;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use crate::card::{COLLECTION_GAMES, grouped, hours_minutes, profile_name};
use crate::stats::{Board, Book, fmt_ticks, mode_key};
use crate::ui::fonts::Type;
use crate::ui::icons::{Icon, icon};
use crate::ui::mode::Mode;
use crate::ui::shape::{Band, Shape, Side, Veil};
use crate::ui::tokens;
use crate::ui::widgets::{ellipsis_text, text};

/// The module's place in the module list (`lib.rs`): the overlay and its preview.
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = ProfileArgs;

    fn add(app: &mut App, args: ProfileArgs, _startup: &crate::registration::Startup) {
        app.add_plugins(ProfilePlugin {
            preview: args.profile_preview,
        });
    }
}

/// The module's flags.
#[derive(clap::Args, Debug, Default)]
pub struct ProfileArgs {
    /// The `profile.overlay` scene: open the profile overlay on sample data.
    #[arg(skip)]
    pub profile_preview: bool,
}

pub struct ProfilePlugin {
    /// Open on the artboard's sample data (`profile.overlay`).
    pub preview: bool,
}

impl Plugin for ProfilePlugin {
    fn build(&self, app: &mut App) {
        let mut profile = Profile::default();
        if self.preview {
            profile.open = true;
            app.insert_resource(Preview(Some(View::sample())));
        }
        app.insert_resource(profile)
            .add_observer(on_open)
            .add_systems(Update, (close_on_escape, draw).chain())
            // A click on the dim closes it too.
            .add_observer(on_close);
    }
}

/// Whether the overlay is open. Other screens' keys wait while it is (`settings_screen::closed`).
#[derive(Resource, Default, Debug)]
pub struct Profile {
    pub open: bool,
}

/// Marks a card or row that opens the profile on click.
#[derive(Component)]
pub struct OpenProfile;

/// The data the overlay shows: the preview's sample, or the live book.
#[derive(Resource)]
struct Preview(Option<View>);

/// Wraps a card or row as a button that opens the profile (a focus ring comes with it).
pub fn openable<B: Bundle>(content: B) -> impl Bundle + use<B> {
    (
        content,
        Button,
        Hovered::default(),
        TabIndex(0),
        OpenProfile,
        crate::ui::focus::shape_ring(2.0, tokens::INK),
    )
}

fn on_open(activate: On<Activate>, buttons: Query<(), With<OpenProfile>>, mut profile: ResMut<Profile>) {
    if buttons.contains(activate.entity) && !profile.open {
        crate::audio::ui::post(crate::audio::ui::UiSound::Select);
        profile.open = true;
    }
}

/// A click on the dim closes; Escape does the same.
fn on_close(activate: On<Activate>, dims: Query<&CloseProfile>, mut profile: ResMut<Profile>) {
    if dims.contains(activate.entity) && profile.open {
        profile.open = false;
    }
}

#[derive(Component)]
struct CloseProfile;

#[derive(Component)]
struct Root;

/// The overlay's own camera: it draws over any screen's UI, including results (which has its
/// own camera and no default UI camera).
#[derive(Component)]
struct ProfileCamera;

fn close_on_escape(mut keys: ResMut<ButtonInput<KeyCode>>, mut profile: ResMut<Profile>) {
    if profile.open && keys.just_pressed(KeyCode::Escape) {
        crate::audio::ui::post(crate::audio::ui::UiSound::Back);
        profile.open = false;
        // The press closed the top layer; the screen beneath must not also act on it.
        keys.clear_just_pressed(KeyCode::Escape);
    }
}

/// Builds the overlay's tree when it opens and takes it down when it closes.
fn draw(world: &mut World) {
    let open = world.resource::<Profile>().open;
    let roots: Vec<(Entity, bool)> = world
        .query_filtered::<(Entity, Has<crate::ui::motion::Leaving>), With<Root>>()
        .iter(world)
        .collect();
    let cameras: Vec<Entity> = world
        .query_filtered::<Entity, With<ProfileCamera>>()
        .iter(world)
        .collect();
    if !open {
        // It fades out (#2078), its camera with it.
        for (root, _) in roots {
            let camera = world.get::<UiTargetCamera>(root).map(|c| c.0);
            crate::ui::motion::leave(world, root, camera);
        }
        return;
    }
    if roots.iter().any(|(_, leaving)| !leaving) {
        return;
    }
    // Opened again while the old one fades: that one goes now.
    for (root, _) in roots {
        world.entity_mut(root).despawn();
    }
    for camera in cameras {
        world.entity_mut(camera).despawn();
    }
    let view = match world.get_resource::<Preview>().and_then(|p| p.0.clone()) {
        Some(view) => view,
        None => {
            let empty = Book::default();
            let book = world
                .get_resource::<crate::stats::Stats>()
                .map_or(&empty, |s| &s.book);
            View::from_book(book, &profile_name())
        }
    };
    let camera = world
        .spawn((
            Camera2d,
            Camera {
                order: 40,
                clear_color: ClearColorConfig::None,
                ..default()
            },
            RenderLayers::none(),
            ProfileCamera,
        ))
        .id();
    world.spawn((
        Root,
        crate::ui::motion::fade_in(),
        UiTargetCamera(camera),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            padding: UiRect::all(Val::Px(36.0)),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(16.0),
            ..default()
        },
        BackgroundColor(tokens::dark(Color::srgb_u8(5, 6, 10), 0.72)),
        GlobalZIndex(70),
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            // The dim under the content: a click closes the overlay.
            c.spawn((
                CloseProfile,
                Button,
                Hovered::default(),
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    top: Val::Px(0.0),
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                BackgroundColor(Color::NONE),
            ));
            c.spawn((
                Node {
                    width: Val::Percent(100.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(14.0),
                    padding: UiRect::all(Val::Px(24.0)),
                    ..default()
                },
                Shape::fill(tokens::CARD_SOLID)
                    .with_ring(1.0, tokens::white(0.08))
                    .with_shadow(18.0, 48.0, tokens::black(0.55)),
                Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
                    hero(c, &view);
                    showcase(c, &view);
                    modes(c, &view);
                    bottom(c, &view);
                })),
            ));
        })),
    ));
}

/// The cover band: the collection ring around the avatar, the name, deaths and play time, and
/// the two online slots (`—` until #84).
fn hero(c: &mut ChildSpawner, view: &View) {
    let accent = tokens::ACCENT;
    let name = view.name.clone();
    let cleared = crate::locale::format(
        "profile_cleared_line",
        &[("cleared", &view.games_cleared), ("total", &view.games_total)],
    );
    let deaths = grouped(view.deaths);
    let play = hours_minutes(view.play_seconds);
    c.spawn((
        Node {
            width: Val::Percent(100.0),
            flex_shrink: 0.0,
            padding: UiRect::all(Val::Px(20.0)),
            align_items: AlignItems::Center,
            column_gap: Val::Px(28.0),
            ..default()
        },
        Shape::fill(tokens::over(accent, 0.10, tokens::CARD_SOLID))
            .with_veil(Veil {
                stops: [
                    tokens::over(accent, 0.22, tokens::CARD_SOLID),
                    tokens::CARD_SOLID,
                    tokens::GROUND,
                ],
                mid: 0.55,
                vertical: true,
            })
            .with_ring(1.0, accent.with_alpha(0.35)),
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            collection_ring(c, &name, accent);
            // Name and the collection line.
            c.spawn((
                Node {
                    flex_grow: 1.0,
                    min_width: Val::Px(0.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(6.0),
                    ..default()
                },
                Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
                    c.spawn((
                        text(&name, Type::condensed(52.0, 700), tokens::INK),
                        TextLayout::no_wrap(),
                    ));
                    c.spawn((
                        text(&cleared, Type::barlow(15.0, 500), tokens::SOFT),
                        TextLayout::no_wrap(),
                    ));
                })),
            ));
            big_stat(c, crate::locale::text("profile_deaths"), &deaths, &play);
            big_stat(
                c,
                crate::locale::text("profile_global_rank"),
                "—",
                crate::locale::text("profile_online_soon"),
            );
            big_stat(c, "pp", "—", crate::locale::text("profile_online_soon"));
        })),
    ));
}

/// The ring around the avatar: the collection, in the Time Attack accent.
fn collection_ring(c: &mut ChildSpawner, name: &str, accent: Color) {
    let initial = name
        .chars()
        .next()
        .map_or_else(|| "?".to_owned(), |ch| ch.to_uppercase().collect());
    c.spawn((
        Node {
            width: Val::Px(124.0),
            height: Val::Px(124.0),
            flex_shrink: 0.0,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            border: UiRect::all(Val::Px(5.0)),
            border_radius: BorderRadius::all(Val::Percent(50.0)),
            ..default()
        },
        BorderColor::all(accent),
        children![(
            Node {
                width: Val::Px(104.0),
                height: Val::Px(104.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border_radius: BorderRadius::all(Val::Px(14.0)),
                ..default()
            },
            Shape::fill(tokens::AVATAR_FROM),
            children![text(&initial, Type::condensed(52.0, 700), tokens::INK)],
        )],
    ));
}

fn big_stat(c: &mut ChildSpawner, label: &str, value: &str, note: &str) {
    let (label, value, note) = (label.to_owned(), value.to_owned(), note.to_owned());
    c.spawn((
        Node {
            width: Val::Px(170.0),
            flex_shrink: 0.0,
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(2.0),
            padding: UiRect::all(Val::Px(14.0)),
            ..default()
        },
        Shape::fill(tokens::white(0.05)).with_ring(1.0, tokens::white(0.10)),
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn((text(&label, Type::LABEL, tokens::MUTED), TextLayout::no_wrap()));
            c.spawn((
                text(&value, Type::condensed(38.0, 700), tokens::INK),
                TextLayout::no_wrap(),
            ));
            c.spawn(ellipsis_text(&note, Type::barlow(12.0, 500), tokens::SOFT));
        })),
    ));
}

/// The three most recently played games' PBs.
fn showcase(c: &mut ChildSpawner, view: &View) {
    section(c, crate::locale::text("profile_showcase"));
    let cards = view.showcase.clone();
    c.spawn((
        Node {
            width: Val::Percent(100.0),
            column_gap: Val::Px(16.0),
            ..default()
        },
        Children::spawn(SpawnIter(cards.into_iter().map(showcase_card))),
    ));
}

fn showcase_card(card: Showcase) -> impl Bundle + use<> {
    let rate = card.rate.max(1);
    let time = fmt_ticks(card.ticks, rate);
    let initial = card
        .game
        .chars()
        .next()
        .map_or_else(|| "?".to_owned(), |ch| ch.to_uppercase().collect());
    (
        Node {
            flex_grow: 1.0,
            flex_basis: Val::Px(0.0),
            min_width: Val::Px(0.0),
            height: Val::Px(150.0),
            padding: UiRect::all(Val::Px(16.0)),
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::FlexEnd,
            row_gap: Val::Px(3.0),
            ..default()
        },
        Shape::fill(tokens::dark(tokens::GROUND, 0.85))
            .with_ring(1.0, tokens::white(0.10))
            .with_band(Band {
                side: Side::Bottom,
                width: 3.0,
                color: tokens::ACCENT,
                fade_to: 0.8,
            }),
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn((
                Node {
                    width: Val::Px(34.0),
                    height: Val::Px(34.0),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    border_radius: BorderRadius::all(Val::Px(8.0)),
                    ..default()
                },
                Shape::fill(tokens::AVATAR_FROM),
                children![text(&initial, Type::barlow(16.0, 700), tokens::INK)],
            ));
            c.spawn((
                text(&time, Type::condensed(34.0, 700), tokens::INK),
                TextLayout::no_wrap(),
            ));
            c.spawn(ellipsis_text(&card.game, Type::barlow(15.0, 700), tokens::INK));
            c.spawn(ellipsis_text(&card.map, Type::barlow(13.0, 500), tokens::SOFT));
        })),
    )
}

/// The Time Attack and Classic panels, each with its own accent.
fn modes(c: &mut ChildSpawner, view: &View) {
    c.spawn((
        Node {
            width: Val::Percent(100.0),
            column_gap: Val::Px(16.0),
            ..default()
        },
        Children::spawn((
            Spawn(mode_panel(
                Mode::TimeAttack,
                &view.ta,
                crate::locale::text("profile_cleared"),
            )),
            Spawn(mode_panel(
                Mode::Classic,
                &view.classic,
                crate::locale::text("profile_finished"),
            )),
        )),
    ));
}

fn mode_panel(mode: Mode, panel: &ModePanel, cleared_label: &str) -> impl Bundle + use<> {
    let accent = mode.accent();
    let panel = panel.clone();
    let cleared_label = cleared_label.to_owned();
    let mode_label = mode.label().to_owned();
    (
        Node {
            flex_grow: 1.0,
            flex_basis: Val::Px(0.0),
            min_width: Val::Px(0.0),
            height: Val::Px(168.0),
            padding: UiRect::all(Val::Px(18.0)),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(14.0),
            ..default()
        },
        Shape::fill(tokens::CARD_SOLID)
            .with_veil(Veil {
                stops: [
                    tokens::over(accent, 0.20, tokens::CARD_SOLID),
                    tokens::CARD_SOLID,
                    tokens::CARD_SOLID,
                ],
                mid: 0.4,
                vertical: true,
            })
            .with_ring(1.0, accent.with_alpha(0.42)),
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn((
                Node {
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(10.0),
                    ..default()
                },
                Children::spawn((
                    Spawn((
                        Node {
                            width: Val::Px(22.0),
                            height: Val::Px(6.0),
                            border_radius: BorderRadius::all(Val::Px(3.0)),
                            ..default()
                        },
                        BackgroundColor(accent),
                    )),
                    Spawn((
                        text(&mode_label, Type::barlow(18.0, 700), tokens::INK),
                        TextLayout::no_wrap(),
                    )),
                )),
            ));
            c.spawn((
                Node {
                    width: Val::Percent(100.0),
                    column_gap: Val::Px(12.0),
                    ..default()
                },
                Children::spawn((
                    Spawn(stat_cell(&cleared_label, &panel.cleared.to_string())),
                    Spawn(stat_cell(
                        crate::locale::text("profile_maps"),
                        &panel.maps.to_string(),
                    )),
                    Spawn(stat_cell(
                        crate::locale::text("profile_deaths"),
                        &grouped(panel.deaths),
                    )),
                    Spawn(stat_cell(
                        crate::locale::text("profile_play_time"),
                        &hours_minutes(panel.play_seconds),
                    )),
                )),
            ));
        })),
    )
}

fn stat_cell(label: &str, value: &str) -> impl Bundle + use<> {
    let (label, value) = (label.to_owned(), value.to_owned());
    (
        Node {
            flex_grow: 1.0,
            flex_basis: Val::Px(0.0),
            min_width: Val::Px(0.0),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(2.0),
            ..default()
        },
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn((text(&label, Type::LABEL, tokens::MUTED), TextLayout::no_wrap()));
            c.spawn((
                text(&value, Type::barlow(22.0, 600), tokens::INK),
                TextLayout::no_wrap(),
            ));
        })),
    )
}

/// Recent activity and milestone facts.
fn bottom(c: &mut ChildSpawner, view: &View) {
    let recent = view.recent.clone();
    let milestones = view.milestones.clone();
    c.spawn((
        Node {
            width: Val::Percent(100.0),
            flex_grow: 1.0,
            min_height: Val::Px(0.0),
            column_gap: Val::Px(16.0),
            ..default()
        },
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn((
                Node {
                    flex_grow: 3.0,
                    flex_basis: Val::Px(0.0),
                    min_width: Val::Px(0.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(8.0),
                    overflow: Overflow::clip_y(),
                    ..default()
                },
                Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
                    c.spawn(text(
                        crate::locale::text("profile_recent"),
                        Type::LABEL,
                        tokens::MUTED,
                    ));
                    if recent.is_empty() {
                        c.spawn(text(
                            crate::locale::text("profile_none_yet"),
                            Type::barlow(14.0, 500),
                            tokens::SOFT,
                        ));
                    }
                    for item in &recent {
                        c.spawn(recent_row(item));
                    }
                })),
            ));
            c.spawn((
                Node {
                    flex_grow: 2.0,
                    flex_basis: Val::Px(0.0),
                    min_width: Val::Px(0.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(8.0),
                    overflow: Overflow::clip_y(),
                    ..default()
                },
                Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
                    c.spawn(text(
                        crate::locale::text("profile_milestones"),
                        Type::LABEL,
                        tokens::MUTED,
                    ));
                    for milestone in &milestones {
                        c.spawn(milestone_row(milestone));
                    }
                })),
            ));
        })),
    ));
}

fn recent_row(item: &Recent) -> impl Bundle + use<> {
    let item = item.clone();
    (
        Node {
            width: Val::Percent(100.0),
            height: Val::Px(46.0),
            flex_shrink: 0.0,
            align_items: AlignItems::Center,
            column_gap: Val::Px(10.0),
            padding: UiRect::horizontal(Val::Px(12.0)),
            ..default()
        },
        Shape::fill(tokens::white(0.05)).with_ring(1.0, tokens::white(0.06)),
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn((
                Node {
                    width: Val::Px(6.0),
                    height: Val::Px(26.0),
                    flex_shrink: 0.0,
                    border_radius: BorderRadius::all(Val::Px(3.0)),
                    ..default()
                },
                BackgroundColor(item.color),
            ));
            c.spawn((
                Node {
                    flex_grow: 1.0,
                    min_width: Val::Px(0.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(1.0),
                    ..default()
                },
                Children::spawn((
                    Spawn(ellipsis_text(&item.line, Type::barlow(14.0, 700), tokens::INK)),
                    Spawn(ellipsis_text(
                        &item.detail,
                        Type::barlow(12.0, 500),
                        tokens::MUTED,
                    )),
                )),
            ));
        })),
    )
}

fn milestone_row(milestone: &Milestone) -> impl Bundle + use<> {
    let milestone = milestone.clone();
    (
        Node {
            width: Val::Percent(100.0),
            height: Val::Px(42.0),
            flex_shrink: 0.0,
            align_items: AlignItems::Center,
            column_gap: Val::Px(10.0),
            padding: UiRect::horizontal(Val::Px(12.0)),
            ..default()
        },
        Shape::fill(tokens::white(0.05)),
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn(icon(milestone.icon, 20.0, tokens::GOLD));
            c.spawn((
                Node {
                    flex_grow: 1.0,
                    min_width: Val::Px(0.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(1.0),
                    ..default()
                },
                Children::spawn((
                    Spawn(ellipsis_text(
                        &milestone.title,
                        Type::barlow(14.0, 700),
                        tokens::INK,
                    )),
                    Spawn(ellipsis_text(
                        &milestone.detail,
                        Type::barlow(12.0, 500),
                        tokens::MUTED,
                    )),
                )),
            ));
        })),
    )
}

fn section(c: &mut ChildSpawner, label: &str) {
    c.spawn((
        Node {
            padding: UiRect::top(Val::Px(4.0)),
            ..default()
        },
        children![text(label, Type::LABEL, tokens::MUTED)],
    ));
}

// ---------------------------------------------------------------------------------------------
// Data
// ---------------------------------------------------------------------------------------------

/// What the overlay shows, built once from the book.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub name: String,
    pub games_cleared: usize,
    pub games_total: usize,
    pub deaths: u64,
    pub play_seconds: f64,
    pub ta: ModePanel,
    pub classic: ModePanel,
    pub showcase: Vec<Showcase>,
    pub recent: Vec<Recent>,
    pub milestones: Vec<Milestone>,
}

/// One mode's numbers over the whole book.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModePanel {
    /// Games finished in this mode.
    pub cleared: usize,
    /// Maps finished in this mode.
    pub maps: usize,
    pub deaths: u64,
    pub play_seconds: f64,
}

impl ModePanel {
    fn of(book: &Book) -> ModePanel {
        ModePanel::sum(book, true)
    }

    fn classic(book: &Book) -> ModePanel {
        ModePanel::sum(book, false)
    }

    fn sum(book: &Book, ranked: bool) -> ModePanel {
        let key = mode_key(ranked);
        let totals = book.mode_totals(ranked);
        ModePanel {
            cleared: totals.games_cleared,
            maps: book
                .maps
                .values()
                .filter(|m| m.modes.get(key).is_some_and(|s| s.finishes > 0))
                .count(),
            deaths: totals.deaths,
            play_seconds: totals.play_seconds,
        }
    }
}

/// One showcase card: a game's PB.
#[derive(Clone, Debug, PartialEq)]
pub struct Showcase {
    pub game: String,
    pub map: String,
    pub ticks: u64,
    pub rate: u32,
}

/// One recent activity line.
#[derive(Clone, Debug, PartialEq)]
pub struct Recent {
    pub game: String,
    pub line: String,
    pub detail: String,
    pub color: Color,
}

/// One milestone fact.
#[derive(Clone, Debug, PartialEq)]
pub struct Milestone {
    pub icon: Icon,
    pub title: String,
    pub detail: String,
}

impl View {
    pub fn from_book(book: &Book, name: &str) -> View {
        let totals = book.totals();
        View {
            name: name.to_owned(),
            games_cleared: totals.games_cleared,
            games_total: COLLECTION_GAMES.max(totals.games_cleared),
            deaths: totals.deaths,
            play_seconds: totals.play_seconds,
            ta: ModePanel::of(book),
            classic: ModePanel::classic(book),
            showcase: showcase_of(book),
            recent: recent(book),
            milestones: milestones(book),
        }
    }

    /// The `profile.overlay` scene's sample (`C16_Profile.dc.html`), so its picture is the same on
    /// every machine.
    pub fn sample() -> View {
        let mut book = Book::default();
        let run = |ticks: u64, deaths: u32, at: u64| crate::stats::Run {
            ticks,
            deaths,
            splits: vec![ticks],
            segment_deaths: vec![deaths],
            finished_at: at,
            replay: None,
            death_log: Default::default(),
        };
        let games: [(&str, &str, u64, u32, u64); 3] = [
            ("kaenbyou", "very-hard", 38 * 60 + 12, 1284u32, 1_762_000_000u64),
            ("lemon", "hard", 12 * 60 + 1, 412, 1_760_000_000),
            ("spook-house", "normal", 26 * 60 + 44, 733, 1_758_000_000),
        ];
        for (game, map, seconds, deaths, at) in games {
            let key = crate::stats::map_key(game, map);
            let m = book.map_mut(&key, game, 50);
            m.clears = 1;
            m.deaths = u64::from(deaths);
            m.play_seconds = seconds as f64;
            let mut board = Board::default();
            board.add(run(seconds * 50, deaths, at));
            m.boards.insert(crate::stats::board_key(true, "NM"), board);
            let mode = m.mode_mut(true);
            mode.finishes = 1;
            mode.deaths = u64::from(deaths);
            mode.play_seconds = seconds as f64;
            mode.finished_at = Some(at);
            mode.last_played = Some(at);
        }
        // Classic finishes on two more games.
        for (game, map, at) in [
            ("runner", "main", 1_757_000_000u64),
            ("fairy", "main", 1_756_000_000),
        ] {
            let key = crate::stats::map_key(game, map);
            let m = book.map_mut(&key, game, 50);
            m.clears = 1;
            m.play_seconds = 4_000.0;
            let mode = m.mode_mut(false);
            mode.finishes = 1;
            mode.play_seconds = 4_000.0;
            mode.finished_at = Some(at);
            mode.last_played = Some(at);
        }
        let mut view = View::from_book(&book, "nugamus");
        view.games_cleared = 5;
        view.deaths = 80_083;
        view.play_seconds = 376.0 * 3600.0;
        view
    }
}

/// The PB per game for the three most recently played games.
fn showcase_of(book: &Book) -> Vec<Showcase> {
    // Latest activity per game: the newest mode date, else the newest run.
    let mut last: Vec<(String, u64)> = Vec::new();
    for (key, map) in &book.maps {
        let game = game_of(key);
        let at = map_activity(map);
        match last.iter_mut().find(|(g, _)| g == game) {
            Some((_, seen)) => *seen = (*seen).max(at),
            None => last.push((game.to_owned(), at)),
        }
    }
    last.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    last.into_iter()
        .take(3)
        .filter_map(|(game, _)| {
            book.maps
                .iter()
                .filter(|(key, _)| game_of(key) == game)
                .filter_map(|(key, map)| {
                    let map_id = key.strip_prefix(&game)?.strip_prefix('/')?;
                    map.boards
                        .values()
                        .filter_map(|b| b.pb().map(|run| (run.ticks, map_id, map.tick_rate.max(1))))
                        .min_by_key(|(ticks, _, _)| *ticks)
                })
                .min_by_key(|(ticks, _, _)| *ticks)
                .map(|(ticks, map, rate)| Showcase {
                    game,
                    map: map.to_owned(),
                    ticks,
                    rate,
                })
        })
        .collect()
}

/// Recent PBs and Classic finishes, newest first, at most five.
fn recent(book: &Book) -> Vec<Recent> {
    let mut events: Vec<(u64, Recent)> = Vec::new();
    for (key, map) in &book.maps {
        let game = game_of(key).to_owned();
        for board in map.boards.values() {
            if let Some(pb) = board.pb() {
                events.push((
                    pb.finished_at,
                    Recent {
                        game: game.clone(),
                        line: crate::locale::format(
                            "profile_recent_pb",
                            &[("time", &fmt_ticks(pb.ticks, map.tick_rate.max(1)))],
                        ),
                        detail: key
                            .strip_prefix(&game)
                            .and_then(|r| r.strip_prefix('/'))
                            .unwrap_or(key)
                            .to_owned(),
                        color: tokens::ACCENT,
                    },
                ));
            }
        }
        for (mode, ranked) in [("original", false), ("ranked", true)] {
            if let Some(stats) = map.modes.get(mode)
                && let Some(at) = stats.finished_at
            {
                events.push((
                    at,
                    Recent {
                        game: game.clone(),
                        line: crate::locale::text(if ranked {
                            "profile_recent_ta"
                        } else {
                            "profile_recent_classic"
                        })
                        .to_owned(),
                        detail: key
                            .strip_prefix(&game)
                            .and_then(|r| r.strip_prefix('/'))
                            .unwrap_or(key)
                            .to_owned(),
                        color: if ranked { tokens::ACCENT } else { tokens::CLASSIC },
                    },
                ));
            }
        }
    }
    events.sort_by_key(|event| std::cmp::Reverse(event.0));
    events.into_iter().take(5).map(|(_, item)| item).collect()
}

/// Four milestone facts from the book: first clear, deathless stage, best time, games finished.
fn milestones(book: &Book) -> Vec<Milestone> {
    let mut first: Option<(u64, String)> = None;
    let mut deathless: Option<(u64, String)> = None;
    let mut best: Option<(u64, String, u32)> = None;
    for (key, map) in &book.maps {
        let map_id = key.rsplit_once('/').map_or(key.as_str(), |(_, map)| map);
        for board in map.boards.values() {
            for run in &board.runs {
                let detail = format!("{map_id} · {}", fmt_ticks(run.ticks, map.tick_rate.max(1)));
                if first.as_ref().is_none_or(|(at, _)| run.finished_at < *at) {
                    first = Some((run.finished_at, detail.clone()));
                }
                if run.deaths == 0 && deathless.as_ref().is_none_or(|(ticks, _)| run.ticks < *ticks) {
                    deathless = Some((run.ticks, detail));
                }
                if best.as_ref().is_none_or(|(ticks, _, _)| run.ticks < *ticks) {
                    best = Some((run.ticks, map_id.to_owned(), map.tick_rate.max(1)));
                }
            }
        }
    }
    let dash = "—";
    let games = book.totals().games_cleared;
    vec![
        Milestone {
            icon: Icon::Check,
            title: crate::locale::text("profile_first_clear").to_owned(),
            detail: first.map_or_else(|| dash.to_owned(), |(_, detail)| detail),
        },
        Milestone {
            icon: Icon::Skull,
            title: crate::locale::text("profile_deathless").to_owned(),
            detail: deathless.map_or_else(|| dash.to_owned(), |(_, detail)| detail),
        },
        Milestone {
            icon: Icon::Clock,
            title: crate::locale::text("profile_best_time").to_owned(),
            detail: best.map_or_else(
                || dash.to_owned(),
                |(ticks, map, rate)| format!("{map} · {}", fmt_ticks(ticks, rate)),
            ),
        },
        Milestone {
            icon: Icon::Crown,
            title: crate::locale::text("profile_games_finished").to_owned(),
            detail: crate::locale::format("profile_games_count", &[("n", &games)]),
        },
    ]
}

/// A map key's game id (`key` is `<game>/<map>`).
fn game_of(key: &str) -> &str {
    key.split_once('/').map_or(key, |(game, _)| game)
}

/// When a map was last played in any mode, or its newest run.
fn map_activity(map: &crate::stats::MapStats) -> u64 {
    let modes = map
        .modes
        .values()
        .flat_map(|s| [s.last_played, s.finished_at])
        .flatten()
        .max()
        .unwrap_or(0);
    modes.max(
        map.boards
            .values()
            .flat_map(|b| b.runs.iter().map(|r| r.finished_at))
            .max()
            .unwrap_or(0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(game: &str, clears: u32, deaths: u64, seconds: f64) -> crate::stats::MapStats {
        crate::stats::MapStats {
            game: game.to_owned(),
            tick_rate: 50,
            clears,
            deaths,
            play_seconds: seconds,
            ..crate::stats::MapStats::default()
        }
    }

    /// Closing fades the overlay out: its root outlives the close by the fade, takes no pointer,
    /// and goes with its camera; with reduced motion it goes at once (#2078).
    #[test]
    fn closing_fades_the_overlay_out() {
        use bevy::time::TimeUpdateStrategy;
        crate::testkit::init();
        let roots = |app: &mut App| {
            app.world_mut()
                .query_filtered::<Entity, With<Root>>()
                .iter(app.world())
                .count()
        };
        let cameras = |app: &mut App| {
            app.world_mut()
                .query_filtered::<Entity, With<ProfileCamera>>()
                .iter(app.world())
                .count()
        };
        for reduced in [false, true] {
            let mut app = App::new();
            app.add_plugins((MinimalPlugins, crate::ui::motion::plugin))
                .insert_resource(TimeUpdateStrategy::ManualDuration(
                    std::time::Duration::from_millis(16),
                ))
                .init_resource::<ButtonInput<KeyCode>>()
                .add_plugins(ProfilePlugin { preview: true });
            app.world_mut()
                .resource_mut::<crate::ui::motion::ReducedMotion>()
                .0 = reduced;
            app.update();
            assert_eq!((roots(&mut app), cameras(&mut app)), (1, 1), "open");
            app.world_mut().resource_mut::<Profile>().open = false;
            app.update();
            if reduced {
                assert_eq!(
                    (roots(&mut app), cameras(&mut app)),
                    (0, 0),
                    "reduced: gone at once"
                );
                continue;
            }
            assert_eq!(roots(&mut app), 1, "still fading");
            let root = app
                .world_mut()
                .query_filtered::<Entity, With<Root>>()
                .single(app.world())
                .unwrap();
            assert_eq!(app.world().get::<Pickable>(root), Some(&Pickable::IGNORE));
            for _ in 0..30 {
                app.update();
            }
            assert_eq!(
                (roots(&mut app), cameras(&mut app)),
                (0, 0),
                "gone after the fade"
            );
        }
    }

    #[test]
    fn the_view_sums_each_mode_from_the_book() {
        let mut book = Book::default();
        let mut a = map("a", 1, 100, 60.0);
        a.mode_mut(true).finishes = 1;
        a.mode_mut(true).deaths = 70;
        a.mode_mut(true).play_seconds = 40.0;
        a.mode_mut(false).finishes = 3;
        a.mode_mut(false).deaths = 30;
        a.mode_mut(false).play_seconds = 20.0;
        book.maps.insert("a/main".into(), a);
        let view = View::from_book(&book, "kid");
        assert_eq!(
            (view.games_cleared, view.deaths, view.play_seconds),
            (1, 100, 60.0)
        );
        assert_eq!(
            (view.ta.cleared, view.ta.deaths, view.ta.play_seconds),
            (1, 70, 40.0)
        );
        assert_eq!(
            (
                view.classic.cleared,
                view.classic.deaths,
                view.classic.play_seconds
            ),
            (1, 30, 20.0)
        );
    }

    #[test]
    fn the_showcase_is_the_three_most_recent_games_pbs() {
        let mut book = Book::default();
        for (game, at, ticks) in [
            ("old", 10, 900),
            ("new", 30, 500),
            ("mid", 20, 700),
            ("fourth", 5, 100),
        ] {
            let mut m = map(game, 1, 1, 10.0);
            let mut board = Board::default();
            board.add(crate::stats::Run {
                ticks,
                deaths: 1,
                splits: vec![ticks],
                segment_deaths: vec![1],
                finished_at: at,
                replay: None,
                death_log: Default::default(),
            });
            m.boards.insert("ranked/NM".into(), board);
            m.mode_mut(true).last_played = Some(at);
            book.maps.insert(format!("{game}/main"), m);
        }
        let view = View::from_book(&book, "kid");
        let games: Vec<&str> = view.showcase.iter().map(|s| s.game.as_str()).collect();
        assert_eq!(games, ["new", "mid", "old"], "newest three, not the fastest");
        assert_eq!(view.showcase[0].ticks, 500);
        assert_eq!(view.showcase[0].map, "main");
    }

    #[test]
    fn milestones_are_facts_and_read_dash_when_unknown() {
        let empty = View::from_book(&Book::default(), "kid");
        assert!(
            empty.milestones[..3].iter().all(|m| m.detail == "—"),
            "{:?}",
            empty.milestones
        );
        assert_eq!(empty.milestones[3].detail, "0 games", "no game finished yet");
        let mut book = Book::default();
        let mut m = map("a", 1, 0, 10.0);
        let mut board = Board::default();
        board.add(crate::stats::Run {
            ticks: 250,
            deaths: 0,
            splits: vec![250],
            segment_deaths: vec![0],
            finished_at: 7,
            replay: None,
            death_log: Default::default(),
        });
        m.boards.insert("ranked/NM".into(), board);
        book.maps.insert("a/main".into(), m);
        let view = View::from_book(&book, "kid");
        assert_eq!(view.milestones[0].detail, "main · 0:05.00");
        assert_eq!(view.milestones[1].detail, "main · 0:05.00", "deathless");
        assert_eq!(view.milestones[2].detail, "main · 0:05.00", "best time");
    }
}
