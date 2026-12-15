//! A game's right-click menu (#2094): Play, Practice, Show controls, Favorite, each collection
//! and Remove from library on the game under the pointer, at the pointer. Escape, a click outside
//! or a pick closes it.

use bevy::picking::events::{PointerClick, PointerPress};
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use bevy::window::PrimaryWindow;

use super::collections::Collections;
use super::library::Library;
use super::list::{GamePanel, Selection};
use crate::ui::mode::Mode;
use crate::ui::widgets::{chip, menu_panel};

/// What a menu item does.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Play,
    /// Opens the practice picker (Time Attack only: where its button is).
    Practice,
    /// Shows the Details tab, which lists the game's controls.
    Controls,
    Favorite,
    /// Adds the game to, or takes it out of, the collection with this index in
    /// [`Collections::names`].
    Collection(usize),
    Remove,
}

/// The open menu and the full-window catcher behind it.
#[derive(Component)]
pub struct GameMenu;

/// Whether no game menu is open: game select's own keys run only then.
pub(super) fn closed(menus: Query<(), With<GameMenu>>) -> bool {
    menus.is_empty()
}

fn close(commands: &mut Commands, menus: &Query<Entity, With<GameMenu>>) {
    for m in menus {
        commands.entity(m).despawn();
    }
}

/// A right-click on a game picks it and opens its menu at the pointer.
#[allow(clippy::too_many_arguments, reason = "the menu's inputs")]
pub(super) fn on_right_click(
    click: On<PointerClick>,
    games: Query<&GamePanel>,
    lib: Option<Res<Library>>,
    lists: Option<Res<Collections>>,
    sel: Option<ResMut<Selection>>,
    window: Query<&Window, With<PrimaryWindow>>,
    scale: Option<Res<UiScale>>,
    menus: Query<Entity, With<GameMenu>>,
    practice: Query<(), With<super::practice::OpenButton>>,
    mut commands: Commands,
) {
    if click.button != PointerButton::Secondary {
        return;
    }
    let (Ok(game), Some(lib), Some(mut sel)) = (games.get(click.entity), lib, sel) else {
        return;
    };
    let Some(info) = lib.games.get(game.0) else {
        return;
    };
    close(&mut commands, &menus);
    if sel.game != game.0 {
        *sel = Selection { game: game.0, map: 0 };
    }
    crate::audio::ui::post(crate::audio::ui::UiSound::DropdownOpen);
    let scale = scale.map_or(1.0, |s| s.0).max(1e-3);
    let (at, size) = window.single().map_or((Vec2::ZERO, Vec2::splat(1e4)), |w| {
        (w.cursor_position().unwrap_or_default(), w.size())
    });
    // Kept inside the window: it opens left or up of the pointer near the far edges.
    let names = lists.as_ref().map(|l| l.names()).unwrap_or_default();
    let rows = 4 + names.len() + usize::from(!practice.is_empty());
    let (w, h) = (240.0 * scale, (24.0 + 42.0 * rows as f32) * scale);
    let x = if at.x + w > size.x { at.x - w } else { at.x };
    let y = if at.y + h > size.y { at.y - h } else { at.y };
    let favorite = lists.as_ref().is_some_and(|l| l.is_favorite(&info.id));
    let member: Vec<bool> = names
        .iter()
        .map(|n| {
            lists
                .as_ref()
                .is_some_and(|l| l.contains(&super::collections::Pick::Named(n.clone()), &info.id))
        })
        .collect();
    let has_practice = !practice.is_empty();
    let local = crate::import::is_library(&info.path);
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            GlobalZIndex(19),
            GameMenu,
        ))
        .observe(
            |_: On<PointerPress>, menus: Query<Entity, With<GameMenu>>, mut commands: Commands| {
                close(&mut commands, &menus);
            },
        );
    commands
        .spawn((menu_panel(), GameMenu))
        .insert(Node {
            position_type: PositionType::Absolute,
            left: Val::Px(x.max(0.0) / scale),
            top: Val::Px(y.max(0.0) / scale),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Stretch,
            row_gap: Val::Px(6.0),
            padding: UiRect::all(Val::Px(12.0)),
            ..default()
        })
        .with_children(|m| {
            m.spawn((chip(crate::locale::text("select_play"), false), Item::Play));
            if has_practice {
                m.spawn((
                    chip(crate::locale::text("select_menu_practice"), false),
                    Item::Practice,
                ));
            }
            m.spawn((
                chip(crate::locale::text("select_menu_controls"), false),
                Item::Controls,
            ));
            let fav = if favorite {
                "collections_favorited"
            } else {
                "collections_favorite"
            };
            m.spawn((chip(crate::locale::text(fav), favorite), Item::Favorite));
            // Each collection, lit when the game is in it.
            for (i, (name, on)) in names.iter().zip(member).enumerate() {
                m.spawn((chip(name, on), Item::Collection(i)));
            }
            // A folder game is the player's file: only an imported copy can be removed here.
            if local {
                m.spawn((chip(crate::locale::text("select_remove"), false), Item::Remove));
            }
        });
}

/// A pick does its thing on the selected game and closes the menu.
#[allow(clippy::too_many_arguments, reason = "the menu's actions")]
pub(super) fn on_activate(
    activate: On<Activate>,
    items: Query<&Item>,
    lib: Option<Res<Library>>,
    sel: Option<Res<Selection>>,
    lists: Option<ResMut<Collections>>,
    mode: Option<Res<Mode>>,
    tab: Option<ResMut<super::ranking::Tab>>,
    practice: Query<Entity, With<super::practice::OpenButton>>,
    menus: Query<Entity, With<GameMenu>>,
    mut commands: Commands,
) {
    let (Ok(item), Some(lib), Some(sel)) = (items.get(activate.entity), lib, sel) else {
        return;
    };
    close(&mut commands, &menus);
    let Some(game) = lib.games.get(sel.game) else {
        return;
    };
    crate::audio::ui::post(crate::audio::ui::UiSound::Select);
    match item {
        Item::Play => super::play(
            &mut commands,
            game.path.clone(),
            super::map_id(game, sel.map),
            super::play_mode(mode.as_deref()),
            None,
        ),
        Item::Practice => {
            if let Some(button) = practice.iter().next() {
                commands.trigger(Activate { entity: button });
            }
        }
        Item::Controls => {
            if let Some(mut tab) = tab {
                *tab = super::ranking::Tab::Details;
            }
        }
        Item::Favorite => {
            if let Some(mut lists) = lists {
                lists.toggle_favorite(&game.id);
            }
        }
        Item::Collection(i) => {
            if let Some(mut lists) = lists
                && let Some(name) = lists.names().get(*i).cloned()
            {
                lists.toggle(&super::collections::Pick::Named(name), &game.id);
            }
        }
        Item::Remove => super::ask_remove(&mut commands, game),
    }
}

/// Escape closes the menu (and only the menu).
pub(super) fn keys(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    menus: Query<Entity, With<GameMenu>>,
    mut commands: Commands,
) {
    if !menus.is_empty() && keys.just_pressed(KeyCode::Escape) {
        keys.clear_just_pressed(KeyCode::Escape);
        crate::audio::ui::post(crate::audio::ui::UiSound::Back);
        close(&mut commands, &menus);
    }
}
