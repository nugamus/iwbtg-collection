//! The screen: fullscreen ratios, windowed presets, the game camera and the backdrop behind the
//! game (docs/decisions/0006-product.md, Look and screen). The game keeps its native size; this only decides how
//! big one game pixel is on the monitor (`hud::layout`, which also places the HUD columns) and what
//! fills the rest.
//!
//! The choices are Settings rows, flags (`--fullscreen`, `--ratio`, `--window`) and keys: F11
//! fullscreen, F9 next windowed size, each saying what it did (#2109). Each choice is saved in the
//! settings file (`settings.rs`), so the next start keeps it. The backdrop blur is the Settings
//! slider (`display.backdrop_blur`).

use std::sync::OnceLock;

use bevy::camera::ScalingMode;
use bevy::prelude::*;
use bevy::window::{MonitorSelection, PrimaryWindow, WindowMode};
use iwbtg_format::key_art::{self, KeyArt};
use iwbtg_format::manifest::Manifest;
use iwbtg_sim::def::RoomId;

use crate::art::ArtFiles;
use crate::hud::layout;
use crate::hud::{HudLayout, HudOptions};
use crate::package::decode_png;
use crate::settings::{self, Settings};
use crate::shell::{self, AppScreen, InRun, RUN_ONLY, RunScreen};
use crate::ui::backdrop::{self, Backdrop, BackdropPlugin};
use crate::view::{Game, GameCamera, RoomSize, ViewRect};
use crate::visual::PlainBackdrop;

/// The aspect ratios fullscreen offers; `None` is the monitor's own.
pub const RATIOS: [Option<(u32, u32)>; 6] = [
    None,
    Some((4, 3)),
    Some((16, 9)),
    Some((16, 10)),
    Some((21, 9)),
    Some((32, 9)),
];

/// The window size with no package open and for the "Default" window setting.
pub const DEFAULT_WINDOW: (u32, u32) = (800, 608);

/// The standard window sizes, by aspect (16:9, 21:9, 32:9, 4:3), largest first in each. The
/// settings list shows those that fit the monitor, the largest at the top; F9 cycles them.
pub const WINDOWS: [(u32, u32); 17] = [
    (3840, 2160),
    (2560, 1440),
    (1920, 1080),
    (1600, 900),
    (1366, 768),
    (1280, 720),
    (5120, 2160),
    (3440, 1440),
    (2560, 1080),
    (5120, 1440),
    (3840, 1080),
    (2048, 1536),
    (1600, 1200),
    (1280, 960),
    (1024, 768),
    (800, 600),
    (800, 608),
];

/// The aspect name of a window size (`16:9`, `21:9`, `32:9`, `4:3`), or `None` for another shape
/// (the game's own 800 x 608).
pub fn aspect_name(w: u32, h: u32) -> Option<&'static str> {
    let r = w as f32 / h.max(1) as f32;
    [
        ("16:9", 16.0 / 9.0),
        ("21:9", 2.37),
        ("32:9", 32.0 / 9.0),
        ("4:3", 4.0 / 3.0),
    ]
    .into_iter()
    .find(|(_, a)| (r - a).abs() < 0.03)
    .map(|(n, _)| n)
}

/// The primary monitor's size in physical px, once the window knows it (0 before).
static MONITOR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The primary monitor's size, when known.
pub fn monitor_size() -> Option<(u32, u32)> {
    let v = MONITOR.load(std::sync::atomic::Ordering::Relaxed);
    (v != 0).then_some(((v >> 32) as u32, v as u32))
}

/// The window sizes that fit the monitor (all when it is not known), largest area first.
pub fn window_sizes() -> Vec<(u32, u32)> {
    let fits = |&(w, h): &(u32, u32)| monitor_size().is_none_or(|(mw, mh)| w <= mw && h <= mh);
    let mut out: Vec<(u32, u32)> = WINDOWS.iter().copied().filter(fits).collect();
    out.sort_by_key(|&(w, h)| std::cmp::Reverse(u64::from(w) * u64::from(h)));
    out
}

