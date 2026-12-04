//! The HUD editor, opened by the settings' "On the HUD" Customize button: a picture of the game
//! window with the HUD's elements where a run shows them (the leaderboard in the left column; the
//! timer, deaths, stage, stage deaths, input display and mods in the right one) around the game in
//! the middle. A click on an element, or Enter or Space on the one under the keys, shows or hides
//! it; the change applies at once (`hud::Shown`) and is saved like every setting. Arrows move,
//! Escape closes the editor and leaves the settings open.

use bevy::input::keyboard::KeyCode;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};

use crate::locale;
use crate::settings;
use crate::ui::fonts::Type;
use crate::ui::shape::Shape;
use crate::ui::tokens;
use crate::ui::widgets::text;

/// The elements, in keyboard order, with the side they sit on (false: left column).
pub const ELEMENTS: [(&str, &str, bool); 7] = [
    ("leaderboard", "set_hud_leaderboard", false),
    ("timer", "set_hud_timer", true),
    ("deaths", "set_hud_deaths", true),
    ("stage", "set_hud_stage", true),
    ("stage_deaths", "set_hud_stage_deaths", true),
    ("input", "set_hud_input", true),
    ("mods", "set_hud_mods", true),
];

/// Whether the editor is open, and the element under the keys.
#[derive(Resource, Debug, Default)]
pub struct Editor {
    pub open: bool,
    pub at: usize,
}

impl Editor {
    pub fn open(&mut self) {
        self.open = true;
        self.at = 0;
    }
}

/// Whether the editor is closed (the settings overlay's keys wait while it is open).
pub fn closed(e: Option<Res<Editor>>) -> bool {
    !e.is_some_and(|e| e.open)
}

/// The editor's root, built from the shown elements and the cursor.
#[derive(Component)]
struct Root((Vec<bool>, usize));

/// A tile: the element it switches.
#[derive(Component, Clone, Copy)]
struct Tile(usize);

/// The editor's Done button.
#[derive(Component)]
struct Done;

pub fn plugin(app: &mut App) {
    app.init_resource::<Editor>()
        .add_observer(on_activate)
        .add_systems(Update, (keys, draw).chain().after(super::calibrate::Systems));
}

/// Which elements show now, in [`ELEMENTS`] order.
fn shown() -> Vec<bool> {
    let mut show = settings::get().hud_show;
    ELEMENTS
        .iter()
        .map(|(name, ..)| show.get_mut(name).is_some_and(|b| *b))
        .collect()
}

/// Shows or hides element `i`, saves it and applies it to the HUD.
fn switch(world: &mut World, i: usize) {
    let Some((name, ..)) = ELEMENTS.get(i) else {
        return;
    };
    settings::update(|s| {
        if let Some(b) = s.hud_show.get_mut(name) {
            *b = !*b;
        }
    });
    let s = settings::get();
    if let Some(mut hud) = world.get_resource_mut::<crate::hud::Shown>() {
        hud.0 = s.hud_show;
    }
}

fn keys(world: &mut World) {
    if !world.resource::<Editor>().open {
        return;
    }
    let Some(keys) = world.get_resource::<ButtonInput<KeyCode>>() else {
        return;
    };
    let down = keys.any_just_pressed([KeyCode::ArrowDown, KeyCode::ArrowRight]);
    let up = keys.any_just_pressed([KeyCode::ArrowUp, KeyCode::ArrowLeft]);
    let pick = keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter, KeyCode::Space]);
    let close = keys.just_pressed(KeyCode::Escape);
    let n = ELEMENTS.len();
    let mut editor = world.resource_mut::<Editor>();
    if close {
        editor.open = false;
        return;
    }
    if down {
        editor.at = (editor.at + 1) % n;
    }
    if up {
        editor.at = (editor.at + n - 1) % n;
    }
    let at = editor.at;
    if pick {
        switch(world, at);
    }
}

fn on_activate(
    activate: On<Activate>,
    tiles: Query<&Tile>,
    done: Query<(), With<Done>>,
    mut commands: Commands,
) {
    if let Ok(&Tile(i)) = tiles.get(activate.entity) {
        commands.queue(move |world: &mut World| {
            world.resource_mut::<Editor>().at = i;
            switch(world, i);
        });
    } else if done.contains(activate.entity) {
        commands.queue(|world: &mut World| world.resource_mut::<Editor>().open = false);
    }
}

/// Builds the editor while it is open (again when an element or the cursor changes) and takes it
/// down when it closes.
fn draw(world: &mut World) {
    let open = world.resource::<Editor>().open;
    let key = (shown(), world.resource::<Editor>().at);
    let roots: Vec<(Entity, bool)> = world
        .query::<(Entity, &Root)>()
        .iter(world)
        .map(|(e, r)| (e, r.0 == key))
        .collect();
    if roots.iter().any(|(_, same)| *same) && open {
        return;
    }
    for (e, _) in roots {
        world.entity_mut(e).despawn();
    }
    if open {
        build(world, key);
    }
}

