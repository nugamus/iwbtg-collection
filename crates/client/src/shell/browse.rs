//! Browse, the catalog (m5 C15, #50): every published game as a card, downloaded on demand.
//!
//! Search comes first and has the focus when the screen opens; below it three filters and a sort,
//! then six large cards (3 x 2) and the focused game's details on the right. A card's button turns
//! into its download's progress bar; the full list is the bell's In progress part. A game on the
//! removal list is one quiet line above the grid, never a grey card.
//!
//! The screen follows the UI foundation: it is built once, focus moves only a ring (no layout),
//! the grid, the filters and the detail panel are `ui::live` parts that rebuild only when their
//! data changes, and the page scales with the window through `ui::fit_scale`.

use bevy::camera::visibility::RenderLayers;
use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::IsDefaultUiCamera;
use bevy::ui_widgets::Activate;
use bevy::window::PrimaryWindow;

use super::AppScreen;
use crate::catalog::{self, CatalogState, Entry, Filters, InstalledFilter, Sort, Status};
use crate::ui::backdrop::{Backdrop, dim};
use crate::ui::focus;
use crate::ui::fonts::Type;
use crate::ui::hints::hints;
use crate::ui::live;
use crate::ui::mode::Mode;
use crate::ui::shape::Shape;
use crate::ui::tokens;
use crate::ui::toolbar::toolbar_with;
use crate::ui::widgets::{
    ButtonKind, SearchField, button_off, button_with, chip, chip_off, control, ellipsis_text, search_field,
    text,
};

/// The window's title on Browse.
pub const TITLE: &str = "IWBTG Collection";
/// The artboard's height, scaled to the real window (`ui::fit_scale`).
const DESIGN_HEIGHT: f32 = 1080.0;
/// The grid's columns and the card height (m5 C15: three across, 330 px tall).
const COLUMNS: usize = 3;
const CARD_HEIGHT: f32 = 330.0;
/// The right panel's width (560 of 1920).
const PANEL_WIDTH: f32 = 560.0;

/// What the screen remembers between frames: the query, the filters and the focused card.
#[derive(Resource, Debug, Default)]
pub struct BrowseState {
    pub search: String,
    pub filters: Filters,
    /// The focused card, an index into [`BrowseState::ids`].
    pub focused: usize,
    /// The ids the grid currently shows, so the keys know how far to move.
    pub ids: Vec<String>,
}

pub struct BrowsePlugin;

impl Plugin for BrowsePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<BrowseState>()
            .add_systems(OnEnter(AppScreen::Browse), enter)
            .add_systems(
                Update,
                (
                    read_search,
                    (draw_grid, draw_detail, draw_controls).chain(),
                    update_removal,
                    focus_cards,
                    (keys.run_if(crate::settings_screen::closed), scale),
                )
                    .chain()
                    .run_if(in_state(AppScreen::Browse)),
            )
            .add_observer(on_activate);
    }
}

/// The page's camera.
fn camera(commands: &mut Commands) -> Entity {
    commands
        .spawn((
            Camera2d,
            Camera {
                order: 10,
                clear_color: ClearColorConfig::None,
                ..default()
            },
            RenderLayers::none(),
            IsDefaultUiCamera,
            DespawnOnExit(AppScreen::Browse),
        ))
        .id()
}

