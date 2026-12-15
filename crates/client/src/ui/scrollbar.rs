//! The scrollbar (#2085): a thin thumb on the right of a scroll area, sized to the share in view
//! and placed by the scroll. It shows while the area scrolls and fades after [`LINGER`] seconds,
//! as osu!lazer's. A scroll node opts in with [`Scrollbar`]. The thumb can be dragged: it moves
//! the area's `ScrollPosition` (a screen that eases its own scroll reads [`Scrollbar::dragged`]
//! and follows).

use bevy::prelude::*;

use super::tokens;

/// How long the thumb stays after the last scroll, seconds; then it fades over a third of that.
pub const LINGER: f32 = 1.0;
/// The thumb's width and shortest length, UI px.
const WIDTH: f32 = 4.0;
const MIN_LENGTH: f32 = 24.0;
/// The width the pointer can grab, UI px: wider than the thumb drawn.
const GRAB: f32 = 14.0;

pub(super) fn plugin(app: &mut App) {
    app.add_systems(PostUpdate, follow.after(bevy::ui::UiSystems::Layout))
        .add_observer(drag)
        .add_observer(drag_end)
        .add_observer(wheel);
}

/// A scroll node the wheel scrolls directly, for an area with no scroll logic of its own (the
/// bell's list). Settings eases its own scroll and does not use it.
#[derive(Component, Default)]
pub struct WheelScroll;

/// UI px a wheel notch scrolls a [`WheelScroll`] area.
const NOTCH: f32 = 48.0;

/// The wheel over a [`WheelScroll`] area (or anything in it) scrolls it, clamped to its content.
fn wheel(
    mut scroll: On<bevy::picking::events::PointerScroll>,
    parents: Query<&ChildOf>,
    mut areas: Query<(&mut ScrollPosition, &ComputedNode), With<WheelScroll>>,
) {
    let Some(area) = std::iter::once(scroll.entity)
        .chain(parents.iter_ancestors(scroll.entity))
        .find(|e| areas.contains(*e))
    else {
        return;
    };
    scroll.propagate(false);
    let Ok((mut pos, node)) = areas.get_mut(area) else {
        return;
    };
    let lines = match scroll.unit {
        bevy::input::mouse::MouseScrollUnit::Line => scroll.y,
        bevy::input::mouse::MouseScrollUnit::Pixel => scroll.y / 40.0,
    };
    let k = node.inverse_scale_factor();
    let max = ((node.content_size().y - node.size().y) * k).max(0.0);
    let to = (pos.y - lines * NOTCH).clamp(0.0, max);
    if (to - pos.y).abs() > f32::EPSILON {
        pos.y = to;
    }
}

/// A scroll node that shows a scrollbar; `idle` is the time since it last moved.
#[derive(Component, Default)]
pub struct Scrollbar {
    last: f32,
    idle: f32,
    /// The thumb is being dragged.
    pub dragged: bool,
}

/// The thumb's grab area, a child of the scroll node; its child is the bar drawn.
#[derive(Component)]
pub struct Thumb;

/// The bar drawn in a [`Thumb`].
#[derive(Component)]
struct Bar;

/// How far content moves for a thumb move of 1 UI px.
fn ratio(view: f32, content: f32) -> f32 {
    match thumb(view, content, 0.0) {
        Some((_, length)) if view > length => (content - view) / (view - length),
        _ => 0.0,
    }
}

/// Dragging the thumb scrolls its area, 1:1 with the thumb.
fn drag(
    drag: On<bevy::picking::events::PointerDrag>,
    thumbs: Query<&ChildOf, With<Thumb>>,
    mut areas: Query<(&mut Scrollbar, &mut ScrollPosition, &ComputedNode)>,
    scale: Option<Res<UiScale>>,
) {
    let Ok(parent) = thumbs.get(drag.entity) else {
        return;
    };
    let Ok((mut bar, mut pos, node)) = areas.get_mut(parent.parent()) else {
        return;
    };
    let k = node.inverse_scale_factor();
    let (view, content) = (node.size().y * k, node.content_size().y * k);
    let dy = drag.delta.y / scale.map_or(1.0, |s| s.0).max(1e-3);
    bar.dragged = true;
    pos.y = (pos.y + dy * ratio(view, content)).clamp(0.0, (content - view).max(0.0));
}

fn drag_end(
    end: On<bevy::picking::events::PointerDragEnd>,
    thumbs: Query<&ChildOf, With<Thumb>>,
    mut areas: Query<&mut Scrollbar>,
) {
    if let Ok(parent) = thumbs.get(end.entity)
        && let Ok(mut bar) = areas.get_mut(parent.parent())
    {
        bar.dragged = false;
    }
}

