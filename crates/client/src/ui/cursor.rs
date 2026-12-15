//! The pointer's shape (#2085): a hand over what you can click, a text bar over what you can type
//! into, a sideways or up-down resize arrow over what you drag ([`Drags`]: a slider's track, a
//! scrollbar's thumb), the arrow elsewhere. This is the only system that writes the window's
//! [`CursorIcon`].

use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui_widgets::Button;
use bevy::window::{CursorIcon, PrimaryWindow, SystemCursorIcon};

/// A control the pointer drags along one axis: the cursor says which way.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drags {
    Sideways,
    UpDown,
}

pub(super) fn plugin(app: &mut App) {
    app.add_systems(PostUpdate, follow_hover);
}

/// The cursor for what the mouse is over: a text field wins over a button it sits in.
fn shape(
    hovered: impl Iterator<Item = Entity>,
    parents: &Query<&ChildOf>,
    kinds: &Query<(Has<Button>, Has<EditableText>, Option<&Drags>)>,
) -> SystemCursorIcon {
    let mut icon = SystemCursorIcon::Default;
    let mut drags = None;
    for hit in hovered {
        for e in std::iter::once(hit).chain(parents.iter_ancestors(hit)) {
            match kinds.get(e) {
                Ok((_, true, _)) => return SystemCursorIcon::Text,
                Ok((_, _, Some(d))) => drags = Some(*d),
                Ok((true, _, _)) => icon = SystemCursorIcon::Pointer,
                _ => {}
            }
        }
    }
    match drags {
        Some(Drags::Sideways) => SystemCursorIcon::EwResize,
        Some(Drags::UpDown) => SystemCursorIcon::NsResize,
        None => icon,
    }
}

fn follow_hover(
    mut commands: Commands,
    hover: Option<Res<HoverMap>>,
    parents: Query<&ChildOf>,
    kinds: Query<(Has<Button>, Has<EditableText>, Option<&Drags>)>,
    windows: Query<(Entity, Option<&CursorIcon>), With<PrimaryWindow>>,
) {
    let Ok((window, current)) = windows.single() else {
        return;
    };
    let hits = hover
        .as_deref()
        .and_then(|h| h.get(&PointerId::Mouse))
        .into_iter()
        .flat_map(|m| m.keys().copied());
    let want = CursorIcon::System(shape(hits, &parents, &kinds));
    if current != Some(&want) {
        commands.entity(window).insert(want);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::picking::backend::HitData;

    fn app() -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_plugins(plugin)
            .init_resource::<HoverMap>();
        let window = app.world_mut().spawn((Window::default(), PrimaryWindow)).id();
        (app, window)
    }

    fn hover(app: &mut App, over: Option<Entity>) -> CursorIcon {
        let mut map = app.world_mut().resource_mut::<HoverMap>();
        map.clear();
        if let Some(e) = over {
            map.entry(PointerId::Mouse)
                .or_default()
                .insert(e, HitData::new(Entity::PLACEHOLDER, 0.0, None, None));
        }
        app.update();
        let window = app
            .world_mut()
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(app.world())
            .unwrap();
        app.world().get::<CursorIcon>(window).unwrap().clone()
    }

    /// A button's label sets the hand, a search field the text bar, leaving the arrow.
    #[test]
    fn the_cursor_follows_what_it_is_over() {
        let (mut app, _) = app();
        let button = app.world_mut().spawn(Button).id();
        let label = app.world_mut().spawn(ChildOf(button)).id();
        let field = app.world_mut().spawn(EditableText::default()).id();
        assert_eq!(
            hover(&mut app, Some(label)),
            CursorIcon::System(SystemCursorIcon::Pointer)
        );
        assert_eq!(
            hover(&mut app, Some(field)),
            CursorIcon::System(SystemCursorIcon::Text)
        );
        assert_eq!(
            hover(&mut app, None),
            CursorIcon::System(SystemCursorIcon::Default)
        );
        // A slider's track is a button you drag: the resize arrow wins over the hand.
        let track = app.world_mut().spawn((Button, Drags::Sideways)).id();
        assert_eq!(
            hover(&mut app, Some(track)),
            CursorIcon::System(SystemCursorIcon::EwResize)
        );
    }
}
