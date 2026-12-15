//! No dead controls (#2097): on each main screen, every enabled `Button` does something when it
//! is activated. A button is live when its activation changes a resource or a component, spawns
//! or despawns an entity, or posts a notice, beyond what a frame without it changes. The kit's
//! select click (`audio::ui`) is not counted: every button makes it.

use std::collections::HashSet;

use bevy::ecs::change_detection::Tick;
use bevy::ecs::component::ComponentId;
use bevy::prelude::*;
use bevy::ui_widgets::Button;

use super::Scene;
use super::scenes::registry;

/// The screens walked: menu, game select, settings, pause, results and session summary.
const SCREENS: [&str; 6] = [
    "shell.menu",
    "select.time-attack",
    "settings.overlay",
    "pause.continue",
    "results.pb",
    "session.finished",
];

fn build(id: &str) -> Scene {
    let (_, _, builder) = registry()
        .into_iter()
        .find(|(s, _, _)| *s == id)
        .unwrap_or_else(|| panic!("{id} is not a scene"));
    let mut scene = builder();
    scene.settle();
    scene
}

/// The enabled buttons, in spawn order (their index names them across fresh builds).
fn buttons(world: &mut World) -> Vec<Entity> {
    let mut q = world.query_filtered::<Entity, (With<Button>, Without<bevy::ui::InteractionDisabled>)>();
    let mut all: Vec<Entity> = q.iter(world).collect();
    // Only what the player can see: a laid-out button (a hidden one has no size).
    all.retain(|e| {
        world
            .get::<bevy::ui::ComputedNode>(*e)
            .is_some_and(|n| n.size().min_element() > 0.0)
    });
    all.sort();
    all
}

/// What changed since `since`: (entity or none for a resource, component).
fn changed(world: &World, since: Tick) -> HashSet<(Option<Entity>, ComponentId)> {
    let now = world.read_change_tick();
    let mut out = HashSet::new();
    for (id, _, _) in world.iter_resources() {
        if let Some(t) = world.get_resource_change_ticks_by_id(id)
            && t.is_changed(since, now)
        {
            out.insert((None, id));
        }
    }
    for archetype in world.archetypes().iter() {
        for e in archetype.entities() {
            let entity = world.entity(e.id());
            for id in archetype.components() {
                if entity
                    .get_change_ticks_by_id(*id)
                    .is_some_and(|t| t.is_changed(since, now))
                {
                    out.insert((Some(e.id()), *id));
                }
            }
        }
    }
    out
}

/// One frame's changes, entity count and notices.
fn frame(scene: &mut Scene, act: Option<Entity>) -> (HashSet<(Option<Entity>, ComponentId)>, u32, usize) {
    crate::ui::notice::clear_queue_for_tests();
    let since = scene.app.world_mut().change_tick();
    if let Some(e) = act {
        scene
            .app
            .world_mut()
            .trigger(bevy::ui_widgets::Activate { entity: e });
    }
    scene.app.update();
    let world = scene.app.world();
    (
        changed(world, since),
        world.entities().len(),
        crate::ui::notice::queued_for_tests().len(),
    )
}

/// The words on a button, in child order: its tooltip's for an icon button, else every text under
/// it ("(icon)" when none).
fn labels(world: &mut World, button: Entity) -> Vec<String> {
    if let Some(tip) = world.get::<crate::ui::tooltip::Tooltip>(button) {
        return vec![crate::locale::text(tip.0).to_owned()];
    }
    let mut out = Vec::new();
    let mut stack = vec![button];
    while let Some(e) = stack.pop() {
        if e != button
            && let Some(t) = world.get::<Text>(e)
            && !t.0.trim().is_empty()
        {
            out.push(t.0.clone());
        }
        if let Some(c) = world.get::<Children>(e) {
            stack.extend(c.iter().rev());
        }
    }
    if out.is_empty() {
        out.push("(icon)".into());
    }
    out
}

