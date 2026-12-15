//! The select screen (`--select <folder>`): the packages in a folder, and the imported library
//! (`import::library_from_data`), as game select's list (#149, `select/list.rs`): a panel per
//! game with its key art, its maps under the selected one. Delete asks, then removes the client's
//! copy of an imported game and reads the list again in place (`import::forget`, #2094).
//! Up and Down pick a map, Left and Right a game, a click picks either; Enter (or a click on the
//! selected map) plays in the picked mode (m5: Time Attack the stripped game, Classic the game as
//! made, #851), Escape goes back to the main menu. The toolbar (`ui::toolbar`)
//! runs along the top. Above the list, search, group, sort and filters (#150,
//! `select/controls.rs`, `select/filters.rs`) pick the rows it shows. The left side is a
//! title wedge, stats and stage strip (#148, `select/hero.rs`), then the keys and collections.

use std::path::{Path, PathBuf};

use bevy::camera::visibility::RenderLayers;
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::picking::events::PointerClick;
use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;
use bevy::window::PrimaryWindow;
use iwbtg_sim::mods::ModSet;
use iwbtg_sim::stripped::PlayMode;

use super::AppScreen;
use crate::stats::Book;
use crate::ui::backdrop::{Backdrop, dim};
use crate::ui::fonts::Type;
use crate::ui::mode::Mode;
use crate::ui::notice;
use crate::ui::tokens;

pub mod collections;
pub mod controls;
pub mod empty;
pub mod filters;
pub mod footer;
pub mod game_menu;
pub mod hero;
pub mod library;
pub mod list;
pub mod mod_sheet;
pub mod practice;
pub mod preview;
pub mod ranking;

use collections::Collections;
use filters::Filters;
use library::{GameInfo, Library};
use list::{GamePanel, ListDim, MapPanel, Selection, Shown};

/// The window's title on the select screen.
pub const TITLE: &str = "IWBTG Collection";
/// The layout is drawn for a window this tall (the artboard's 1080), scaled to the real one.
const DESIGN_HEIGHT: f32 = 1080.0;
/// How far m5's toolbar moves m4's game select down (`A3_SelectTimeAttack`: the search row from
/// y 48 to 96).
pub const UNDER_TOOLBAR: f32 = 48.0;

/// The keys hint under the pick; while a staged start prepares it says `Opening <name>…`.
#[derive(Component)]
pub(super) struct HintText;

/// The keys hint. An empty library says so in the list's place (`empty`, #2104).
fn hint_line() -> &'static str {
    crate::locale::text("select_hint")
}

/// The select screen: added by main.rs with the window (it needs the UI kit). The flag is
/// The `select.mod-select` scene: the mod select sheet opens with the screen.
pub struct SelectPlugin(pub Option<PathBuf>, pub bool, pub bool, pub bool);

impl Plugin for SelectPlugin {
    fn build(&self, app: &mut App) {
        let folder = self.0.clone();
        let preview = self.1;
        let practice_preview = self.2;
        // List the imported library beside the folder (an isolated test run keeps the list
        // exactly the folder's, so a capture never depends on this machine's library).
        let with_library = self.3;
        crate::ui::nav::add(app);
        // The player's favorites and collections (a test inserts its own empty set first).
        if app.world().get_resource::<Collections>().is_none() {
            app.insert_resource(Collections::open(crate::storage::Store::data()));
        }
        app.init_resource::<ListDim>()
            .init_resource::<Filters>()
            .init_resource::<collections::Renaming>()
            .init_resource::<Shown>()
            .init_resource::<mod_sheet::Sheet>()
            .init_resource::<practice::Sheet>()
            .init_resource::<practice::Pick>()
            .insert_resource(practice::Preview(practice_preview))
            // `failed` reads it; the screen's tests add this plugin without `ShellPlugin`.
            .add_message::<super::StartFailed>()
            .add_systems(
                OnEnter(AppScreen::Select),
                move |mut commands: Commands,
                      mut images: ResMut<Assets<Image>>,
                      lib: Option<ResMut<Library>>,
                      (sel, opened): (Option<Res<Selection>>, Option<Res<OpenedGame>>),
                      stats: Option<Res<crate::stats::Stats>>,
                      mods: Option<Res<crate::mods::RunMods>>,
                      speed: Option<Res<crate::practice::SlowSpeed>>,
                      mut sheet: ResMut<mod_sheet::Sheet>,
                      mut practice_sheet: ResMut<practice::Sheet>,
                      mut practice_pick: ResMut<practice::Pick>,
                      filters: Res<Filters>,
                      lists: Res<Collections>,
                      mut shown: ResMut<Shown>,
                      mut backdrop: ResMut<Backdrop>,
                      mode: Option<Res<Mode>>,
                      mut window: Query<&mut Window, With<PrimaryWindow>>| {
                    let mut paths = folder.as_deref().map(packages).unwrap_or_default();
                    let folder_len = paths.len();
                    if with_library {
                        paths.extend(crate::import::library_from_data());
                    }
                    let empty = Book::default();
                    let book = stats.as_ref().map_or(&empty, |s| &s.book);
                    // The sheet's picks live in `RunMods` and `SlowSpeed`; a headless test has
                    // neither until here.
                    if mods.is_none() {
                        commands.insert_resource(crate::mods::RunMods(ModSet::NONE));
                    }
                    if speed.is_none() {
                        commands.insert_resource(crate::practice::SlowSpeed(crate::practice::SLOW_DEFAULT));
                    }
                    let mods = mods.map_or(ModSet::NONE, |m| m.0);
                    let speed = speed.map_or(crate::practice::SLOW_DEFAULT, |s| s.0);
                    sheet.open = false;
                    practice_sheet.open = false;
                    practice_pick.start = None;
                    if preview {
                        sheet.open();
                    }
                    let camera = camera(&mut commands);
                    let classic = is_classic(mode.as_deref());
                    let sel = sel.map(|s| *s).unwrap_or_default();
                    // Back from a game opened before game select was shown: that game is picked.
                    let opened = opened.map(|o| {
                        commands.remove_resource::<OpenedGame>();
                        o.0.clone()
                    });
                    // A package replaced or changed at the same path has a new key (#1593).
                    let keys: Vec<library::PathKey> = paths.iter().map(|p| library::path_key(p)).collect();
                    let same = |l: &Library| l.matches(folder.as_deref(), &paths, &keys);
                    let sel = match lib {
                        // Back from a run: the art is kept, the PBs and clears are read again.
                        Some(lib) if same(&lib) => {
                            let lib = lib.into_inner();
                            lib.refresh(book, mods);
                            let sel = opened_selection(lib, sel, opened.as_deref());
                            enter(
                                &mut commands,
                                camera,
                                folder.as_deref(),
                                lib,
                                sel,
                                &filters,
                                &lists,
                                &mut shown,
                                classic,
                            )
                        }
                        _ => {
                            let mut lib =
                                Library::load_with(folder.as_deref(), &paths, folder_len, &mut images);
                            lib.refresh(book, mods);
                            let sel = opened_selection(&lib, sel, opened.as_deref());
                            let sel = enter(
                                &mut commands,
                                camera,
                                folder.as_deref(),
                                &lib,
                                sel,
                                &filters,
                                &lists,
                                &mut shown,
                                classic,
                            );
                            commands.insert_resource(lib);
                            sel
                        }
                    };
                    commands.insert_resource(sel);
                    commands.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(0.0),
                            right: Val::Px(0.0),
                            top: Val::Px(0.0),
                            ..default()
                        },
                        UiTargetCamera(camera),
                        DespawnOnExit(AppScreen::Select),
                        children![crate::ui::toolbar::toolbar(
                            mode.as_deref().copied().unwrap_or_default()
                        )],
                    ));
                    footer::spawn(
                        &mut commands,
                        camera,
                        mods,
                        footer::player(stats.as_deref(), classic),
                        classic,
                        true,
                    );
                    mod_sheet::spawn(
                        &mut commands,
                        camera,
                        mods,
                        speed,
                        crate::settings::get().auto_retry,
                    );
                    // The art on screen stays until the pick's own is decoded (`hero`), so
                    // entering does not flash the fallback (#2108).
                    backdrop.dim = dim::SELECT;
                    for mut w in &mut window {
                        w.title = TITLE.to_owned();
                    }
                },
            )
            .add_observer(on_click)
            .add_observer(empty::on_activate)
            .add_observer(on_wheel)
            .add_observer(on_press)
            .add_observer(on_drag)
            .init_resource::<ListDrag>()
            .init_resource::<list::ListScroll>()
            .add_observer(footer::on_activate)
            .init_resource::<footer::RandomHistory>()
            .add_observer(ranking::on_activate)
            .init_resource::<ranking::Tab>()
            .init_resource::<ranking::Scope>()
            .add_observer(practice::open)
            .add_observer(practice::on_activate)
            .add_observer(controls::on_activate)
            .add_observer(collections::favorite)
            .add_observer(collections::member)
            .add_observer(collections::create)
            .add_observer(mod_sheet::on_activate)
            .add_observer(mod_sheet::on_dim_click)
            .add_observer(mod_sheet::on_slow_press)
            .add_observer(mod_sheet::on_slow_click)
            .init_resource::<mod_sheet::SlowDrag>()
            .add_observer(mod_sheet::on_ghost)
            .add_observer(game_menu::on_right_click)
            .add_observer(game_menu::on_activate)
            .add_systems(
                Update,
                (
                    (
                        (follow_mode, controls::search).chain(),
                        list::refilter,
                        (
                            controls::labels,
                            footer::spin,
                            footer::keys
                                .run_if(practice::closed)
                                .run_if(crate::settings_screen::closed),
                        ),
                        (
                            game_menu::keys,
                            keys.run_if(mod_sheet::closed)
                                .run_if(game_menu::closed)
                                .run_if(practice::closed)
                                .run_if(crate::settings_screen::closed),
                        )
                            .chain(),
                        collections::keys,
                        mod_sheet::keys,
                        mod_sheet::slide,
                        mod_sheet::follow,
                        mod_sheet::auto_retry,
                        records,
                        (
                            list::looks,
                            list::hover,
                            list::arc.after(crate::ui::motion::Motion),
                        )
                            .chain(),
                        (list::arrange, list::follow_scroll).chain(),
                        (list::settle, empty::follow),
                        list::dim,
                        list::want_previews,
                        list::previews,
                        hero::follow,
                        ranking::follow,
                        collections::favorite_label,
                        collections::chips,
                    )
                        .chain(),
                    (
                        opening,
                        failed,
                        collections::editor_labels,
                        practice::chips,
                        practice::keys,
                        practice::preview,
                        (mod_sheet::slow_drag, mod_sheet::slow_looks).chain(),
                        scale,
                    )
                        .chain(),
                )
                    .chain()
                    .run_if(in_state(AppScreen::Select)),
            );
        // The picked game's music preview (#49), and the toolbar's now-playing item.
        preview::plugin(app);
    }
}

