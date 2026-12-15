//! The scenes the two lanes run (umbrella #1834, PR 2): one builder per headless scene, the
//! registry the manifest must agree with, and a test per scene that calls `finish()`. A
//! `visual_only` scene has no builder; `cargo xtask test shots` renders it and the manifest names
//! why it cannot be headless.

use std::path::{Path, PathBuf};

use bevy::prelude::*;
use bevy::ui_widgets::Button;

use crate::pause::{Menu, PauseArgs, PausePlugin};
use crate::registration::{ClientModule, Startup};
use crate::shell::{AppScreen, RunScreen};
use crate::ui::backdrop::{Backdrop, dim};

use super::{Scene, WINDOW, init};

/// The folder the client lists as its library: the test fixtures.
fn library() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// The scene's state from `ui-scenes.toml`: the data each builder applies.
fn state(id: &str) -> crate::scene_state::State {
    crate::scene_state::state(id).unwrap_or_else(|| panic!("{id} is not in ui-scenes.toml"))
}

/// One headless scene's registry entry: (id, test fn, builder).
pub(crate) type SceneEntry = (&'static str, &'static str, fn() -> Scene);

/// Every headless scene: the ids and test names are the manifest's.
pub(crate) fn registry() -> Vec<SceneEntry> {
    vec![
        ("shell.menu", "testkit::scenes::shell_menu", build_shell_menu),
        (
            "browse.catalog",
            "testkit::scenes::browse_catalog",
            build_browse_catalog,
        ),
        (
            "select.time-attack",
            "testkit::scenes::select_time_attack",
            build_select_time_attack,
        ),
        (
            "select.ranked",
            "testkit::scenes::select_ranked",
            build_select_ranked,
        ),
        (
            "settings.overlay",
            "testkit::scenes::settings_overlay",
            build_settings_overlay,
        ),
        (
            "settings.about",
            "testkit::scenes::settings_about",
            build_settings_about,
        ),
        (
            "settings.scrolled",
            "testkit::scenes::settings_scrolled",
            build_settings_scrolled,
        ),
        (
            "select.tooltip",
            "testkit::scenes::select_tooltip",
            build_select_tooltip,
        ),
        (
            "settings.room-check",
            "testkit::scenes::settings_room_check",
            build_settings_room_check,
        ),
        (
            "room-check.dock",
            "testkit::scenes::room_check_dock",
            build_room_check_dock,
        ),
        ("results.pb", "testkit::scenes::results_pb", build_results_pb),
        (
            "results.not-clear",
            "testkit::scenes::results_not_clear",
            build_results_not_clear,
        ),
        (
            "pause.continue",
            "testkit::scenes::pause_continue",
            build_pause_continue,
        ),
        (
            "loading.card",
            "testkit::scenes::loading_card",
            build_loading_card,
        ),
        ("ui.gallery", "testkit::scenes::ui_gallery", build_ui_gallery),
        ("ui.route", "testkit::scenes::ui_route", build_ui_route),
        ("hud.run", "testkit::scenes::hud_run", build_hud_run),
        ("hud.ghost", "testkit::scenes::hud_ghost", build_hud_ghost),
        (
            "card.preview",
            "testkit::scenes::card_preview",
            build_card_preview,
        ),
        (
            "profile.overlay",
            "testkit::scenes::profile_overlay",
            build_profile_overlay,
        ),
        (
            "script-error.page",
            "testkit::scenes::script_error_page",
            build_script_error,
        ),
        (
            "report.dialog",
            "testkit::scenes::report_dialog",
            build_report_dialog,
        ),
        (
            "settings.calibrate",
            "testkit::scenes::settings_calibrate",
            build_settings_calibrate,
        ),
        (
            "select.practice",
            "testkit::scenes::select_practice",
            build_select_practice,
        ),
        (
            "select.classic",
            "testkit::scenes::select_classic",
            build_select_classic,
        ),
        (
            "settings.hud-editor",
            "testkit::scenes::settings_hud_editor",
            build_settings_hud_editor,
        ),
        (
            "select.mod-select",
            "testkit::scenes::select_mod_select",
            build_select_mod_select,
        ),
        (
            "updater.dialog",
            "testkit::scenes::updater_dialog",
            build_updater_dialog,
        ),
        (
            "updater.settings",
            "testkit::scenes::updater_settings",
            build_updater_settings,
        ),
        (
            "session.finished",
            "testkit::scenes::session_finished",
            build_session_finished,
        ),
        (
            "notice.storage",
            "testkit::scenes::notice_storage",
            build_notice_storage,
        ),
        (
            "notice.over-pause",
            "testkit::scenes::notice_over_pause",
            build_notice_over_pause,
        ),
        (
            "overlay.debug",
            "testkit::scenes::overlay_debug",
            build_overlay_debug,
        ),
        (
            "viewer.preview",
            "testkit::scenes::viewer_preview",
            build_viewer_preview,
        ),
    ]
}

/// The main menu (`shell.menu`): the real menu over an empty library, with the settings overlay
/// its Settings button opens.
pub(crate) fn build_shell_menu() -> Scene {
    shell_menu(Default::default())
}

/// Browse, the catalog (`browse.catalog`): the fixture's six games and one removal.
pub(crate) fn build_browse_catalog() -> Scene {
    init();
    let mut scene = Scene::empty(WINDOW);
    scene.id = "browse.catalog";
    scene.min_nodes = 60;
    scene.app.add_plugins((
        crate::shell::ShellPlugin {
            library: Some(library()),
            trace_mode: false,
            start: AppScreen::Browse,
            exit_after_run: false,
        },
        crate::catalog::CatalogPlugin {
            url: None,
            preview: true,
        },
        crate::shell::browse::BrowsePlugin,
    ));
    scene
}

