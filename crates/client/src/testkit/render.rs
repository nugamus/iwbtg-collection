//! Rendered scenes (test layer 4): the same scenes the headless suite lays out, drawn by the real
//! renderer into an offscreen image and compared with committed goldens.
//!
//! No winit and no window surface: the primary `Window` still exists (settings code resizes it as
//! in production), and every camera that targets it is pointed at one framebuffer image of the
//! window's physical size. Pipelines compile synchronously and rendering is not pipelined, so one
//! `update` draws the frame it extracted.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use bevy::app::PluginsState;
use bevy::audio::AudioPlugin;
use bevy::camera::{CameraUpdateSystems, ImageRenderTarget, RenderTarget};
use bevy::log::LogPlugin;
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::pipelined_rendering::PipelinedRenderingPlugin;
use bevy::render::render_resource::{Extent3d, TextureFormat};
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::time::TimeUpdateStrategy;
use bevy::window::{ExitCondition, PrimaryWindow, WindowResolution};
use bevy::winit::WinitPlugin;

use super::Scene;
use crate::ui::UiKitPlugin;
use crate::ui::motion::ReducedMotion;
use crate::view::SHOT_FRAME;

static RENDER: AtomicBool = AtomicBool::new(false);

/// Makes every scene built from now on in this process render (layer 4) instead of laying out
/// only (layer 3). The shots test sets it once; the headless tests run in other processes.
pub fn set_rendering(on: bool) {
    RENDER.store(on, Ordering::SeqCst);
}

pub fn rendering() -> bool {
    RENDER.load(Ordering::SeqCst)
}

/// The image every window camera draws into.
#[derive(Resource)]
pub struct Framebuffer(pub Handle<Image>);

/// The full Bevy stack with an offscreen renderer and the same app-level resources as
/// [`super::headless_app`].
pub fn render_app(size: UVec2) -> App {
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(ImagePlugin::default_nearest())
            .set(WindowPlugin {
                primary_window: Some(Window {
                    resolution: WindowResolution::new(size.x, size.y).with_scale_factor_override(1.0),
                    ..default()
                }),
                exit_condition: ExitCondition::DontExit,
                close_when_requested: false,
                ..default()
            })
            .set(RenderPlugin {
                synchronous_pipeline_compilation: true,
                ..default()
            })
            .disable::<WinitPlugin>()
            .disable::<PipelinedRenderingPlugin>()
            .disable::<AudioPlugin>()
            .disable::<LogPlugin>(),
    )
    .add_plugins(crate::render_fix::plugin)
    .init_resource::<crate::hud::HudLayout>()
    .init_resource::<crate::hud::Suspended>()
    .init_resource::<crate::hud::Paused>()
    .init_state::<crate::shell::AppScreen>()
    .insert_resource(TimeUpdateStrategy::ManualDuration(SHOT_FRAME))
    .add_plugins(UiKitPlugin)
    .insert_resource(ReducedMotion(true))
    .add_systems(
        PostUpdate,
        (follow_window_size, retarget_window_cameras)
            .chain()
            .before(CameraUpdateSystems),
    );
    let image = Image::new_target_texture(size.x, size.y, TextureFormat::Rgba8UnormSrgb, None);
    let handle = app.world_mut().resource_mut::<Assets<Image>>().add(image);
    app.insert_resource(Framebuffer(handle));
    app
}

/// Keeps the framebuffer the window's physical size, so a resolution change in a scene (or in
/// the settings code it drives) changes the picture exactly as it would change the swapchain.
fn follow_window_size(
    window: Query<&Window, With<PrimaryWindow>>,
    framebuffer: Res<Framebuffer>,
    mut images: ResMut<Assets<Image>>,
) {
    let Ok(window) = window.single() else { return };
    let size = window.physical_size();
    let Some(image) = images.get(&framebuffer.0) else {
        return;
    };
    if image.size() != size
        && size.x > 0
        && size.y > 0
        && let Some(mut image) = images.get_mut(&framebuffer.0)
    {
        image.resize(Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        });
    }
}

/// Points every camera that targets a window at the framebuffer. Cameras that draw into their own
/// images (blur, the results room) are left alone.
fn retarget_window_cameras(
    mut commands: Commands,
    window: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<(Entity, &RenderTarget), With<Camera>>,
    framebuffer: Res<Framebuffer>,
) {
    let scale_factor = window.single().map_or(1.0, Window::scale_factor);
    for (entity, target) in &cameras {
        if matches!(target, RenderTarget::Window(_)) {
            commands
                .entity(entity)
                .insert(RenderTarget::Image(ImageRenderTarget {
                    handle: framebuffer.0.clone(),
                    scale_factor,
                }));
        }
    }
}

/// Waits until the renderer's plugins finished their async setup; `App::finish` needs that.
pub(super) fn wait_for_plugins(app: &mut App) {
    while app.plugins_state() == PluginsState::Adding {
        bevy::tasks::tick_global_task_pools_on_main_thread();
    }
}

/// An RGBA8 picture.
pub struct Picture {
    pub size: UVec2,
    pub rgba: Vec<u8>,
}

impl Scene {
    /// Renders the settled scene and reads the framebuffer back.
    pub fn capture(&mut self) -> Result<Picture, String> {
        self.update();
        let framebuffer = self
            .app
            .world()
            .get_resource::<Framebuffer>()
            .ok_or("capture needs a rendered scene (testkit::render::set_rendering)")?
            .0
            .clone();
        let slot: Arc<Mutex<Option<Image>>> = Arc::default();
        let sink = slot.clone();
        self.app
            .world_mut()
            .spawn(Screenshot::image(framebuffer))
            .observe(move |captured: On<ScreenshotCaptured>| {
                if let Ok(mut slot) = sink.lock() {
                    *slot = Some(captured.image.clone());
                }
            });
        for _ in 0..30 {
            self.app.update();
            if slot.lock().is_ok_and(|s| s.is_some()) {
                break;
            }
        }
        let image = slot
            .lock()
            .ok()
            .and_then(|mut s| s.take())
            .ok_or("no screenshot after 30 frames")?;
        let size = image.size();
        let mut rgba = image.data.ok_or("the screenshot has no pixel data")?;
        if matches!(
            image.texture_descriptor.format,
            TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb
        ) {
            for px in rgba.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
        }
        Ok(Picture { size, rgba })
    }
}

/// Where the shots of one run go: `target/uitest/`.
pub fn out_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/uitest")
}
