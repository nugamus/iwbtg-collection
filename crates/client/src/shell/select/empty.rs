//! Game select's empty states (#2104): when the list shows no game, a line in its place says why
//! and offers the one thing to do about it. No games yet: drop a game file on the window. A
//! search that matches nothing: Clear search. Filters that hide everything: Reset filters.

use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Activate;

use super::AppScreen;
use super::filters::Filters;
use super::library::Library;
use super::list::Shown;
use crate::ui::fonts::Type;
use crate::ui::tokens;
use crate::ui::widgets::{ButtonKind, SearchField, button, text};

/// Why the list is empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    NoGames,
    NoMatch,
    Filtered,
}

/// The empty state's box, its two lines and its button.
#[derive(Component)]
pub(super) struct EmptyState;
#[derive(Component)]
pub(super) struct Title;
#[derive(Component)]
pub(super) struct Line;

/// The empty state's buttons; the one the case needs shows.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyButton {
    /// Opens the file picker (no games yet).
    AddGame,
    ClearSearch,
    ResetFilters,
}

/// Why the list is empty, or `None` when it shows a game.
pub fn why(lib: &Library, shown: &Shown, filters: &Filters) -> Option<Why> {
    if lib.games.is_empty() {
        Some(Why::NoGames)
    } else if !shown.order().is_empty() {
        None
    } else if filters.search.trim().is_empty() {
        Some(Why::Filtered)
    } else {
        Some(Why::NoMatch)
    }
}

/// Spawns the (hidden) empty state where the list goes.
pub(super) fn spawn(commands: &mut Commands, camera: Entity) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(64.0),
                top: Val::Px(super::list::TOP + 80.0),
                width: Val::Px(760.0),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexStart,
                row_gap: Val::Px(12.0),
                display: Display::None,
                ..default()
            },
            EmptyState,
            UiTargetCamera(camera),
            DespawnOnExit(AppScreen::Select),
        ))
        .with_children(|c| {
            c.spawn((text("", Type::barlow(28.0, 700), tokens::INK), Title));
            c.spawn((
                text("", Type::barlow(16.0, 400), tokens::SOFT),
                TextLayout::linebreak(LineBreak::WordOrCharacter),
                Line,
            ));
            for b in [
                EmptyButton::AddGame,
                EmptyButton::ClearSearch,
                EmptyButton::ResetFilters,
            ] {
                if b == EmptyButton::AddGame && !crate::import::CAN_PICK {
                    continue;
                }
                let label = match b {
                    EmptyButton::AddGame => "select_add_game",
                    EmptyButton::ClearSearch => "select_clear_search",
                    EmptyButton::ResetFilters => "select_reset_filters",
                };
                c.spawn((button(crate::locale::text(label), ButtonKind::Secondary), b));
            }
        });
}

/// Shows the state the list is in, with its words and button.
#[allow(
    clippy::type_complexity,
    clippy::too_many_arguments,
    reason = "the box, its lines and its buttons"
)]
pub(super) fn follow(
    lib: Res<Library>,
    shown: Res<Shown>,
    filters: Res<Filters>,
    mut boxes: Query<&mut Node, (With<EmptyState>, Without<EmptyButton>)>,
    mut titles: Query<&mut Text, (With<Title>, Without<Line>)>,
    mut lines: Query<&mut Text, (With<Line>, Without<Title>)>,
    mut buttons: Query<(&EmptyButton, &mut Node), Without<EmptyState>>,
    added: Query<(), Added<EmptyState>>,
) {
    if !lib.is_changed() && !shown.is_changed() && !filters.is_changed() && added.is_empty() {
        return;
    }
    let why = why(&lib, &shown, &filters);
    for mut node in &mut boxes {
        let want = if why.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != want {
            node.display = want;
        }
    }
    let Some(why) = why else {
        return;
    };
    let (title, line) = match why {
        Why::NoGames => (
            crate::locale::text("select_empty_title").to_owned(),
            crate::locale::text("select_empty_line").to_owned(),
        ),
        Why::NoMatch => (
            crate::locale::format("select_no_match", &[("query", &filters.search.trim())]),
            String::new(),
        ),
        Why::Filtered => (crate::locale::text("select_filtered").to_owned(), String::new()),
    };
    for mut t in &mut titles {
        t.0 = Type::barlow(28.0, 700).set(&title);
    }
    for mut t in &mut lines {
        t.0 = Type::barlow(16.0, 400).set(&line);
    }
    for (b, mut node) in &mut buttons {
        let on = matches!(
            (why, b),
            (Why::NoGames, EmptyButton::AddGame)
                | (Why::NoMatch, EmptyButton::ClearSearch)
                | (Why::Filtered, EmptyButton::ResetFilters)
        );
        let want = if on { Display::Flex } else { Display::None };
        if node.display != want {
            node.display = want;
        }
    }
}

/// Clear search empties the search field; Reset filters puts every filter back.
pub(super) fn on_activate(
    activate: On<Activate>,
    buttons: Query<&EmptyButton>,
    mut fields: Query<&mut EditableText, With<SearchField>>,
    filters: Option<ResMut<Filters>>,
    mut commands: Commands,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    match button {
        EmptyButton::AddGame => commands.queue(crate::import::ask_for_file),
        EmptyButton::ClearSearch => {
            for mut f in &mut fields {
                f.clear();
            }
        }
        EmptyButton::ResetFilters => {
            if let Some(mut f) = filters {
                let search = f.search.clone();
                *f = Filters {
                    search,
                    ..Filters::default()
                };
            }
        }
    }
}
