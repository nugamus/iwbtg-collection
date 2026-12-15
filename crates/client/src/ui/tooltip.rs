//! Tooltips (#2085): an icon-only button names what it does after the pointer rests on it. The
//! button carries [`Tooltip`] with a locale key and [`Hovered`]; after [`DELAY`] the label shows
//! under it, on the button's side of the window so it stays inside. A press or a wheel turn hides
//! it until the pointer leaves.

use bevy::input::mouse::MouseWheel;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use super::fonts::Type;
use super::tokens;
use super::widgets::text;

/// How long the pointer rests before the label shows, seconds.
pub const DELAY: f32 = 0.5;

pub(super) fn plugin(app: &mut App) {
    app.add_systems(Update, follow);
}

/// What this button does, as a locale key; it needs [`Hovered`].
#[derive(Component, Clone, Copy, Debug)]
pub struct Tooltip(pub &'static str);

/// The shown label.
#[derive(Component)]
pub struct TooltipLabel;

/// The button under the pointer, how long it has rested there, and whether a press hid the tip.
#[derive(Default)]
struct Rest {
    on: Option<Entity>,
    seconds: f32,
    hushed: bool,
}

#[allow(clippy::too_many_arguments, reason = "the tooltip's inputs")]
fn follow(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut rest: Local<Rest>,
    tips: Query<(Entity, &Tooltip, &Hovered, Option<&UiGlobalTransform>)>,
    labels: Query<Entity, With<TooltipLabel>>,
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    mut wheel: MessageReader<MouseWheel>,
    windows: Query<&Window, With<PrimaryWindow>>,
) {
    let under = tips.iter().find(|(_, _, h, _)| h.get());
    let on = under.map(|(e, ..)| e);
    let pressed = mouse.is_some_and(|m| m.get_just_pressed().next().is_some());
    let scrolled = wheel.read().count() > 0;
    if on != rest.on {
        *rest = Rest { on, ..default() };
    } else {
        rest.seconds += time.delta_secs();
    }
    rest.hushed |= pressed || scrolled;
    let show = !rest.hushed && rest.seconds >= DELAY;
    let shown = !labels.is_empty();
    if !show {
        for label in &labels {
            commands.entity(label).despawn();
        }
        return;
    }
    let Some((button, tip, _, at)) = under else {
        return;
    };
    if shown {
        return;
    }
    // On the window's right half the label hangs left from the button's right edge.
    let right = match (at, windows.single()) {
        (Some(at), Ok(w)) => at.translation.x > w.physical_width() as f32 / 2.0,
        _ => false,
    };
    let mut node = Node {
        position_type: PositionType::Absolute,
        top: Val::Percent(100.0),
        margin: UiRect::top(Val::Px(6.0)),
        padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)),
        border_radius: BorderRadius::all(Val::Px(6.0)),
        ..default()
    };
    if right {
        node.right = Val::Px(0.0);
    } else {
        node.left = Val::Px(0.0);
    }
    commands.entity(button).with_child((
        TooltipLabel,
        node,
        BackgroundColor(tokens::GLASS),
        Pickable::IGNORE,
        // Over every layer: settings (60), confirm (40), notices (30).
        GlobalZIndex(90),
        children![(
            text(crate::locale::text(tip.0), Type::barlow(14.0, 600), tokens::INK),
            TextLayout::no_wrap(),
            Pickable::IGNORE,
        )],
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::time::TimeUpdateStrategy;
    use std::time::Duration;

    fn label_count(app: &mut App) -> usize {
        app.world_mut()
            .query_filtered::<(), With<TooltipLabel>>()
            .iter(app.world())
            .count()
    }

    /// Every `Tooltip` key in the code is a locale key in every language (the locale guard reads
    /// literal `text("…")` calls only).
    #[test]
    fn tooltip_keys_are_localized() {
        for key in [
            "toolbar_notifications",
            "toolbar_settings",
            "soon_online",
            "soon_metadata",
        ] {
            assert_ne!(crate::locale::text(key), key, "{key}");
        }
    }

    /// Resting 600 ms on the toolbar gear shows its localized name; leaving hides it.
    #[test]
    fn a_rested_button_names_itself() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_message::<MouseWheel>()
            .add_plugins(plugin)
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(100)));
        let gear = app
            .world_mut()
            .spawn((Tooltip("toolbar_settings"), Hovered(true), Node::default()))
            .id();
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(label_count(&mut app), 0, "not before the delay");
        for _ in 0..5 {
            app.update();
        }
        assert_eq!(label_count(&mut app), 1);
        let shown: Vec<String> = app
            .world_mut()
            .query::<&Text>()
            .iter(app.world())
            .map(|t| t.0.clone())
            .collect();
        assert!(
            shown
                .iter()
                .any(|t| t.contains(crate::locale::text("toolbar_settings")))
        );
        app.world_mut().entity_mut(gear).insert(Hovered(false));
        app.update();
        assert_eq!(label_count(&mut app), 0);
    }
}