/// The menu scene with its settings overlay, opened at `settings` (closed when `None`).
fn shell_menu(settings: crate::settings_screen::SettingsScreenArgs) -> Scene {
    init();
    let state = state("shell.menu");
    let mut scene = Scene::empty(WINDOW);
    scene.id = "shell.menu";
    scene.min_nodes = 20;
    // The player's collections would make a capture depend on this machine; the screen inserts an
    // empty set when none is there (its own tests do the same).
    scene
        .app
        .world_mut()
        .insert_resource(crate::shell::select::collections::Collections::default());
    // Game select is reachable from the menu, so the scene has it to leave from and come back to.
    scene.app.add_plugins((
        crate::shell::ShellPlugin {
            library: Some(library()),
            trace_mode: false,
            start: AppScreen::Menu,
            exit_after_run: false,
        },
        crate::shell::select::SelectPlugin(Some(library()), false, false, false),
        crate::shell::menu::MenuPlugin { preview: state.menu },
    ));
    crate::settings_screen::Registration::add(&mut scene.app, settings, &Startup::default());
    scene
}

/// Game select, Time Attack (`select.time-attack`), over the real library worker.
pub(crate) fn build_select_time_attack() -> Scene {
    init();
    let mut scene = Scene::empty(WINDOW);
    scene.id = "select.time-attack";
    scene.min_nodes = 200;
    // The player's own collections would make a capture depend on this machine; the screen
    // inserts an empty set when none is there (its own tests do the same).
    scene
        .app
        .world_mut()
        .insert_resource(crate::shell::select::collections::Collections::default());
    scene.app.add_plugins((
        crate::shell::ShellPlugin {
            library: Some(library()),
            trace_mode: false,
            start: AppScreen::Select,
            exit_after_run: false,
        },
        crate::shell::select::SelectPlugin(Some(library()), false, false, false),
    ));
    scene
}

/// Game select on the maps fixture's first map with sample stats (`select.ranked`): deaths per
/// stage in the strip and five of your runs on the board, the fastest your PB.
pub(crate) fn build_select_ranked() -> Scene {
    let mut scene = build_select_time_attack();
    scene.id = "select.ranked";
    if !state("select.ranked").ranked_sample {
        return scene;
    }
    let mut stats = crate::stats::Stats::open(None);
    let map = stats.book.map_mut("demo_maps/medium", "demo_maps", 50);
    map.deaths = 1_284;
    map.clears = 5;
    map.play_seconds = 7.5 * 3600.0;
    map.segment_deaths = vec![1_002, 282];
    let board = map.boards.entry(crate::stats::board_key(true, "NM")).or_default();
    for (i, (ticks, deaths)) in [
        (118_000u64, 212u32),
        (121_500, 260),
        (127_250, 301),
        (133_900, 288),
        (140_100, 223),
    ]
    .into_iter()
    .enumerate()
    {
        board.add(crate::stats::Run {
            ticks,
            deaths,
            splits: vec![ticks * 2 / 3, ticks],
            segment_deaths: vec![deaths * 3 / 4, deaths / 4],
            finished_at: 1_762_000_000 - i as u64 * 86_400 * 3,
            replay: None,
            death_log: Default::default(),
        });
    }
    scene.app.world_mut().insert_resource(stats);
    // Pick the maps fixture once the library is read.
    scene.app.add_systems(
        Update,
        |lib: Option<Res<crate::shell::select::library::Library>>,
         mut sel: ResMut<crate::shell::select::list::Selection>,
         mut done: Local<bool>| {
            if *done {
                return;
            }
            if let Some(game) = lib.and_then(|l| l.games.iter().position(|g| g.id == "demo_maps")) {
                *sel = crate::shell::select::list::Selection { game, map: 0 };
                *done = true;
            }
        },
    );
    scene
}

/// The settings overlay (`settings.overlay`) over the real main menu host.
pub(crate) fn build_settings_overlay() -> Scene {
    let args = crate::settings_screen::SettingsScreenArgs {
        settings_preview: state("settings.overlay").settings,
        ..default()
    };
    let mut scene = shell_menu(args);
    scene.id = "settings.overlay";
    scene.min_nodes = 200;
    scene
}

/// The settings list scrolled down by its scrollbar's thumb (`settings.scrolled`, #2085): the
/// thumb shows, held, a third of the way down.
pub(crate) fn build_settings_scrolled() -> Scene {
    let args = crate::settings_screen::SettingsScreenArgs {
        settings_preview: state("settings.scrolled").settings,
        ..default()
    };
    let mut scene = shell_menu(args);
    scene.id = "settings.scrolled";
    scene.min_nodes = 200;
    scene.app.add_systems(
        Update,
        |mut areas: Query<(&mut crate::ui::scrollbar::Scrollbar, &mut ScrollPosition)>| {
            for (mut bar, mut pos) in &mut areas {
                bar.dragged = true;
                if (pos.y - 600.0).abs() > 0.5 {
                    pos.y = 600.0;
                }
            }
        },
    );
    scene
}

/// Game select with the pointer resting on the toolbar's gear (`select.tooltip`, #2085): its
/// tooltip names it.
pub(crate) fn build_select_tooltip() -> Scene {
    let mut scene = build_select_time_attack();
    scene.id = "select.tooltip";
    // Frames long enough that the rest passes the tooltip's delay while the scene settles.
    scene
        .app
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_millis(300),
        ));
    scene.app.add_systems(
        PreUpdate,
        (|buttons: Query<(
            Entity,
            &crate::ui::toolbar::ToolbarButton,
            &bevy::picking::hover::Hovered,
        )>,
          mut commands: Commands| {
            for (e, b, h) in &buttons {
                let want = *b == crate::ui::toolbar::ToolbarButton::Settings;
                if h.0 != want {
                    commands.entity(e).insert(bevy::picking::hover::Hovered(want));
                }
            }
        })
        .after(bevy::picking::PickingSystems::Last),
    );
    scene
}

