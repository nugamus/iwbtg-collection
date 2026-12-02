//! The in-run HUD: three columns, live leaderboard left, game centre, run info right
//! (docs/decisions/0006-product.md, In-game display; docs/ARCHITECTURE.md).
//!
//! `layout` decides where the game and the columns go; `screen.rs` puts the game camera there and
//! this module places the panels. Keys (no settings screen yet, #53): Shift+Tab hides and shows the
//! HUD, F7 toggles integer scale, Ctrl+`=` and Ctrl+`-` change the UI scale by 5%. Integer scale,
//! UI scale and which elements show (`[hud.show]`, `--hud-show`, `--hud-hide`) are saved in the
//! settings file; the HUD always starts shown.

pub mod layout;
pub mod leaderboard;
pub mod run_info;
pub mod session_panel;

pub use run_info::Paused;

use bevy::camera::visibility::RenderLayers;
use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;

use crate::settings::{self, HudShow};
use crate::shell::{self, AppScreen, InRun, RUN_ONLY};
use crate::ui::UiKitPlugin;
use crate::ui::backdrop::BackdropCamera;
use crate::ui::{notice, tokens};
use layout::{Density, Layout, Options, UI_SCALE_RANGE};

/// `input,stage_deaths`: HUD element names ([`HudShow::NAMES`]).
fn parse_elements(s: &str) -> Result<Elements, String> {
    s.split(',')
        .map(|n| n.trim().to_ascii_lowercase().replace('-', "_"))
        .filter(|n| !n.is_empty())
        .map(|n| {
            if HudShow::NAMES.contains(&n.as_str()) {
                Ok(n)
            } else {
                Err(format!(
                    "`{n}` is not a HUD element ({})",
                    HudShow::NAMES.join(", ")
                ))
            }
        })
        .collect::<Result<_, _>>()
        .map(Elements)
}

/// A list of HUD element names.
#[derive(Clone, Debug, PartialEq)]
pub struct Elements(pub Vec<String>);

/// `right,jump`: actions the input display draws as held (screenshot checks).
fn parse_actions(s: &str) -> Result<u32, String> {
    s.split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .try_fold(0, |bits, n| {
            iwbtg_sim::input::Action::from_name(n)
                .map(|a| bits | a.bit())
                .ok_or_else(|| format!("`{n}` is not an action"))
        })
}

fn parse_ui_scale(s: &str) -> Result<u32, String> {
    s.trim_end_matches('%')
        .parse()
        .ok()
        .filter(|p| UI_SCALE_RANGE.contains(p))
        .ok_or_else(|| "the UI scale is a percentage from 75 to 150".to_string())
}

/// The HUD's command-line flags. All but the preview flags are saved in the settings file.
#[derive(clap::Args, Debug, Default)]
pub struct HudArgs {
    /// Show these HUD elements (comma-separated): leaderboard, timer, deaths, stage,
    /// stage_deaths, input, mods.
    #[arg(long, value_name = "ELEMENTS", value_parser = parse_elements)]
    pub hud_show: Option<Elements>,
    /// Hide these HUD elements (the names of `--hud-show`).
    #[arg(long, value_name = "ELEMENTS", value_parser = parse_elements)]
    pub hud_hide: Option<Elements>,
    /// Screenshot checks: draw these actions as held in the input display (`right,jump`).
    #[arg(long, hide = true, value_name = "ACTIONS", value_parser = parse_actions)]
    pub hud_preview_held: Option<u32>,
    /// Screenshot checks: a sample leaderboard (local, pace, top, empty, frozen) with its time.
    #[arg(long, hide = true, value_name = "SAMPLE")]
    pub hud_preview_leaderboard: Option<leaderboard::Sample>,
    /// Screenshot checks: start with the HUD hidden, as Shift+Tab leaves it.
    #[arg(long, hide = true)]
    pub hud_preview_hidden: bool,
    /// Screenshot checks: raise this text in the sign box on the run's first tick, as a sign that
    /// has just spoken leaves it (`view/hud.rs`, #459).
    #[arg(long, hide = true, value_name = "TEXT")]
    pub hud_preview_sign: Option<String>,
    /// Scale the side panels (never the game), 75 to 150 percent (Ctrl+= and Ctrl+- step by 5).
    #[arg(long, value_name = "PERCENT", value_parser = parse_ui_scale)]
    pub ui_scale: Option<u32>,
    /// Scale the game by the largest whole step that fits instead of filling the room it has (F7).
    #[arg(long)]
    pub integer_scale: bool,
}

