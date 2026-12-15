//! UI scenes in a windowless, GPU-free App (umbrella #1834, PR 1).
//!
//! A scene opens a real production screen through its real plugin/registration, lays it out with
//! bevy_ui and no renderer, and lets a test assert on the settled layout. The recipe is the one
//! verified against Bevy 0.20.1 (Phase 0): `MinimalPlugins`, the asset/text/input/picking/UI
//! plugins, a fake `Window + PrimaryWindow`, and a per-frame pass that fills every camera's
//! `target_info` (the renderer normally does that). No `RenderPlugin`, `WinitPlugin`, `LogPlugin`
//! or `bevy_audio`.
//!
//! Test-only substitution is I/O only: isolated settings, a cleared notice queue, fixed time and
//! reduced motion. The screen itself is the production one.

#![allow(
    dead_code,
    reason = "the Scene API is used by the scene suite as it grows (PR 2+)"
)]

use std::sync::Once;

use bevy::camera::RenderTargetInfo;
use bevy::image::TextureAtlasLayout;
use bevy::input::ButtonState;
use bevy::input::InputPlugin;
use bevy::input::keyboard::{Key, KeyboardInput, NativeKey};
use bevy::input_focus::{InputDispatchPlugin, InputFocusPlugin};
use bevy::picking::{DefaultPickingPlugins, Pickable};
use bevy::prelude::*;
use bevy::shader::{Shader, ShaderLoader};
use bevy::state::app::StatesPlugin;
use bevy::text::{TextLayoutInfo, TextPlugin};
use bevy::time::TimeUpdateStrategy;
use bevy::ui::{UiPlugin, UiSystems};
use bevy::ui_widgets::{Activate, Button, TextInput, UiWidgetsPlugins};
use bevy::window::{ExitCondition, PrimaryWindow, WindowResolution};

use crate::shell::{AppScreen, RunScreen};
use crate::ui::UiKitPlugin;
use crate::ui::backdrop::{Backdrop, BackdropMaterial};
use crate::ui::icons::UiIcon;
use crate::ui::motion::ReducedMotion;
use crate::ui::shape::{FadeMask, Shape, ShapeLayer, UiOpacity};
use crate::ui::tokens::MIN_TARGET;
use crate::ui::widgets::{ButtonKind, ButtonLook, Chip, ControlValue, Ellipsis, ModCard, ModOption, Switch};

/// The time one headless frame advances the clocks by, so the fixed clock, the HUD timer and the
/// animations stand where a real 60 fps run would put them, whatever the machine (#942).
pub(crate) const SHOT_FRAME: std::time::Duration = std::time::Duration::from_nanos(1_000_000_000 / 60);

pub mod compare;
#[cfg(test)]
mod dead;
pub mod render;
mod scenario;
pub mod scenes;
mod shots;
#[cfg(test)]
mod tab;

static INIT: Once = Once::new();

/// Process-wide setup, once: isolated settings (no file read or write), the default language, and
/// an empty notice queue. The client's statics (`settings::STORE`, `locale::LANGUAGE`,
/// `notice::QUEUE`) outlive one App, so this must run before the first scene.
pub fn init() {
    INIT.call_once(|| {
        crate::settings::load(true);
        // No save file is read or written by a scene (`--no-save-file`).
        crate::savefile::configure(&crate::savefile::SaveArgs { no_save_file: true });
        // Initialises `LANGUAGE` from the isolated settings (en).
        let _ = crate::locale::language();
        crate::ui::notice::clear_queue_for_tests();
        crate::audio::ui::clear_queue_for_tests();
    });
}

/// The default scene window: the artboards' 1920x1080.
pub const WINDOW: UVec2 = UVec2::new(1920, 1080);