fn tile(i: usize, label: &str, on: bool, focused: bool, height: f32) -> impl Bundle + use<> {
    let fill = if on {
        tokens::over(tokens::ACCENT, 0.28, tokens::CARD_SOLID)
    } else {
        tokens::white(0.05)
    };
    let shape = Shape {
        shear: 0.0,
        radius: 8.0,
        ..if focused {
            Shape::fill(fill).with_ring(2.0, Color::WHITE)
        } else {
            Shape::fill(fill).with_ring(1.0, tokens::white(0.25))
        }
    };
    let label = label.to_owned();
    let state = locale::text(if on {
        "hud_editor_shown"
    } else {
        "hud_editor_hidden"
    })
    .to_owned();
    (
        Button,
        Hovered::default(),
        Tile(i),
        Node {
            width: Val::Percent(100.0),
            height: Val::Px(height),
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::Center,
            padding: UiRect::horizontal(Val::Px(12.0)),
            row_gap: Val::Px(2.0),
            ..default()
        },
        shape,
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn(text(
                &label,
                Type::barlow(15.0, 700),
                if on { tokens::INK } else { tokens::MUTED },
            ));
            c.spawn(text(
                &state,
                Type::barlow(12.0, 500),
                if on { tokens::SOFT } else { tokens::MUTED },
            ));
        })),
    )
}

fn build(world: &mut World, key: (Vec<bool>, usize)) {
    let (on, at) = key.clone();
    world.spawn((
        Root(key),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            row_gap: Val::Px(18.0),
            ..default()
        },
        BackgroundColor(tokens::dark(Color::srgb_u8(5, 6, 10), 0.78)),
        GlobalZIndex(70),
        crate::pause::OverPause,
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn(text(
                locale::text("hud_editor_title"),
                Type::condensed(44.0, 700).italic(),
                tokens::INK,
            ));
            c.spawn(text(
                locale::text("hud_editor_hint"),
                Type::barlow(15.0, 500),
                tokens::SOFT,
            ));
            // The game window: the left column, the game, the right column.
            c.spawn((
                Node {
                    width: Val::Px(880.0),
                    max_width: Val::Percent(92.0),
                    height: Val::Px(440.0),
                    padding: UiRect::all(Val::Px(14.0)),
                    column_gap: Val::Px(14.0),
                    ..default()
                },
                Shape {
                    shear: 0.0,
                    radius: 12.0,
                    ..Shape::fill(tokens::white(0.04)).with_ring(1.0, tokens::white(0.3))
                },
            ))
            .with_children(|c| {
                let column = |c: &mut ChildSpawner, right: bool, on: &[bool], at: usize| {
                    c.spawn(Node {
                        width: Val::Percent(22.0),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(8.0),
                        ..default()
                    })
                    .with_children(|c| {
                        for (i, (_, label, side)) in ELEMENTS.iter().enumerate() {
                            if *side == right {
                                let h = if right { 50.0 } else { 160.0 };
                                c.spawn(tile(i, locale::text(label), on[i], i == at, h));
                            }
                        }
                    });
                };
                column(c, false, &on, at);
                c.spawn((
                    Node {
                        flex_grow: 1.0,
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                    Shape {
                        shear: 0.0,
                        radius: 6.0,
                        ..Shape::fill(tokens::black(0.35))
                    },
                    children![text(
                        locale::text("hud_editor_game"),
                        Type::barlow(16.0, 600),
                        tokens::MUTED
                    )],
                ));
                column(c, true, &on, at);
            });
            c.spawn((
                Done,
                crate::ui::widgets::button_with(
                    crate::ui::widgets::ButtonKind::Primary,
                    44.0,
                    24.0,
                    children![text(locale::text("hud_editor_done"), Type::PRIMARY, tokens::INK)],
                ),
            ));
        })),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Enter switches the element under the keys and the HUD follows at once; Escape closes the
    /// editor only.
    #[test]
    fn keys_switch_the_element_and_escape_closes() {
        // Settings in memory, no file.
        crate::testkit::init();
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .insert_resource(crate::hud::Shown(settings::get().hud_show))
            .add_systems(Update, keys);
        app.world_mut().init_resource::<Editor>();
        app.world_mut().resource_mut::<Editor>().open();
        let before = settings::get().hud_show.timer;
        let press = |app: &mut App, k: KeyCode| {
            app.world_mut().resource_mut::<ButtonInput<KeyCode>>().press(k);
            app.update();
            let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            input.release_all();
            input.clear();
        };
        press(&mut app, KeyCode::ArrowDown);
        assert_eq!(app.world().resource::<Editor>().at, 1, "on the timer");
        press(&mut app, KeyCode::Enter);
        assert_eq!(settings::get().hud_show.timer, !before);
        assert_eq!(
            app.world().resource::<crate::hud::Shown>().0.timer,
            !before,
            "the HUD follows"
        );
        press(&mut app, KeyCode::Enter);
        assert_eq!(settings::get().hud_show.timer, before);
        press(&mut app, KeyCode::Escape);
        assert!(!app.world().resource::<Editor>().open);
    }
}