/// The HUD's place in the module list (main.rs): its flags and plugin.
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = HudArgs;

    fn prepare(args: &mut HudArgs, _startup: &crate::registration::Startup) -> Result<(), String> {
        configure(args);
        Ok(())
    }

    fn add(
        app: &mut bevy::prelude::App,
        _args: HudArgs,
        _startup: &crate::registration::Startup,
    ) {
        app.add_plugins(HudPlugin);
    }
}

/// Called by `main` after `settings::load`: puts the flags into the settings.
pub fn configure(args: &HudArgs) {
    settings::update(|s| {
        if let Some(p) = args.ui_scale {
            s.ui_scale = p;
        }
        s.integer_scale |= args.integer_scale;
        for (names, on) in [(&args.hud_show, true), (&args.hud_hide, false)] {
            for name in names.iter().flat_map(|e| &e.0) {
                if let Some(slot) = s.hud_show.get_mut(name) {
                    *slot = on;
                }
            }
        }
    });
    let _ = PREVIEW.set(run_info::Preview {
        held: args.hud_preview_held.unwrap_or(0),
        leaderboard: args.hud_preview_leaderboard,
    });
    let _ = START_HIDDEN.set(args.hud_preview_hidden);
    let _ = SIGN_PREVIEW.set(args.hud_preview_sign.clone());
}

/// The preview flags, set once by [`configure`].
static PREVIEW: std::sync::OnceLock<run_info::Preview> = std::sync::OnceLock::new();
/// `--hud-preview-hidden`, set once by [`configure`].
static START_HIDDEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
/// `--hud-preview-sign`, set once by [`configure`].
static SIGN_PREVIEW: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

/// The text a `--hud-preview-sign` check raises in the view's sign box on the run's first tick.
pub fn sign_preview() -> Option<&'static str> {
    SIGN_PREVIEW.get().and_then(|s| s.as_deref())
}

/// Which HUD elements show (`[hud.show]`).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Default)]
pub struct Shown(pub HudShow);

/// The player's HUD choices (read by `screen.rs` for the layout).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Default)]
pub struct HudOptions(pub Options);

/// Where everything went this frame (`screen.rs` writes it).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Default)]
pub struct HudLayout(pub Layout);

/// The results screen (#41) covers the HUD: while it shows, the columns and the game's shadow are
/// hidden and the UI scale is the results' to set.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Default)]
pub struct Suspended(pub bool);

/// The HUD's camera: draws only UI, over the game.
#[derive(Component)]
pub(crate) struct HudCamera;

/// A column of the HUD; `left` is the leaderboard's.
#[derive(Component)]
pub(crate) struct Column {
    left: bool,
}

/// The shadow around the game, drawn under it by the backdrop's camera.
#[derive(Component)]
struct GameShadow;

/// What the panels were built for, so they are rebuilt only when it changes: density, width,
/// run info's look and the leaderboard's runs (`Live::generation`).
#[derive(Component, PartialEq, Clone)]
struct Built(Density, u32, run_info::Look, u32);

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<UiKitPlugin>() {
            app.add_plugins(UiKitPlugin);
        }
        let s = settings::get();
        app.insert_resource(HudOptions(Options {
            shown: !START_HIDDEN.get().copied().unwrap_or(false),
            ui_scale: s.ui_scale as f32 / 100.0,
            integer: s.integer_scale,
        }))
        .insert_resource(Shown(s.hud_show))
        .insert_resource(PREVIEW.get().copied().unwrap_or_default())
        .init_resource::<HudLayout>()
        .init_resource::<Suspended>()
        .init_resource::<Paused>()
        .init_resource::<run_info::Look>()
        .init_resource::<run_info::RunInfo>()
        .init_resource::<run_info::StageDeaths>()
        .init_resource::<leaderboard::Live>()
        .add_systems(OnEnter(AppScreen::Run), spawn.in_set(InRun))
        .add_systems(
            Update,
            (
                keys,
                shadow,
                run_info::read,
                leaderboard::track,
                place.after(crate::screen::apply),
                run_info::show,
                session_panel::update,
                leaderboard::animate,
            )
                .chain()
                .in_set(InRun),
        );
        // Each run starts with the run's own state, not the last run's.
        shell::reset_on_enter::<Suspended>(app);
        shell::reset_on_enter::<Paused>(app);
        shell::reset_on_enter::<run_info::Look>(app);
        shell::reset_on_enter::<run_info::RunInfo>(app);
        shell::reset_on_enter::<run_info::StageDeaths>(app);
        shell::reset_on_enter::<leaderboard::Live>(app);
    }
}