/// Builds the page once, when Browse opens.
#[allow(clippy::too_many_arguments, reason = "the page's parts")]
fn enter(
    mut commands: Commands,
    catalog: Res<CatalogState>,
    mode: Option<Res<Mode>>,
    mut browse: ResMut<BrowseState>,
    mut backdrop: Option<ResMut<Backdrop>>,
    mut window: Query<&mut Window, With<PrimaryWindow>>,
    mut scale: ResMut<UiScale>,
) {
    let mode = mode.as_deref().copied().unwrap_or_default();
    let camera = camera(&mut commands);
    // A new opening: search empty, first card focused.
    *browse = BrowseState::default();
    let placeholder = crate::locale::text("browse_search");
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            UiTargetCamera(camera),
            DespawnOnExit(AppScreen::Browse),
        ))
        .with_children(|page| {
            page.spawn(toolbar_with(mode, Some(crate::locale::text("browse_crumb"))));
            page.spawn((
                Node {
                    flex_grow: 1.0,
                    min_height: Val::Px(0.0),
                    flex_direction: FlexDirection::Row,
                    column_gap: Val::Px(60.0),
                    padding: UiRect {
                        left: Val::Px(80.0),
                        right: Val::Px(80.0),
                        top: Val::Px(40.0),
                        bottom: Val::Px(26.0),
                    },
                    ..default()
                },
                // The toolbar fills the top; the page begins under it.
                UiTargetCamera(camera),
            ))
            .with_children(|body| {
                body.spawn((Node {
                    flex_grow: 1.0,
                    min_width: Val::Px(0.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(16.0),
                    ..default()
                },))
                    .with_children(|left| {
                        // Search.
                        left.spawn((
                            Node {
                                height: Val::Px(48.0),
                                flex_shrink: 0.0,
                                ..default()
                            },
                            children![search_field(placeholder, "")],
                        ));
                        // The filters and the sort.
                        left.spawn((
                            Node {
                                height: Val::Px(38.0),
                                flex_shrink: 0.0,
                                align_items: AlignItems::Center,
                                column_gap: Val::Px(10.0),
                                padding: UiRect::left(Val::Px(10.0)),
                                ..default()
                            },
                            ControlsPart,
                        ));
                        // The removal line, hidden until a valid list named one.
                        left.spawn((
                            Node {
                                display: if catalog.removed_line.is_some() {
                                    Display::Flex
                                } else {
                                    Display::None
                                },
                                align_items: AlignItems::Center,
                                column_gap: Val::Px(10.0),
                                flex_shrink: 0.0,
                                ..default()
                            },
                            RemovalLine,
                            children![(
                                text(
                                    catalog.removed_line.as_deref().unwrap_or_default(),
                                    Type::barlow(14.0, 400),
                                    tokens::SOFT
                                ),
                                RemovalText
                            )],
                        ));
                        // The grid: six cards at a time, scrolling.
                        left.spawn((
                            GridPart,
                            Node {
                                display: Display::Grid,
                                flex_grow: 1.0,
                                min_height: Val::Px(0.0),
                                grid_template_columns: vec![GridTrack::flex(1.0); COLUMNS],
                                grid_auto_rows: vec![GridTrack::px(CARD_HEIGHT)],
                                column_gap: Val::Px(24.0),
                                row_gap: Val::Px(26.0),
                                overflow: Overflow::scroll_y(),
                                ..default()
                            },
                        ));
                        // The keys.
                        left.spawn(hints(&[
                            ("Type", crate::locale::text("browse_hint_search")),
                            ("↑↓←→", crate::locale::text("browse_hint_pick")),
                            (crate::ui::hints::ENTER, crate::locale::text("browse_hint_get")),
                            (crate::ui::hints::ESC, crate::locale::text("browse_hint_back")),
                        ]));
                    });
                // The focused game.
                body.spawn((
                    DetailPanel,
                    Node {
                        width: Val::Px(PANEL_WIDTH),
                        flex_shrink: 0.0,
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(18.0),
                        padding: UiRect::all(Val::Px(28.0)),
                        border_radius: BorderRadius::all(Val::Px(10.0)),
                        overflow: Overflow::clip(),
                        ..default()
                    },
                    BackgroundColor(tokens::CARD),
                ));
            });
        });
    if let Some(backdrop) = backdrop.as_mut() {
        backdrop.art = None;
        backdrop.dim = dim::BROWSE;
    }
    // The page lays out at the design height before the window's scale is known.
    if let Ok(window) = window.single_mut() {
        let size = window.size();
        if size.x >= 1.0 && size.y >= 1.0 {
            scale.0 = crate::ui::fit_scale(size, DESIGN_HEIGHT, super::select::MIN_WIDTH);
        }
    }
    for mut window in &mut window {
        window.title = TITLE.to_owned();
    }
}