/// Keeps [`monitor_size`] up to date.
fn track_monitor(monitors: Query<&bevy::window::Monitor, With<bevy::window::PrimaryMonitor>>) {
    if let Some(m) = monitors.iter().next() {
        let v = (u64::from(m.physical_width) << 32) | u64::from(m.physical_height);
        MONITOR.store(v, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Parses `16:9` (or `native`).
pub fn parse_ratio(s: &str) -> Result<Option<(u32, u32)>, String> {
    if s.eq_ignore_ascii_case("native") {
        return Ok(None);
    }
    let r = s
        .split_once(':')
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .filter(|r| RATIOS.contains(&Some(*r)));
    r.map(Some)
        .ok_or_else(|| "a ratio is native, 4:3, 16:9, 16:10, 21:9 or 32:9".to_string())
}

/// Parses `1600x1216`.
pub fn parse_size(s: &str) -> Result<(u32, u32), String> {
    s.split_once(['x', 'X'])
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .filter(|(w, h)| *w >= 200 && *h >= 200)
        .ok_or_else(|| "a window size is WIDTHxHEIGHT, at least 200 x 200".to_string())
}

/// The screen's command-line flags.
#[derive(clap::Args, Debug, Default)]
pub struct ScreenArgs {
    /// Start fullscreen (F11 toggles). Like `--ratio` and `--window`, saved in the settings file,
    /// so the next start without the flag keeps it.
    #[arg(long)]
    pub fullscreen: bool,
    /// The shape of the area the game may use: native, 4:3, 16:9, 16:10, 21:9 or 32:9. The game
    /// and the HUD are laid out inside it; the rest is the blurred backdrop. Default: native (the
    /// monitor's own shape; players do not pick it).
    #[arg(long, value_name = "RATIO")]
    pub ratio: Option<String>,
    /// Windowed size, WIDTHxHEIGHT (F9 cycles the standard sizes that fit the monitor).
    #[arg(long, value_name = "WxH", value_parser = parse_size)]
    pub window: Option<(u32, u32)>,
}

/// The screen's place in the module list (main.rs): its flags (checked in `prepare`) and plugin.
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = ScreenArgs;

    fn prepare(args: &mut ScreenArgs, _startup: &crate::registration::Startup) -> Result<(), String> {
        configure(args)
    }

    fn add(app: &mut bevy::prelude::App, _args: ScreenArgs, _startup: &crate::registration::Startup) {
        app.add_plugins(ScreenPlugin);
    }
}

impl ScreenArgs {
    /// Puts the flags given on the command line into the settings; the rest keep their saved value.
    pub fn apply(&self, s: &mut Settings) -> Result<(), String> {
        // The game area follows the monitor's own shape; only the flag (tests, recordings) picks
        // another one.
        s.ratio = match &self.ratio {
            Some(r) => parse_ratio(r).map_err(|e| format!("--ratio {r}: {e}"))?,
            None => None,
        };
        s.fullscreen |= self.fullscreen;
        if self.window.is_some() {
            s.window = self.window;
        }
        Ok(())
    }
}

/// What the command line asked for.
#[derive(Clone, Copy, Default)]
pub struct Options {
    pub fullscreen: bool,
    pub ratio: Option<(u32, u32)>,
    pub window: Option<(u32, u32)>,
}

static OPTIONS: OnceLock<Options> = OnceLock::new();

/// Called by `main` after `settings::load` and before the window opens: saves the flags and
/// starts from the saved choices.
pub fn configure(args: &ScreenArgs) -> Result<(), String> {
    let mut s = settings::get();
    args.apply(&mut s)?;
    settings::update(|saved| *saved = s.clone());
    let _ = OPTIONS.set(Options {
        fullscreen: s.fullscreen,
        ratio: s.ratio,
        window: s.window,
    });
    Ok(())
}

/// The part of the window the game and the HUD may use, in physical px: the largest rectangle
/// of `ratio` that fits, centred (the whole window for `None`).
pub fn area(window: (u32, u32), ratio: Option<(u32, u32)>) -> Rect {
    let (ww, wh) = (window.0.max(1) as f32, window.1.max(1) as f32);
    let (sw, sh) = match ratio {
        Some((rw, rh)) if ww * rh as f32 >= wh * rw as f32 => (wh * rw as f32 / rh as f32, wh),
        Some((rw, rh)) => (ww, ww * rh as f32 / rw as f32),
        None => (ww, wh),
    };
    let min = Vec2::new(((ww - sw) / 2.0).floor(), ((wh - sh) / 2.0).floor());
    Rect::from_corners(min, min + Vec2::new(sw.floor(), sh.floor()))
}

/// The current choices.
#[derive(Resource)]
pub struct Screen {
    fullscreen: bool,
    exclusive: bool,
    ratio: usize,
    window: usize,
    title: Option<String>,
}

impl Screen {
    /// Takes the display mode, ratio and window preset from `s` (the settings overlay, #53).
    pub fn set(&mut self, s: &Settings) {
        self.fullscreen = s.fullscreen;
        self.exclusive = s.exclusive;
        self.ratio = RATIOS.iter().position(|r| *r == s.ratio).unwrap_or(0);
        if let Some(i) = s.window.and_then(|w| WINDOWS.iter().position(|p| *p == w)) {
            self.window = i;
        }
    }
}

/// The black panel under the game and the room it is sized for.
#[derive(Resource, Default)]
struct Letterbox {
    room: Option<RoomId>,
    panel: Option<Entity>,
    /// The run's key art is on the backdrop.
    backdrop: bool,
}

pub struct ScreenPlugin;

impl Plugin for ScreenPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<BackdropPlugin>() {
            app.add_plugins(BackdropPlugin);
        }
        let o = OPTIONS.get().copied().unwrap_or_default();
        app.insert_resource(Screen {
            fullscreen: o.fullscreen,
            exclusive: settings::get().exclusive,
            ratio: RATIOS.iter().position(|r| *r == o.ratio).unwrap_or(0),
            window: o
                .window
                .and_then(|w| WINDOWS.iter().position(|p| *p == w))
                .unwrap_or(0),
            title: None,
        })
        .insert_resource(StartSize(o.window))
        .init_resource::<Letterbox>()
        .init_resource::<HudOptions>()
        .init_resource::<HudLayout>()
        .add_systems(
            Update,
            (
                track_monitor,
                keys,
                apply_mode.run_if(resource_exists::<Screen>),
                (apply, room_panel, keep_panel, game_backdrop)
                    .chain()
                    .after(crate::view::follow_view)
                    .in_set(InRun),
            )
                .chain(),
        )
        .add_systems(OnEnter(RunScreen::Playing), gameplay_dim)
        .add_systems(OnExit(AppScreen::Run), leave.in_set(InRun));
        shell::reset_on_enter::<Letterbox>(app);
    }
}