/// The first-launch notice over the menu (`settings.about`, m5 B2, #73).
pub(crate) fn build_settings_about() -> Scene {
    let args = crate::settings_screen::SettingsScreenArgs {
        about_preview: state("settings.about").about,
        ..default()
    };
    let mut scene = shell_menu(args);
    scene.id = "settings.about";
    scene.min_nodes = 30;
    scene
}

/// The owner's room check board over the menu (`settings.room-check`, developer mode): the
/// client's test packages as the games.
pub(crate) fn build_settings_room_check() -> Scene {
    let mut scene = shell_menu(crate::settings_screen::SettingsScreenArgs::default());
    scene.id = "settings.room-check";
    scene.min_nodes = 40;
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    crate::room_check::add_to(&mut scene.app, Some(fixtures));
    scene
        .app
        .add_systems(Update, |mut done: Local<bool>, mut commands: Commands| {
            if !*done {
                *done = true;
                commands.queue(crate::room_check::open);
            }
        });
    scene
}

/// A room check in a run (`room-check.dock`): the dock beside the game, one room rated wrong
/// with a note, one right, the cursor's line empty.
pub(crate) fn build_room_check_dock() -> Scene {
    let mut scene = hud_scene("room-check.dock", 30);
    scene.expect_run_screen = Some(RunScreen::Playing);
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    crate::room_check::add_to(&mut scene.app, Some(fixtures.clone()));
    crate::room_check::preview_session(scene.app.world_mut(), &fixtures.join("clear.pkg"));
    enter_run(&mut scene, RunScreen::Playing);
    scene
}

/// The UI gallery (`ui.gallery`) on a headless window.
pub(crate) fn build_ui_gallery() -> Scene {
    init();
    let mut scene = Scene::empty(WINDOW);
    scene.id = "ui.gallery";
    scene.min_nodes = 200;
    crate::ui::gallery::add(&mut scene.app, false, false);
    scene
}

/// The route line at every length and reading (`ui.route`, m5 E7 #1656), on a headless window.
pub(crate) fn build_ui_route() -> Scene {
    init();
    let mut scene = Scene::empty(WINDOW);
    scene.id = "ui.route";
    scene.min_nodes = 20;
    crate::ui::gallery::add(&mut scene.app, false, state("ui.route").route);
    scene
}

/// A scene with the `clear.pkg` run loaded but not entered; the caller adds the screen's plugins
/// and then calls [`enter_run`].
fn run_scene(id: &'static str, min_nodes: usize) -> Scene {
    run_scene_in(id, min_nodes, false)
}

/// [`run_scene`] in a ranked (Time Attack) or Classic run.
fn run_scene_in(id: &'static str, min_nodes: usize, ranked: bool) -> Scene {
    init();
    let mut scene = Scene::empty(WINDOW);
    scene.id = id;
    scene.min_nodes = min_nodes;
    scene.app.add_sub_state::<RunScreen>();
    crate::view::insert_test_run_config_in(scene.app.world_mut(), ranked);
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clear.pkg");
    crate::shell::load(scene.app.world_mut(), &package, false).expect("the clear.pkg fixture opens");
    scene.app.world_mut().insert_resource(Backdrop {
        dim: dim::GAMEPLAY,
        ..default()
    });
    scene
}

/// Enters the run, then the screen: `OnEnter(AppScreen::Run)` runs the screen plugins' run
/// resources, and the next frame opens `screen`.
fn enter_run(scene: &mut Scene, screen: RunScreen) {
    scene
        .app
        .world_mut()
        .resource_mut::<NextState<AppScreen>>()
        .set(AppScreen::Run);
    scene.update();
    scene
        .app
        .world_mut()
        .resource_mut::<NextState<RunScreen>>()
        .set(screen);
    scene.update();
}

/// The pause menu on Continue (`pause.continue`), over a Classic run.
pub(crate) fn build_pause_continue() -> Scene {
    let mut scene = run_scene("pause.continue", 80);
    scene.expect_run_screen = Some(RunScreen::Paused);
    scene.expect_dim = Some(dim::GAMEPLAY);
    scene.app.add_plugins(PausePlugin {
        args: PauseArgs::default(),
    });
    // Options opens the settings overlay over the page, as in the client.
    crate::settings_screen::Registration::add(&mut scene.app, Default::default(), &Startup::default());
    scene
        .app
        .world_mut()
        .resource_mut::<NextState<AppScreen>>()
        .set(AppScreen::Run);
    scene.update();
    {
        let mut menu = scene.app.world_mut().resource_mut::<Menu>();
        menu.classic = true;
        menu.selected = state("pause.continue").pause.unwrap_or_default();
    }
    scene
        .app
        .world_mut()
        .resource_mut::<NextState<RunScreen>>()
        .set(RunScreen::Paused);
    scene.update();
    scene
}

/// The layer stack of #1929: a paused Classic run under the settings overlay with its value menu
/// (the resolution list) open. Not a shot scene: the player cannot open Settings inside a run;
/// the test presses Escape three times to prove each press closes one layer.
pub(crate) fn build_layers_escape() -> Scene {
    let mut scene = run_scene("layers.escape", 80);
    scene.app.add_plugins(PausePlugin {
        args: PauseArgs::default(),
    });
    crate::settings_screen::Registration::add(
        &mut scene.app,
        crate::settings_screen::SettingsScreenArgs::default(),
        &Startup::default(),
    );
    // The settings overlay draws on the default UI camera; a run has one only with the HUD.
    scene
        .app
        .world_mut()
        .spawn((Camera2d, bevy::ui::IsDefaultUiCamera));
    scene
        .app
        .world_mut()
        .resource_mut::<NextState<AppScreen>>()
        .set(AppScreen::Run);
    scene.update();
    {
        let mut menu = scene.app.world_mut().resource_mut::<Menu>();
        menu.classic = true;
        menu.selected = crate::pause::Item::Continue;
    }
    scene
        .app
        .world_mut()
        .resource_mut::<NextState<RunScreen>>()
        .set(RunScreen::Paused);
    scene.update();
    scene
        .app
        .world_mut()
        .resource_mut::<crate::settings_screen::Overlay>()
        .show();
    scene.update();
    scene
}