#[derive(Component)]
struct GridPart;
#[derive(Component)]
pub(crate) struct DetailPanel;
#[derive(Component)]
struct ControlsPart;
#[derive(Component)]
struct RemovalLine;
#[derive(Component)]
struct RemovalText;
/// One card, by its index in the grid.
#[derive(Component, Clone, Copy)]
pub(crate) struct Card(pub(crate) usize);
/// The card's action (Get, Update).
#[derive(Component, Clone, Copy)]
struct CardAction(usize);
/// The detail panel's big action.
#[derive(Component)]
struct DetailAction;
/// A filter or the sort.
#[derive(Component, Clone, Copy)]
struct FilterChip(Filter);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filter {
    Status,
    Installed,
    Tag,
    Sort,
}

/// Scales the page with the window (`select::scale` for this screen).
fn scale(window: Single<&Window, With<PrimaryWindow>>, mut ui_scale: ResMut<UiScale>) {
    let size = window.size();
    if size.x < 1.0 || size.y < 1.0 {
        return;
    }
    let s = crate::ui::fit_scale(size, DESIGN_HEIGHT, super::select::MIN_WIDTH);
    if (ui_scale.0 - s).abs() > 1e-4 {
        ui_scale.0 = s;
    }
}

/// Reads the search field into the screen's state; a changed query refocuses the first card.
fn read_search(fields: Query<&EditableText, With<SearchField>>, mut browse: ResMut<BrowseState>) {
    let Ok(field) = fields.single() else {
        return;
    };
    let text = field.value().to_string();
    if text != browse.search {
        browse.search = text;
        browse.focused = 0;
    }
}

/// Shows the removal line when a verified list named a game, and keeps its words current.
fn update_removal(
    catalog: Res<CatalogState>,
    mut line: Query<&mut Node, With<RemovalLine>>,
    mut texts: Query<&mut Text, With<RemovalText>>,
) {
    let shown = catalog.removed_line.is_some();
    let display = if shown { Display::Flex } else { Display::None };
    for mut node in &mut line {
        if node.display != display {
            node.display = display;
        }
    }
    if let Some(removed) = &catalog.removed_line {
        for mut text in &mut texts {
            if text.0 != *removed {
                text.0 = removed.clone();
            }
        }
    }
}

/// The grid's cards, as data. Equal data rebuilds nothing (`ui::live`).
#[derive(Clone, PartialEq)]
struct CardData {
    id: String,
    title: String,
    creator: String,
    facts: String,
    status: Status,
    progress: f32,
    letter: String,
    status_name: String,
    /// The port status pill (`Ranked`, `Beta`, ...), or Unknown: never the download state.
    badge: String,
    badge_ink: Color,
}

impl CardData {
    fn of(entry: &Entry, catalog: &CatalogState) -> CardData {
        let status = catalog.status(entry);
        let job = catalog.job(&entry.id);
        let progress = job.map_or(0.0, |job| job.phase.fraction());
        let creator = entry
            .creators
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        // The catalog has no map count: the pill carries the port status, the line the size.
        let facts = size_line(entry.size);
        let letter = entry
            .title
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "?".to_owned());
        let badge = entry
            .port_status
            .clone()
            .unwrap_or_else(|| crate::locale::text("browse_unknown").to_owned());
        CardData {
            id: entry.id.clone(),
            title: entry.title.clone(),
            creator,
            facts,
            status,
            progress,
            letter,
            status_name: status.label().to_owned(),
            badge_ink: port_status_color(entry.port_status.as_deref()),
            badge,
        }
    }
}

/// The port status pill's colour (m5 C15's `ST` table).
fn port_status_color(status: Option<&str>) -> Color {
    match status {
        Some("Ranked") => tokens::RANKED,
        Some("Loved") => tokens::ACCENT_LIGHT,
        Some("Beta") => tokens::INK,
        Some("Unranked") => tokens::AMBER,
        _ => tokens::MUTED,
    }
}