/// A new set of mods reads the list's PBs again (they are per board, and every set has its own).
fn records(
    mods: Res<crate::mods::RunMods>,
    stats: Option<Res<crate::stats::Stats>>,
    mut lib: ResMut<Library>,
) {
    if !mods.is_changed() || mods.is_added() {
        return;
    }
    let empty = Book::default();
    lib.refresh(stats.as_ref().map_or(&empty, |s| &s.book), mods.0);
}

/// The packages in `folder`: folders with a `game.toml` and `.iwbz` files, by name.
pub fn packages(folder: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = read
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| crate::package::is_iwbz(p) || (p.is_dir() && p.join("game.toml").is_file()))
        .collect();
    out.sort();
    out
}

fn camera(commands: &mut Commands) -> Entity {
    commands
        .spawn((
            Camera2d,
            Camera {
                order: 10,
                clear_color: ClearColorConfig::None,
                ..default()
            },
            RenderLayers::none(),
            IsDefaultUiCamera,
            DespawnOnExit(AppScreen::Select),
        ))
        .id()
}

/// A game opened before game select was shown (`shell::leave`) whose run just ended.
#[derive(Resource)]
pub(crate) struct OpenedGame(pub String);

/// `sel`, or the opened game's first map when `opened` names a game of `lib`.
fn opened_selection(lib: &Library, sel: Selection, opened: Option<&str>) -> Selection {
    opened
        .and_then(|id| lib.games.iter().position(|g| g.id == id))
        .map_or(sel, |game| Selection { game, map: 0 })
}

/// Spawns the page for `lib` with the rows `filters` leave (into `shown`) and returns the
/// selection, kept inside the rows.
#[allow(clippy::too_many_arguments, reason = "the page's parts")]
fn enter(
    commands: &mut Commands,
    camera: Entity,
    folder: Option<&Path>,
    lib: &Library,
    sel: Selection,
    filters: &Filters,
    lists: &Collections,
    shown: &mut Shown,
    classic: bool,
) -> Selection {
    shown.rows = filters::rows(&lib.games, &lib.records, filters, lists);
    let order = shown.order();
    let game = if order.contains(&sel.game) {
        sel.game
    } else {
        order.first().copied().unwrap_or(0)
    };
    let maps = lib.games.get(game).map_or(0, |g| g.maps.len());
    let sel = Selection {
        game,
        map: sel.map.min(maps.saturating_sub(1)),
    };
    let where_ = folder.map_or_else(String::new, |f| f.display().to_string());
    let hint = hint_line();
    // The left side (#148): the title wedge, the stats and the stage strip, then the Details
    // and Ranking tabs (#151); Details holds the folder and the collections until #498.
    let side = hero::spawn(commands, camera);
    ranking::spawn(
        commands,
        side,
        (
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(12.0),
                ..default()
            },
            children![
                crate::ui::widgets::ellipsis_text(&where_, Type::barlow(14.0, 400), tokens::MUTED),
                collections::controls(lists, lib.games.get(sel.game).map(|g| g.id.as_str())),
            ],
        ),
    );
    footer::hint(commands, camera, hint);
    empty::spawn(commands, camera);
    controls::spawn(commands, camera, lib, filters);
    list::spawn(commands, camera, lib, sel, shown, classic, true);
    sel
}

/// The toolbar's mode switch on game select rebuilds only what the mode changes: the list (map
/// rows come and go) and the footer (Classic's Play or Practice and Mods). The camera, toolbar,
/// hero and tabs stay; they follow `Mode` themselves (#2107).
#[allow(clippy::too_many_arguments, reason = "the parts a mode switch rebuilds")]
fn follow_mode(
    mode: Option<Res<Mode>>,
    lib: Option<Res<Library>>,
    shown: Option<Res<Shown>>,
    mut sel: Option<ResMut<Selection>>,
    stats: Option<Res<crate::stats::Stats>>,
    mods: Option<Res<crate::mods::RunMods>>,
    frames: Query<(Entity, &UiTargetCamera), With<list::Frame>>,
    bars: Query<Entity, With<footer::Bar>>,
    mut commands: Commands,
) {
    let (Some(mode), Some(lib), Some(shown)) = (mode, lib, shown) else {
        return;
    };
    if !mode.is_changed() || mode.is_added() {
        return;
    }
    let Some(camera) = frames.iter().next().map(|(_, c)| c.0) else {
        return;
    };
    for (e, _) in &frames {
        commands.entity(e).despawn();
    }
    for e in &bars {
        commands.entity(e).despawn();
    }
    let classic = is_classic(Some(&mode));
    let mut picked = sel.as_deref().copied().unwrap_or_default();
    if classic && picked.map != 0 {
        picked.map = 0;
        if let Some(sel) = sel.as_deref_mut() {
            *sel = picked;
        }
    }
    list::spawn(&mut commands, camera, &lib, picked, &shown, classic, false);
    footer::spawn(
        &mut commands,
        camera,
        mods.map_or(ModSet::NONE, |m| m.0),
        footer::player(stats.as_deref(), classic),
        classic,
        false,
    );
}

/// The id of the game's `index`th map; `None` for a game without maps (one that did not read).
pub(super) fn map_id(game: &GameInfo, index: usize) -> Option<String> {
    game.maps.get(index).map(|m| m.id.clone())
}

/// Stages the package at `path` on map `map` (`None`: its first); the list stays up with
/// `Opening <name>…` until it is ready, and one that does not open shows the NOT OPENED notice.
pub(super) fn play(
    commands: &mut Commands,
    path: PathBuf,
    map: Option<String>,
    mode: PlayMode,
    start: Option<iwbtg_sim::room::StartPoint>,
) {
    commands.queue(move |world: &mut World| {
        if let Some(mut practice) = world.get_resource_mut::<crate::practice::Practice>() {
            practice.0 = false;
        }
        super::start_map(world, &path, map.as_deref(), mode, start);
    });
}

/// Game select is in Classic (the same screen; one entry per game, no maps, mods or practice).
pub(super) fn is_classic(mode: Option<&Mode>) -> bool {
    mode.copied().unwrap_or_default() == Mode::Classic
}

/// How the picked mode plays a game: Time Attack the stripped game from its ranked start,
/// Classic the game as made (docs/decisions/0006-product.md, Two ways to play each game).
pub(super) fn play_mode(mode: Option<&Mode>) -> PlayMode {
    match mode.copied().unwrap_or_default() {
        Mode::TimeAttack => PlayMode::Stripped,
        Mode::Classic => PlayMode::Original,
    }
}

/// A staged start that did not commit: the run on screen (if any) is unchanged, and the notice
/// says why.
fn failed(mut failed: MessageReader<super::StartFailed>) {
    for start in failed.read() {
        // A dropped package's notice names the file (`import::drop_failed`): one notice each.
        if start.source != super::StartSource::Select {
            continue;
        }
        eprintln!("{}", start.error);
        notice::post(
            notice::Kind::Drop,
            &crate::import::start_failed_notice(&start.error),
        );
    }
}

/// Shows `Opening <name>…` while a start is preparing, and the keys hint otherwise.
fn opening(
    pending: Option<Res<super::PendingStart>>,
    mut last: Local<String>,
    mut hint: Query<&mut Text, With<HintText>>,
) {
    // Nothing to write unless the pending start appeared or went away; the base hint does not
    // allocate the common path.
    let opening = pending.as_deref().map(super::PendingStart::opening);
    let text = opening.as_deref().unwrap_or(hint_line());
    if last.as_str() == text {
        return;
    }
    last.clear();
    last.push_str(text);
    let styled = Type::BODY.set(text);
    for mut t in &mut hint {
        t.0 = styled.clone();
    }
}

/// The keyboard, its repeat and the mouse buttons, as `keys` reads them.
type KeyInput<'w> = (
    Res<'w, ButtonInput<KeyCode>>,
    Option<Res<'w, crate::ui::nav::NavRepeat>>,
    Option<Res<'w, ButtonInput<MouseButton>>>,
);