fn spawn(mut commands: Commands) {
    let camera = commands
        .spawn((
            Camera2d,
            HudCamera,
            Camera {
                order: 10,
                clear_color: ClearColorConfig::None,
                ..default()
            },
            RenderLayers::none(),
            IsDefaultUiCamera,
            RUN_ONLY,
        ))
        .id();
    for left in [true, false] {
        commands.spawn((
            Node {
                position_type: PositionType::Absolute,
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                ..default()
            },
            Column { left },
            UiTargetCamera(camera),
            RUN_ONLY,
        ));
    }
}

/// Spawns the shadow around the game once the backdrop's camera is there. `Hud169`:
/// `box-shadow: 0 0 60px rgba(0,0,0,.6)`, drawn over the backdrop and under the game.
fn shadow(
    mut commands: Commands,
    backdrop: Query<Entity, With<BackdropCamera>>,
    shown: Query<(), With<GameShadow>>,
) {
    if !shown.is_empty() {
        return;
    }
    let Some(camera) = backdrop.iter().next() else {
        return;
    };
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            ..default()
        },
        BoxShadow::new(tokens::black(0.6), Val::ZERO, Val::ZERO, Val::ZERO, Val::Px(60.0)),
        GameShadow,
        UiTargetCamera(camera),
        RUN_ONLY,
        GlobalZIndex(10),
    ));
}

/// Shift+Tab, F7, Ctrl+= and Ctrl+-.
fn keys(keys: Res<ButtonInput<KeyCode>>, mut hud: ResMut<HudOptions>) {
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    if shift && keys.just_pressed(KeyCode::Tab) {
        hud.0.shown = !hud.0.shown;
    }
    if keys.just_pressed(KeyCode::F7) {
        hud.0.integer = !hud.0.integer;
        let on = hud.0.integer;
        settings::update(|s| s.integer_scale = on);
    }
    let step = if ctrl && keys.any_just_pressed([KeyCode::Equal, KeyCode::NumpadAdd]) {
        5
    } else if ctrl && keys.any_just_pressed([KeyCode::Minus, KeyCode::NumpadSubtract]) {
        -5
    } else {
        0
    };
    if step != 0 {
        let now = (hud.0.ui_scale * 100.0).round() as i32 + step;
        let p = now.clamp(*UI_SCALE_RANGE.start() as i32, *UI_SCALE_RANGE.end() as i32) as u32;
        hud.0.ui_scale = p as f32 / 100.0;
        settings::update(|s| s.ui_scale = p);
    }
}

type ColumnParts = (
    Entity,
    &'static Column,
    &'static mut Node,
    &'static mut Visibility,
    Option<&'static Built>,
);

