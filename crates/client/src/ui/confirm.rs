//! The confirm dialog (#1934): before an action that loses something (quitting the client,
//! deleting a collection), a modal card asks first. Cancel is focused, so Enter on a misclick
//! keeps everything; Escape and a click on the dim cancel too. The card holds the keyboard while
//! it shows, so no screen behind it reacts.

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use super::fonts::Type;
use super::shape::Shape;
use super::tokens;
use super::widgets::{self, ButtonKind, text};

/// The action waiting for an answer.
type Action = Box<dyn FnOnce(&mut World) + Send + Sync>;

/// What the open dialog does on Confirm, and on Cancel.
#[derive(Resource)]
struct Pending(Option<Action>, Option<Action>);

/// The dialog's root (the dim).
#[derive(Component)]
pub struct ConfirmDialog;

/// A button of the dialog.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Cancel,
    Confirm,
}

pub(crate) fn plugin(app: &mut App) {
    app.add_observer(on_activate)
        .add_observer(on_dim_click)
        .add_systems(PreUpdate, hold_keys.after(bevy::input::InputSystems));
}

/// Asks `title` (with `body` under it) before `run`; `confirm` labels the button that runs it.
pub fn ask(
    commands: &mut Commands,
    title: String,
    body: String,
    confirm: String,
    run: impl FnOnce(&mut World) + Send + Sync + 'static,
) {
    ask_or(commands, title, body, confirm, run, |_| {});
}

/// [`ask`], with `cancel` run when the player says no (Cancel, Escape, a click outside).
pub fn ask_or(
    commands: &mut Commands,
    title: String,
    body: String,
    confirm: String,
    run: impl FnOnce(&mut World) + Send + Sync + 'static,
    cancel: impl FnOnce(&mut World) + Send + Sync + 'static,
) {
    commands.queue(move |world: &mut World| {
        close(world);
        world.insert_resource(Pending(Some(Box::new(run)), Some(Box::new(cancel))));
        let cancel = spawn(world, &title, &body, &confirm);
        if let Some(mut focus) = world.get_resource_mut::<InputFocus>() {
            focus.set(cancel, FocusCause::Navigated);
        }
    });
}

/// Takes the dialog down unanswered: neither action runs (a timed question that ran out).
pub fn dismiss(world: &mut World) {
    close(world);
}

fn close(world: &mut World) {
    let shown: Vec<Entity> = world
        .query_filtered::<Entity, With<ConfirmDialog>>()
        .iter(world)
        .collect();
    for e in shown {
        world.despawn(e);
    }
    world.remove_resource::<Pending>();
}

/// The dim, the card, its words and the two buttons; returns Cancel.
fn spawn(world: &mut World, title: &str, body: &str, confirm: &str) -> Entity {
    let mut cancel = Entity::PLACEHOLDER;
    world
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(tokens::black(0.62)),
            // Over every screen and the notices (30), like the update dialog.
            GlobalZIndex(40),
            ConfirmDialog,
        ))
        .with_children(|dim| {
            dim.spawn((
                Node {
                    width: Val::Px(560.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(16.0),
                    padding: UiRect::axes(Val::Px(36.0), Val::Px(28.0)),
                    ..default()
                },
                Shape {
                    shear: 0.0,
                    radius: 10.0,
                    ..Shape::fill(tokens::CARD_SOLID).with_shadow(30.0, 80.0, tokens::black(0.6))
                },
                Pickable {
                    should_block_lower: true,
                    is_hoverable: false,
                },
            ))
            .with_children(|card| {
                card.spawn((
                    text(title, Type::barlow(26.0, 700), tokens::INK),
                    TextLayout::linebreak(LineBreak::WordOrCharacter),
                ));
                if !body.is_empty() {
                    card.spawn((
                        text(body, Type::barlow(16.0, 400), tokens::SOFT),
                        TextLayout::linebreak(LineBreak::WordOrCharacter),
                    ));
                }
                card.spawn(Node {
                    column_gap: Val::Px(10.0),
                    justify_content: JustifyContent::FlexEnd,
                    margin: UiRect::top(Val::Px(8.0)),
                    ..default()
                })
                .with_children(|row| {
                    cancel = row
                        .spawn((
                            widgets::button(crate::locale::text("confirm_cancel"), ButtonKind::Secondary),
                            Answer::Cancel,
                        ))
                        .id();
                    row.spawn((widgets::button(confirm, ButtonKind::Primary), Answer::Confirm));
                });
            });
        });
    cancel
}