/// `Visibility` down the tree into `InheritedVisibility`, as Bevy's visibility plugin does.
fn propagate_visibility(
    roots: Query<Entity, (With<Visibility>, Without<ChildOf>)>,
    nodes: Query<(&Visibility, Option<&Children>)>,
    mut inherited: Query<&mut InheritedVisibility>,
) {
    let mut stack: Vec<(Entity, bool)> = roots.iter().map(|e| (e, true)).collect();
    while let Some((e, parent)) = stack.pop() {
        let Ok((v, children)) = nodes.get(e) else {
            continue;
        };
        let on = match v {
            Visibility::Hidden => false,
            Visibility::Visible => true,
            Visibility::Inherited => parent,
        };
        if let Ok(mut i) = inherited.get_mut(e)
            && i.get() != on
        {
            *i = if on {
                InheritedVisibility::VISIBLE
            } else {
                InheritedVisibility::HIDDEN
            };
        }
        stack.extend(children.into_iter().flatten().map(|c| (*c, on)));
    }
}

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
        // `DefaultPlugins` adds it too: a focused widget gets its keys (`Button` on Enter).
        InputDispatchPlugin,
        DefaultPickingPlugins,
        UiWidgetsPlugins,
        UiPlugin,
        StatesPlugin,
    ))
    .init_asset::<TextureAtlasLayout>()
    .init_asset::<Shader>()
    .init_asset_loader::<ShaderLoader>()
    // The results' heatmap draws the room through it.
    .init_asset::<crate::ui::filter::FilterMaterial>()
    .init_resource::<UiScale>()
    .init_resource::<ButtonInput<KeyCode>>()
    .init_resource::<ButtonInput<MouseButton>>()
    // The run-screen state other screens publish to (`pause::publish`).
    .init_resource::<crate::hud::HudLayout>()
    .init_resource::<crate::hud::Suspended>()
    .init_resource::<crate::hud::Paused>()
    .init_state::<AppScreen>()
    .insert_resource(TimeUpdateStrategy::ManualDuration(SHOT_FRAME))
    .add_plugins(UiKitPlugin)
    .insert_resource(ReducedMotion(true))
    .add_systems(PostUpdate, sync_camera_target.before(UiSystems::Prepare))
    // Hidden parts are not focusable: tab navigation reads `InheritedVisibility` (#2091), which
    // the renderer's visibility plugin (not in a headless app) would propagate.
    .add_systems(PostUpdate, propagate_visibility);
    // No winit backend creates a window, so spawn the one the UI lays out against.
    app.world_mut().spawn((
        Window {
            resolution: WindowResolution::new(size.x, size.y).with_scale_factor_override(1.0),
            ..default()
        },
        PrimaryWindow,
    ));
    app
}

/// The renderer's `camera_system` normally fills `target_info`. Headless there is none, so fill it
/// from the fake window every frame before the UI lays out. Screens spawn their cameras after
/// startup, so this catches them too; resizing is a matter of mutating the fake `Window`.
fn sync_camera_target(window: Query<&Window, With<PrimaryWindow>>, mut cameras: Query<&mut Camera>) {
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

/// What a node is, for labels and the audits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Node,
    Text,
    Button,
    Image,
    Shape,
    Icon,
    Chip,
    Switch,
    ModCard,
    ModOption,
    TextInput,
}

/// A `Shape` with an image: (image size, `ShapeLayer` child's size, `margins`).
pub type ShapeImage = (Vec2, Option<Vec2>, (f32, f32, f32));

/// One settled UI node.
#[derive(Clone, Debug)]
pub struct NodeInfo {
    pub entity: Entity,
    pub parent: Option<Entity>,
    pub path: String,
    pub label: String,
    pub kind: Kind,
    pub text: Option<String>,
    /// Physical pixels, in window space (origin top-left).
    pub rect: Rect,
    /// Physical, from `ComputedNode.content_box()`.
    pub content: Vec2,
    /// Logical, from `ComputedNode.size() * inverse_scale_factor`.
    pub logical: Vec2,
    /// The fixed height a control declares (`Val::Px`), if any: a deliberate variant such as the
    /// results footer's 48 px buttons.
    pub declared_height: Option<f32>,
    pub z: i32,
    pub global_z: Option<i32>,
    /// The nearest `GlobalZIndex` in the chain: the stacking layer the node draws in.
    pub effective_z: i32,
    pub visible: bool,
    pub opacity: f32,
    pub interactive: bool,
    pub ignore: bool,
    pub button_kind: Option<ButtonKind>,
    pub ellipsis: bool,
    pub text_size: Option<Vec2>,
    pub clip_x: bool,
    pub clip_y: bool,
    /// The intersection of the clipping ancestors' boxes, in window space: content outside it is
    /// not drawn (a scrolled list).
    pub clip_rect: Option<Rect>,
    pub fade_mask: bool,
    /// Entirely below or above the window: a translated page below the fold.
    pub below_fold: bool,
    /// `ImageNode`: the image's size (zero when the handle does not resolve) and its crop.
    pub image: Option<(Vec2, Option<Rect>)>,
    /// A `Shape` with an image: the image size, its `ShapeLayer` child's size, and `margins`.
    pub shape_image: Option<ShapeImage>,
    /// A slider's rail: a thin continuous control whose thumb is the target.
    pub is_slider: bool,
}

impl NodeInfo {
    fn area(&self) -> f32 {
        self.rect.width().max(0.0) * self.rect.height().max(0.0)
    }
}

/// The settled layout of a scene.
pub struct Snapshot {
    pub window: UVec2,
    pub nodes: Vec<NodeInfo>,
    /// Each `MaterialNode<BackdropMaterial>` layer's physical size.
    pub backdrop_layers: Vec<Vec2>,
    pub backdrop_dim: Option<f32>,
}

/// A failed audit.
pub struct Failure {
    pub rule: &'static str,
    pub label: String,
    pub message: String,
}

impl Failure {
    fn render(&self, scene: &str) -> String {
        format!(
            "FAIL {scene} :: {} :: {} :: {}",
            self.rule, self.label, self.message
        )
    }
}

/// The declared exceptions a scene allows.
#[derive(Default)]
pub struct Allow {
    /// (label pattern A, label pattern B, reason); either label may match the pattern.
    pub overlap: Vec<(String, String, String)>,
}