/// The loading card (`loading.card`) of the `clear.pkg` run.
pub(crate) fn build_loading_card() -> Scene {
    let mut scene = run_scene("loading.card", 40);
    scene.expect_run_screen = Some(RunScreen::Loading);
    scene.app.add_plugins(crate::loading::LoadingPlugin {
        args: crate::loading::LoadingArgs {
            loading_preview: state("loading.card").loading,
        },
        skip: false,
    });
    enter_run(&mut scene, RunScreen::Loading);
    scene
}

/// The results page on a personal best (`results.pb`) with the artboards' sample run.
pub(crate) fn build_results_pb() -> Scene {
    let mut scene = run_scene("results.pb", 100);
    scene.expect_run_screen = Some(RunScreen::Results);
    scene
        .app
        .add_plugins(crate::results::ResultsPlugin(crate::results::ResultsArgs {
            results_preview: state("results.pb").results,
            ..default()
        }));
    enter_run(&mut scene, RunScreen::Playing);
    scene
}

/// The results page on a run that reached `end` with required content missing
/// (`results.not-clear`, #1938).
pub(crate) fn build_results_not_clear() -> Scene {
    let mut scene = run_scene("results.not-clear", 100);
    scene.expect_run_screen = Some(RunScreen::Results);
    scene
        .app
        .add_plugins(crate::results::ResultsPlugin(crate::results::ResultsArgs {
            results_preview: state("results.not-clear").results,
            ..default()
        }));
    enter_run(&mut scene, RunScreen::Playing);
    scene
}

/// A live run's app up to (not including) entering it: the screen plugin's layout, the game
/// camera and the HUD's columns and camera, all headless (#1850). The caller adds any screen that
/// must start its run resources on entering the run, then calls [`enter_run`].
fn hud_scene(id: &'static str, min_nodes: usize) -> Scene {
    hud_scene_in(id, min_nodes, false)
}

/// [`hud_scene`] in a ranked (Time Attack) or Classic run.
fn hud_scene_in(id: &'static str, min_nodes: usize, ranked: bool) -> Scene {
    let mut scene = run_scene_in(id, min_nodes, ranked);
    scene.expect_dim = Some(dim::GAMEPLAY);
    // `screen::apply` sizes the game from the view the view plugin normally publishes, and puts
    // the game camera on that rectangle. `ArtPlugin` and the view plugin normally publish the
    // key art's files and the room size on entering a run; here they are set directly.
    let files = scene
        .app
        .world()
        .resource::<crate::shell::LoadedPackage>()
        .pkg
        .files
        .clone();
    let world = scene.app.world_mut();
    world.insert_resource(crate::art::ArtFiles(files));
    world.insert_resource(crate::view::RoomSize(Vec2::new(640.0, 480.0)));
    world.insert_resource(crate::view::ViewRect {
        x: 0.0,
        y: 0.0,
        w: 640.0,
        h: 480.0,
        angle: 0.0,
    });
    scene.app.world_mut().spawn((Camera2d, crate::view::GameCamera));
    scene
        .app
        .add_plugins((crate::screen::ScreenPlugin, crate::hud::HudPlugin));
    // The `clear.pkg` run is Classic, which draws only the game and the session panel; the
    // manifest's `hud = "session"` turns that panel on (the default is off).
    scene
        .app
        .world_mut()
        .resource_mut::<crate::hud::Shown>()
        .0
        .session = state(id).hud.as_deref() == Some("session");
    scene
}

/// The HUD over a live run (`hud.run`).
pub(crate) fn build_hud_run() -> Scene {
    let mut scene = hud_scene("hud.run", 15);
    scene.expect_run_screen = Some(RunScreen::Playing);
    enter_run(&mut scene, RunScreen::Playing);
    scene
}

/// The ghost card and the in-room ghost over a live ranked run (`hud.ghost`, #64). The preview
/// replay is built from the loaded package (no player data); the live run then clears the same
/// warp so both have entered `goal` and the card has a signed gap.
pub(crate) fn build_hud_ghost() -> Scene {
    let mut scene = hud_scene_in("hud.ghost", 20, true);
    scene.expect_run_screen = Some(RunScreen::Playing);
    // Land the card's slide at once, so the golden is not a mid-animation frame.
    scene.app.insert_resource(crate::ui::motion::ReducedMotion(true));
    scene.app.add_plugins(crate::ghost::GhostPlugin { preview: true });
    crate::ghost::preview_for_tests(scene.app.world_mut());
    // Enter the run while `RunScreen` is still Loading, so no fixed tick moves the live run
    // while the preview replay is built: both start the warp at tick 0 and the live enters the
    // goal room first.
    scene
        .app
        .world_mut()
        .resource_mut::<NextState<AppScreen>>()
        .set(AppScreen::Run);
    scene.update();
    crate::ghost::drive_live_into_warp(scene.app.world_mut());
    crate::ghost::advance_for_test(scene.app.world_mut());
    scene
        .app
        .world_mut()
        .resource_mut::<NextState<RunScreen>>()
        .set(RunScreen::Playing);
    scene.update();
    // The first frame builds the card from the new state, the second lays it out.
    scene.update();
    scene
}

/// A notice posted while the pause menu is open (`notice.over-pause`, #1843): the notice draws
/// over the page, on a camera above the HUD's and the page's.
pub(crate) fn build_notice_over_pause() -> Scene {
    let mut scene = hud_scene("notice.over-pause", 100);
    scene.expect_run_screen = Some(RunScreen::Paused);
    scene.app.add_plugins(PausePlugin {
        args: PauseArgs::default(),
    });
    crate::ui::notice::preview(
        &mut scene.app,
        crate::ui::notice::Kind::Storage,
        "could not update the save file: Access is denied. (os error 5)",
    );
    enter_run(&mut scene, RunScreen::Playing);
    // The run is Classic; open the page directly, as `--pause-preview` does.
    scene.app.world_mut().resource_mut::<Menu>().classic = true;
    scene
        .app
        .world_mut()
        .resource_mut::<NextState<RunScreen>>()
        .set(RunScreen::Paused);
    scene.update();
    scene
}

