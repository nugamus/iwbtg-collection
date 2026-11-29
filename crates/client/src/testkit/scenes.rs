//! The scenes the headless suite opens (umbrella #1834). PR 1 ships `pause.continue`; PR 2 adds
//! the manifest and the other seven scenes, and `the_manifest_and_the_registry_agree`.

use std::path::Path;

use bevy::prelude::*;
use bevy::ui_widgets::Button;

use crate::pause::{Menu, PauseArgs, PausePlugin};
use crate::shell::{AppScreen, RunScreen};
use crate::ui::backdrop::{Backdrop, dim};

use super::{Scene, WINDOW, init};

/// The pause menu on Continue, over a Classic run (`clear.pkg`), built through the real
/// `PausePlugin`. The scene app adds no HUD, so it also proves the page lays out on its own
/// camera target (#1835).
pub fn pause_continue() -> Scene {
    init();
    let mut scene = Scene::empty(WINDOW);
    scene.id = "pause.continue";
    scene.min_nodes = 80;
    scene.expect_run_screen = Some(RunScreen::Paused);
    scene.expect_dim = Some(dim::GAMEPLAY);
    scene.app.add_sub_state::<RunScreen>();
    crate::view::insert_test_run_config(scene.app.world_mut());
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clear.pkg");
    crate::shell::load(scene.app.world_mut(), &package, false).expect("the clear.pkg fixture opens");
    scene.app.add_plugins(PausePlugin {
        args: PauseArgs::default(),
    });
    // A paused run sits over the gameplay backdrop dim (the run sets it; the scene states it).
    scene.app.world_mut().insert_resource(Backdrop {
        dim: dim::GAMEPLAY,
        ..default()
    });
    // Enter the run (OnEnter inserts `Menu` and `Fruit`), then pause it.
    scene
        .app
        .world_mut()
        .resource_mut::<NextState<AppScreen>>()
        .set(AppScreen::Run);
    scene.update();
    scene.app.world_mut().resource_mut::<Menu>().classic = true;
    scene
        .app
        .world_mut()
        .resource_mut::<NextState<RunScreen>>()
        .set(RunScreen::Paused);
    scene.update();
    scene
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Kind;

    /// Collapses the first wide button's box: a zero-width panel.
    fn collapse_first_button(world: &mut World) {
        let plate = {
            let mut q = world.query::<(Entity, &ComputedNode, &Button)>();
            q.iter(world)
                .filter(|(_, n, _)| n.size().x > 100.0)
                .map(|(e, _, _)| e)
                .next()
                .expect("a wide button")
        };
        let mut node = world.get_mut::<Node>(plate).unwrap();
        node.width = Val::Px(0.0);
        node.height = Val::Px(0.0);
        node.min_width = Val::Px(0.0);
        node.min_height = Val::Px(0.0);
        node.padding = UiRect::ZERO;
        node.flex_grow = 0.0;
        node.flex_shrink = 0.0;
    }

    /// The scene opens the real pause page and passes every audit.
    #[test]
    fn the_pause_page_passes_every_audit() {
        pause_continue().finish();
    }

    /// #1835: the page root has a non-zero `ComputedNode` size with no `HudPlugin`.
    #[test]
    fn the_pause_page_lays_out_without_the_hud() {
        let mut scene = pause_continue();
        scene.settle();
        let world = scene.app.world_mut();
        let mut roots = world.query::<(&Node, &ComputedNode)>();
        let sizes: Vec<Vec2> = roots
            .iter(world)
            .filter(|(node, _)| {
                node.width == Val::Percent(100.0) || node.width == Val::Px(scene.size.x as f32)
            })
            .map(|(_, computed)| computed.size())
            .collect();
        assert!(
            sizes.iter().any(|s| s.x > 100.0 && s.y > 100.0),
            "no page-sized root laid out: {sizes:?}"
        );
    }

    fn failures_after(scene: &mut Scene, seed: impl FnOnce(&mut World)) -> Vec<String> {
        scene.settle();
        seed(scene.app.world_mut());
        scene.frames(4);
        let snapshot = scene.snapshot();
        scene
            .audit(&snapshot)
            .into_iter()
            .map(|f| f.rule.to_owned())
            .collect()
    }

    /// A zero-width row (a panel that is also a button) fails the target-size audit.
    #[test]
    fn a_zero_width_panel_fails_the_target_size_audit() {
        let mut scene = pause_continue();
        let rules = failures_after(&mut scene, collapse_first_button);
        assert!(
            rules.iter().any(|r| r == "target sizes"),
            "expected a target-sizes failure, got {rules:?}"
        );
    }

    /// An image whose handle resolves to nothing fails the art audit.
    #[test]
    fn a_zero_image_fails_the_art_audit() {
        let mut scene = pause_continue();
        let rules = failures_after(&mut scene, |world| {
            let mut q = world.query::<(Entity, &ImageNode)>();
            let fruit = q.iter(world).next().map(|(e, _)| e).expect("the fruit image");
            world.get_mut::<ImageNode>(fruit).unwrap().image = Handle::default();
        });
        assert!(
            rules.iter().any(|r| r == "art"),
            "expected an art failure, got {rules:?}"
        );
    }

    /// A no-wrap line cut by its box, without an ellipsis, fails the text-fit audit.
    #[test]
    fn silently_cut_text_fails_the_text_fit_audit() {
        let mut scene = pause_continue();
        let rules = failures_after(&mut scene, |world| {
            let mut q = world.query::<(Entity, &Text)>();
            let text = q.iter(world).next().map(|(e, _)| e).expect("a text node");
            world.get_mut::<Node>(text).unwrap().width = Val::Px(12.0);
            world.entity_mut(text).insert(TextLayout::no_wrap());
        });
        assert!(
            rules.iter().any(|r| r == "text fits"),
            "expected a text-fits failure, got {rules:?}"
        );
    }

    /// The three seeded regressions together exercise at least three distinct audits.
    #[test]
    fn the_seeded_regressions_cover_three_audits() {
        let mut seen = std::collections::BTreeSet::new();
        let mut zero_width = pause_continue();
        seen.extend(failures_after(&mut zero_width, collapse_first_button));
        let mut zero_image = pause_continue();
        seen.extend(failures_after(&mut zero_image, |world| {
            let mut q = world.query::<(Entity, &ImageNode)>();
            let fruit = q.iter(world).next().map(|(e, _)| e).expect("the fruit image");
            world.get_mut::<ImageNode>(fruit).unwrap().image = Handle::default();
        }));
        let mut cut = pause_continue();
        seen.extend(failures_after(&mut cut, |world| {
            let mut q = world.query::<(Entity, &Text)>();
            let text = q.iter(world).next().map(|(e, _)| e).expect("a text node");
            world.get_mut::<Node>(text).unwrap().width = Val::Px(12.0);
            world.entity_mut(text).insert(TextLayout::no_wrap());
        }));
        assert!(
            seen.len() >= 3,
            "the seeded regressions must cover at least three audits, covered {seen:?}"
        );
        // The scene itself still has text and an image, so those audits are not vacuous.
        let mut scene = pause_continue();
        scene.settle();
        let snapshot = scene.snapshot();
        assert!(
            snapshot
                .nodes
                .iter()
                .any(|n| n.kind == Kind::Text && n.text.is_some())
        );
        assert!(snapshot.nodes.iter().any(|n| n.image.is_some()));
    }
}