fn card_bundle(index: usize, card: CardData) -> impl Bundle + use<> {
    (
        Card(index),
        Node {
            height: Val::Px(CARD_HEIGHT),
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::SpaceBetween,
            padding: UiRect::all(Val::Px(16.0)),
            border_radius: BorderRadius::all(Val::Px(10.0)),
            overflow: Overflow::clip(),
            ..default()
        },
        BackgroundColor(tokens::CARD),
        focus::ring(3.0, Color::WHITE),
        children![
            // The E8 first-letter tile and the status.
            (
                Node {
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::FlexStart,
                    ..default()
                },
                children![
                    (
                        Node {
                            width: Val::Px(64.0),
                            height: Val::Px(64.0),
                            border_radius: BorderRadius::all(Val::Px(10.0)),
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                        BackgroundColor(tokens::white(0.08)),
                        children![text(&card.letter, Type::barlow(28.0, 700), tokens::INK)],
                    ),
                    text(&card.badge, Type::barlow(12.0, 700), card.badge_ink),
                ],
            ),
            (
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(2.0),
                    ..default()
                },
                children![
                    ellipsis_text(&card.title, Type::barlow(18.0, 700), tokens::INK),
                    ellipsis_text(&card.creator, Type::barlow(14.0, 400), tokens::MUTED),
                ],
            ),
            (
                Node {
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(12.0),
                    ..default()
                },
                children![
                    (
                        Node {
                            flex_grow: 1.0,
                            min_width: Val::Px(0.0),
                            // A column, so the ellipsis box takes this row's width (its doc).
                            flex_direction: FlexDirection::Column,
                            ..default()
                        },
                        children![ellipsis_text(&card.facts, Type::barlow(14.0, 400), tokens::SOFT)],
                    ),
                    (
                        Node {
                            flex_shrink: 0.0,
                            ..default()
                        },
                        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
                            card_action(c, index, &card);
                        }))
                    ),
                ],
            ),
        ],
    )
}

/// The card's action: a button that downloads, or the download's progress bar, or Installed.
fn card_action(c: &mut ChildSpawner, index: usize, card: &CardData) {
    match card.status {
        Status::Available | Status::Update => {
            c.spawn((
                button_with(
                    ButtonKind::Primary,
                    40.0,
                    16.0,
                    text(&card.status_name, Type::barlow(15.0, 700), tokens::INK),
                ),
                CardAction(index),
            ));
        }
        Status::Queued | Status::Downloading => {
            let percent = (card.progress * 100.0) as u32;
            let label = if card.status == Status::Downloading {
                crate::locale::format("browse_progress", &[("percent", &percent)])
            } else {
                card.status_name.clone()
            };
            c.spawn((
                Node {
                    min_width: Val::Px(120.0),
                    height: Val::Px(40.0),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    overflow: Overflow::clip(),
                    ..default()
                },
                Shape::fill(tokens::over(tokens::ACCENT, 0.25, tokens::GROUND)),
                children![
                    (
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(0.0),
                            top: Val::Px(0.0),
                            bottom: Val::Px(0.0),
                            width: Val::Percent(card.progress * 100.0),
                            ..default()
                        },
                        BackgroundColor(tokens::ACCENT),
                        Pickable::IGNORE,
                    ),
                    text(&label, Type::barlow(15.0, 700), tokens::INK),
                ],
            ));
        }
        Status::Installed | Status::Removed => {
            c.spawn(button_off(
                ButtonKind::Secondary,
                40.0,
                16.0,
                text(&card.status_name, Type::barlow(15.0, 700), tokens::MUTED),
            ));
        }
    }
}

/// Builds the grid from the catalog's rows, and clamps the focus.
fn draw_grid(
    mut commands: Commands,
    grid: Query<Entity, With<GridPart>>,
    catalog: Res<CatalogState>,
    mut browse: ResMut<BrowseState>,
) {
    let rows = catalog.shown(&browse.search, &browse.filters);
    let cards: Vec<CardData> = rows.iter().map(|entry| CardData::of(entry, &catalog)).collect();
    let ids: Vec<String> = cards.iter().map(|card| card.id.clone()).collect();
    if browse.ids != ids {
        browse.ids = ids;
    }
    browse.focused = browse.focused.min(cards.len().saturating_sub(1));
    let Ok(grid) = grid.single() else {
        return;
    };
    live::queue_refresh(&mut commands, grid, cards, |c, cards| {
        for (index, card) in cards.iter().enumerate() {
            c.spawn(card_bundle(index, card.clone()));
        }
    });
}

/// Marks the focused card; the ring is an outline, so no layout moves.
fn focus_cards(browse: Res<BrowseState>, mut cards: Query<(&Card, &mut focus::Focused)>) {
    for (card, mut focused) in &mut cards {
        focus::set(&mut focused, card.0 == browse.focused);
    }
}