/// The arrows move the selection among the games shown ([`list::step`]; Left and Right move
/// the search field's cursor instead while it holds text), Enter plays the selected map in the
/// picked mode.
/// Escape closes an open dropdown, else clears the search, else goes back to the main menu. While the new
/// collection's name field has the focus, the arrows and Enter stay out of the way: Enter
/// creates the collection ([`collections::keys`]) and Escape goes back to the search field.
#[allow(clippy::too_many_arguments, reason = "the screen's keys")]
fn keys(
    (keys, nav, mouse): KeyInput,
    lib: Res<Library>,
    shown: Res<Shown>,
    mut focus: ResMut<InputFocus>,
    buttons: Query<(), With<bevy::ui_widgets::Button>>,
    names: Query<(), With<collections::NameField>>,
    menus: Query<Entity, With<controls::Menu>>,
    mut search: Query<(Entity, &mut bevy::text::EditableText), With<crate::ui::widgets::SearchField>>,
    mut sel: ResMut<Selection>,
    mode: Option<Res<Mode>>,
    mut next: ResMut<NextState<AppScreen>>,
    mut commands: Commands,
) {
    let maps = list::map_counts(&lib, is_classic(mode.as_deref()));
    let order = shown.order();
    let typing = search.iter().any(|(_, s)| !s.value().to_string().is_empty());
    // The search field has the keyboard even when it is empty: Delete there edits text, it does
    // not remove the selected game.
    let searching = focus
        .get()
        .is_some_and(|e| search.iter().any(|(field, _)| field == e));
    let naming = focus.get().is_some_and(|e| names.contains(e));
    // Held keys repeat (#2081); Home and End belong to the search text while it has some.
    for key in [
        KeyCode::ArrowDown,
        KeyCode::ArrowUp,
        KeyCode::ArrowRight,
        KeyCode::ArrowLeft,
        KeyCode::PageDown,
        KeyCode::PageUp,
        KeyCode::Home,
        KeyCode::End,
    ] {
        let sideways = matches!(
            key,
            KeyCode::ArrowLeft | KeyCode::ArrowRight | KeyCode::Home | KeyCode::End
        );
        let pressed = if matches!(key, KeyCode::Home | KeyCode::End) {
            keys.just_pressed(key)
        } else {
            crate::ui::nav::fired(nav.as_deref(), &keys, key)
        };
        if pressed && !(sideways && typing) && !naming {
            let next = list::jump(&order, &maps, *sel, key);
            if next != *sel {
                *sel = next;
                crate::audio::ui::post(crate::audio::ui::UiSound::Move);
            }
        }
    }
    // Enter on a focused button activates the button, not the game.
    let on_button = focus.get().is_some_and(|e| buttons.contains(e));
    if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter])
        && !on_button
        && !naming
        && order.contains(&sel.game)
        && let Some(game) = lib.games.get(sel.game)
    {
        crate::audio::ui::post(crate::audio::ui::UiSound::Select);
        play(
            &mut commands,
            game.path.clone(),
            map_id(game, sel.map),
            play_mode(mode.as_deref()),
            None,
        );
    }
    // The mouse's Back button is Escape (#2081).
    let back = mouse.is_some_and(|m| m.just_pressed(MouseButton::Back));
    if keys.just_pressed(KeyCode::Escape) || back {
        crate::audio::ui::post(crate::audio::ui::UiSound::Back);
        if naming {
            if let Some((entity, _)) = search.iter_mut().next() {
                focus.set(entity, FocusCause::Navigated);
            }
        } else if !controls::close_menus(&mut commands, &menus) {
            if typing {
                for (_, mut s) in &mut search {
                    s.clear();
                }
            } else {
                // No Home button: Back steps towards the main menu (m5 B8).
                next.set(AppScreen::Menu);
            }
        }
    }
    // Delete removes the client's copy of an imported game (`import::forget`) after asking
    // (#2094). A game in the player's own folder is not ours to delete: the notice says so and
    // nothing changes. Game select then reads its list again, staying where it is: the search,
    // the filters and the place in the list are kept.
    if keys.just_pressed(KeyCode::Delete)
        && !typing
        && !searching
        && !naming
        && menus.is_empty()
        && let Some(game) = lib.games.get(sel.game)
    {
        ask_remove(&mut commands, game);
    }
}

/// Asks before removing `game` from the library; a game in a folder only gets the notice why not.
pub(super) fn ask_remove(commands: &mut Commands, game: &library::GameInfo) {
    let title = game.title.clone();
    if !crate::import::is_library(&game.path) {
        notice::post(
            notice::Kind::Library,
            &crate::locale::format("select_remove_folder", &[("game", &title)]),
        );
        return;
    }
    let id = game.id.clone();
    crate::ui::confirm::ask(
        commands,
        crate::locale::format("select_remove_ask", &[("game", &title)]),
        crate::locale::text("select_remove_ask_body").to_owned(),
        crate::locale::text("select_remove").to_owned(),
        move |world| {
            // Kept in memory so the notice can put it back (#2105).
            let kept = crate::import::library_bytes(&id);
            match crate::import::forget(&id) {
                Ok(()) => {
                    let message = crate::locale::format("select_removed", &[("game", &title)]);
                    match kept {
                        Some(bytes) => {
                            let (id, title) = (id.clone(), title.clone());
                            notice::post_with(notice::Kind::Library, &message, "notice_undo", move |world| {
                                undo_remove(world, &id, &title, &bytes)
                            });
                        }
                        None => notice::post(notice::Kind::Library, &message),
                    }
                }
                Err(e) => notice::post(
                    notice::Kind::Library,
                    &crate::locale::format("select_remove_failed", &[("game", &title), ("why", &e)]),
                ),
            }
            // Entered again, game select reads the library without the game.
            if let Some(mut next) = world.get_resource_mut::<NextState<AppScreen>>() {
                next.set(AppScreen::Select);
            }
        },
    );
}

/// Undo of a removal: the package's bytes go back into the data library and game select reads
/// it again, the game picked.
fn undo_remove(world: &mut World, id: &str, title: &str, bytes: &[u8]) {
    match crate::import::restore(id, bytes) {
        Ok(()) => {
            notice::post(
                notice::Kind::Library,
                &crate::locale::format("select_restored", &[("game", &title)]),
            );
            world.insert_resource(OpenedGame(id.to_owned()));
            if let Some(mut next) = world.get_resource_mut::<NextState<AppScreen>>() {
                next.set(AppScreen::Select);
            }
        }
        Err(e) => notice::post(
            notice::Kind::Library,
            &crate::locale::format("select_remove_failed", &[("game", &title), ("why", &e)]),
        ),
    }
}

/// The wheel over the list scrolls it, as osu!'s carousel: the selection stays where it is (#2081).
/// Over anything else (the Details or ranking panel) it does nothing.
fn on_wheel(
    mut wheel: On<bevy::picking::events::PointerScroll>,
    frames: Query<(), With<list::Frame>>,
    view: Option<ResMut<list::ListScroll>>,
) {
    if !frames.contains(wheel.entity) {
        return;
    }
    wheel.propagate(false);
    let Some(mut view) = view else {
        return;
    };
    let lines = match wheel.unit {
        bevy::input::mouse::MouseScrollUnit::Line => wheel.y,
        // A touchpad gives pixels: a line per 40.
        bevy::input::mouse::MouseScrollUnit::Pixel => wheel.y / 40.0,
    };
    // Rolling away from you (positive) shows the rows further up.
    view.by(lines * list::WHEEL_STEP, false);
}

/// How far the pointer moved since its last press on the list, screen px: a drag that moved
/// further than [`CLICK_SLOP`] is not a click (#2081).
#[derive(Resource, Default)]
struct ListDrag(f32);

/// A press that moves less than this is still a click, screen px.
const CLICK_SLOP: f32 = 6.0;

fn on_press(
    press: On<bevy::picking::events::PointerPress>,
    frames: Query<(), With<list::Frame>>,
    mut drag: ResMut<ListDrag>,
) {
    if frames.contains(press.entity) {
        drag.0 = 0.0;
    }
}

/// Dragging the list scrolls it under the pointer, as osu!'s carousel.
fn on_drag(
    mut drag_event: On<bevy::picking::events::PointerDrag>,
    frames: Query<(), With<list::Frame>>,
    view: Option<ResMut<list::ListScroll>>,
    mut drag: ResMut<ListDrag>,
    scale: Option<Res<UiScale>>,
) {
    if !frames.contains(drag_event.entity) {
        return;
    }
    drag_event.propagate(false);
    drag.0 += drag_event.delta.length();
    let Some(mut view) = view else {
        return;
    };
    let scale = scale.map_or(1.0, |s| s.0).max(1e-3);
    view.by(drag_event.delta.y / scale, true);
}

/// A click on a game opens it on its first map; a click on a map selects it, and on the
/// selected map plays the game.
#[allow(
    clippy::too_many_arguments,
    reason = "the pick and the drag that may cancel it"
)]
fn on_click(
    click: On<PointerClick>,
    games: Query<&GamePanel>,
    maps: Query<&MapPanel>,
    lib: Option<Res<Library>>,
    sel: Option<ResMut<Selection>>,
    mode: Option<Res<Mode>>,
    drag: Option<Res<ListDrag>>,
    mut commands: Commands,
) {
    let (Some(lib), Some(mut sel)) = (lib, sel) else {
        return;
    };
    // A right-click opens the game's menu (`game_menu`), never plays.
    if click.button != bevy::picking::pointer::PointerButton::Primary {
        return;
    }
    // The end of a drag is not a pick.
    if drag.is_some_and(|d| d.0 > CLICK_SLOP) {
        return;
    }
    if let Ok(game) = games.get(click.entity) {
        crate::audio::ui::post(crate::audio::ui::UiSound::Select);
        if game.0 != sel.game {
            *sel = Selection { game: game.0, map: 0 };
        } else if is_classic(mode.as_deref())
            && let Some(info) = lib.games.get(game.0)
        {
            // Classic has no map rows: a click on the picked game plays it.
            play(
                &mut commands,
                info.path.clone(),
                map_id(info, 0),
                PlayMode::Original,
                None,
            );
        }
    } else if let Ok(map) = maps.get(click.entity) {
        crate::audio::ui::post(crate::audio::ui::UiSound::Select);
        let picked = Selection {
            game: map.0,
            map: map.1,
        };
        if picked == *sel {
            if let Some(game) = lib.games.get(map.0) {
                play(
                    &mut commands,
                    game.path.clone(),
                    map_id(game, map.1),
                    play_mode(mode.as_deref()),
                    None,
                );
            }
        } else {
            *sel = picked;
        }
    }
}

/// The narrowest the shell's pages may be laid out, design px: the main menu's widest band
/// (Play focused, four more buttons and the right margin), game select's list beside its left
/// column, and the shelf's hero beside its progress panel all fit (#1692).
pub(super) const MIN_WIDTH: f32 = 1720.0;