/// The player card alone on the backdrop (`card.preview`), the artboard's sample (#148).
pub(crate) fn build_card_preview() -> Scene {
    init();
    let mut scene = Scene::empty(WINDOW);
    scene.id = "card.preview";
    scene.min_nodes = 15;
    scene.expect_dim = Some(dim::SELECT);
    crate::card::preview::add(
        &mut scene.app,
        state("card.preview").card.unwrap_or(crate::card::Variant::Footer),
        crate::card::preview::sample(),
    );
    scene
}

/// The profile overlay (`profile.overlay`, m5 C16, #60) over the real main menu host, on the
/// artboard's sample data so the picture is the same on every machine.
pub(crate) fn build_profile_overlay() -> Scene {
    let mut scene = shell_menu(Default::default());
    scene.id = "profile.overlay";
    scene.min_nodes = 120;
    crate::profile::Registration::add(
        &mut scene.app,
        crate::profile::ProfileArgs {
            profile_preview: state("profile.overlay").profile,
        },
        &Startup::default(),
    );
    scene
}

/// The script error page (`script-error.page`) with the fixture's sample error (#101).
pub(crate) fn build_script_error() -> Scene {
    let mut scene = run_scene("script-error.page", 20);
    scene.expect_run_screen = Some(RunScreen::Error);
    scene.expect_dim = Some(dim::LOADING);
    scene.app.add_plugins(crate::script_error::ScriptErrorPlugin(
        crate::script_error::ScriptErrorArgs {
            script_error_preview: state("script-error.page").script_error,
        },
    ));
    enter_run(&mut scene, RunScreen::Playing);
    scene
}

/// The report confirmation over the script error card (`report.dialog`, #197).
pub(crate) fn build_report_dialog() -> Scene {
    let mut scene = run_scene("report.dialog", 20);
    scene.expect_run_screen = Some(RunScreen::Error);
    scene.expect_dim = Some(dim::LOADING);
    scene.app.add_plugins(crate::script_error::ScriptErrorPlugin(
        crate::script_error::ScriptErrorArgs {
            script_error_preview: state("report.dialog").script_error,
        },
    ));
    let preview = state("report.dialog").report;
    crate::report::Registration::add(
        &mut scene.app,
        crate::report::ReportArgs {
            report_preview: preview,
        },
        &Startup::default(),
    );
    enter_run(&mut scene, RunScreen::Playing);
    scene
}

/// The settings overlay's gamepad calibration sheet (`settings.calibrate`).
pub(crate) fn build_settings_calibrate() -> Scene {
    let args = crate::settings_screen::SettingsScreenArgs {
        calibrate_preview: state("settings.calibrate").calibrate,
        ..default()
    };
    let mut scene = shell_menu(args);
    scene.id = "settings.calibrate";
    scene.min_nodes = 80;
    scene
}

/// Game select with the practice sheet open (`select.practice`, #1850).
pub(crate) fn build_select_practice() -> Scene {
    select_scene("select.practice")
}

/// Game select with the mod select sheet open (`select.mod-select`).
pub(crate) fn build_select_mod_select() -> Scene {
    select_scene("select.mod-select")
}

/// Game select in Classic (`select.classic`): one entry per game, its Classic numbers, Play.
pub(crate) fn build_select_classic() -> Scene {
    let mut scene = select_scene("select.classic");
    scene
        .app
        .world_mut()
        .insert_resource(crate::ui::mode::Mode::Classic);
    scene
}

/// The HUD editor over the settings (`settings.hud-editor`): a run's columns around the options.
pub(crate) fn build_settings_hud_editor() -> Scene {
    let mut scene = build_settings_overlay();
    scene.id = "settings.hud-editor";
    if state("settings.hud-editor").hud_editor {
        scene
            .app
            .world_mut()
            .resource_mut::<crate::settings_screen::hud_editor::Editor>()
            .open();
    }
    scene
}

fn select_scene(id: &'static str) -> Scene {
    let state = state(id);
    init();
    let mut scene = Scene::empty(WINDOW);
    scene.id = id;
    scene.min_nodes = 200;
    scene
        .app
        .world_mut()
        .insert_resource(crate::shell::select::collections::Collections::default());
    scene.app.add_plugins((
        crate::shell::ShellPlugin {
            library: Some(library()),
            trace_mode: false,
            start: AppScreen::Select,
            exit_after_run: false,
        },
        crate::shell::select::SelectPlugin(Some(library()), state.mod_select, state.practice, false),
    ));
    scene
}

/// The updater's "update ready" dialog over the main menu (`updater.dialog`, #1606).
pub(crate) fn build_updater_dialog() -> Scene {
    let mut scene = build_shell_menu();
    scene.id = "updater.dialog";
    scene.min_nodes = 40;
    // `false`: the "update ready" notice is process-wide and its timer bar would keep another
    // scene from settling (the dialog is the surface here).
    crate::updater::add(
        &mut scene.app,
        crate::updater::UpdaterArgs {
            update_preview: state("updater.dialog").updater,
            ..default()
        },
        false,
    );
    scene
}

/// The Settings → Updates rows (`updater.settings`, #1675) in the settings overlay.
pub(crate) fn build_updater_settings() -> Scene {
    let mut scene = build_settings_overlay();
    scene.id = "updater.settings";
    scene.min_nodes = 200;
    crate::updater::add(
        &mut scene.app,
        crate::updater::UpdaterArgs {
            updates_preview: state("updater.settings").updates,
            ..default()
        },
        false,
    );
    scene
}