/// A scene's live App, its window size and what it expects.
pub struct Scene {
    pub app: App,
    pub size: UVec2,
    /// The scene id, in every failure line.
    pub id: &'static str,
    /// The fewest laid-out nodes a scene may have (a vacuous pass guard).
    pub min_nodes: usize,
    /// The run screen the scene expects, when it is a run screen.
    pub expect_run_screen: Option<RunScreen>,
    /// The backdrop dim the scene expects, when it declares one.
    pub expect_dim: Option<f32>,
    pub allow: Allow,
    /// `App::finish`/`cleanup` run once, after every scene plugin is in (Bevy forbids adding a
    /// plugin afterwards).
    ready: bool,
}

impl Scene {
    fn new(app: App, size: UVec2) -> Self {
        Self {
            app,
            size,
            id: "scene",
            min_nodes: 1,
            expect_run_screen: None,
            expect_dim: None,
            allow: Allow::default(),
            ready: false,
        }
    }

    /// A scene with the UI stack on an empty screen.
    pub fn empty(size: UVec2) -> Self {
        let app = if render::rendering() {
            render::render_app(size)
        } else {
            headless_app(size)
        };
        Self::new(app, size)
    }

    /// Finalises the app once, after the scene's plugins are added.
    fn ensure_ready(&mut self) {
        if !self.ready {
            render::wait_for_plugins(&mut self.app);
            self.app.finish();
            self.app.cleanup();
            self.ready = true;
        }
    }