/// The thumb's top and length in a view `view` tall over `content`, scrolled by `y` (all UI px);
/// `None` when everything is in view. The top is in content coordinates: an absolute child of a
/// scroll node moves with its content.
pub fn thumb(view: f32, content: f32, y: f32) -> Option<(f32, f32)> {
    if content <= view + 1.0 || view <= 0.0 {
        return None;
    }
    let length = (view * view / content).max(MIN_LENGTH).min(view);
    let max = content - view;
    let share = (y / max).clamp(0.0, 1.0);
    Some((y + share * (view - length), length))
}

fn follow(
    mut commands: Commands,
    time: Res<Time<Real>>,
    mut areas: Query<(
        Entity,
        &mut Scrollbar,
        &ScrollPosition,
        &ComputedNode,
        Option<&Children>,
    )>,
    mut thumbs: Query<(&mut Node, &Children), With<Thumb>>,
    mut bars: Query<&mut BackgroundColor, With<Bar>>,
) {
    for (area, mut bar, pos, node, children) in &mut areas {
        let k = node.inverse_scale_factor();
        let (view, content) = (node.size().y * k, node.content_size().y * k);
        if (pos.y - bar.last).abs() > 0.5 {
            bar.last = pos.y;
            bar.idle = 0.0;
        } else {
            bar.idle += time.delta_secs();
        }
        let alpha = if bar.dragged {
            0.5
        } else if bar.idle < LINGER {
            0.25
        } else {
            0.25 * (1.0 - (bar.idle - LINGER) / (LINGER / 3.0)).clamp(0.0, 1.0)
        };
        let shape = thumb(view, content, pos.y);
        let existing = children.and_then(|c| c.iter().find(|e| thumbs.contains(*e)));
        match (existing, shape) {
            (Some(t), Some((top, length))) => {
                if let Ok((mut n, kids)) = thumbs.get_mut(t) {
                    let want = (Val::Px(top), Val::Px(length), Display::Flex);
                    if (n.top, n.height, n.display) != want {
                        (n.top, n.height, n.display) = want;
                    }
                    let c = tokens::white(alpha);
                    for k in kids {
                        if let Ok(mut bg) = bars.get_mut(*k)
                            && bg.0 != c
                        {
                            bg.0 = c;
                        }
                    }
                }
            }
            (Some(t), None) => {
                if let Ok((mut n, _)) = thumbs.get_mut(t)
                    && n.display != Display::None
                {
                    n.display = Display::None;
                }
            }
            (None, Some((top, length))) => {
                commands.entity(area).with_child((
                    Thumb,
                    super::cursor::Drags::UpDown,
                    Node {
                        position_type: PositionType::Absolute,
                        right: Val::Px(0.0),
                        top: Val::Px(top),
                        width: Val::Px(GRAB),
                        height: Val::Px(length),
                        justify_content: JustifyContent::FlexEnd,
                        padding: UiRect::right(Val::Px(4.0)),
                        ..default()
                    },
                    children![(
                        Bar,
                        Node {
                            width: Val::Px(WIDTH),
                            height: Val::Percent(100.0),
                            border_radius: BorderRadius::all(Val::Px(WIDTH / 2.0)),
                            ..default()
                        },
                        BackgroundColor(tokens::white(alpha)),
                        Pickable::IGNORE,
                    )],
                ));
            }
            (None, None) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The thumb is the visible share long and runs from the top to the bottom of the view.
    #[test]
    fn the_thumb_shows_the_share_in_view() {
        assert_eq!(thumb(500.0, 500.0, 0.0), None, "all in view");
        let (top, length) = thumb(500.0, 2000.0, 0.0).unwrap();
        assert_eq!((top, length), (0.0, 125.0));
        // Scrolled to the end: the thumb's bottom is the view's bottom.
        let (top, length) = thumb(500.0, 2000.0, 1500.0).unwrap();
        assert!((top - 1500.0 + length - 500.0).abs() < 1e-3);
        assert_eq!(thumb(500.0, 100_000.0, 0.0).unwrap().1, MIN_LENGTH);
    }

    /// Dragging the thumb from the top to the bottom of the view scrolls the whole content.
    #[test]
    fn a_thumb_drag_moves_the_content_in_proportion() {
        let (view, content) = (500.0, 2000.0);
        let (_, length) = thumb(view, content, 0.0).unwrap();
        assert!(((view - length) * ratio(view, content) - (content - view)).abs() < 1e-3);
        assert_eq!(ratio(500.0, 400.0), 0.0, "nothing to scroll");
    }
}
