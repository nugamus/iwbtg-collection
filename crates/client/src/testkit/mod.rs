//! UI scenes in a windowless, GPU-free App (umbrella #1834, Phase 0 spike).
//!
//! A scene opens a real production screen through its real plugin/registration, lays it out with
//! bevy_ui and no renderer, and lets a test assert on the settled layout. The recipe is the one
//! verified against Bevy 0.20.1: `MinimalPlugins`, the asset/text/input/picking/UI plugins, a fake
//! `Window + PrimaryWindow`, and a per-frame pass that fills every camera's `target_info` (the
//! renderer normally does that). No `RenderPlugin`, `WinitPlugin`, `LogPlugin` or `bevy_audio`.
//!
//! Test-only substitution is I/O only: isolated settings, a cleared notice queue, fixed time and
//! reduced motion. The screen itself is the production one.

#![allow(dead_code, reason = "Phase 0 spike: the API grows in PR 1")]

use std::sync::Once;

use bevy::camera::RenderTargetInfo;
use bevy::input::InputPlugin;
use bevy::input_focus::InputFocusPlugin;
use bevy::picking::DefaultPickingPlugins;
use bevy::prelude::*;
use bevy::shader::ShaderLoader;
use bevy::state::app::StatesPlugin;
use bevy::text::{TextLayoutInfo, TextPlugin};
use bevy::time::TimeUpdateStrategy;
use bevy::ui::{UiPlugin, UiSystems};
use bevy::ui_widgets::UiWidgetsPlugins;
use bevy::window::{ExitCondition, PrimaryWindow, WindowResolution};

use crate::registration::{ClientModule, Startup};
use crate::shell::AppScreen;
use crate::ui::motion::ReducedMotion;
use crate::ui::UiKitPlugin;
use crate::view::SHOT_FRAME;

static INIT: Once = Once::new();

/// Process-wide setup, once: isolated settings (no file read or write), the default language, and
/// an empty notice queue. The client's statics (`settings::STORE`, `locale::LANGUAGE`,
/// `notice::QUEUE`) outlive one App, so this must run before the first scene.
pub fn init() {
    INIT.call_once(|| {
        crate::settings::load(true);
        // Initialises `LANGUAGE` from the isolated settings (en).
        let _ = crate::locale::language();
        crate::ui::notice::clear_queue_for_tests();
    });
}

/// The default scene window: the artboards' 1920x1080.
pub const WINDOW: UVec2 = UVec2::new(1920, 1080);

/// The windowless app with the UI stack. `size` is the physical window size; the fake `Window`
/// has a 1.0 scale factor, so physical pixels are logical pixels.
pub fn headless_app(size: UVec2) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        WindowPlugin {
            primary_window: None,
            exit_condition: ExitCondition::DontExit,
            close_when_requested: false,
            ..default()
        },
        ImagePlugin::default(),
        TextPlugin,
        InputPlugin,
        InputFocusPlugin,
        DefaultPickingPlugins,
        UiWidgetsPlugins,
        UiPlugin,
        StatesPlugin,
    ))
    .init_asset::<bevy::image::TextureAtlasLayout>()
    .init_asset::<bevy::shader::Shader>()
    .init_asset_loader::<ShaderLoader>()
    .init_resource::<UiScale>()
    .init_resource::<ButtonInput<KeyCode>>()
    .init_resource::<ButtonInput<MouseButton>>()
    .init_state::<AppScreen>()
    .insert_resource(TimeUpdateStrategy::ManualDuration(SHOT_FRAME))
    .add_plugins(UiKitPlugin)
    .insert_resource(ReducedMotion(true))
    .add_systems(PostUpdate, sync_camera_target.before(UiSystems::Prepare));
    // No winit backend creates a window, so spawn the one the UI lays out against.
    app.world_mut().spawn((
        Window {
            resolution: WindowResolution::new(size.x, size.y).with_scale_factor_override(1.0),
            ..default()
        },
        PrimaryWindow,
    ));
    app.finish();
    app.cleanup();
    app
}

/// The renderer's `camera_system` normally fills `target_info`. Headless there is none, so fill it
/// from the fake window every frame before the UI lays out. Screens spawn their cameras after
/// startup, so this catches them too; resizing is a matter of mutating the fake `Window`.
fn sync_camera_target(
    window: Query<&Window, With<PrimaryWindow>>,
    mut cameras: Query<&mut Camera>,
) {
    let Ok(window) = window.single() else {
        return;
    };
    let info = RenderTargetInfo {
        physical_size: window.physical_size(),
        scale_factor: window.scale_factor(),
    };
    for mut camera in &mut cameras {
        camera.computed.target_info = Some(info.clone());
    }
}