/// The right panel's data.
#[derive(Clone, PartialEq)]
struct DetailData {
    present: bool,
    title: String,
    creator: String,
    description: Option<String>,
    tags: Option<String>,
    facts: Vec<(String, String)>,
    status: Status,
    progress: f32,
    status_name: String,
    size: u64,
}

impl DetailData {
    fn of(entry: &Entry, catalog: &CatalogState) -> Self {
        let status = catalog.status(entry);
        let creator = entry
            .creators
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let mut tags: Vec<&str> = entry.tags.iter().flatten().map(String::as_str).collect();
        tags.extend(entry.free_tags.iter().flatten().map(String::as_str));
        let mut facts = vec![
            (
                crate::locale::text("browse_size").to_owned(),
                size_line(entry.size),
            ),
            (
                crate::locale::text("browse_port").to_owned(),
                entry.version.clone(),
            ),
            (
                crate::locale::text("browse_status").to_owned(),
                entry
                    .port_status
                    .clone()
                    .unwrap_or_else(|| crate::locale::text("browse_unknown").to_owned()),
            ),
        ];
        if let Some(stars) = entry.stars {
            facts.push((
                crate::locale::text("browse_stars").to_owned(),
                format!("{stars:.2}"),
            ));
        }
        let job = catalog.job(&entry.id);
        DetailData {
            present: true,
            title: entry.title.clone(),
            creator,
            description: entry.description.clone(),
            tags: (!tags.is_empty()).then(|| tags.join(" · ")),
            facts,
            status,
            progress: job.map_or(0.0, |job| job.phase.fraction()),
            status_name: status.label().to_owned(),
            size: entry.size,
        }
    }

    fn empty() -> Self {
        DetailData {
            present: false,
            title: crate::locale::text("browse_empty").to_owned(),
            creator: String::new(),
            description: None,
            tags: None,
            facts: Vec::new(),
            status: Status::Available,
            progress: 0.0,
            status_name: String::new(),
            size: 0,
        }
    }
}

fn draw_detail(
    mut commands: Commands,
    panel: Query<Entity, With<DetailPanel>>,
    catalog: Res<CatalogState>,
    browse: Res<BrowseState>,
) {
    let rows = catalog.shown(&browse.search, &browse.filters);
    let data = rows
        .get(browse.focused)
        .map_or_else(DetailData::empty, |entry| DetailData::of(entry, &catalog));
    let Ok(panel) = panel.single() else {
        return;
    };
    live::queue_refresh(&mut commands, panel, data, |c, data| {
        c.spawn(ellipsis_text(&data.title, Type::barlow(32.0, 700), tokens::INK));
        if !data.present {
            return;
        }
        if !data.creator.is_empty() {
            c.spawn(text(
                &crate::locale::format("browse_by", &[("creator", &data.creator)]),
                Type::barlow(16.0, 400),
                tokens::SOFT,
            ));
        }
        if let Some(description) = &data.description {
            c.spawn(text(description, Type::barlow(16.0, 400), tokens::ON_ART));
        }
        if let Some(tags) = &data.tags {
            c.spawn(ellipsis_text(tags, Type::barlow(13.0, 700), tokens::INK));
        }
        if !data.facts.is_empty() {
            c.spawn(Node {
                display: Display::Grid,
                grid_template_columns: vec![GridTrack::flex(1.0); 3],
                column_gap: Val::Px(14.0),
                ..default()
            })
            .with_children(|grid| {
                for (key, value) in &data.facts {
                    grid.spawn(Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(3.0),
                        ..default()
                    })
                    .with_children(|cell| {
                        cell.spawn(text(key, Type::barlow(11.0, 700), tokens::MUTED));
                        cell.spawn(text(value, Type::barlow(18.0, 600), tokens::INK));
                    });
                }
            });
        }
        detail_action(c, data);
        c.spawn(Node {
            flex_grow: 1.0,
            ..default()
        });
    });
}

