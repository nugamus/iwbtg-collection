//! Tab reaches every control (#2091): on a screen, Tab from the first focus walks the enabled,
//! laid-out buttons, every one of them.

use std::collections::BTreeSet;

use bevy::input::keyboard::KeyCode;
use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::ui_widgets::Button;

use super::scenes::registry;

fn reached(id: &str) -> (BTreeSet<Entity>, BTreeSet<Entity>) {
    let (_, _, builder) = registry()
        .into_iter()
        .find(|(s, _, _)| *s == id)
        .unwrap_or_else(|| panic!("{id} is not a scene"));
    let mut scene = builder();
    scene.settle();
    let world = scene.app.world_mut();
    let mut q = world.query_filtered::<(Entity, &bevy::ui::ComputedNode), (
        With<Button>,
        Without<bevy::ui::InteractionDisabled>,
    )>();
    let all: BTreeSet<Entity> = q
        .iter(world)
        .filter(|(_, n)| n.size().min_element() > 0.0)
        // A hidden sheet's buttons (the mod sheet before it opens) are not on screen.
        .filter(|(e, _)| world.get::<InheritedVisibility>(*e).is_none_or(|v| v.get()))
        .map(|(e, _)| e)
        .collect();
    let mut seen = BTreeSet::new();
    for _ in 0..all.len() * 2 + 4 {
        scene.press(KeyCode::Tab);
        if let Some(e) = scene.app.world().resource::<InputFocus>().get()
            && all.contains(&e)
        {
            seen.insert(e);
        }
    }
    (all, seen)
}

/// The screens whose controls are all kit or tab-indexed buttons. Settings, pause and the menu
/// keep focus models of their own until the UI foundation's focus item (#1884).
#[test]
fn tab_reaches_every_button() {
    for id in [
        "select.time-attack",
        "select.mod-select",
        "select.practice",
        "results.pb",
        "session.finished",
        "updater.dialog",
    ] {
        let (all, seen) = reached(id);
        let missed: Vec<_> = all.difference(&seen).collect();
        assert!(!all.is_empty(), "{id} has buttons");
        assert!(
            missed.is_empty(),
            "{id}: {} of {} buttons never focused: {missed:?}",
            missed.len(),
            all.len()
        );
    }
}