/// Scales the page with the window: by its height, or by its width when the window is narrower
/// than [`MIN_WIDTH`] at that height (`ui::fit_scale`).
pub(super) fn scale(
    window: Single<&Window, With<PrimaryWindow>>,
    editor: Option<Res<crate::settings_screen::hud_editor::Editor>>,
    mut ui_scale: ResMut<UiScale>,
) {
    // The HUD editor lays out at the HUD's own scale while it is open.
    if editor.is_some_and(|e| e.open) {
        return;
    }
    let size = window.size();
    if size.x < 1.0 || size.y < 1.0 {
        return;
    }
    // The menu size setting shrinks the page within what fits (#2098).
    let s = crate::ui::fit_scale(size, DESIGN_HEIGHT, MIN_WIDTH) * crate::settings::get().menu_scale as f32
        / 100.0;
    if (ui_scale.0 - s).abs() > 1e-4 {
        ui_scale.0 = s;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use library::file_name;

    #[test]
    fn the_list_holds_package_folders_and_iwbz_files_by_name() {
        let d = std::env::temp_dir().join(format!("iwbtg-select-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("b-game")).unwrap();
        std::fs::write(d.join("b-game/game.toml"), "").unwrap();
        std::fs::create_dir_all(d.join("not-a-game")).unwrap();
        std::fs::write(d.join("a.iwbz"), "").unwrap();
        std::fs::write(d.join("notes.txt"), "").unwrap();
        let names: Vec<String> = packages(&d).iter().map(|p| file_name(p)).collect();
        assert_eq!(names, ["a.iwbz", "b-game"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The select screen on the test fixtures, without a window.
    fn screen() -> App {
        use bevy::state::app::StatesPlugin;
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default(), StatesPlugin))
            .init_asset::<Image>()
            .init_asset::<bevy::audio::AudioSource>()
            .insert_resource(crate::audio::Levels {
                music: 1.0,
                sound: 1.0,
            })
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<bevy::input_focus::InputFocus>()
            .init_resource::<UiScale>()
            .init_resource::<Backdrop>()
            .init_resource::<Collections>()
            .init_resource::<crate::practice::Practice>()
            .init_state::<AppScreen>()
            .add_plugins(SelectPlugin(Some(fixtures), false, false, false))
            .add_plugins(crate::ui::confirm::plugin);
        app.update();
        app.update();
        app
    }

    /// Moving through the list updates it in place: no UI node is spawned or despawned outside
    /// the parts that show the pick's own data (the hero's slots and the ranking panel, which
    /// `ui::live` rebuilds when that data changes; UI foundation, #1685, #148).
    #[test]
    fn moving_the_selection_respawns_nothing() {
        use crate::ui::latency::node_set;
        let mut app = screen();
        let tap = |app: &mut App, key: KeyCode| {
            app.world_mut().resource_mut::<ButtonInput<KeyCode>>().press(key);
            app.update();
            let mut k = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            k.release(key);
            k.clear();
            app.update();
        };
        // Every UI node but those under a part keyed on the pick's data.
        let lasting = |app: &mut App| {
            let world = app.world_mut();
            let mut roots: Vec<Entity> = world
                .query_filtered::<Entity, With<hero::HeroSlot>>()
                .iter(world)
                .collect();
            roots.extend(
                world
                    .query::<(Entity, &ranking::Part)>()
                    .iter(world)
                    // The Details tab follows the pick's data too (a game's controls, #2102).
                    .filter(|(_, p)| {
                        matches!(**p, ranking::Part::RankingPanel | ranking::Part::DetailsContent)
                    })
                    .map(|(e, _)| e),
            );
            let mut inside = std::collections::BTreeSet::new();
            while let Some(e) = roots.pop() {
                if let Some(children) = world.get::<Children>(e) {
                    for c in children.iter() {
                        inside.insert(c);
                        roots.push(c);
                    }
                }
            }
            let mut all = node_set(world);
            all.retain(|e| !inside.contains(e));
            all
        };
        let before = lasting(&mut app);
        let start = *app.world().resource::<Selection>();
        for key in [
            KeyCode::ArrowDown,
            KeyCode::ArrowDown,
            KeyCode::ArrowUp,
            KeyCode::ArrowRight,
            KeyCode::ArrowLeft,
        ] {
            tap(&mut app, key);
            assert_eq!(lasting(&mut app), before, "{key:?}");
        }
        assert_ne!(*app.world().resource::<Selection>(), start, "the selection moved");
    }

    /// The hint under the pick, as drawn.
    fn hint_text(app: &mut App) -> String {
        let world = app.world_mut();
        let mut hint = world.query_filtered::<&Text, With<HintText>>();
        hint.single(world).unwrap().0.clone()
    }

    /// The select screen shows `Opening <name>…` while a staged start prepares (#1023): the
    /// player gets feedback before the expensive work, without leaving the list.
    #[test]
    fn the_hint_says_opening_while_a_start_prepares() {
        let mut app = screen();
        assert_eq!(hint_text(&mut app), hint_line());

        let (tx, rx) = std::sync::mpsc::channel();
        app.world_mut().insert_resource(super::super::PendingStart {
            generation: 1,
            path: PathBuf::from("big-game.pkg"),
            map: None,
            mode: PlayMode::Original,
            start: None,
            source: super::super::StartSource::Select,
            practice: false,
            rx: std::sync::Mutex::new(rx),
        });
        app.update();
        assert_eq!(hint_text(&mut app), "Opening big-game.pkg…");

        // Once the staged start is gone (committed or failed), the keys hint is back.
        drop(tx);
        app.world_mut().remove_resource::<super::super::PendingStart>();
        app.update();
        assert_eq!(hint_text(&mut app), hint_line());
    }

    /// Puts `text` in the search field, as typing does.
    fn type_in(app: &mut App, text: &str) {
        let world = app.world_mut();
        let mut fields =
            world.query_filtered::<&mut bevy::text::EditableText, With<crate::ui::widgets::SearchField>>();
        for mut field in fields.iter_mut(world) {
            *field = bevy::text::EditableText::new(text);
        }
    }

    /// Each game row's target place and opacity, by game.
    fn targets(app: &mut App) -> Vec<(usize, f32, f32)> {
        use crate::ui::motion::{OffsetY, Opacity, Tween};
        let world = app.world_mut();
        let mut out: Vec<(usize, f32, f32)> = world
            .query::<(&list::GameRow, &Tween<OffsetY>, &Tween<Opacity>)>()
            .iter(world)
            .map(|(r, y, o)| (r.0, y.to, o.to))
            .collect();
        out.sort_by_key(|t| t.0);
        out
    }

    /// Typing filters the list: the games that stay slide to their new places, the rest fade
    /// out; the selection moves to a game that is shown. A new sort slides the rows (#150).
    #[test]
    fn a_search_fades_out_the_rest_and_a_sort_slides_the_rows() {
        let mut app = screen();
        let shown = app.world().resource::<Shown>().order();
        assert_eq!(shown.len(), 10, "every fixture is listed");
        let before = targets(&mut app);
        assert!(before.iter().all(|t| (t.2 - 1.0).abs() < 1e-6));

        type_in(&mut app, "FIXTURE");
        app.update();
        // clear.pkg is "Clear fixture" (1), maps.pkg "Maps fixture" (3), rooms.pkg "Rooms
        // fixture" (5), script_error.pkg "Script error fixture" (7), start_error.pkg "Start error
        // fixture" (8), text.pkg "Text fixture" (9).
        assert_eq!(app.world().resource::<Shown>().order(), [1, 3, 5, 7, 8, 9]);
        let after = targets(&mut app);
        for (g, y, opacity) in &after {
            let shown = [1, 3, 5, 7, 8, 9].contains(g);
            assert_eq!(*opacity, if shown { 1.0 } else { 0.0 }, "game {g}");
            if *g == 1 {
                assert_eq!(*y, 0.0, "the first game shown moves to the top");
            }
        }
        assert_eq!(app.world().resource::<Selection>().game, 1);

        type_in(&mut app, "");
        app.world_mut().resource_mut::<Filters>().group = filters::Field::Cleared;
        app.update();
        let rows = &app.world().resource::<Shown>().rows;
        assert_eq!(rows[0], filters::Row::Header("Not cleared".into(), 10));
        let headers = {
            let world = app.world_mut();
            world.query::<&list::HeaderRow>().iter(world).count()
        };
        assert_eq!(headers, 1, "a header row is spawned for the group");
        let grouped = targets(&mut app);
        assert!(
            grouped.iter().all(|t| t.1 >= list::HEADER_HEIGHT),
            "every game slides down under the header"
        );
    }

    /// Activates the first entity that has component `C` and passes `pick`.
    fn activate<C: Component>(app: &mut App, pick: impl Fn(&C) -> bool) {
        let world = app.world_mut();
        let entity = world
            .query::<(Entity, &C)>()
            .iter(world)
            .find(|(_, c)| pick(c))
            .map(|(e, _)| e)
            .expect("the entity is spawned");
        world.trigger(bevy::ui_widgets::Activate { entity });
        app.update();
    }

    /// Every text on the page, spans included.
    fn header_words(app: &mut App) -> String {
        let world = app.world_mut();
        let mut texts: Vec<(Entity, String)> = world
            .query::<(Entity, AnyOf<(&Text, &TextSpan)>)>()
            .iter(world)
            .map(|(e, (t, span))| {
                (
                    e,
                    t.map_or_else(|| span.map_or_else(String::new, |s| s.0.clone()), |t| t.0.clone()),
                )
            })
            .collect();
        texts.sort_by_key(|t| t.0);
        texts.into_iter().map(|t| t.1).collect::<Vec<_>>().join("|")
    }

    /// The Practice panel lists the map's stage and rooms; a chip and Start stage a practice
    /// run (`Practice` set, the picked `StartPoint` in `PendingStart`, #39).
    #[test]
    fn the_practice_pickers_stage_a_practice_start() {
        use super::super::PendingStart;
        use iwbtg_sim::room::StartPoint;
        use practice::{OpenButton, OptionStart, StartButton};
        let mut app = screen();
        *app.world_mut().resource_mut::<Selection>() = Selection { game: 3, map: 1 };
        app.update();
        activate::<OpenButton>(&mut app, |_| true);
        assert!(app.world().resource::<practice::Sheet>().open);
        activate::<OptionStart>(&mut app, |o| matches!(o.0, StartPoint::Room { .. }));
        assert!(app.world().resource::<practice::Pick>().start.is_some());
        activate::<StartButton>(&mut app, |_| true);
        assert!(!app.world().resource::<practice::Sheet>().open, "Start closes it");
        assert!(app.world().resource::<crate::practice::Practice>().0);
        let pending = app.world().resource::<PendingStart>();
        assert!(
            matches!(pending.start, Some(StartPoint::Room { .. })),
            "the picked stage's room"
        );
    }

    /// Enter plays the selected map in the mode picked on the main menu or in the toolbar:
    /// Time Attack stripped from the ranked start, Classic the game as made (m5, #1608).
    #[test]
    fn enter_plays_the_selected_map_in_the_picked_mode() {
        use super::super::PendingStart;
        let mut app = screen();
        // The hard map of the maps fixture (game 3 in the title order).
        *app.world_mut().resource_mut::<Selection>() = Selection { game: 3, map: 1 };
        app.update();
        tap(&mut app, KeyCode::Enter);
        let pending = app.world().resource::<PendingStart>();
        assert_eq!(
            pending.mode,
            PlayMode::Stripped,
            "Time Attack until one is picked"
        );
        assert_eq!(pending.map.as_deref(), Some("hard"));
        assert!(pending.path.ends_with("maps.pkg"));

        app.world_mut().insert_resource(Mode::Classic);
        tap(&mut app, KeyCode::Enter);
        assert_eq!(
            app.world().resource::<PendingStart>().mode,
            PlayMode::Original,
            "Classic plays the game as made"
        );
    }

    /// Back from a game opened before game select was shown (a file opened from the OS), that
    /// game is the pick (#2110).
    #[test]
    fn the_opened_game_is_picked_on_entering() {
        let mut app = screen();
        let id = app.world().resource::<Library>().games[2].id.clone();
        app.world_mut()
            .resource_mut::<NextState<AppScreen>>()
            .set(AppScreen::Menu);
        app.update();
        app.world_mut().insert_resource(OpenedGame(id));
        app.world_mut()
            .resource_mut::<NextState<AppScreen>>()
            .set(AppScreen::Select);
        app.update();
        app.update();
        assert_eq!(
            *app.world().resource::<Selection>(),
            Selection { game: 2, map: 0 }
        );
        assert!(!app.world().contains_resource::<OpenedGame>(), "picked once");
    }

    /// A search that matches nothing says so and offers Clear search; filters that hide every
    /// game offer Reset filters; both put the list back (#2104).
    #[test]
    fn empty_lists_say_why_and_offer_the_way_back() {
        use empty::EmptyButton;
        let mut app = screen();
        let state = |app: &mut App| {
            let lib = app.world().resource::<Library>();
            empty::why(
                lib,
                app.world().resource::<Shown>(),
                app.world().resource::<Filters>(),
            )
        };
        let shown_box = |app: &mut App| {
            app.world_mut()
                .query_filtered::<&Node, With<empty::EmptyState>>()
                .single(app.world())
                .expect("the empty state")
                .display
                != Display::None
        };
        assert_eq!(state(&mut app), None);
        assert!(!shown_box(&mut app));
        let field = app
            .world_mut()
            .query_filtered::<Entity, With<crate::ui::widgets::SearchField>>()
            .single(app.world())
            .unwrap();
        *app.world_mut()
            .get_mut::<bevy::text::EditableText>(field)
            .unwrap() = bevy::text::EditableText::new("zzzz no such game");
        app.update();
        app.update();
        assert_eq!(state(&mut app), Some(empty::Why::NoMatch));
        assert!(shown_box(&mut app));
        let words = header_words(&mut app);
        assert!(words.contains("No game matches"), "{words}");
        activate::<EmptyButton>(&mut app, |b| *b == EmptyButton::ClearSearch);
        app.update();
        assert_eq!(state(&mut app), None, "Clear search brings the list back");
        assert!(!shown_box(&mut app));

        app.world_mut().resource_mut::<Filters>().trick = Some("no such trick".into());
        app.update();
        app.update();
        assert_eq!(state(&mut app), Some(empty::Why::Filtered));
        activate::<EmptyButton>(&mut app, |b| *b == EmptyButton::ResetFilters);
        app.update();
        assert_eq!(state(&mut app), None, "Reset filters brings the list back");
    }

    /// Escape with nothing to close or clear goes back to the main menu: there is no Home
    /// button (m5 B8).
    #[test]
    fn escape_goes_back_to_the_main_menu() {
        let mut app = screen();
        tap(&mut app, KeyCode::Escape);
        app.update();
        assert_eq!(*app.world().resource::<State<AppScreen>>().get(), AppScreen::Menu);
        assert!(app.should_exit().is_none());
    }

    /// Holding Down runs through the list (more than ten steps in a second); a tap moves one
    /// row; Page Down, End and Home jump; the mouse's Back button leaves for the menu (#2081).
    #[test]
    fn held_keys_repeat_and_page_keys_jump() {
        use bevy::time::TimeUpdateStrategy;
        let mut app = screen();
        app.insert_resource(TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs_f32(1.0 / 60.0),
        ));
        let pick = |app: &App| *app.world().resource::<Selection>();
        let start = pick(&app);
        crate::audio::ui::clear_queue_for_tests();
        tap(&mut app, KeyCode::ArrowDown);
        assert_eq!(
            crate::audio::ui::take_for_tests(),
            [crate::audio::ui::UiSound::Move],
            "a key step ticks once (#2099)"
        );
        for _ in 0..30 {
            app.update();
        }
        let one = pick(&app);
        assert_eq!(
            one,
            list::step(
                &app.world().resource::<Shown>().order(),
                &maps(&app),
                start,
                KeyCode::ArrowDown
            ),
            "a tap moves one row"
        );
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::ArrowDown);
        let (mut moves, mut last) = (0, one);
        for _ in 0..60 {
            app.update();
            app.world_mut().resource_mut::<ButtonInput<KeyCode>>().clear();
            let now = pick(&app);
            moves += usize::from(now != last);
            last = now;
        }
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(KeyCode::ArrowDown);
        app.update();
        assert!(moves > 10, "held for a second: {moves} rows");

        let order = app.world().resource::<Shown>().order();
        tap(&mut app, KeyCode::Home);
        app.update();
        assert_eq!(
            pick(&app),
            Selection {
                game: order[0],
                map: 0
            }
        );
        tap(&mut app, KeyCode::PageDown);
        app.update();
        assert_eq!(pick(&app).game, order[list::PAGE.min(order.len() - 1)]);
        tap(&mut app, KeyCode::End);
        app.update();
        assert_eq!(pick(&app).game, *order.last().unwrap());

        app.init_resource::<ButtonInput<MouseButton>>();
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Back);
        app.update();
        app.update();
        assert_eq!(*app.world().resource::<State<AppScreen>>().get(), AppScreen::Menu);
    }

    fn maps(app: &App) -> Vec<usize> {
        list::map_counts(app.world().resource::<Library>(), false)
    }

    /// The wheel and a drag over the list scroll it and leave the selection alone, as osu!'s
    /// carousel; a click at the end of a drag picks nothing; over the Details side the wheel
    /// does nothing (#2081).
    #[test]
    fn the_wheel_and_a_drag_scroll_the_list_only() {
        use bevy::camera::NormalizedRenderTarget;
        use bevy::input::mouse::MouseScrollUnit;
        use bevy::input::touch::TouchPhase;
        use bevy::picking::backend::HitData;
        use bevy::picking::events::{Pointer, PointerClick, PointerDrag, PointerPress, PointerScroll};
        use bevy::picking::pointer::{Location, PointerButton, PointerId};
        use bevy::window::WindowRef;

        let mut app = screen();
        let pointer = || {
            Pointer::new(
                PointerId::Mouse,
                Location {
                    target: NormalizedRenderTarget::Window(
                        WindowRef::Entity(Entity::PLACEHOLDER)
                            .normalize(None)
                            .unwrap_or_else(|| unreachable!()),
                    ),
                    position: Vec2::ZERO,
                },
            )
        };
        let hit = || HitData::new(Entity::PLACEHOLDER, 0.0, None, None);
        let notch = |app: &mut App, entity: Entity, y: f32| {
            app.world_mut().trigger(PointerScroll {
                entity,
                pointer: pointer(),
                unit: MouseScrollUnit::Line,
                x: 0.0,
                y,
                hit: hit(),
                phase: TouchPhase::Moved,
            });
            app.update();
        };
        let panels: Vec<(Entity, usize)> = app
            .world_mut()
            .query::<(Entity, &GamePanel)>()
            .iter(app.world())
            .map(|(e, p)| (e, p.0))
            .collect();
        let (panel, _) = panels[0];
        // A long library: the fixtures fit on one screen, so give the list room to scroll.
        app.world_mut().resource_mut::<list::ListScroll>().lowest = -1000.0;
        let start = *app.world().resource::<Selection>();
        let y = |app: &App| app.world().resource::<list::ListScroll>().y;
        let y0 = y(&app);
        notch(&mut app, panel, -1.0);
        assert_eq!(y(&app), y0 - list::WHEEL_STEP, "one notch scrolls down");
        assert_eq!(*app.world().resource::<Selection>(), start, "and picks nothing");
        notch(&mut app, panel, 1.0);
        assert_eq!(y(&app), y0, "and back up");
        notch(&mut app, panel, 1.0);
        assert_eq!(
            y(&app),
            0.0f32.min(y0 + list::WHEEL_STEP).max(y0),
            "never past the top"
        );

        let side = app
            .world_mut()
            .query_filtered::<Entity, With<hero::HeroSlot>>()
            .iter(app.world())
            .next()
            .expect("the Details side");
        let before = y(&app);
        notch(&mut app, side, -1.0);
        assert_eq!(y(&app), before, "not over the side");

        // Press, drag up 50 px, release over another game: the list moved, nothing was picked.
        let (other, other_game) = *panels.iter().find(|(_, g)| *g != start.game).expect("two games");
        app.world_mut().trigger(PointerPress {
            entity: panel,
            pointer: pointer(),
            button: PointerButton::Primary,
            hit: hit(),
            count: 1,
        });
        app.world_mut().trigger(PointerDrag {
            entity: panel,
            pointer: pointer(),
            button: PointerButton::Primary,
            distance: Vec2::new(0.0, -50.0),
            delta: Vec2::new(0.0, -50.0),
        });
        app.update();
        assert_eq!(y(&app), (before - 50.0).max(-1000.0), "the list follows the drag");
        app.world_mut().trigger(PointerClick {
            entity: other,
            pointer: pointer(),
            button: PointerButton::Primary,
            hit: hit(),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
        app.update();
        assert_eq!(
            *app.world().resource::<Selection>(),
            start,
            "the drag's release picks nothing"
        );

        // A plain click still picks.
        app.world_mut().trigger(PointerPress {
            entity: other,
            pointer: pointer(),
            button: PointerButton::Primary,
            hit: hit(),
            count: 1,
        });
        app.world_mut().trigger(PointerClick {
            entity: other,
            pointer: pointer(),
            button: PointerButton::Primary,
            hit: hit(),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
        app.update();
        assert_eq!(app.world().resource::<Selection>().game, other_game);
    }

    /// Presses and releases `key` over one frame.
    fn tap(app: &mut App, key: KeyCode) {
        app.world_mut().resource_mut::<ButtonInput<KeyCode>>().press(key);
        app.update();
        let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        input.release(key);
        input.clear();
    }

    /// Puts `name` in the new collection field, as typing does.
    fn name_collection(app: &mut App, name: &str) {
        let world = app.world_mut();
        let mut fields =
            world.query_filtered::<&mut bevy::text::EditableText, With<collections::NameField>>();
        for mut field in fields.iter_mut(world) {
            *field = bevy::text::EditableText::new(name);
        }
    }

    /// The Favorite toggle, a named collection and the Collections filter (#105).
    #[test]
    fn favorites_and_collections_come_from_the_left_side_and_filter_the_list() {
        use crate::ui::widgets::Chip;
        use collections::{Collections, CreateButton, Favorite, FavoriteLabel, Member, Pick};
        let mut app = screen();
        *app.world_mut().resource_mut::<Selection>() = Selection { game: 3, map: 0 };
        app.update();
        assert_eq!(app.world().resource::<Library>().games[3].id, "demo_maps");

        activate::<Favorite>(&mut app, |_| true);
        assert!(
            app.world().resource::<Collections>().is_favorite("demo_maps"),
            "the toggle favorites the selected game"
        );
        let label = {
            let world = app.world_mut();
            world
                .query_filtered::<&Text, With<FavoriteLabel>>()
                .iter(world)
                .map(|t| t.0.clone())
                .collect::<Vec<_>>()
        };
        assert!(label.iter().any(|l| l.contains("Favorited")), "{label:?}");

        app.world_mut().resource_mut::<Filters>().collection = Some(Pick::Favorites);
        app.update();
        assert_eq!(
            app.world().resource::<Shown>().order(),
            [3],
            "the filter keeps only the favorite"
        );

        app.world_mut().resource_mut::<Filters>().collection = None;
        app.update();
        name_collection(&mut app, "Warmups");
        activate::<CreateButton>(&mut app, |_| true);
        app.update();
        let lists = app.world().resource::<Collections>();
        assert_eq!(lists.names(), ["Warmups"]);
        assert!(
            lists.contains(&Pick::Named("Warmups".into()), "demo_maps"),
            "the selected game joins the new collection"
        );

        app.world_mut().resource_mut::<Filters>().collection = Some(Pick::Named("Warmups".into()));
        app.update();
        assert_eq!(
            app.world().resource::<Shown>().order(),
            [3],
            "the filter keeps the collection's games"
        );

        let on = {
            let world = app.world_mut();
            world
                .query::<(&Member, &Chip)>()
                .iter(world)
                .find(|(m, _)| m.0 == "Warmups")
                .map(|(_, chip)| chip.on)
        };
        assert_eq!(on, Some(true), "the new collection's chip is on");
        activate::<Member>(&mut app, |m| m.0 == "Warmups");
        app.update();
        assert!(
            !app.world()
                .resource::<Collections>()
                .contains(&Pick::Named("Warmups".into()), "demo_maps"),
            "the chip takes the game out"
        );
        app.update();
        assert!(
            app.world().resource::<Shown>().order().is_empty(),
            "the filter now finds nothing"
        );
    }

    /// The name field's text.
    fn field_text(app: &mut App) -> String {
        let world = app.world_mut();
        world
            .query_filtered::<&bevy::text::EditableText, With<collections::NameField>>()
            .iter(world)
            .map(|field| field.value().to_string())
            .next()
            .unwrap_or_default()
    }

    /// A named collection is renamed and deleted from its Collections menu, keeping its games
    /// and the favorites (#1495).
    #[test]
    fn a_collection_renames_and_deletes_from_the_collections_menu() {
        use collections::{Collections, CreateButton, CreateLabel, Pick, Renaming};
        use controls::{Control, Pick as Option};
        let mut app = screen();
        *app.world_mut().resource_mut::<Selection>() = Selection { game: 3, map: 0 };
        app.update();
        activate::<collections::Favorite>(&mut app, |_| true);
        name_collection(&mut app, "Warmups");
        activate::<CreateButton>(&mut app, |_| true);
        app.update();
        app.world_mut().resource_mut::<Filters>().collection = Some(Pick::Named("Warmups".into()));
        app.update();

        // Collections -> Rename "Warmups": the field holds the old name, the button says Rename.
        activate::<Control>(&mut app, |c| *c == Control::Collections);
        activate::<Option>(
            &mut app,
            |p| matches!(p, Option::Rename(name) if name == "Warmups"),
        );
        assert_eq!(app.world().resource::<Renaming>().0.as_deref(), Some("Warmups"));
        assert_eq!(field_text(&mut app), "Warmups");
        let label = {
            let world = app.world_mut();
            world
                .query_filtered::<&Text, With<CreateLabel>>()
                .iter(world)
                .map(|t| t.0.clone())
                .collect::<Vec<_>>()
        };
        assert!(label.iter().any(|l| l == "Rename"), "{label:?}");

        name_collection(&mut app, "Practice");
        activate::<CreateButton>(&mut app, |_| true);
        app.update();
        let lists = app.world().resource::<Collections>();
        assert_eq!(lists.names(), ["Practice"]);
        assert!(
            lists.contains(&Pick::Named("Practice".into()), "demo_maps"),
            "renaming kept the game"
        );
        assert!(app.world().resource::<Renaming>().0.is_none());
        assert_eq!(
            app.world().resource::<Filters>().collection,
            Some(Pick::Named("Practice".into())),
            "the filter follows the new name"
        );
        assert_eq!(app.world().resource::<Shown>().order(), [3]);

        // Collections -> Delete "Practice": the list goes, the games and the favorite stay.
        activate::<Control>(&mut app, |c| *c == Control::Collections);
        activate::<Option>(
            &mut app,
            |p| matches!(p, Option::Delete(name) if name == "Practice"),
        );
        app.update();
        assert_eq!(
            app.world().resource::<Collections>().names(),
            ["Practice"],
            "it asks first (#1934)"
        );
        activate::<crate::ui::confirm::Answer>(&mut app, |a| *a == crate::ui::confirm::Answer::Confirm);
        app.update();
        let lists = app.world().resource::<Collections>();
        assert!(lists.names().is_empty());
        assert!(lists.is_favorite("demo_maps"), "the favorite stays");
        assert_eq!(
            app.world().resource::<Filters>().collection,
            None,
            "the filter falls back to Any"
        );
        assert_eq!(
            app.world().resource::<Shown>().order().len(),
            10,
            "the games are still in the library"
        );
        app.world_mut().resource_mut::<Filters>().collection = Some(Pick::Favorites);
        app.update();
        assert_eq!(
            app.world().resource::<Shown>().order(),
            [3],
            "the Favorites filter still finds the favorite"
        );
    }

    /// The Mods button opens the sheet; Sudden Death and Slow motion turn the header Unranked
    /// with the reason; Back and Done keep the picks on the Mods button (#497, #2090).
    #[test]
    fn the_mod_sheet_picks_mods_and_says_where_the_run_counts() {
        use crate::mods::RunMods;
        use mod_sheet::{Sheet, SheetButton};
        let mut app = screen();
        assert!(!app.world().resource::<Sheet>().open);
        activate::<SheetButton>(&mut app, |b| *b == SheetButton::Mods);
        assert!(app.world().resource::<Sheet>().open);
        app.update();
        assert!(header_words(&mut app).contains("RANKED"), "ranked with no mods");

        activate::<mod_sheet::Card>(&mut app, |c| c.0 == iwbtg_sim::mods::Mod::SuddenDeath);
        app.update();
        assert_eq!(app.world().resource::<RunMods>().0.codes(), "SD");
        let words = header_words(&mut app);
        assert!(words.contains("+ SD"), "{words}");

        activate::<mod_sheet::Card>(&mut app, |c| c.0 == iwbtg_sim::mods::Mod::SlowMotion);
        app.update();
        let words = header_words(&mut app);
        assert!(words.contains("UNRANKED"), "{words}");
        assert!(words.contains("Slow motion 75% is a practice assist"), "{words}");

        activate::<SheetButton>(&mut app, |b| *b == SheetButton::Back);
        assert_eq!(
            app.world().resource::<RunMods>().0.codes(),
            "SD+SL",
            "Back keeps the picks, as osu! (#2090)"
        );
        assert!(!app.world().resource::<Sheet>().open);

        activate::<SheetButton>(&mut app, |b| *b == SheetButton::Mods);
        activate::<mod_sheet::Card>(&mut app, |c| c.0 == iwbtg_sim::mods::Mod::SlowMotion);
        activate::<SheetButton>(&mut app, |b| *b == SheetButton::Done);
        app.update();
        assert_eq!(app.world().resource::<RunMods>().0.codes(), "SD");
        assert!(
            header_words(&mut app).contains("|SD|"),
            "the Mods button shows SD"
        );
    }

    /// A right-click on a game picks it and opens its menu; Favorite flips it, Escape closes
    /// the menu only, and a right-click never plays (#2094).
    #[test]
    fn a_right_click_opens_the_game_menu() {
        use bevy::camera::NormalizedRenderTarget;
        use bevy::picking::backend::HitData;
        use bevy::picking::events::{Pointer, PointerClick};
        use bevy::picking::pointer::{Location, PointerButton, PointerId};
        use bevy::window::WindowRef;
        let mut app = screen();
        let start = *app.world().resource::<Selection>();
        let (other, index) = app
            .world_mut()
            .query::<(Entity, &GamePanel)>()
            .iter(app.world())
            .find(|(_, g)| g.0 != start.game)
            .map(|(e, g)| (e, g.0))
            .unwrap();
        app.world_mut().trigger(PointerClick {
            entity: other,
            pointer: Pointer::new(
                PointerId::Mouse,
                Location {
                    target: NormalizedRenderTarget::Window(
                        WindowRef::Entity(Entity::PLACEHOLDER)
                            .normalize(None)
                            .unwrap_or_else(|| unreachable!()),
                    ),
                    position: Vec2::ZERO,
                },
            ),
            button: PointerButton::Secondary,
            hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
        app.update();
        assert_eq!(
            app.world().resource::<Selection>().game,
            index,
            "it picks the game"
        );
        let items: Vec<game_menu::Item> = app
            .world_mut()
            .query::<&game_menu::Item>()
            .iter(app.world())
            .copied()
            .collect();
        assert!(items.contains(&game_menu::Item::Play) && items.contains(&game_menu::Item::Favorite));
        activate::<game_menu::Item>(&mut app, |i| *i == game_menu::Item::Favorite);
        app.update();
        let id = app.world().resource::<Library>().games[index].id.clone();
        assert!(
            app.world()
                .resource::<collections::Collections>()
                .is_favorite(&id)
        );
        assert!(!game_menu_open(&mut app), "a pick closes it");
        assert!(
            app.world().get_resource::<crate::shell::PendingStart>().is_none(),
            "a right-click never plays"
        );

        // Escape closes the menu and leaves game select where it is.
        app.world_mut().trigger(PointerClick {
            entity: other,
            pointer: Pointer::new(
                PointerId::Mouse,
                Location {
                    target: NormalizedRenderTarget::Window(
                        WindowRef::Entity(Entity::PLACEHOLDER)
                            .normalize(None)
                            .unwrap_or_else(|| unreachable!()),
                    ),
                    position: Vec2::ZERO,
                },
            ),
            button: PointerButton::Secondary,
            hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
        app.update();
        assert!(game_menu_open(&mut app));
        // Show controls turns to the Details tab, which lists them.
        assert_ne!(*app.world().resource::<ranking::Tab>(), ranking::Tab::Details);
        activate::<game_menu::Item>(&mut app, |i| *i == game_menu::Item::Controls);
        app.update();
        assert_eq!(*app.world().resource::<ranking::Tab>(), ranking::Tab::Details);
        assert!(!game_menu_open(&mut app));

        // Escape closes the menu and leaves game select where it is.
        app.world_mut().trigger(PointerClick {
            entity: other,
            pointer: Pointer::new(
                PointerId::Mouse,
                Location {
                    target: NormalizedRenderTarget::Window(
                        WindowRef::Entity(Entity::PLACEHOLDER)
                            .normalize(None)
                            .unwrap_or_else(|| unreachable!()),
                    ),
                    position: Vec2::ZERO,
                },
            ),
            button: PointerButton::Secondary,
            hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
        app.update();
        assert!(game_menu_open(&mut app));
        tap(&mut app, KeyCode::Escape);
        app.update();
        assert!(!game_menu_open(&mut app));
        assert_eq!(
            *app.world().resource::<State<AppScreen>>().get(),
            AppScreen::Select
        );
    }

    /// Details lists a game's extra actions with their keys and follows a rebind made in
    /// Settings (#2102).
    #[test]
    fn details_follow_a_rebind() {
        crate::testkit::init();
        let mut app = screen();
        app.init_resource::<crate::settings_screen::Overlay>();
        crate::settings::set_memory(|s| s.bindings = Default::default());
        let game = app
            .world()
            .resource::<Library>()
            .games
            .iter()
            .position(|g| g.details.controls[0].as_deref() == Some("Teleport"))
            .expect("a fixture labels extra1");
        *app.world_mut().resource_mut::<Selection>() = Selection { game, map: 0 };
        *app.world_mut().resource_mut::<ranking::Tab>() = ranking::Tab::Details;
        app.update();
        app.update();
        let texts = |app: &mut App| -> Vec<String> {
            let mut q = app.world_mut().query::<&Text>();
            q.iter(app.world()).map(|t| t.0.clone()).collect()
        };
        assert!(
            !texts(&mut app).iter().any(|t| t.contains("Teleport (F5)")),
            "not bound to F5 yet"
        );
        let mut config = crate::bindings::Config::default();
        config.set("extra1=F5").unwrap();
        crate::settings::set_memory(|s| s.bindings = config.to_table());
        app.world_mut()
            .resource_mut::<crate::settings_screen::Overlay>()
            .set_changed();
        app.update();
        app.update();
        let now = texts(&mut app);
        crate::settings::set_memory(|s| s.bindings = Default::default());
        assert!(
            now.iter().any(|t| t.contains("Teleport (F5)")),
            "the new key shows: {now:?}"
        );
    }

    /// The toolbar's mode switch rebuilds the list and footer in place: no camera is spawned, the
    /// toolbar and hero stay, Classic has no map rows and Time Attack gets them back (#2107).
    #[test]
    fn a_mode_switch_rebuilds_in_place() {
        let mut app = screen();
        app.insert_resource(Mode::TimeAttack);
        app.update();
        app.update();
        let count = |app: &mut App, f: fn(&mut World) -> Vec<Entity>| f(app.world_mut());
        fn cameras(w: &mut World) -> Vec<Entity> {
            w.query_filtered::<Entity, With<Camera>>().iter(w).collect()
        }
        fn toolbars(w: &mut World) -> Vec<Entity> {
            w.query_filtered::<Entity, With<crate::ui::toolbar::Toolbar>>()
                .iter(w)
                .collect()
        }
        fn heroes(w: &mut World) -> Vec<Entity> {
            w.query_filtered::<Entity, With<hero::HeroSlot>>()
                .iter(w)
                .collect()
        }
        fn map_rows(w: &mut World) -> Vec<Entity> {
            w.query_filtered::<Entity, With<MapPanel>>().iter(w).collect()
        }
        let before = (
            count(&mut app, cameras),
            count(&mut app, toolbars),
            count(&mut app, heroes),
        );
        assert!(!count(&mut app, map_rows).is_empty(), "Time Attack lists maps");
        *app.world_mut().resource_mut::<Mode>() = Mode::Classic;
        app.update();
        app.update();
        assert_eq!(
            (
                count(&mut app, cameras),
                count(&mut app, toolbars),
                count(&mut app, heroes)
            ),
            before,
            "camera, toolbar and hero stay"
        );
        assert!(count(&mut app, map_rows).is_empty(), "Classic has no map rows");
        assert_eq!(
            *app.world().resource::<State<AppScreen>>().get(),
            AppScreen::Select
        );
        *app.world_mut().resource_mut::<Mode>() = Mode::TimeAttack;
        app.update();
        app.update();
        assert!(!count(&mut app, map_rows).is_empty(), "the maps come back");
        assert_eq!(
            app.world_mut()
                .query_filtered::<Entity, With<footer::Bar>>()
                .iter(app.world())
                .count(),
            1,
            "one footer"
        );
    }

    fn game_menu_open(app: &mut App) -> bool {
        app.world_mut()
            .query_filtered::<(), With<game_menu::GameMenu>>()
            .iter(app.world())
            .count()
            > 0
    }

    /// The arrows move the focus over the open sheet's cards, by column and row; Left and Right
    /// on Slow motion step its speed (#2090).
    #[test]
    fn the_arrows_walk_the_mod_cards() {
        use iwbtg_sim::mods::Mod;
        use mod_sheet::{Card, SheetButton};
        let mut app = screen();
        activate::<SheetButton>(&mut app, |b| *b == SheetButton::Mods);
        app.update();
        let focused = |app: &mut App| {
            let e = app.world().resource::<bevy::input_focus::InputFocus>().get()?;
            app.world().get::<Card>(e).map(|c| c.0)
        };
        tap(&mut app, KeyCode::ArrowDown);
        let first = focused(&mut app).expect("a card has the focus");
        tap(&mut app, KeyCode::ArrowRight);
        let next = focused(&mut app).unwrap();
        assert_ne!(first, next, "Right goes to the next column");
        tap(&mut app, KeyCode::ArrowLeft);
        assert_eq!(focused(&mut app), Some(first));
        // Walk to Slow motion: the Practice column.
        for _ in 0..2 {
            tap(&mut app, KeyCode::ArrowRight);
        }
        for _ in 0..6 {
            if focused(&mut app) == Some(Mod::SlowMotion) {
                break;
            }
            tap(&mut app, KeyCode::ArrowDown);
        }
        assert_eq!(focused(&mut app), Some(Mod::SlowMotion));
        let before = app.world().resource::<crate::practice::SlowSpeed>().0;
        tap(&mut app, KeyCode::ArrowLeft);
        assert!(app.world().resource::<crate::practice::SlowSpeed>().0 < before);
        assert_eq!(focused(&mut app), Some(Mod::SlowMotion), "the focus stays");
    }

    /// Delete on a game in the player's folder removes nothing and says why, in the player's
    /// language; game select stays open (#2094).
    #[test]
    fn delete_on_a_folder_game_only_says_why() {
        let mut app = screen();
        crate::ui::notice::clear_queue_for_tests();
        // Off the search field (Delete there edits its text).
        app.world_mut().resource_mut::<InputFocus>().clear();
        tap(&mut app, KeyCode::Delete);
        app.update();
        let posted = crate::ui::notice::queued_for_tests();
        assert!(
            posted.iter().any(|(_, m)| m.contains("is in a folder")),
            "{posted:?}"
        );
        let dialogs = app
            .world_mut()
            .query_filtered::<(), With<crate::ui::confirm::ConfirmDialog>>()
            .iter(app.world())
            .count();
        assert_eq!(dialogs, 0, "nothing to confirm");
        assert_eq!(
            *app.world().resource::<State<AppScreen>>().get(),
            AppScreen::Select
        );
    }

    /// F1 opens Mods, F2 picks at random (the selection changes once, at the end of the spin),
    /// Shift+F2 goes back, F3 opens Options (#2113).
    #[test]
    fn function_keys_open_mods_pick_random_and_rewind() {
        use bevy::time::TimeUpdateStrategy;
        let mut app = screen();
        app.insert_resource(TimeUpdateStrategy::ManualDuration(
            std::time::Duration::from_secs_f32(1.0 / 60.0),
        ))
        .insert_resource(crate::settings_screen::Overlay::default());
        tap(&mut app, KeyCode::F1);
        assert!(app.world().resource::<mod_sheet::Sheet>().open, "F1 opens Mods");
        tap(&mut app, KeyCode::F1);
        assert!(!app.world().resource::<mod_sheet::Sheet>().open, "and closes it");

        let start = *app.world().resource::<Selection>();
        tap(&mut app, KeyCode::F2);
        let mut changes = 0;
        let mut last = start;
        for _ in 0..40 {
            app.update();
            let now = *app.world().resource::<Selection>();
            changes += usize::from(now != last);
            last = now;
        }
        assert_ne!(last, start, "F2 picked another game");
        assert!(
            changes <= 1,
            "the selection changed once, not per spin step ({changes})"
        );
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::ShiftLeft);
        tap(&mut app, KeyCode::F2);
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(KeyCode::ShiftLeft);
        app.update();
        assert_eq!(*app.world().resource::<Selection>(), start, "Shift+F2 goes back");

        tap(&mut app, KeyCode::F3);
        assert!(
            app.world().resource::<crate::settings_screen::Overlay>().open,
            "F3 opens Options"
        );
    }

    /// Mod keys flip mods while the sheet is open; Escape and a click on the dim close it and
    /// keep the picks (#2090).
    #[test]
    fn the_mod_sheet_keeps_its_picks_however_it_closes() {
        use crate::mods::RunMods;
        use bevy::camera::NormalizedRenderTarget;
        use bevy::picking::backend::HitData;
        use bevy::picking::events::{Pointer, PointerClick};
        use bevy::picking::pointer::{Location, PointerButton, PointerId};
        use bevy::window::WindowRef;
        use mod_sheet::{Sheet, SheetButton};
        let mut app = screen();
        activate::<SheetButton>(&mut app, |b| *b == SheetButton::Mods);
        app.update();
        tap(&mut app, KeyCode::KeyQ);
        tap(&mut app, KeyCode::KeyA);
        app.update();
        assert_eq!(
            app.world().resource::<RunMods>().0.codes(),
            "SD+NB",
            "Q and A flip SD and NB"
        );
        tap(&mut app, KeyCode::Escape);
        app.update();
        assert!(!app.world().resource::<Sheet>().open);
        assert_eq!(
            app.world().resource::<RunMods>().0.codes(),
            "SD+NB",
            "Escape keeps them"
        );
        tap(&mut app, KeyCode::KeyQ);
        app.update();
        assert_eq!(
            app.world().resource::<RunMods>().0.codes(),
            "SD+NB",
            "closed: Q is not a mod key"
        );

        activate::<SheetButton>(&mut app, |b| *b == SheetButton::Mods);
        app.update();
        tap(&mut app, KeyCode::KeyQ);
        let dim = app
            .world_mut()
            .query_filtered::<Entity, With<mod_sheet::Dim>>()
            .single(app.world())
            .expect("the dim");
        app.world_mut().trigger(PointerClick {
            entity: dim,
            pointer: Pointer::new(
                PointerId::Mouse,
                Location {
                    target: NormalizedRenderTarget::Window(
                        WindowRef::Entity(Entity::PLACEHOLDER)
                            .normalize(None)
                            .unwrap_or_else(|| unreachable!()),
                    ),
                    position: Vec2::ZERO,
                },
            ),
            button: PointerButton::Primary,
            hit: HitData::new(Entity::PLACEHOLDER, 0.0, None, None),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
        app.update();
        assert!(!app.world().resource::<Sheet>().open, "a click outside closes it");
        assert_eq!(
            app.world().resource::<RunMods>().0.codes(),
            "NB",
            "and keeps the picks"
        );
    }

    /// Enter and a click start the picked map's id; a game that did not read has none (#880).
    #[test]
    fn the_picked_map_is_started_by_its_id() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/maps.pkg");
        let (info, _) = library::read(&path);
        assert_eq!(map_id(&info, 0).as_deref(), Some("medium"));
        assert_eq!(map_id(&info, 1).as_deref(), Some("hard"));
        assert_eq!(map_id(&info, 9), None);
    }

    /// A press outside an open dropdown closes it and its click does nothing else; with no
    /// menu open a click works as before (#899).
    #[test]
    fn a_click_outside_a_dropdown_only_closes_it() {
        use bevy::camera::NormalizedRenderTarget;
        use bevy::picking::backend::HitData;
        use bevy::picking::events::{Pointer, PointerClick, PointerPress};
        use bevy::picking::pointer::{Location, PointerButton, PointerId};
        use bevy::window::WindowRef;

        let mut app = screen();
        let pointer = || {
            Pointer::new(
                PointerId::Mouse,
                Location {
                    target: NormalizedRenderTarget::Window(
                        WindowRef::Entity(Entity::PLACEHOLDER)
                            .normalize(None)
                            .unwrap_or_else(|| unreachable!()),
                    ),
                    position: Vec2::ZERO,
                },
            )
        };
        let hit = || HitData::new(Entity::PLACEHOLDER, 0.0, None, None);
        let press = |app: &mut App, entity: Entity| {
            app.world_mut().trigger(PointerPress {
                entity,
                pointer: pointer(),
                button: PointerButton::Primary,
                hit: hit(),
                count: 1,
            });
        };
        let click = |app: &mut App, entity: Entity| {
            app.world_mut().trigger(PointerClick {
                entity,
                pointer: pointer(),
                button: PointerButton::Primary,
                hit: hit(),
                duration: std::time::Duration::ZERO,
                count: 1,
            });
        };
        let open_menus = |app: &mut App| {
            let world = app.world_mut();
            world.query::<&controls::Menu>().iter(world).count()
        };
        let (sort, game) = {
            let world = app.world_mut();
            let sort = world
                .query::<(Entity, &controls::Control)>()
                .iter(world)
                .find(|(_, c)| **c == controls::Control::Sort)
                .map(|(e, _)| e)
                .unwrap();
            let game = world
                .query::<(Entity, &list::GamePanel)>()
                .iter(world)
                .find(|(_, g)| g.0 == 3)
                .map(|(e, _)| e)
                .unwrap();
            (sort, game)
        };
        let before = *app.world().resource::<Selection>();
        assert_ne!(before.game, 3);

        app.world_mut()
            .trigger(bevy::ui_widgets::Activate { entity: sort });
        app.update();
        assert_eq!(
            open_menus(&mut app),
            2,
            "the control opens its menu and a catcher"
        );

        // The catcher is the pickable thing under the pointer on bare backdrop (and over the
        // list), so a press there is a press on it.
        let catcher = {
            let world = app.world_mut();
            world
                .query_filtered::<Entity, With<controls::Catcher>>()
                .single(world)
                .expect("an open menu has a catcher")
        };
        press(&mut app, catcher);
        app.update();
        assert_eq!(
            open_menus(&mut app),
            0,
            "a press on the backdrop closes the menu and its catcher"
        );
        // The press ended on the catcher, which is gone: no click reaches the game beneath.
        assert_eq!(
            *app.world().resource::<Selection>(),
            before,
            "and selects no game"
        );

        app.world_mut()
            .trigger(bevy::ui_widgets::Activate { entity: sort });
        app.update();
        assert_eq!(open_menus(&mut app), 2, "the menu and its catcher");
        app.world_mut()
            .trigger(bevy::ui_widgets::Activate { entity: sort });
        app.update();
        assert_eq!(open_menus(&mut app), 0, "a second click on the control closes it");

        press(&mut app, game);
        click(&mut app, game);
        assert_eq!(
            app.world().resource::<Selection>().game,
            3,
            "the next click works as before"
        );
    }

    /// The preview voices' start positions.
    fn preview_starts(app: &mut App) -> Vec<f64> {
        let world = app.world_mut();
        world
            .query::<&bevy::audio::PlaybackSettings>()
            .iter(world)
            .map(|s| s.start_position.map_or(0.0, |d| d.as_secs_f64()))
            .collect()
    }

    /// #49: the pick's `[preview]` plays from its start; a new pick replaces it, and leaving
    /// select fades it out.
    #[test]
    fn the_pick_plays_its_preview_and_leaving_stops_it() {
        let mut app = screen();
        let wait = |app: &mut App, want: &[f64]| {
            for _ in 0..2000 {
                app.update();
                if preview_starts(app) == want {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            panic!("the preview never played {want:?}: {:?}", preview_starts(app));
        };
        // The first fixture, `audio.pkg`, starts at 12 s.
        wait(&mut app, &[12.0]);
        assert_eq!(
            app.world()
                .resource::<crate::ui::toolbar::NowPlaying>()
                .0
                .as_deref(),
            Some("Demo room · theme")
        );
        // `rooms.pkg` replaces it with its own clip.
        app.world_mut().resource_mut::<Selection>().game = 5;
        wait(&mut app, &[3.0]);
        assert_eq!(
            app.world()
                .resource::<crate::ui::toolbar::NowPlaying>()
                .0
                .as_deref(),
            Some("Rooms fixture · theme")
        );
        // Leaving select clears the item and fades the voice out (#2100): it is still there on
        // the next frame and gone after the fade.
        app.world_mut()
            .resource_mut::<NextState<AppScreen>>()
            .set(AppScreen::Menu);
        app.update();
        app.update();
        assert_eq!(app.world().resource::<crate::ui::toolbar::NowPlaying>().0, None);
        assert_eq!(preview_starts(&mut app), vec![3.0], "fading, not cut");
        wait(&mut app, &[]);

        // The menu plays its game's track (the game its key art came from) and names it.
        let audio = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/audio.pkg");
        app.world_mut().insert_resource(preview::MenuMusic {
            path: audio,
            track: "theme".into(),
            start: 12.0,
            text: "Demo room · theme".into(),
        });
        wait(&mut app, &[12.0]);
        assert_eq!(
            app.world()
                .resource::<crate::ui::toolbar::NowPlaying>()
                .0
                .as_deref(),
            Some("Demo room · theme")
        );
    }
}