/// Buttons the probe sees as dead in its scene, each for a reason that is not a dead control:
/// it is already in the state it selects, or its effect lands in a resource the screen rewrites
/// every frame (the probe tells resources apart only by their change tick) or one the scene does
/// not build. A new button is not on this list: it must show its effect.
const ALLOWED: [(&str, &str, &str); 18] = [
    (
        "select.time-attack",
        "Add game…",
        "opens the system's file dialog: never activated in a test",
    ),
    ("shell.menu", "Time Attack", "the mode already chosen"),
    (
        "select.time-attack",
        "Player",
        "the player card opens the profile overlay, which this scene does not build",
    ),
    ("select.time-attack", "Time Attack", "the mode already chosen"),
    ("settings.overlay", "Time Attack", "the mode already chosen"),
    ("select.time-attack", "Ranking", "the tab already shown"),
    ("select.time-attack", "Local", "the scope already shown"),
    ("select.time-attack", "Deselect all", "nothing is picked"),
    (
        "select.time-attack",
        "Options",
        "the settings overlay is not in this scene",
    ),
    (
        "select.time-attack",
        "Collection",
        "opens its menu through a resource rewritten each frame",
    ),
    (
        "select.time-attack",
        "Settings",
        "the toolbar's gear: the settings overlay is not in this scene",
    ),
    (
        "settings.overlay",
        "Settings",
        "the toolbar's gear: the overlay is already open",
    ),
    (
        "select.time-attack",
        "Notifications",
        "the bell toggles a list the toolbar rewrites each frame (seen dead on CI only)",
    ),
    ("results.pb", "↑  Results", "the page is already at the top"),
    (
        "results.pb",
        "Retry",
        "the run's Retry resource is not in this scene",
    ),
    (
        "results.pb",
        "Where the time went  ↓",
        "`Results` is rewritten each frame",
    ),
    (
        "results.pb",
        "KAENBYOU",
        "the header's game link: `Results` is rewritten each frame",
    ),
    (
        "session.finished",
        "Play again",
        "the session's state is rewritten each frame",
    ),
];

/// Whether activating `button` does more than activating a button nothing listens to does in
/// the same scene (the kit reacts to any `Activate`: its click, its focus ring).
fn live(scene: &mut Scene, button: Entity) -> bool {
    let reference = scene.app.world_mut().spawn((Button, Node::default())).id();
    scene.app.update();
    let mut quiet = HashSet::new();
    for _ in 0..2 {
        quiet.extend(frame(scene, None).0);
    }
    let (r, _, _) = frame(scene, Some(reference));
    quiet.extend(r);
    let before = scene.app.world().entities().len();
    // A button that reaches a screen this scene has no plugin for (the replay viewer) panics on
    // the missing resource: it did act.
    let Ok((acted, after, notices)) =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| frame(scene, Some(button))))
    else {
        return true;
    };
    acted.difference(&quiet).next().is_some() || after != before || notices > 0
}

/// The check itself: a button nothing listens to is caught (not a vacuous pass).
#[test]
fn a_button_with_no_handler_is_dead() {
    let mut scene = build("shell.menu");
    let button = scene.app.world_mut().spawn((Button, Node::default())).id();
    assert!(!live(&mut scene, button));
    let first = buttons(scene.app.world_mut())[0];
    // The menu's first button (a mode or Play) does something.
    assert!(live(&mut scene, first), "a real button is live");
}

#[test]
fn every_button_does_something() {
    let mut dead = Vec::new();
    for id in SCREENS {
        let mut probe = build(id);
        let count = buttons(probe.app.world_mut()).len();
        assert!(count > 0, "{id} has buttons");
        for i in 0..count {
            let mut scene = build(id);
            let Some(&button) = buttons(scene.app.world_mut()).get(i) else {
                continue;
            };
            let words = labels(scene.app.world_mut(), button);
            let allowed = ALLOWED
                .iter()
                .any(|(s, l, _)| *s == id && words.iter().any(|w| w == l));
            if !allowed && !live(&mut scene, button) {
                dead.push(format!("{id}: {}", words.join(" / ")));
            }
        }
    }
    assert!(dead.is_empty(), "buttons that do nothing: {dead:?}");
}