    /// Advances `n` frames.
    pub fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.app.update();
        }
    }

    /// One frame.
    pub fn update(&mut self) {
        self.ensure_ready();
        self.app.update();
    }

    /// Updates until the UI node set and every `ComputedNode` size are unchanged for two frames,
    /// capped at 120 frames. A scene that cannot settle fails, never skips silently.
    pub fn settle(&mut self) {
        self.ensure_ready();
        let mut stable = 0;
        let mut last: Option<(usize, Vec<(u32, u32)>)> = None;
        for _ in 0..120 {
            // Another test's notice must not animate this scene's layout.
            crate::ui::notice::despawn_notices(self.app.world_mut());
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
        panic!("the scene {} never settled its layout within 120 frames", self.id);
    }

    /// Updates until the select screen's preview worker is idle, as `shell/tests.rs` does. A
    /// scene with no library returns after one frame.
    pub fn settle_assets(&mut self) {
        self.ensure_ready();
        self.app.update();
        for _ in 0..2000 {
            self.app.update();
            let Some(lib) = self
                .app
                .world()
                .get_resource::<crate::shell::select::library::Library>()
            else {
                return;
            };
            if !lib.busy() {
                self.app.update();
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        panic!("the scene {} never settled its assets", self.id);
    }

    fn layout_signature(&mut self) -> (usize, Vec<(u32, u32)>) {
        let set = crate::ui::latency::node_set(self.app.world_mut());
        let world = self.app.world_mut();
        let mut q = world.query::<&ComputedNode>();
        let sizes: Vec<(u32, u32)> = q
            .iter(world)
            .map(|n| (n.size().x as u32, n.size().y as u32))
            .collect();
        (set.len(), sizes)
    }

    /// Writes a key press (and release next frame) through the real input path. Writes a
    /// `KeyboardInput` message, not just `ButtonInput`, because `InputPlugin` clears
    /// `just_pressed` in `PreUpdate`.
    pub fn press(&mut self, key: KeyCode) {
        self.ensure_ready();
        self.app.world_mut().write_message(KeyboardInput {
            key_code: key,
            logical_key: Key::Unidentified(NativeKey::Unidentified),
            state: ButtonState::Pressed,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
        self.app.update();
        self.app.world_mut().write_message(KeyboardInput {
            key_code: key,
            logical_key: Key::Unidentified(NativeKey::Unidentified),
            state: ButtonState::Released,
            text: None,
            repeat: false,
            window: Entity::PLACEHOLDER,
        });
        self.app.update();
    }

    /// Sends `Activate` to `entity`, as a click, Enter or Space on a widget does.
    pub fn activate(&mut self, entity: Entity) {
        self.ensure_ready();
        self.app.world_mut().trigger(Activate { entity });
        self.app.update();
    }

    /// Clicks the nearest `Button` above the laid-out text containing `text`, as a pointer click
    /// on that text does.
    pub fn click(&mut self, text: &str) -> Result<(), String> {
        self.ensure_ready();
        let button = {
            let world = self.app.world_mut();
            let mut q = world.query::<(Entity, &Text)>();
            let start = q
                .iter(world)
                .find(|(_, t)| t.0.contains(text))
                .map(|(e, _)| e)
                .ok_or_else(|| format!("no text contains `{text}`"))?;
            let mut at = Some(start);
            let mut found = None;
            while let Some(e) = at {
                if world.get::<Button>(e).is_some() {
                    found = Some(e);
                    break;
                }
                at = world.get::<ChildOf>(e).map(|c| c.0);
            }
            found.ok_or_else(|| format!("`{text}` is not inside a button"))?
        };
        self.app.world_mut().trigger(Activate { entity: button });
        self.app.update();
        Ok(())
    }

    /// Resizes the fake window; the next frames lay the UI out at the new size.
    pub fn resize(&mut self, size: UVec2) {
        self.size = size;
        let world = self.app.world_mut();
        let mut windows = world.query_filtered::<&mut Window, With<PrimaryWindow>>();
        for mut window in windows.iter_mut(world) {
            window.resolution.set_physical_resolution(size.x, size.y);
        }
    }

    /// The settled layout, one entry per UI node.
    pub fn snapshot(&mut self) -> Snapshot {
        self.ensure_ready();
        let world = self.app.world_mut();
        let window = world
            .query_filtered::<&Window, With<PrimaryWindow>>()
            .iter(world)
            .next()
            .map(Window::physical_size)
            .unwrap_or(self.size);
        let entities: Vec<Entity> = world.query_filtered::<Entity, With<Node>>().iter(world).collect();
        let mut nodes = Vec::with_capacity(entities.len());
        for entity in entities {
            let Some(computed) = world.get::<ComputedNode>(entity) else {
                continue;
            };
            let (physical, content, inverse) = (
                computed.size(),
                computed.content_box().size(),
                computed.inverse_scale_factor().max(f32::EPSILON),
            );
            // A `UiTransform` scale (a panel scaled to fit) scales the box as drawn.
            let (scale, centre) = world
                .get::<UiGlobalTransform>(entity)
                .map(|t| {
                    let (scale, _, centre) = t.to_scale_angle_translation();
                    (scale.abs(), centre)
                })
                .unwrap_or((Vec2::ONE, Vec2::ZERO));
            let rect = Rect::from_center_size(centre, physical * scale);
            let below_fold = rect.max.y <= 0.0 || rect.min.y >= window.y as f32;
            // The chain: inherited opacity, fade mask, clipping, and visibility.
            let mut opacity = 1.0_f32;
            let mut fade_mask = false;
            let mut clip_x = false;
            let mut clip_y = false;
            let mut display_none = false;
            let mut hidden = world
                .get::<Visibility>(entity)
                .is_some_and(|v| *v == Visibility::Hidden);
            let mut effective_z: Option<i32> = None;
            let mut clip_rect: Option<Rect> = None;
            let mut cursor = Some(entity);
            while let Some(e) = cursor {
                if let Some(o) = world.get::<UiOpacity>(e) {
                    opacity *= o.0;
                }
                if world.get::<FadeMask>(e).is_some() {
                    fade_mask = true;
                }
                if effective_z.is_none()
                    && let Some(z) = world.get::<GlobalZIndex>(e)
                {
                    effective_z = Some(z.0);
                }
                if let Some(n) = world.get::<Node>(e) {
                    // A scrolling box clips its content as a clipping one does.
                    let cut = |a: OverflowAxis| matches!(a, OverflowAxis::Clip | OverflowAxis::Scroll);
                    let clips = cut(n.overflow.x) || cut(n.overflow.y);
                    clip_x |= n.overflow.x == OverflowAxis::Clip;
                    clip_y |= n.overflow.y == OverflowAxis::Clip;
                    display_none |= n.display == Display::None;
                    if e != entity
                        && clips
                        && let (Some(computed), Some(transform)) =
                            (world.get::<ComputedNode>(e), world.get::<UiGlobalTransform>(e))
                    {
                        let (scale, _, centre) = transform.to_scale_angle_translation();
                        let box_rect = Rect::from_center_size(centre, computed.size() * scale.abs());
                        clip_rect = Some(clip_rect.map_or(box_rect, |r| r.intersect(box_rect)));
                    }
                }
                if e != entity
                    && world
                        .get::<Visibility>(e)
                        .is_some_and(|v| *v == Visibility::Hidden)
                {
                    hidden = true;
                }
                cursor = world.get::<ChildOf>(e).map(|c| c.0);
            }
            // UI hides with `Display::None`, `Visibility::Hidden` and opacity;
            // `InheritedVisibility` is only computed with the renderer's visibility systems,
            // which a headless app does not add.
            let visible = !display_none && !hidden;
            let declared_height = world.get::<Node>(entity).and_then(|n| match n.height {
                Val::Px(h) => Some(h),
                _ => None,
            });
            let text = world
                .get::<Text>(entity)
                .map(|t| t.0.clone())
                .or_else(|| world.get::<TextSpan>(entity).map(|s| s.0.clone()));
            let text_size = world.get::<TextLayoutInfo>(entity).map(|t| t.size);
            let image = world.get::<ImageNode>(entity).map(|node| {
                let dims = image_size(world, &node.image);
                (dims, node.rect)
            });
            let shape_image = world.get::<Shape>(entity).and_then(|shape| {
                let handle = shape.image.clone()?;
                let dims = image_size(world, &handle);
                let layer = world.get::<Children>(entity).and_then(|children| {
                    children
                        .iter()
                        .find(|c| world.get::<ShapeLayer>(*c).is_some())
                        .and_then(|c| world.get::<ComputedNode>(c))
                        .map(|n| n.size())
                });
                let margins = shape.margins((physical.y * inverse).max(0.0));
                Some((dims, layer, margins))
            });
            let button_kind = world.get::<ButtonLook>(entity).map(|b| b.kind);
            let is_button = world.get::<Button>(entity).is_some() || button_kind.is_some();
            let is_text_input = world.get::<TextInput>(entity).is_some();
            let kind = if is_button {
                Kind::Button
            } else if is_text_input {
                Kind::TextInput
            } else if text.is_some() {
                Kind::Text
            } else if image.is_some() {
                Kind::Image
            } else if world.get::<Shape>(entity).is_some() {
                Kind::Shape
            } else if world.get::<UiIcon>(entity).is_some() {
                Kind::Icon
            } else if world.get::<Chip>(entity).is_some() {
                Kind::Chip
            } else if world.get::<Switch>(entity).is_some() {
                Kind::Switch
            } else if world.get::<ModCard>(entity).is_some() {
                Kind::ModCard
            } else if world.get::<ModOption>(entity).is_some() {
                Kind::ModOption
            } else {
                Kind::Node
            };
            let interactive = is_button || is_text_input || world.get::<ModOption>(entity).is_some();
            let path = child_path(world, entity);
            let label = label_of(kind, button_kind, text.as_deref(), &path, rect, world, entity);
            nodes.push(NodeInfo {
                entity,
                parent: world.get::<ChildOf>(entity).map(|c| c.0),
                path,
                label,
                kind,
                text,
                rect,
                content,
                logical: physical * inverse,
                declared_height,
                z: world
                    .get::<GlobalZIndex>(entity)
                    .map(|z| z.0)
                    .or_else(|| world.get::<ZIndex>(entity).map(|z| z.0))
                    .unwrap_or(0),
                global_z: world.get::<GlobalZIndex>(entity).map(|z| z.0),
                effective_z: effective_z.unwrap_or(0),
                visible,
                opacity,
                interactive,
                ignore: world
                    .get::<Pickable>(entity)
                    .is_some_and(|p| *p == Pickable::IGNORE),
                button_kind,
                ellipsis: world.get::<Ellipsis>(entity).is_some(),
                text_size,
                clip_x,
                clip_y,
                clip_rect,
                fade_mask,
                below_fold,
                image,
                shape_image,
                is_slider: world.get::<crate::settings_screen::SliderTrack>(entity).is_some(),
            });
        }
        let mut backdrop_q = world.query::<(&MaterialNode<BackdropMaterial>, &ComputedNode)>();
        let backdrop_layers: Vec<Vec2> = backdrop_q.iter(world).map(|(_, n)| n.size()).collect();
        let backdrop_dim = world.get_resource::<Backdrop>().map(|b| b.dim);
        Snapshot {
            window,
            nodes,
            backdrop_layers,
            backdrop_dim,
        }
    }

    /// Runs every audit and returns the failures.
    pub fn audit(&self, snapshot: &Snapshot) -> Vec<Failure> {
        let mut failures = Vec::new();
        self.audit_reached(snapshot, &mut failures);
        self.audit_text_fits(snapshot, &mut failures);
        self.audit_target_sizes(snapshot, &mut failures);
        self.audit_window_bounds(snapshot, &mut failures);
        self.audit_overlap(snapshot, &mut failures);
        self.audit_art(snapshot, &mut failures);
        self.audit_backdrop(snapshot, &mut failures);
        failures
    }

    /// Settles, snapshots and audits; panics on any failure or a vacuous pass.
    pub fn finish(mut self) {
        self.settle();
        let snapshot = self.snapshot();
        let failures = self.audit(&snapshot);
        if !failures.is_empty() {
            let lines: Vec<String> = failures.iter().map(|f| f.render(self.id)).collect();
            panic!("\n{}", lines.join("\n"));
        }
        println!("PASS {} :: every audit", self.id);
    }

    fn audit_reached(&self, snapshot: &Snapshot, failures: &mut Vec<Failure>) {
        let laid_out = snapshot
            .nodes
            .iter()
            .filter(|n| n.rect.width() > 0.5 && n.rect.height() > 0.5 && n.visible)
            .count();
        if laid_out < self.min_nodes {
            failures.push(Failure {
                rule: "scene reached",
                label: "-".to_owned(),
                message: format!(
                    "only {laid_out} laid-out nodes, need {} (a screen that cannot open must fail)",
                    self.min_nodes
                ),
            });
        }
        if let Some(expected) = self.expect_run_screen {
            let actual = self
                .app
                .world()
                .get_resource::<State<RunScreen>>()
                .map(|s| *s.get());
            if actual != Some(expected) {
                failures.push(Failure {
                    rule: "scene reached",
                    label: "-".to_owned(),
                    message: format!("run screen is {actual:?}, expected {expected:?}"),
                });
            }
        }
    }

    fn audit_text_fits(&self, snapshot: &Snapshot, failures: &mut Vec<Failure>) {
        for node in &snapshot.nodes {
            let (Some(text), Some(size)) = (node.text.as_deref(), node.text_size) else {
                continue;
            };
            if size == Vec2::ZERO || !node.visible || node.opacity < 0.01 || node.fade_mask || node.below_fold
            {
                continue;
            }
            let fits_width = size.x <= node.content.x + 1.0;
            let fits_height = size.y <= node.content.y + 1.0;
            if !fits_width {
                let ellipsized = node.ellipsis && text.trim_end().ends_with('…');
                if !ellipsized {
                    failures.push(Failure {
                        rule: "text fits",
                        label: node.label.clone(),
                        message: format!(
                            "text is {} wide in a {}-wide box and does not end in … (silently cut): {:?}",
                            size.x,
                            node.content.x,
                            short(text)
                        ),
                    });
                }
            }
            if !fits_height && !node.clip_y {
                failures.push(Failure {
                    rule: "text fits",
                    label: node.label.clone(),
                    message: format!(
                        "text is {} tall in a {}-tall box with no clipping ancestor: {:?}",
                        size.y,
                        node.content.y,
                        short(text)
                    ),
                });
            }
        }
    }

    fn audit_target_sizes(&self, snapshot: &Snapshot, failures: &mut Vec<Failure>) {
        for node in &snapshot.nodes {
            if !node.interactive || node.ignore || !node.visible || node.opacity < 0.01 {
                continue;
            }
            let wanted = match node.button_kind {
                Some(kind) => match node.declared_height {
                    // A deliberate variant (the results footer's 48 px buttons) may sit below the
                    // kind's norm, but never below the WCAG floor.
                    Some(declared) => kind.height().min(declared).max(MIN_TARGET),
                    None => kind.height().max(MIN_TARGET),
                },
                None => MIN_TARGET,
            };
            if node.logical.x + 1.0 < MIN_TARGET {
                failures.push(Failure {
                    rule: "target sizes",
                    label: node.label.clone(),
                    message: format!(
                        "target is {:.0} wide, needs {:.0} (WCAG 2.2 2.5.8)",
                        node.logical.x, MIN_TARGET
                    ),
                });
            }
            // A slider's rail is thin by design; its thumb is the target and the row spaces it.
            if node.is_slider {
                continue;
            }
            // Part of a larger control (a track in its row): the ancestor is the target.
            if self.larger_control_covers(snapshot, node, wanted) {
                continue;
            }
            let height = self.target_height(snapshot, node);
            if height + 1.0 < wanted {
                failures.push(Failure {
                    rule: "target sizes",
                    label: node.label.clone(),
                    message: format!(
                        "target is {:.0} tall, needs {:.0} ({} px target or the kind's height)",
                        height, wanted, MIN_TARGET
                    ),
                });
            }
        }
    }

    /// The node sits inside a larger, interactive control that clears `wanted`: that control is
    /// the target.
    fn larger_control_covers(&self, snapshot: &Snapshot, node: &NodeInfo, wanted: f32) -> bool {
        let mut cursor = node.parent;
        while let Some(parent) = cursor {
            let Some(anc) = snapshot.nodes.iter().find(|n| n.entity == parent) else {
                return false;
            };
            if anc.interactive
                && !anc.ignore
                && anc.visible
                && anc.opacity >= 0.01
                && anc.logical.y + 1.0 >= wanted
                && anc.logical.x + 1.0 >= MIN_TARGET
            {
                return true;
            }
            cursor = anc.parent;
        }
        false
    }

    /// The height the pointer actually hits: the node's own, or the nearest `Shape` ancestor's
    /// box for a `TextInput` (the editable line sits inside the field's 48 px glass).
    fn target_height(&self, snapshot: &Snapshot, node: &NodeInfo) -> f32 {
        if node.kind != Kind::TextInput {
            return node.logical.y;
        }
        let mut cursor = node.parent;
        while let Some(parent) = cursor {
            let Some(anc) = snapshot.nodes.iter().find(|n| n.entity == parent) else {
                break;
            };
            if anc.kind == Kind::Shape {
                return anc.logical.y;
            }
            cursor = anc.parent;
        }
        node.logical.y
    }

    fn audit_window_bounds(&self, snapshot: &Snapshot, failures: &mut Vec<Failure>) {
        let window = Rect::new(0.0, 0.0, snapshot.window.x as f32, snapshot.window.y as f32);
        for node in &snapshot.nodes {
            if !node.interactive
                || node.ignore
                || !node.visible
                || node.opacity < 0.01
                || node.below_fold
                || node.fade_mask
            {
                continue;
            }
            // Only the part a scrolling ancestor draws counts: a row scrolled half out of its
            // list is cut at the list's edge, not drawn past the window.
            let rect = node.clip_rect.map_or(node.rect, |clip| node.rect.intersect(clip));
            if rect.width() <= 0.0 || rect.height() <= 0.0 {
                continue;
            }
            if rect.min.x < -1.0
                || rect.min.y < -1.0
                || rect.max.x > window.max.x + 1.0
                || rect.max.y > window.max.y + 1.0
            {
                failures.push(Failure {
                    rule: "window bounds",
                    label: node.label.clone(),
                    message: format!(
                        "interactive rect {} is outside the {}x{} window",
                        rect_str(node.rect),
                        snapshot.window.x,
                        snapshot.window.y
                    ),
                });
            }
        }
    }

    fn audit_overlap(&self, snapshot: &Snapshot, failures: &mut Vec<Failure>) {
        let window_area = (snapshot.window.x * snapshot.window.y) as f32;
        let interesting: Vec<&NodeInfo> = snapshot
            .nodes
            .iter()
            .filter(|n| {
                (n.interactive || n.text.is_some())
                    && !n.ignore
                    && n.visible
                    && n.opacity >= 0.01
                    && !n.below_fold
                    && !n.fade_mask
                    && n.area() > 1.0
            })
            .collect();
        for (i, a) in interesting.iter().enumerate() {
            for b in &interesting[i + 1..] {
                if a.entity == b.entity
                    || is_ancestor(snapshot, a.entity, b.entity)
                    || is_ancestor(snapshot, b.entity, a.entity)
                {
                    continue;
                }
                // Overlays drawn on a higher layer sit over the screen; not a defect.
                if (a.effective_z >= 20) != (b.effective_z >= 20) {
                    continue;
                }
                // A full-window interactive node behind other content is a backdrop/catcher.
                let a_catcher = window_area > 0.0 && a.area() / window_area >= 0.7;
                let b_catcher = window_area > 0.0 && b.area() / window_area >= 0.7;
                if a_catcher != b_catcher {
                    continue;
                }
                let overlap = a.rect.intersect(b.rect);
                let area = overlap.width().max(0.0) * overlap.height().max(0.0);
                if area <= 1.0 {
                    continue;
                }
                // Content scrolled outside its clipping ancestor is not drawn there.
                let drawn = |node: &NodeInfo| match node.clip_rect {
                    Some(clip) => {
                        let inside = overlap.intersect(clip);
                        inside.width().max(0.0) * inside.height().max(0.0)
                    }
                    None => area,
                };
                if drawn(a).min(drawn(b)) <= 1.0 {
                    continue;
                }
                if self.declared_overlap(a, b) {
                    println!("accepted overlap {} x {} (declared)", a.label, b.label);
                    continue;
                }
                failures.push(Failure {
                    rule: "overlap",
                    label: format!("{} / {}", a.label, b.label),
                    message: format!(
                        "interactive/text rects overlap by {:.0} px2 ({} over {})",
                        area,
                        rect_str(overlap),
                        rect_str(b.rect)
                    ),
                });
            }
        }
    }

    fn declared_overlap(&self, a: &NodeInfo, b: &NodeInfo) -> bool {
        self.allow.overlap.iter().any(|(first, second, _)| {
            let hits = |pattern: &str, node: &NodeInfo| node.label.contains(pattern);
            (hits(first, a) && hits(second, b)) || (hits(first, b) && hits(second, a))
        })
    }

    fn audit_art(&self, snapshot: &Snapshot, failures: &mut Vec<Failure>) {
        for node in &snapshot.nodes {
            if let Some((dims, crop)) = &node.image {
                if dims.x <= 0.0 || dims.y <= 0.0 {
                    failures.push(Failure {
                        rule: "art",
                        label: node.label.clone(),
                        message: "ImageNode's image handle does not resolve to a sized image".to_owned(),
                    });
                } else if let Some(crop) = crop
                    && (crop.min.x < 0.0
                        || crop.min.y < 0.0
                        || crop.max.x > dims.x + 0.5
                        || crop.max.y > dims.y + 0.5)
                {
                    failures.push(Failure {
                        rule: "art",
                        label: node.label.clone(),
                        message: format!(
                            "ImageNode crop {} lies outside the {}x{} image",
                            rect_str(*crop),
                            dims.x,
                            dims.y
                        ),
                    });
                }
            }
            if let Some((dims, layer, margins)) = &node.shape_image {
                if dims.x <= 0.0 || dims.y <= 0.0 {
                    failures.push(Failure {
                        rule: "art",
                        label: node.label.clone(),
                        message: "Shape image handle does not resolve to a sized image".to_owned(),
                    });
                }
                let Some(layer) = layer else {
                    failures.push(Failure {
                        rule: "art",
                        label: node.label.clone(),
                        message: "Shape with an image has no ShapeLayer child".to_owned(),
                    });
                    continue;
                };
                if layer.x <= 0.5 || layer.y <= 0.5 {
                    failures.push(Failure {
                        rule: "art",
                        label: node.label.clone(),
                        message: format!("ShapeLayer is {} (zero size)", vec_str(*layer)),
                    });
                }
                // The layer is the shape's box grown by its margins (logical px).
                let (mx, mt, mb) = *margins;
                let want = Vec2::new(node.logical.x + 2.0 * mx, node.logical.y + mt + mb);
                let scale = node.logical.x.max(0.1) / node.rect.width().max(0.1);
                let got = *layer * scale;
                if (got.x - want.x).abs() > 2.0 || (got.y - want.y).abs() > 2.0 {
                    failures.push(Failure {
                        rule: "art",
                        label: node.label.clone(),
                        message: format!(
                            "ShapeLayer is {}, the shape plus margins is {}",
                            vec_str(got),
                            vec_str(want)
                        ),
                    });
                }
            }
        }
    }

    fn audit_backdrop(&self, snapshot: &Snapshot, failures: &mut Vec<Failure>) {
        if snapshot.backdrop_layers.is_empty() {
            failures.push(Failure {
                rule: "backdrop",
                label: "-".to_owned(),
                message: "no MaterialNode<BackdropMaterial> layers in the scene".to_owned(),
            });
            return;
        }
        let want = Vec2::new(snapshot.window.x as f32, snapshot.window.y as f32);
        for (i, layer) in snapshot.backdrop_layers.iter().enumerate() {
            if (layer.x - want.x).abs() > 1.5 || (layer.y - want.y).abs() > 1.5 {
                failures.push(Failure {
                    rule: "backdrop",
                    label: format!("backdrop layer {i}"),
                    message: format!("layer is {}, the window is {}", vec_str(*layer), vec_str(want)),
                });
            }
        }
        if let Some(expected) = self.expect_dim {
            match snapshot.backdrop_dim {
                Some(dim) if (dim - expected).abs() <= 0.001 => {}
                other => failures.push(Failure {
                    rule: "backdrop",
                    label: "-".to_owned(),
                    message: format!("backdrop dim is {other:?}, the scene expects {expected}"),
                }),
            }
        }
    }
}

fn image_size(world: &World, handle: &Handle<Image>) -> Vec2 {
    world
        .get_resource::<Assets<Image>>()
        .and_then(|images| images.get(handle))
        .map_or(Vec2::ZERO, |image| {
            let size = image.size();
            Vec2::new(size.x as f32, size.y as f32)
        })
}

fn child_path(world: &World, entity: Entity) -> String {
    let mut parts = Vec::new();
    let mut current = entity;
    while let Some(parent) = world.get::<ChildOf>(current).map(|c| c.0) {
        if let Some(children) = world.get::<Children>(parent)
            && let Some(index) = children.iter().position(|c| c == current)
        {
            parts.push(index.to_string());
        }
        current = parent;
    }
    parts.reverse();
    parts.join("/")
}

fn label_of(
    kind: Kind,
    button_kind: Option<ButtonKind>,
    text: Option<&str>,
    path: &str,
    rect: Rect,
    world: &World,
    entity: Entity,
) -> String {
    let mut out = match (kind, button_kind) {
        (Kind::Button, Some(k)) => format!("Button {}", format!("{k:?}").to_lowercase()),
        _ => format!("{kind:?}"),
    };
    if let Some(text) = text {
        out.push_str(&format!(" {:?}", short(text)));
    }
    for (marker, name) in [
        (world.get::<ControlValue>(entity).is_some(), "ControlValue"),
        (world.get::<Chip>(entity).is_some(), "Chip"),
        (world.get::<Switch>(entity).is_some(), "Switch"),
        (world.get::<ModCard>(entity).is_some(), "ModCard"),
        (world.get::<ModOption>(entity).is_some(), "ModOption"),
        (world.get::<UiIcon>(entity).is_some(), "UiIcon"),
        (world.get::<Shape>(entity).is_some(), "Shape"),
        (world.get::<FadeMask>(entity).is_some(), "FadeMask"),
    ] {
        if marker {
            out.push(' ');
            out.push_str(name);
        }
    }
    out.push_str(&format!(" path {path} rect {}", rect_str(rect)));
    out
}

fn is_ancestor(snapshot: &Snapshot, ancestor: Entity, of: Entity) -> bool {
    let mut cursor = snapshot
        .nodes
        .iter()
        .find(|n| n.entity == of)
        .and_then(|n| n.parent);
    while let Some(parent) = cursor {
        if parent == ancestor {
            return true;
        }
        cursor = snapshot
            .nodes
            .iter()
            .find(|n| n.entity == parent)
            .and_then(|n| n.parent);
    }
    false
}

fn short(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() > 40 {
        let prefix: String = text.chars().take(40).collect();
        format!("{prefix}…")
    } else {
        text.to_owned()
    }
}

fn rect_str(rect: Rect) -> String {
    format!(
        "{:.0},{:.0} {:.0}x{:.0}",
        rect.min.x,
        rect.min.y,
        rect.width(),
        rect.height()
    )
}

fn vec_str(v: Vec2) -> String {
    format!("{:.0}x{:.0}", v.x, v.y)
}
