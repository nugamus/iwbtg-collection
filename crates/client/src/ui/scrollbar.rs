//! The scrollbar (#2085): a thin thumb on the right of a scroll area, sized to the share in view
//! and placed by the scroll. It shows while the area scrolls and fades after [`LINGER`] seconds,
//! as osu!lazer's. A scroll node opts in with [`Scrollbar`].

use bevy::prelude::*;

use super::tokens;

/// How long the thumb stays after the last scroll, seconds; then it fades over a third of that.
pub const LINGER: f32 = 1.0;
/// The thumb's width and shortest length, UI px.
const WIDTH: f32 = 4.0;
const MIN_LENGTH: f32 = 24.0;

pub(super) fn plugin(app: &mut App) {
    app.add_systems(PostUpdate, follow.after(bevy::ui::UiSystems::Layout));
}

/// A scroll node that shows a scrollbar; `idle` is the time since it last moved.
#[derive(Component, Default)]
pub struct Scrollbar {
    last: f32,
    idle: f32,
}

/// The thumb, a child of the scroll node.
#[derive(Component)]
pub struct Thumb;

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
    mut thumbs: Query<(&mut Node, &mut BackgroundColor), With<Thumb>>,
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
        let alpha = if bar.idle < LINGER {
            0.25
        } else {
            0.25 * (1.0 - (bar.idle - LINGER) / (LINGER / 3.0)).clamp(0.0, 1.0)
        };
        let shape = thumb(view, content, pos.y);
        let existing = children.and_then(|c| c.iter().find(|e| thumbs.contains(*e)));
        match (existing, shape) {
            (Some(t), Some((top, length))) => {
                if let Ok((mut n, mut bg)) = thumbs.get_mut(t) {
                    let want = (Val::Px(top), Val::Px(length), Display::Flex);
                    if (n.top, n.height, n.display) != want {
                        (n.top, n.height, n.display) = want;
                    }
                    let c = tokens::white(alpha);
                    if bg.0 != c {
                        bg.0 = c;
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
                    Node {
                        position_type: PositionType::Absolute,
                        right: Val::Px(4.0),
                        top: Val::Px(top),
                        width: Val::Px(WIDTH),
                        height: Val::Px(length),
                        border_radius: BorderRadius::all(Val::Px(WIDTH / 2.0)),
                        ..default()
                    },
                    BackgroundColor(tokens::white(alpha)),
                    Pickable::IGNORE,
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
}