/// The Classic session summary after the ending (`session.finished`, #1624). The sim runs on
/// the fixed clock in a real run; here it is stepped to the preview's tick directly.
pub(crate) fn build_session_finished() -> Scene {
    let mut scene = run_scene("session.finished", 30);
    scene.expect_run_screen = Some(RunScreen::Session);
    scene.expect_dim = Some(dim::RESULTS);
    scene.app.add_plugins(crate::session::SessionPlugin {
        args: crate::session::SessionArgs {
            session_preview: state("session.finished").session,
        },
    });
    enter_run(&mut scene, RunScreen::Playing);
    {
        let mut game = scene.app.world_mut().non_send_mut::<crate::view::Game>();
        for _ in 0..25 {
            game.sim.step(iwbtg_sim::input::InputFrame::EMPTY);
        }
    }
    scene.frames(5);
    scene
}

/// The replay viewer at 50% (`viewer.preview`, #1853): a preview replay recorded into a
/// temporary store, so no player data is read or written.
pub(crate) fn build_viewer_preview() -> Scene {
    let mut scene = run_scene("viewer.preview", 10);
    {
        let world = scene.app.world_mut();
        world.insert_resource(crate::audio::Queue::new(0));
        world.insert_resource(crate::audio::Shake::default());
    }
    scene
        .app
        .add_plugins(crate::viewer::ViewerPlugin { preview: None });
    enter_run(&mut scene, RunScreen::Playing);
    crate::viewer::preview_for_tests(scene.app.world_mut());
    scene.frames(5);
    scene
}

/// A storage notice under the toolbar's bell (`notice.storage`, m5 D2).
pub(crate) fn build_notice_storage() -> Scene {
    let mut scene = build_shell_menu();
    scene.id = "notice.storage";
    scene.min_nodes = 30;
    crate::ui::notice::preview(
        &mut scene.app,
        crate::ui::notice::Kind::Storage,
        "could not update the save file: Access is denied. (os error 5)",
    );
    scene
}

/// The F3 debug overlay over a run (`overlay.debug`).
pub(crate) fn build_overlay_debug() -> Scene {
    let mut scene = run_scene("overlay.debug", 4);
    scene.expect_run_screen = Some(RunScreen::Playing);
    {
        let world = scene.app.world_mut();
        world.insert_resource(crate::hud::HudOptions::default());
        world.insert_resource(crate::view::Stats {
            window_start: std::time::Instant::now(),
            ticks: 0,
            frames: 0,
            ticks_per_second: 0.0,
            frames_per_second: 0.0,
        });
        world.insert_resource(crate::input::Collector::new(crate::bindings::Bindings::default()));
    }
    scene.app.add_plugins(crate::overlay::OverlayPlugin {
        args: crate::overlay::OverlayArgs {
            overlay: state("overlay.debug").overlay,
        },
        developer: Default::default(),
    });
    enter_run(&mut scene, RunScreen::Playing);
    scene
}