/// Fullscreen or windowed, on every screen: the menus too, not only during a run (UI audit S5).
fn apply_mode(screen: Res<Screen>, mut window: Single<&mut Window, With<PrimaryWindow>>) {
    let mode = if screen.fullscreen && screen.exclusive {
        WindowMode::Fullscreen(
            MonitorSelection::Current,
            bevy::window::VideoModeSelection::Current,
        )
    } else if screen.fullscreen {
        WindowMode::BorderlessFullscreen(MonitorSelection::Current)
    } else {
        WindowMode::Windowed
    };
    if window.mode != mode {
        window.mode = mode;
    }
}

/// A window size from `--window` that is not one of the presets.
#[derive(Resource)]
struct StartSize(Option<(u32, u32)>);

/// F11 toggles fullscreen and F9 steps the window size, each saying what it did; neither fires
/// while a text field or a binding row has the keyboard (#2109). The blur is the settings
/// slider's (the `[`/`]` stand-ins are gone).
fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut screen: ResMut<Screen>,
    mut start: ResMut<StartSize>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    free: crate::ui::focus::KeyboardFree,
) {
    if let Some((w, h)) = start.0.take() {
        window.resolution.set_physical_resolution(w, h);
    }
    if !free.get() || keys.get_just_pressed().next().is_none() {
        return;
    }
    // The bound keys (F11 and F9 by default), read only on a frame with a key going down.
    let bindings =
        crate::bindings::Bindings::from_config(&crate::bindings::config_from_settings()).unwrap_or_default();
    let pressed = |key: crate::bindings::ClientKey| {
        keys.get_just_pressed()
            .filter_map(|k| crate::input::key_code(*k))
            .any(|vk| bindings.client_key(vk) == Some(key))
    };
    if pressed(crate::bindings::ClientKey::Fullscreen) {
        screen.fullscreen = !screen.fullscreen;
        settings::update(|s| s.fullscreen = screen.fullscreen);
        crate::ui::notice::post(
            crate::ui::notice::Kind::Hotkey,
            crate::locale::text(if screen.fullscreen {
                "hotkey_fullscreen"
            } else {
                "hotkey_windowed"
            }),
        );
    }
    if pressed(crate::bindings::ClientKey::WindowSize) && !screen.fullscreen {
        let sizes = window_sizes();
        let at = sizes
            .iter()
            .position(|p| Some(*p) == settings::get().window)
            .map_or(0, |i| (i + 1) % sizes.len().max(1));
        let Some(&(w, h)) = sizes.get(at) else {
            return;
        };
        screen.window = WINDOWS.iter().position(|p| *p == (w, h)).unwrap_or(0);
        window.resolution.set_physical_resolution(w, h);
        settings::update(|s| s.window = Some((w, h)));
        crate::ui::notice::post(
            crate::ui::notice::Kind::Hotkey,
            &crate::locale::format("hotkey_window", &[("size", &format!("{w}x{h}"))]),
        );
    }
}