fn detail_action(c: &mut ChildSpawner, data: &DetailData) {
    match data.status {
        Status::Available | Status::Update => {
            c.spawn((
                button_with(
                    ButtonKind::Primary,
                    64.0,
                    28.0,
                    // A content node of its own: bare `children!` would hang outside the layout.
                    (
                        Node {
                            align_items: AlignItems::Center,
                            column_gap: Val::Px(14.0),
                            ..default()
                        },
                        children![
                            text(&data.status_name, Type::barlow(22.0, 700), tokens::INK),
                            text(&size_line(data.size), Type::barlow(15.0, 600), tokens::MUTED),
                        ],
                    ),
                ),
                DetailAction,
            ));
        }
        Status::Queued | Status::Downloading => {
            let percent = (data.progress * 100.0) as u32;
            let label = if data.status == Status::Downloading {
                crate::locale::format("browse_progress", &[("percent", &percent)])
            } else {
                data.status_name.clone()
            };
            c.spawn((
                Node {
                    height: Val::Px(64.0),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    overflow: Overflow::clip(),
                    ..default()
                },
                Shape::fill(tokens::over(tokens::ACCENT, 0.25, tokens::GROUND)),
                children![
                    (
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(0.0),
                            top: Val::Px(0.0),
                            bottom: Val::Px(0.0),
                            width: Val::Percent(data.progress * 100.0),
                            ..default()
                        },
                        BackgroundColor(tokens::ACCENT),
                        Pickable::IGNORE,
                    ),
                    text(&label, Type::barlow(22.0, 700), tokens::INK),
                ],
            ));
        }
        Status::Installed | Status::Removed => {
            c.spawn(button_off(
                ButtonKind::Secondary,
                64.0,
                28.0,
                text(&data.status_name, Type::barlow(22.0, 700), tokens::MUTED),
            ));
        }
    }
}

/// The filter row's data; equal data rebuilds nothing.
#[derive(Clone, PartialEq)]
struct ControlsData {
    status_label: String,
    status_on: bool,
    status_known: bool,
    installed_label: String,
    installed_on: bool,
    tag_label: String,
    tag_on: bool,
    tag_known: bool,
    sort_label: String,
}

fn controls_data(entries: &[Entry], filters: &Filters) -> ControlsData {
    ControlsData {
        status_label: filters
            .status
            .clone()
            .unwrap_or_else(|| crate::locale::text("browse_all_statuses").to_owned()),
        status_on: filters.status.is_some(),
        status_known: !Filters::statuses(entries).is_empty(),
        installed_label: filters.installed.label().to_owned(),
        installed_on: filters.installed != InstalledFilter::Any,
        tag_label: filters
            .tag
            .clone()
            .unwrap_or_else(|| crate::locale::text("browse_all_tags").to_owned()),
        tag_on: filters.tag.is_some(),
        tag_known: !Filters::tags(entries).is_empty(),
        sort_label: filters.sort.label().to_owned(),
    }
}

fn draw_controls(
    mut commands: Commands,
    part: Query<Entity, With<ControlsPart>>,
    catalog: Res<CatalogState>,
    mut browse: ResMut<BrowseState>,
) {
    // "Newest ports" needs a release date; without one, sort by title rather than guess.
    if !catalog::sort_available(browse.filters.sort, &catalog.entries) {
        browse.filters.sort = Sort::Title;
    }
    let data = controls_data(&catalog.entries, &browse.filters);
    let Ok(part) = part.single() else {
        return;
    };
    live::queue_refresh(&mut commands, part, data, |c, data| {
        if data.status_known {
            c.spawn((
                chip(&data.status_label, data.status_on),
                FilterChip(Filter::Status),
            ));
        } else {
            c.spawn(chip_off(crate::locale::text("browse_all_statuses")));
        }
        c.spawn((
            chip(&data.installed_label, data.installed_on),
            FilterChip(Filter::Installed),
        ));
        if data.tag_known {
            c.spawn((chip(&data.tag_label, data.tag_on), FilterChip(Filter::Tag)));
        } else {
            c.spawn(chip_off(crate::locale::text("browse_all_tags")));
        }
        c.spawn((Node {
            flex_grow: 1.0,
            ..default()
        },));
        c.spawn((
            control(crate::locale::text("browse_sort"), &data.sort_label),
            FilterChip(Filter::Sort),
        ));
    });
}