/// A scene's live App and its window size.
pub struct Scene {
    pub app: App,
    pub size: UVec2,
}

impl Scene {
    /// A scene with the UI stack on an empty screen.
    pub fn new(size: UVec2) -> Self {
        Self {
            app: headless_app(size),
            size,
        }
    }

    /// The real Settings overlay (`settings_screen::Registration`), open with `query`.
    pub fn settings_overlay(mut self, query: &str) -> Self {
        // The overlay normally draws over a host screen that owns the default UI camera (the
        // main menu or the shelf). For this spike the host is a bare default camera; the real
        // scene opens the select screen.
        self.app
            .world_mut()
            .spawn((Camera2d, IsDefaultUiCamera));
        let args = crate::settings_screen::SettingsScreenArgs {
            settings_preview: Some(query.to_owned()),
            ..default()
        };
        crate::settings_screen::Registration::add(&mut self.app, args, &Startup::default());
        self
    }

    /// Advances `n` frames.
    pub fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.app.update();
        }
    }

    /// Updates until layout has settled: the UI node set and every `ComputedNode` size are
    /// unchanged for two frames, capped at 120 frames.
    pub fn settle(&mut self) {
        let mut stable = 0;
        let mut last: Option<(usize, Vec<(u32, u32)>)> = None;
        for _ in 0..120 {
            self.app.update();
            let now = self.layout_signature();
            if last.as_ref() == Some(&now) {
                stable += 1;
                if stable >= 2 {
                    return;
                }
            } else {
                stable = 0;
                last = Some(now);
            }
        }
        panic!("the scene never settled its layout within 120 frames");
    }

    /// Every UI node's size in physical pixels, plus the node count (a cheap settle check).
    fn layout_signature(&mut self) -> (usize, Vec<(u32, u32)>) {
        let world = self.app.world_mut();
        let mut q = world.query::<&ComputedNode>();
        let sizes: Vec<(u32, u32)> = q
            .iter(world)
            .map(|n| (n.size().x as u32, n.size().y as u32))
            .collect();
        (sizes.len(), sizes)
    }

    /// `(total nodes, nodes with a non-zero width and height)`.
    pub fn node_sizes(&mut self) -> (usize, usize) {
        let world = self.app.world_mut();
        let mut q = world.query::<&ComputedNode>();
        let mut total = 0;
        let mut laid_out = 0;
        for node in q.iter(world) {
            total += 1;
            let s = node.size();
            if s.x > 0.5 && s.y > 0.5 {
                laid_out += 1;
            }
        }
        (total, laid_out)
    }

    /// Text entities that produced a non-empty layout: `(count, widest width, tallest height)`.
    pub fn text_layouts(&mut self) -> (usize, f32, f32) {
        let world = self.app.world_mut();
        let mut q = world.query::<&TextLayoutInfo>();
        let mut count = 0;
        let mut widest = 0.0_f32;
        let mut tallest = 0.0_f32;
        for info in q.iter(world) {
            if info.size.x > 0.0 || info.size.y > 0.0 {
                count += 1;
                widest = widest.max(info.size.x);
                tallest = tallest.max(info.size.y);
            }
        }
        (count, widest, tallest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Phase 0: the real settings overlay lays out headlessly and text is laid out.
    #[test]
    fn the_settings_overlay_lays_out_headlessly() {
        init();
        let mut scene = Scene::new(WINDOW).settings_overlay("");
        scene.settle();
        let (total, laid_out) = scene.node_sizes();
        let (texts, widest, tallest) = scene.text_layouts();
        println!(
            "settings overlay: {total} nodes, {laid_out} laid out; {texts} text layouts, widest {widest}x{tallest}"
        );
        assert!(total > 50, "the overlay built a tree ({total} nodes)");
        assert!(laid_out > 30, "{laid_out} nodes have a non-zero size");
        assert!(texts > 10, "{texts} text entities laid out");
        assert!(widest > 10.0, "text has width ({widest})");
        assert!(tallest > 5.0, "text has height ({tallest})");
    }
}
