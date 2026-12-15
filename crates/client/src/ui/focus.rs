//! Focus that never moves the layout (UI foundation, #1681).
//!
//! [`KeyboardFree`] is the check for client hotkeys: none fires while a text field or a
//! settings binding row has the keyboard (#2109).
//!
//! A screen marks the part the keyboard is on by setting [`Focused`]; it does not rebuild
//! anything. What focus looks like is declared once on the part when it is spawned:
//! [`FocusFill`] swaps its background, [`FocusRing`] draws a ring and [`FocusInk`] tints its icon
//! or text. The ring is an [`Outline`] on a plain node or the [`Shape`] ring on a sheared one:
//! both draw outside the layout box, so focusing a part never changes its size or moves its
//! neighbours (a border would: it takes room inside the box).
//!
//! Every change happens in one system, on `Changed<Focused>`: a focus move costs a few
//! component writes, not a respawn.

use bevy::prelude::*;

use crate::ui::shape::{Ink, Shape};

/// Whether the keyboard is on this part. Screens write it; only change it when it differs, so
/// `Changed` stays meaningful ([`set`]).
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Focused(pub bool);

/// The background at rest and with focus.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct FocusFill {
    pub rest: Color,
    pub focus: Color,
}

/// A ring outside the box while focused.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct FocusRing {
    pub width: f32,
    pub color: Color,
}

/// An icon's or a text's colour at rest and with focus.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct FocusInk {
    pub rest: Color,
    pub focus: Color,
}

/// A plain node's focus ring: the ring and the hidden outline it shows (keep the outline on the
/// node: inserting and removing one moves the entity between tables).
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "no screen rings a plain node now; kept for the next")
)]
pub fn ring(width: f32, color: Color) -> (Focused, FocusRing, Outline) {
    (
        Focused(false),
        FocusRing { width, color },
        Outline::new(Val::Px(width), Val::ZERO, Color::NONE),
    )
}

/// A sheared node's focus ring (its [`Shape`] draws it).
pub fn shape_ring(width: f32, color: Color) -> (Focused, FocusRing) {
    (Focused(false), FocusRing { width, color })
}

/// Sets `focused` only when it differs.
pub fn set(focused: &mut Mut<Focused>, on: bool) {
    if focused.0 != on {
        focused.0 = on;
    }
}

pub fn plugin(app: &mut App) {
    app.add_systems(PostUpdate, look.before(bevy::ui::UiSystems::Prepare))
        .add_systems(Update, (group_roots, tab_out_of_text).chain());
}

/// Tab (Shift+Tab back) leaves a text field for the next control: the field takes the key
/// before Bevy's tab navigation sees it (#2091). Our fields are one line, so Tab types nothing.
fn tab_out_of_text(
    keys: Res<ButtonInput<KeyCode>>,
    mut focus: ResMut<bevy::input_focus::InputFocus>,
    fields: Query<(), With<bevy::text::EditableText>>,
    nav: bevy::input_focus::tab_navigation::TabNavigation,
) {
    use bevy::input_focus::tab_navigation::NavAction;
    if !keys.just_pressed(KeyCode::Tab) || !focus.get().is_some_and(|e| fields.contains(e)) {
        return;
    }
    let back = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let action = if back {
        NavAction::Previous
    } else {
        NavAction::Next
    };
    if let Ok(next) = nav.navigate(&focus, action) {
        focus.set(next, bevy::input_focus::FocusCause::Navigated);
    }
}

/// Every UI tree's root is a tab group, so Tab walks a screen's controls (#2091): Bevy's tab
/// navigation only moves among entities under a `TabGroup`. A root that declares its own group
/// (a modal overlay) keeps it.
type Ungrouped = (
    With<Node>,
    Without<ChildOf>,
    Without<bevy::input_focus::tab_navigation::TabGroup>,
);

fn group_roots(mut commands: Commands, roots: Query<Entity, Ungrouped>) {
    for root in &roots {
        // A root can be despawned later this frame (a closing overlay): `try_insert`.
        commands
            .entity(root)
            .try_insert(bevy::input_focus::tab_navigation::TabGroup::default());
    }
}