/// Places the columns, the game's shadow and the notices' area from `HudLayout`, and rebuilds a panel when its
/// density or width changed.
#[allow(clippy::too_many_arguments, reason = "one pass over the columns")]
fn place(
    mut commands: Commands,
    hud: Res<HudOptions>,
    suspended: Res<Suspended>,
    layout: Res<HudLayout>,
    look: Res<run_info::Look>,
    live: Res<leaderboard::Live>,
    window: Single<&Window, With<bevy::window::PrimaryWindow>>,
    mut ui_scale: ResMut<UiScale>,
    mut columns: Query<ColumnParts, Without<GameShadow>>,
    mut shadow: Query<&mut Node, With<GameShadow>>,
    mut notices: ResMut<notice::Area>,
) {
    if suspended.0 {
        for (_, _, _, mut visibility, _) in &mut columns {
            if *visibility != Visibility::Hidden {
                *visibility = Visibility::Hidden;
            }
        }
        for mut node in &mut shadow {
            if node.display != Display::None {
                node.display = Display::None;
            }
        }
        return;
    }
    let l = layout.0;
    // UI px to physical px.
    let px = window.resolution.scale_factor() * l.content;
    if px <= 0.0 {
        return;
    }
    if (ui_scale.0 - l.content).abs() > 1e-4 {
        ui_scale.0 = l.content;
    }
    let set = |node: &mut Node, r: Rect| {
        let want = (
            Val::Px(r.min.x / px),
            Val::Px(r.min.y / px),
            Val::Px(r.width() / px),
            Val::Px(r.height() / px),
        );
        if (node.left, node.top, node.width, node.height) != want {
            (node.left, node.top, node.width, node.height) = want;
        }
    };
    for mut node in &mut shadow {
        if node.display != Display::Flex {
            node.display = Display::Flex;
        }
        set(&mut node, l.game);
    }
    // Notices go in the leaderboard's column, never over the game.
    let area = (l.left.width() > 0.0).then(|| Rect {
        min: l.left.min / px,
        max: l.left.max / px,
    });
    if notices.0 != area {
        notices.0 = area;
    }
    for (entity, column, mut node, mut visibility, built) in &mut columns {
        let shown = if hud.0.shown {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
        if *visibility != shown {
            *visibility = shown;
        }
        let r = if column.left { l.left } else { l.right };
        set(&mut node, r);
        if !hud.0.shown {
            continue;
        }
        // The artboards' proportions: the leaderboard takes 92% of its column and sits 7% from
        // the game; run info takes 84% and sits 9% from it. Small windows use the whole column.
        let col = r.width() / px;
        let small = l.density == Density::Small;
        let (width, gap) = match (column.left, small) {
            (true, true) => (col, 0.0),
            (true, false) => (col * 0.92, col * 0.07),
            (false, _) => (col * 0.84, col * 0.09),
        };
        let runs = if column.left { live.generation } else { 0 };
        let want = Built(l.density, width.round() as u32, look.clone(), runs);
        if built == Some(&want) {
            continue;
        }
        let mut e = commands.entity(entity);
        e.despawn_related::<Children>().insert(want);
        let margin = if column.left {
            UiRect::left(Val::Px(col - width - gap))
        } else {
            UiRect::left(Val::Px(gap))
        };
        let wrap = Node { margin, ..default() };
        if look.classic {
            // A Classic run: only the game and its art, and the session panel when it is on.
            // `ClassicRun.dc.html`: 22 px in and 206 px wide in the 249 px column.
            if column.left && look.show.session {
                let inset = Node {
                    margin: UiRect::left(Val::Px(col * 22.0 / 249.0)),
                    ..default()
                };
                e.with_child((inset, children![session_panel::build(col * 206.0 / 249.0)]));
            }
            continue;
        }
        if column.left {
            if look.show.leaderboard {
                e.with_child((wrap, children![leaderboard::build(width, l.density, &live)]));
            }
        } else {
            e.with_child((wrap, children![run_info::build(width, l.density, look.clone())]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A notice fits the narrowest leaderboard column outside a small window, so it stays off
    /// the game at 16:9 and 4:3 (#668). The column is at least `MIN_LEFT` UI px: the UI scale
    /// shrinks until it is.
    #[test]
    fn a_notice_fits_the_narrowest_leaderboard_column() {
        const { assert!(layout::MIN_LEFT - 2.0 * notice::MARGIN >= notice::MIN_WIDTH) };
    }

    fn press(app: &mut App, held: &[KeyCode], key: KeyCode) {
        {
            let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            input.reset_all();
            for k in held {
                input.press(*k);
            }
            input.press(key);
        }
        app.update();
        let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        input.release_all();
        input.clear();
    }

    #[test]
    fn shift_tab_toggles_the_hud_and_ctrl_steps_the_ui_scale_within_its_range() {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<HudOptions>()
            .add_systems(Update, keys);
        let hud = |app: &App| app.world().resource::<HudOptions>().0;
        press(&mut app, &[], KeyCode::Tab);
        assert!(hud(&app).shown, "Tab alone does nothing");
        press(&mut app, &[KeyCode::ShiftLeft], KeyCode::Tab);
        assert!(!hud(&app).shown);
        press(&mut app, &[KeyCode::ShiftRight], KeyCode::Tab);
        assert!(hud(&app).shown);
        press(&mut app, &[KeyCode::ControlLeft], KeyCode::Equal);
        assert!((hud(&app).ui_scale - 1.05).abs() < 1e-6);
        for _ in 0..20 {
            press(&mut app, &[KeyCode::ControlLeft], KeyCode::Minus);
        }
        assert!((hud(&app).ui_scale - 0.75).abs() < 1e-6, "stops at 75%");
        press(&mut app, &[], KeyCode::F7);
        assert!(hud(&app).integer);
    }

    #[test]
    fn element_and_action_lists_parse() {
        assert_eq!(
            parse_elements("input, Stage-Deaths"),
            Ok(Elements(vec!["input".to_string(), "stage_deaths".to_string()]))
        );
        assert!(parse_elements("splits").is_err());
        use iwbtg_sim::input::Action;
        assert_eq!(
            parse_actions("right,jump"),
            Ok(Action::Right.bit() | Action::Jump.bit())
        );
        assert!(parse_actions("fly").is_err());
    }

    #[test]
    fn the_ui_scale_flag_takes_75_to_150_percent() {
        assert_eq!(parse_ui_scale("125"), Ok(125));
        assert_eq!(parse_ui_scale("80%"), Ok(80));
        assert!(parse_ui_scale("200").is_err());
        assert!(parse_ui_scale("big").is_err());
    }

    /// Foundation rule 1 (#1691): the columns are built once for their density, width, look and
    /// board; hiding and showing the HUD, the results covering it and frames that change nothing
    /// keep every node. A new look (a run's mods) rebuilds the panel.
    #[test]
    fn the_columns_are_built_once() {
        use bevy::window::{PrimaryWindow, WindowResolution};
        // What `screen.rs` does: the layout follows the options (no columns while hidden).
        fn relayout(hud: Res<HudOptions>, mut layout: ResMut<HudLayout>) {
            let area = Rect::new(0.0, 0.0, 1920.0, 1080.0);
            let want = HudLayout(layout::compute(area, 1.0, Vec2::new(800.0, 608.0), hud.0));
            if *layout != want {
                *layout = want;
            }
        }
        let mut app = App::new();
        let options = HudOptions::default();
        let area = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        app.init_resource::<ButtonInput<KeyCode>>()
            .insert_resource(options)
            .init_resource::<Suspended>()
            .insert_resource(HudLayout(layout::compute(area, 1.0, Vec2::new(800.0, 608.0), options.0)))
            .init_resource::<run_info::Look>()
            .init_resource::<leaderboard::Live>()
            .init_resource::<UiScale>()
            .init_resource::<notice::Area>()
            .add_systems(Update, (keys, relayout, place).chain());
        app.world_mut().spawn((
            Window {
                resolution: WindowResolution::new(1920, 1080),
                ..default()
            },
            PrimaryWindow,
        ));
        for left in [true, false] {
            app.world_mut().spawn((Node::default(), Column { left }));
        }
        app.update();
        app.update();
        let built = crate::ui::latency::node_set(app.world_mut());
        assert!(built.len() > 20, "both panels are built");

        press(&mut app, &[KeyCode::ShiftLeft], KeyCode::Tab);
        assert!(!app.world().resource::<HudOptions>().0.shown);
        press(&mut app, &[KeyCode::ShiftLeft], KeyCode::Tab);
        app.world_mut().resource_mut::<Suspended>().0 = true;
        app.update();
        app.world_mut().resource_mut::<Suspended>().0 = false;
        app.update();
        assert_eq!(crate::ui::latency::node_set(app.world_mut()), built);

        app.world_mut().resource_mut::<run_info::Look>().unranked = true;
        app.update();
        assert_ne!(crate::ui::latency::node_set(app.world_mut()), built, "a new look");
    }
}