fn ratio_name(r: Option<(u32, u32)>) -> String {
    r.map_or("native".to_string(), |(w, h)| format!("{w}:{h}"))
}

/// Sets the window mode, lays out the game and the HUD columns (`hud::layout`) and puts the game
/// camera on the game's rectangle: the camera is clipped to it (`Camera.viewport`) and scaled so
/// the view fills it, so nothing of the room shows beside the view.
#[allow(
    clippy::too_many_arguments,
    reason = "one Bevy system reading what the layout needs"
)]
pub(crate) fn apply(
    mut screen: ResMut<Screen>,
    view: Res<ViewRect>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    mut camera: Single<(&mut Projection, &mut Camera), With<GameCamera>>,
    backdrop: Res<Backdrop>,
    hud: Res<HudOptions>,
    mut placed: ResMut<HudLayout>,
) {
    let size = (
        window.resolution.physical_width(),
        window.resolution.physical_height(),
    );
    let ratio = RATIOS[screen.ratio];
    let dpi = window.resolution.scale_factor();
    let l = layout::compute(area(size, ratio), dpi, Vec2::new(view.w, view.h), hud.0);
    if placed.0 != l {
        placed.0 = l;
    }
    let (projection, cam) = &mut *camera;
    let (pos, along) = (l.game.min.max(Vec2::ZERO), l.game.size().max(Vec2::ONE));
    let want = bevy::camera::Viewport {
        physical_position: UVec2::new(pos.x as u32, pos.y as u32)
            .min(UVec2::new(size.0, size.1).saturating_sub(UVec2::ONE)),
        physical_size: UVec2::new(
            (along.x as u32).min(size.0.saturating_sub(pos.x as u32)).max(1),
            (along.y as u32).min(size.1.saturating_sub(pos.y as u32)).max(1),
        ),
        ..default()
    };
    if cam
        .viewport
        .as_ref()
        .map(|v| (v.physical_position, v.physical_size))
        != Some((want.physical_position, want.physical_size))
    {
        cam.viewport = Some(want);
    }
    if let Projection::Orthographic(o) = &mut **projection {
        // One world unit is `scale` physical pixels.
        o.scaling_mode = ScalingMode::WindowSize;
        o.scale = dpi / l.scale;
        o.viewport_origin = Vec2::splat(0.5);
    }
    let base = screen.title.get_or_insert_with(|| window.title.clone()).clone();
    let title = format!(
        "{base} [{}x{} px, x{:.2}{}, {}{}, UI {:.0}%, blur {:.0}%]",
        size.0,
        size.1,
        l.scale,
        if hud.0.integer { " integer" } else { "" },
        ratio_name(ratio),
        if screen.fullscreen { ", fullscreen" } else { "" },
        hud.0.ui_scale * 100.0,
        backdrop.blur * 100.0
    );
    if window.title != title {
        window.title = title;
    }
}