type Looks<'a> = (
    &'a Focused,
    Option<&'a FocusFill>,
    Option<&'a FocusRing>,
    Option<&'a FocusInk>,
    Option<&'a mut BackgroundColor>,
    Option<&'a mut Outline>,
    Option<&'a mut Shape>,
    Option<&'a mut ImageNode>,
    Option<&'a mut TextColor>,
    Option<&'a mut Ink>,
);

/// Applies each changed focus.
pub fn look(mut parts: Query<Looks, Changed<Focused>>) {
    for (focused, fill, ring, ink, bg, outline, shape, image, text, base) in &mut parts {
        let on = focused.0;
        if let (Some(f), Some(mut bg)) = (fill, bg) {
            let want = if on { f.focus } else { f.rest };
            if bg.0 != want {
                bg.0 = want;
            }
        }
        if let Some(r) = ring {
            let want = on.then_some((r.width, r.color));
            if let Some(mut shape) = shape {
                if shape.ring != want {
                    shape.ring = want;
                }
            } else if let Some(mut o) = outline {
                let color = if on { r.color } else { Color::NONE };
                if o.color != color {
                    o.color = color;
                }
            }
        }
        if let Some(i) = ink {
            let want = if on { i.focus } else { i.rest };
            // Kit text and faded icons take their colour from `Ink` every frame (opacity and
            // list fades, `shape::sync_shapes`): the focus colour goes there too.
            if let Some(mut base) = base
                && base.0 != want
            {
                base.0 = want;
            }
            if let Some(mut image) = image
                && image.color != want
            {
                image.color = want;
            }
            if let Some(mut t) = text
                && t.0 != want
            {
                t.0 = want;
            }
        }
    }
}

/// Whether client hotkeys (F9, F11, F3, the HUD keys) may act: no text field has the focus and
/// no settings binding row is waiting for a key (#2109).
#[derive(bevy::ecs::system::SystemParam)]
pub struct KeyboardFree<'w, 's> {
    focus: Option<Res<'w, bevy::input_focus::InputFocus>>,
    texts: Query<'w, 's, (), With<bevy::text::EditableText>>,
    settings: Option<Res<'w, crate::settings_screen::Overlay>>,
}

impl KeyboardFree<'_, '_> {
    pub fn get(&self) -> bool {
        let typing = self
            .focus
            .as_ref()
            .and_then(|f| f.get())
            .is_some_and(|e| self.texts.contains(e));
        !typing && !self.settings.as_ref().is_some_and(|o| o.listening())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_changes_looks_and_never_the_node() {
        let mut app = App::new();
        app.add_systems(Update, look);
        let node = Node {
            width: Val::Px(100.0),
            height: Val::Px(40.0),
            ..default()
        };
        let plain = app
            .world_mut()
            .spawn((
                node.clone(),
                BackgroundColor(Color::NONE),
                FocusFill {
                    rest: Color::NONE,
                    focus: Color::WHITE,
                },
                ring(2.0, Color::WHITE),
            ))
            .id();
        let sheared = app
            .world_mut()
            .spawn((
                node.clone(),
                Shape::fill(Color::BLACK),
                shape_ring(2.0, Color::WHITE),
            ))
            .id();
        app.update();
        for e in [plain, sheared] {
            app.world_mut().get_mut::<Focused>(e).unwrap().0 = true;
        }
        app.update();
        let w = app.world();
        assert_eq!(w.get::<BackgroundColor>(plain).unwrap().0, Color::WHITE);
        assert_eq!(w.get::<Outline>(plain).unwrap().color, Color::WHITE);
        assert_eq!(w.get::<Shape>(sheared).unwrap().ring, Some((2.0, Color::WHITE)));
        assert_eq!(
            w.get::<Node>(plain).unwrap(),
            &node,
            "focus never touches the layout"
        );
        assert_eq!(w.get::<Node>(sheared).unwrap(), &node);
        app.world_mut().get_mut::<Focused>(sheared).unwrap().0 = false;
        let ink = FocusInk {
            rest: Color::BLACK,
            focus: Color::WHITE,
        };
        let label = app
            .world_mut()
            .spawn((TextColor(Color::BLACK), Ink(Color::BLACK), ink, Focused(true)))
            .id();
        app.update();
        assert_eq!(app.world().get::<Shape>(sheared).unwrap().ring, None);
        assert_eq!(
            app.world().get::<Ink>(label).unwrap().0,
            Color::WHITE,
            "kit text keeps its focus colour through the fade pass"
        );
    }
}