/// Confirm runs the action; Cancel drops it. Either closes the dialog.
fn on_activate(activate: On<Activate>, answers: Query<&Answer>, mut commands: Commands) {
    let Ok(answer) = answers.get(activate.entity).copied() else {
        return;
    };
    commands.queue(move |world: &mut World| answer_with(world, answer));
}

/// A click on the dim around the card cancels.
fn on_dim_click(
    click: On<bevy::picking::events::PointerClick>,
    dims: Query<(), With<ConfirmDialog>>,
    mut commands: Commands,
) {
    if dims.contains(click.entity) {
        commands.queue(|world: &mut World| answer_with(world, Answer::Cancel));
    }
}

fn answer_with(world: &mut World, answer: Answer) {
    let (run, cancel) = world
        .get_resource_mut::<Pending>()
        .map_or((None, None), |mut p| (p.0.take(), p.1.take()));
    close(world);
    crate::audio::ui::post(match answer {
        Answer::Confirm => crate::audio::ui::UiSound::Select,
        Answer::Cancel => crate::audio::ui::UiSound::Back,
    });
    let act = if answer == Answer::Confirm { run } else { cancel };
    if let Some(act) = act {
        act(world);
    }
}

/// While the dialog shows it is modal: Escape cancels and no key reaches the screens behind.
/// Enter and Space are the focused button's, through the widget's own `Activate`.
fn hold_keys(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    shown: Query<(), With<ConfirmDialog>>,
    mut commands: Commands,
) {
    if shown.is_empty() {
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        commands.queue(|world: &mut World| answer_with(world, Answer::Cancel));
    }
    keys.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Resource, Default)]
    struct Done(u32);

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<InputFocus>()
            .init_resource::<Done>()
            .add_plugins(plugin);
        app
    }

    fn ask_once(app: &mut App) {
        app.world_mut().commands().queue(|w: &mut World| {
            let mut c = w.commands();
            ask(&mut c, "Sure?".into(), String::new(), "Do it".into(), |w| {
                w.resource_mut::<Done>().0 += 1;
            });
        });
        app.update();
        app.update();
    }

    fn press(app: &mut App, answer: Answer) {
        let button = app
            .world_mut()
            .query::<(Entity, &Answer)>()
            .iter(app.world())
            .find(|(_, a)| **a == answer)
            .map(|(e, _)| e)
            .expect("the button");
        app.world_mut().trigger(Activate { entity: button });
        app.update();
    }

    fn shown(app: &mut App) -> bool {
        app.world_mut()
            .query_filtered::<(), With<ConfirmDialog>>()
            .iter(app.world())
            .next()
            .is_some()
    }

    /// Cancel and Escape keep everything; Confirm does the action; Cancel is focused (#1934).
    #[test]
    fn cancel_keeps_and_confirm_acts() {
        let mut app = app();
        ask_once(&mut app);
        assert!(shown(&mut app));
        let focused = app.world().resource::<InputFocus>().get();
        let cancel = app
            .world_mut()
            .query::<(Entity, &Answer)>()
            .iter(app.world())
            .find(|(_, a)| **a == Answer::Cancel)
            .map(|(e, _)| e);
        assert_eq!(focused, cancel, "Cancel has the keyboard");
        press(&mut app, Answer::Cancel);
        assert!(!shown(&mut app));
        assert_eq!(app.world().resource::<Done>().0, 0, "cancel did nothing");

        ask_once(&mut app);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Escape);
        app.update();
        app.update();
        assert!(!shown(&mut app), "Escape cancels");
        assert_eq!(app.world().resource::<Done>().0, 0);
        assert!(
            !app.world()
                .resource::<ButtonInput<KeyCode>>()
                .just_pressed(KeyCode::Escape),
            "the screen behind never sees the key"
        );

        ask_once(&mut app);
        press(&mut app, Answer::Confirm);
        assert!(!shown(&mut app));
        assert_eq!(app.world().resource::<Done>().0, 1, "confirm acted");
    }
}