/// The game shows (`RunScreen::Playing`): the backdrop takes the gameplay dim. The loading card
/// and the results set theirs on entering (#839).
fn gameplay_dim(backdrop: Option<ResMut<Backdrop>>) {
    if let Some(mut b) = backdrop {
        b.dim = settings::get().background_dim as f32 / 100.0;
    }
}

/// Sets the background once: the game's key art (`[key_art]`, else the first ranked room's
/// background, else its colour, else the client's own), blurred by the player's setting. The
/// dim is the run screen's (`gameplay_dim`, the loading card's, the results'). The backdrop system draws it over the whole window, so the game never
/// has black bars (docs/decisions/0006-product.md, Look and screen).
fn game_backdrop(
    files: Res<ArtFiles>,
    room: Res<RoomSize>,
    mut images: ResMut<Assets<Image>>,
    mut backdrop: ResMut<Backdrop>,
    plain: Option<Res<PlainBackdrop>>,
    mut state: ResMut<Letterbox>,
) {
    if state.backdrop {
        return;
    }
    // The room size comes from the sim's first tick; until then there is nothing to size by.
    if room.0.x < 1.0 {
        return;
    }
    state.backdrop = true;
    let art = files
        .0
        .get("game.toml")
        .and_then(|b| std::str::from_utf8(b).ok())
        .and_then(|t| Manifest::parse(t).ok())
        .map_or(KeyArt::None, |m| key_art::resolve(&files.0, &m, None));
    let art = plain_art(art, plain.as_deref());
    let image = backdrop::key_art_image(&files.0, &art, (room.0.x as u32, room.0.y as u32), |bytes| {
        decode_png(bytes).map(|s| (s.rgba, s.size.0, s.size.1))
    });
    backdrop.art = Some(images.add(image));
    backdrop.blur = settings::get().backdrop_blur as f32 / 100.0;
}

/// The run is over: the backdrop drops the game's key art (its image unloads) and the window title
/// is the next screen's.
fn leave(mut backdrop: ResMut<Backdrop>, mut screen: ResMut<Screen>) {
    backdrop.art = None;
    backdrop.dim = backdrop::dim::SELECT;
    screen.title = None;
}

/// No background (`--mods NB`, visual.rs): a backdrop that would show the room's own background
/// (its image or its colour) is the plain grey instead. The package's key art and the client's
/// own scene (no art at all) are not the room's background and stay.
fn plain_art(art: KeyArt, plain: Option<&PlainBackdrop>) -> KeyArt {
    match (art, plain) {
        (KeyArt::RoomBackground(_) | KeyArt::Colour(_), Some(p)) => {
            let c = p.0.to_srgba();
            KeyArt::Colour([c.red, c.green, c.blue].map(|v| (v * 255.0).round() as u8))
        }
        (art, _) => art,
    }
}

/// Spawns a black panel the size of the room under the game, so the backdrop never shows
/// through a room with no art of its own.
fn room_panel(mut commands: Commands, game: NonSend<Game>, mut state: ResMut<Letterbox>) {
    let room = game.sim.world().room;
    let Some(def) = game.sim.def().room(room) else {
        return;
    };
    if state.room != Some(room) {
        state.room = Some(room);
        if let Some(e) = state.panel.take() {
            commands.entity(e).despawn();
        }
        let room_size = Vec2::new(def.width as f32, def.height as f32);
        state.panel = Some(
            commands
                .spawn((
                    Sprite::from_color(Color::BLACK, room_size),
                    Transform::from_xyz(0.0, 0.0, -998.0),
                    RUN_ONLY,
                ))
                .id(),
        );
    }
}