/// Applies the manifest's declared overlaps for this scene (the one source of truth).
pub(super) fn checked(mut scene: Scene) -> Scene {
    let text = include_str!("../../ui-scenes.toml");
    if let Ok(doc) = text.parse::<toml::Table>()
        && let Some(scenes) = doc.get("scenes").and_then(|v| v.as_array())
    {
        for entry in scenes {
            if entry.get("id").and_then(|v| v.as_str()) != Some(scene.id) {
                continue;
            }
            if let Some(allow) = entry
                .get("allow")
                .and_then(|v| v.get("overlap"))
                .and_then(|v| v.as_array())
            {
                for pair in allow {
                    let Some(parts) = pair.as_array() else {
                        continue;
                    };
                    scene.allow.overlap.push((
                        parts.first().and_then(|v| v.as_str()).unwrap_or("").to_owned(),
                        parts.get(1).and_then(|v| v.as_str()).unwrap_or("").to_owned(),
                        parts.get(2).and_then(|v| v.as_str()).unwrap_or("").to_owned(),
                    ));
                }
            }
            break;
        }
    }
    scene
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Kind;
    use std::collections::BTreeSet;

    /// Every headless scene opens the real screen and passes every audit.
    #[test]
    fn shell_menu() {
        checked(build_shell_menu()).finish();
    }

    /// Browse opens on the fixture: the search field has the focus, six cards and the detail
    /// panel exist, and moving the focus to another card moves no card (UI foundation, #1681).
    #[test]
    fn browse_catalog() {
        use crate::shell::browse::{BrowseState, Card, DetailPanel};
        use crate::ui::widgets::SearchField;
        use bevy::input_focus::InputFocus;
        use bevy::ui::UiGlobalTransform;

        fn card_bounds(world: &mut World) -> Vec<(usize, Rect)> {
            let mut query = world.query::<(&Card, &ComputedNode, &UiGlobalTransform)>();
            let mut rows: Vec<(usize, Rect)> = query
                .iter(world)
                .map(|(card, node, transform)| {
                    let (scale, _, centre) = transform.to_scale_angle_translation();
                    (card.0, Rect::from_center_size(centre, node.size() * scale.abs()))
                })
                .collect();
            rows.sort_by_key(|(index, _)| *index);
            rows
        }

        let mut scene = checked(build_browse_catalog());
        scene.settle();
        let world = scene.app.world_mut();
        assert_eq!(
            world.resource::<State<AppScreen>>().get(),
            &AppScreen::Browse,
            "the scene is Browse"
        );
        let field = {
            let mut query = world.query_filtered::<Entity, With<SearchField>>();
            query.single(world).expect("the search field")
        };
        assert_eq!(
            world.resource::<InputFocus>().get(),
            Some(field),
            "search comes first and has the focus"
        );
        let cards = {
            let mut query = world.query::<&Card>();
            query.iter(world).count()
        };
        assert_eq!(cards, 6, "six cards");
        let detail = {
            let mut query = world.query_filtered::<Entity, With<DetailPanel>>();
            query.iter(world).next().is_some()
        };
        assert!(detail, "the focused game's details on the right");
        let before = card_bounds(world);
        assert_eq!(before.len(), 6);
        world.resource_mut::<BrowseState>().focused = 1;
        scene.frames(4);
        let after = card_bounds(scene.app.world_mut());
        assert_eq!(before, after, "moving the focus moves no card");
        // Every window size the page is drawn for passes every audit.
        for size in [
            UVec2::new(1920, 1080),
            UVec2::new(1440, 1080),
            UVec2::new(1280, 1024),
            UVec2::new(1024, 768),
            UVec2::new(960, 540),
            UVec2::new(2560, 1080),
            UVec2::new(800, 1000),
        ] {
            scene.resize(size);
            scene.settle();
            let snapshot = scene.snapshot();
            let failures: Vec<String> = scene
                .audit(&snapshot)
                .iter()
                .map(|f| format!("{}: {} :: {}", f.rule, f.label, f.message))
                .collect();
            assert!(
                failures.is_empty(),
                "{}x{}:\n{}",
                size.x,
                size.y,
                failures.join("\n")
            );
        }
        scene.finish();
    }

    #[test]
    fn select_time_attack() {
        checked(build_select_time_attack()).finish();
    }

    #[test]
    fn settings_overlay() {
        checked(build_settings_overlay()).finish();
    }

    #[test]
    fn settings_scrolled() {
        checked(build_settings_scrolled()).finish();
    }

    #[test]
    fn select_tooltip() {
        checked(build_select_tooltip()).finish();
    }

    #[test]
    fn settings_about() {
        checked(build_settings_about()).finish();
    }

    #[test]
    fn settings_room_check() {
        checked(build_settings_room_check()).finish();
    }

    #[test]
    fn room_check_dock() {
        checked(build_room_check_dock()).finish();
    }

    #[test]
    fn ui_gallery() {
        checked(build_ui_gallery()).finish();
    }

    #[test]
    fn ui_route() {
        checked(build_ui_route()).finish();
    }

    #[test]
    fn pause_continue() {
        checked(build_pause_continue()).finish();
    }

    #[test]
    fn loading_card() {
        checked(build_loading_card()).finish();
    }

    #[test]
    fn results_pb() {
        checked(build_results_pb()).finish();
    }

    #[test]
    fn results_not_clear() {
        checked(build_results_not_clear()).finish();
    }

    #[test]
    fn hud_run() {
        checked(build_hud_run()).finish();
    }

    #[test]
    fn hud_ghost() {
        checked(build_hud_ghost()).finish();
    }

    #[test]
    fn card_preview() {
        checked(build_card_preview()).finish();
    }

    #[test]
    fn profile_overlay() {
        let mut scene = checked(build_profile_overlay());
        scene.settle();
        let snapshot = scene.snapshot();
        assert!(
            snapshot
                .nodes
                .iter()
                .any(|n| n.text.as_deref().is_some_and(|t| t.contains("Time Attack"))),
            "the profile's Time Attack panel"
        );
        scene.finish();
    }

    #[test]
    fn script_error_page() {
        checked(build_script_error()).finish();
    }

    #[test]
    fn report_dialog() {
        let mut scene = checked(build_report_dialog());
        scene.settle();
        let snapshot = scene.snapshot();
        for want in ["Report to the porter", "Sends this note", "Send report"] {
            assert!(
                snapshot
                    .nodes
                    .iter()
                    .any(|n| n.text.as_deref().is_some_and(|t| t.contains(want))),
                "the confirmation's `{want}`"
            );
        }
        scene.finish();
    }

    #[test]
    fn settings_calibrate() {
        checked(build_settings_calibrate()).finish();
    }

    #[test]
    fn select_practice() {
        checked(build_select_practice()).finish();
    }

    #[test]
    fn select_classic() {
        checked(build_select_classic()).finish();
    }

    #[test]
    fn select_ranked() {
        checked(build_select_ranked()).finish();
    }

    #[test]
    fn settings_hud_editor() {
        checked(build_settings_hud_editor()).finish();
    }

    #[test]
    fn select_mod_select() {
        checked(build_select_mod_select()).finish();
    }

    #[test]
    fn updater_dialog() {
        let mut scene = checked(build_updater_dialog());
        scene.settle();
        let snapshot = scene.snapshot();
        assert!(
            snapshot
                .nodes
                .iter()
                .any(|n| n.text.as_deref().is_some_and(|t| t.contains("is ready"))),
            "the dialog's `update_ready` line"
        );
        scene.finish();
    }

    #[test]
    fn updater_settings() {
        checked(build_updater_settings()).finish();
    }

    #[test]
    fn session_finished() {
        checked(build_session_finished()).finish();
    }

    #[test]
    fn notice_storage() {
        checked(build_notice_storage()).finish();
    }

    /// #1843: a notice posted while the pause menu is open draws over the page. The page has its
    /// own camera, so the notice must render on a camera after it (or, on one camera, at a
    /// higher `GlobalZIndex`); its stack alone is not enough.
    #[test]
    fn notice_over_pause() {
        let mut scene = checked(build_notice_over_pause());
        scene.settle();
        let mut found = Vec::new();
        {
            let mut q = scene
                .app
                .world_mut()
                .query::<(&GlobalZIndex, &bevy::ui::ComputedUiTargetCamera)>();
            for (z, target) in q.iter(scene.app.world()) {
                if matches!(z.0, 20 | 30) {
                    found.push((z.0, target.get()));
                }
            }
        }
        let world = scene.app.world();
        let layer = |z: i32| -> (isize, i32) {
            let camera = found
                .iter()
                .find(|(global_z, _)| *global_z == z)
                .and_then(|(_, camera)| *camera)
                .unwrap_or_else(|| panic!("no root at GlobalZIndex {z}"));
            let order = world.get::<Camera>(camera).expect("its camera").order;
            (order, z)
        };
        // The pause page (20) and the notice stack (30) in that order: the notice is on top.
        assert!(layer(30) > layer(20), "the notice is behind the pause page");
        scene.finish();
    }

    #[test]
    fn overlay_debug() {
        let mut scene = checked(build_overlay_debug());
        scene.settle();
        let snapshot = scene.snapshot();
        assert!(
            snapshot
                .nodes
                .iter()
                .any(|n| n.text.as_deref().is_some_and(|t| t.contains("tick "))),
            "the overlay's tick line"
        );
        scene.finish();
    }

    #[test]
    fn viewer_preview() {
        let mut scene = checked(build_viewer_preview());
        scene.settle();
        assert!(
            scene.app.world().resource::<crate::viewer::Viewer>().is_open(),
            "the viewer opens on the preview replay"
        );
        scene.finish();
    }

    /// The HUD scene lays the game out beside the columns: the game rectangle is inside the
    /// window and each column sits outside it (#1850).
    #[test]
    fn the_hud_columns_stay_beside_the_game_rect() {
        let mut scene = build_hud_run();
        scene.settle();
        let window = scene.size.as_vec2();
        let layout = scene.app.world().resource::<crate::hud::HudLayout>().0;
        for (name, rect) in [
            ("game", layout.game),
            ("left", layout.left),
            ("right", layout.right),
        ] {
            assert!(
                rect.min.cmpge(Vec2::ZERO).all()
                    && rect.max.cmple(window).all()
                    && rect.width() > 1.0
                    && rect.height() > 1.0,
                "{name} column {rect:?} is outside the {window:?} window"
            );
        }
        assert!(
            layout.left.max.x <= layout.game.min.x + 1.0 && layout.game.max.x <= layout.right.min.x + 1.0,
            "the columns overlap the game: left {:?}, game {:?}, right {:?}",
            layout.left,
            layout.game,
            layout.right
        );
    }

    /// The manifest and the registry cannot drift: every headless scene has a builder and a test,
    /// every test is listed, and a `visual_only` scene names its reason and has neither.
    #[test]
    fn the_manifest_and_the_registry_agree() {
        let text = include_str!("../../ui-scenes.toml");
        let doc: toml::Table = text.parse().expect("ui-scenes.toml parses");
        let scenes = doc
            .get("scenes")
            .and_then(|v| v.as_array())
            .expect("ui-scenes.toml has [[scenes]]");
        let reg = registry();
        let mut ids = BTreeSet::new();
        for scene in scenes {
            let id = scene
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or_else(|| panic!("a scene has no id"));
            assert!(ids.insert(id.to_owned()), "duplicate scene id {id}");
            if let Some(reason) = scene.get("visual_only").and_then(|v| v.as_str()) {
                assert!(!reason.trim().is_empty(), "{id}: visual_only needs a reason");
                assert!(
                    scene.get("test").is_none(),
                    "{id}: a visual_only scene has no headless test"
                );
                assert!(
                    !reg.iter().any(|(rid, _, _)| *rid == id),
                    "{id}: visual_only must not be in the registry"
                );
                continue;
            }
            let test = scene
                .get("test")
                .and_then(|v| v.as_str())
                .unwrap_or_else(|| panic!("{id}: a headless scene needs `test`"));
            let (_, registry_test, _) = reg
                .iter()
                .find(|(rid, _, _)| *rid == id)
                .unwrap_or_else(|| panic!("{id}: no builder in the registry"));
            assert_eq!(
                *registry_test, test,
                "{id}: manifest test and registry test differ"
            );
        }
        for (id, _, _) in &reg {
            assert!(ids.contains(*id), "registry scene {id} is not in the manifest");
        }
    }

    /// #1835: the pause page root has a non-zero `ComputedNode` size with no `HudPlugin`.
    #[test]
    fn the_pause_page_lays_out_without_the_hud() {
        let mut scene = build_pause_continue();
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
        let mut scene = build_pause_continue();
        let rules = failures_after(&mut scene, collapse_first_button);
        assert!(
            rules.iter().any(|r| r == "target sizes"),
            "expected a target-sizes failure, got {rules:?}"
        );
    }

    /// An image whose handle resolves to nothing fails the art audit.
    #[test]
    fn a_zero_image_fails_the_art_audit() {
        let mut scene = build_pause_continue();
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

    /// Two buttons drawn over each other fail the overlap audit.
    #[test]
    fn two_overlapping_buttons_fail_the_overlap_audit() {
        let mut scene = build_pause_continue();
        let rules = failures_after(&mut scene, |world| {
            let mut q = world.query::<(Entity, &Button, &UiGlobalTransform)>();
            let mut items: Vec<(Entity, f32)> = q
                .iter(world)
                .map(|(e, _, transform)| (e, transform.to_scale_angle_translation().2.y))
                .collect();
            assert!(items.len() >= 2, "the page has buttons");
            let (first, first_y) = items.remove(0);
            let (second, second_y) = items.remove(0);
            let _ = first;
            // Shift the second over the first: a deliberate overlap.
            world.get_mut::<Node>(second).unwrap().top = Val::Px(first_y - second_y);
        });
        assert!(
            rules.iter().any(|r| r == "overlap"),
            "expected an overlap failure, got {rules:?}"
        );
    }

    /// A no-wrap line cut by its box, without an ellipsis, fails the text-fit audit.
    #[test]
    fn silently_cut_text_fails_the_text_fit_audit() {
        let mut scene = build_pause_continue();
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
        let mut seen = BTreeSet::new();
        let mut zero_width = build_pause_continue();
        seen.extend(failures_after(&mut zero_width, collapse_first_button));
        let mut zero_image = build_pause_continue();
        seen.extend(failures_after(&mut zero_image, |world| {
            let mut q = world.query::<(Entity, &ImageNode)>();
            let fruit = q.iter(world).next().map(|(e, _)| e).expect("the fruit image");
            world.get_mut::<ImageNode>(fruit).unwrap().image = Handle::default();
        }));
        let mut cut = build_pause_continue();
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
        let mut scene = build_pause_continue();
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