/// Keys: arrows pick a card, Enter downloads the focused one, Escape goes back.
#[allow(clippy::too_many_arguments, reason = "the screen's keys and data")]
fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut focus: Option<ResMut<InputFocus>>,
    fields: Query<(), With<SearchField>>,
    mut browse: ResMut<BrowseState>,
    catalog: Res<CatalogState>,
    mut next: ResMut<NextState<AppScreen>>,
    mut commands: Commands,
) {
    let typing = focus
        .as_ref()
        .and_then(|f| f.get())
        .is_some_and(|entity| fields.contains(entity));
    let len = browse.ids.len();
    let step = |from: usize, by: isize, len: usize| -> usize {
        let to = from as isize + by;
        if to < 0 || to >= len as isize {
            from
        } else {
            to as usize
        }
    };
    if typing {
        // Down leaves the search field for the first card; the other arrows move its cursor.
        if keys.just_pressed(KeyCode::ArrowDown) && len > 0 {
            browse.focused = 0;
            if let Some(focus) = focus.as_mut() {
                focus.clear();
            }
        }
    } else if len > 0 {
        if keys.just_pressed(KeyCode::ArrowRight) && browse.focused % COLUMNS + 1 < COLUMNS {
            browse.focused = step(browse.focused, 1, len);
        }
        if keys.just_pressed(KeyCode::ArrowLeft) && !browse.focused.is_multiple_of(COLUMNS) {
            browse.focused = step(browse.focused, -1, len);
        }
        if keys.just_pressed(KeyCode::ArrowDown) {
            browse.focused = step(browse.focused, COLUMNS as isize, len);
        }
        if keys.just_pressed(KeyCode::ArrowUp) {
            browse.focused = step(browse.focused, -(COLUMNS as isize), len);
        }
    }
    // Enter on another widget (a filter chip, a card's button) is that widget's: it activates
    // through `Activate`, and this must not download a second game behind it.
    let on_other_widget = focus
        .as_ref()
        .and_then(|f| f.get())
        .is_some_and(|entity| !fields.contains(entity));
    if !on_other_widget
        && keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter])
        && let Some(entry) = browse
            .ids
            .get(browse.focused)
            .and_then(|id| catalog.entries.iter().find(|entry| &entry.id == id))
    {
        commands.write_message(catalog::DownloadRequest(entry.clone()));
    }
    if keys.just_pressed(KeyCode::Escape) {
        next.set(AppScreen::Menu);
    }
}

/// A click on a card's action, the detail button or a filter.
fn on_activate(
    activate: On<Activate>,
    cards: Query<&CardAction>,
    details: Query<&DetailAction>,
    chips: Query<&FilterChip>,
    mut browse: ResMut<BrowseState>,
    catalog: Res<CatalogState>,
    mut commands: Commands,
) {
    let entry_at = |browse: &BrowseState, index: usize| -> Option<Entry> {
        browse
            .ids
            .get(index)
            .and_then(|id| catalog.entries.iter().find(|entry| &entry.id == id))
            .cloned()
    };
    if let Ok(action) = cards.get(activate.entity) {
        browse.focused = action.0;
        if let Some(entry) = entry_at(&browse, action.0) {
            commands.write_message(catalog::DownloadRequest(entry));
        }
        return;
    }
    if details.get(activate.entity).is_ok() {
        if let Some(entry) = entry_at(&browse, browse.focused) {
            commands.write_message(catalog::DownloadRequest(entry));
        }
        return;
    }
    let Ok(chip) = chips.get(activate.entity) else {
        return;
    };
    match chip.0 {
        Filter::Status => browse.filters.cycle_status(&catalog.entries),
        Filter::Installed => browse.filters.installed = browse.filters.installed.cycle(),
        Filter::Tag => browse.filters.cycle_tag(&catalog.entries),
        Filter::Sort => browse.filters.cycle_sort(&catalog.entries),
    }
    browse.focused = 0;
}

/// `14.0 MB`.
fn size_line(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    const KB: f64 = 1024.0;
    let bytes = bytes as f64;
    if bytes >= MB {
        format!("{:.1} MB", bytes / MB)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes / KB)
    } else {
        format!("{bytes:.0} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_reads_in_mb_and_kb() {
        assert_eq!(size_line(14_680_064), "14.0 MB");
        assert_eq!(size_line(2048), "2.0 KB");
        assert_eq!(size_line(512), "512 B");
    }
}