/// Keeps the panel at the view's size, with the camera.
fn keep_panel(
    state: Res<Letterbox>,
    camera: Single<&Transform, With<GameCamera>>,
    view: Res<ViewRect>,
    mut sprites: Query<(&mut Sprite, &mut Transform), Without<GameCamera>>,
) {
    if let Some(e) = state.panel
        && let Ok((mut s, mut t)) = sprites.get_mut(e)
    {
        s.custom_size = Some(Vec2::new(view.w, view.h));
        t.translation.x = camera.translation.x;
        t.translation.y = camera.translation.y;
        t.rotation = camera.rotation;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_background_makes_the_rooms_backdrop_plain_and_keeps_key_art() {
        let plain = PlainBackdrop(crate::visual::PLAIN);
        let grey = KeyArt::Colour([0x3a; 3]);
        assert_eq!(
            plain_art(
                KeyArt::RoomBackground(iwbtg_format::key_art::RoomLayer {
                    path: "a.png".into(),
                    stretch: false,
                    tile: (true, true),
                    offset: (0, 0),
                    color: None,
                }),
                Some(&plain)
            ),
            grey
        );
        assert_eq!(plain_art(KeyArt::Colour([1, 2, 3]), Some(&plain)), grey);
        assert_eq!(
            plain_art(KeyArt::Image("k.png".into()), Some(&plain)),
            KeyArt::Image("k.png".into())
        );
        assert_eq!(plain_art(KeyArt::None, Some(&plain)), KeyArt::None);
        assert_eq!(
            plain_art(KeyArt::Colour([1, 2, 3]), None),
            KeyArt::Colour([1, 2, 3])
        );
    }

    #[test]
    fn a_ratio_limits_the_area_to_its_largest_centred_rectangle() {
        assert_eq!(area((1920, 1080), None), Rect::new(0.0, 0.0, 1920.0, 1080.0));
        assert_eq!(
            area((1920, 1080), Some((4, 3))),
            Rect::new(240.0, 0.0, 1680.0, 1080.0)
        );
        assert_eq!(
            area((1920, 1080), Some((32, 9))),
            Rect::new(0.0, 270.0, 1920.0, 810.0)
        );
    }

    #[test]
    fn flags_override_the_saved_choices_and_the_rest_stay() {
        let saved = Settings {
            ratio: Some((16, 9)),
            window: Some((1280, 720)),
            ..Settings::default()
        };
        let none = ScreenArgs {
            fullscreen: false,
            ratio: None,
            window: None,
        };
        let mut s = saved.clone();
        none.apply(&mut s).unwrap();
        assert_eq!(
            s.ratio, None,
            "a saved ratio goes back to the monitor's own shape"
        );
        assert_eq!(s.window, saved.window, "no flag keeps the rest");
        let some = ScreenArgs {
            fullscreen: true,
            ratio: Some("native".into()),
            window: Some((1600, 1216)),
        };
        some.apply(&mut s).unwrap();
        assert!(s.fullscreen);
        assert_eq!(s.ratio, None);
        assert_eq!(s.window, Some((1600, 1216)));
        let bad = ScreenArgs {
            ratio: Some("5:4".into()),
            ..none
        };
        assert!(bad.apply(&mut s).is_err());
    }

    #[test]
    fn ratios_and_sizes_parse() {
        assert_eq!(parse_ratio("16:9"), Ok(Some((16, 9))));
        assert_eq!(parse_ratio("Native"), Ok(None));
        assert!(parse_ratio("5:4").is_err());
        assert_eq!(parse_size("1600x1216"), Ok((1600, 1216)));
        assert!(parse_size("10x10").is_err());
    }
}
