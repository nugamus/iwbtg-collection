//! Importing packages (docs/ARCHITECTURE.md, #36).
//!
//! - An `.iwbz` the client opens (from the command line, which is also what an OS file
//!   association calls) is kept in the library, `library/<id>.iwbz` in the data folder, and game
//!   select lists the library beside its folder ([`library_packages`]; a `Delete` there removes
//!   the copied file, [`forget`]).
//! - A package dropped on the window (an `.iwbz` file or a package folder) opens in the same
//!   window, from the select screen or during a run (`shell::start_drop`, #841, #1444): the
//!   package opens and its sprites decode on a worker, so the run in progress keeps ticking
//!   until the new one commits, and then it ends as when it is left (its replay and stats are
//!   finished on `OnExit(Run)`); the client keeps the flags it started with. A drop that does
//!   not open shows a notice with the file's name and why (`ui::notice`, #648) and nothing
//!   changes. While a file is held over the window, a card says what dropping it does. An
//!   isolated test run keeps and shows nothing.

use std::path::{Path, PathBuf};

use bevy::prelude::*;
use bevy::window::FileDragAndDrop;

use crate::package::{self, OpenError};
use crate::shell::{
    self, AppScreen, InRun, LoadedPackage, StartError, StartFailed, StartFailure, StartSource,
};
use crate::storage::{self, Store};
use crate::ui::notice;
use crate::ui::widgets::text;
use crate::ui::{fonts::Type, tokens};

/// Keeps each opened `.iwbz` and opens dropped packages.
pub struct ImportPlugin {
    /// False for an isolated test run, which leaves no trace on the machine.
    pub keep: bool,
}

/// The import's place in the module list (main.rs): its plugin. An isolated test run keeps nothing.
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = crate::registration::NoArgs;

    fn add(
        app: &mut bevy::prelude::App,
        _args: crate::registration::NoArgs,
        _startup: &crate::registration::Startup,
    ) {
        app.add_plugins(ImportPlugin { keep: true });
    }
}

impl Plugin for ImportPlugin {
    fn build(&self, app: &mut App) {
        // A package file on disk can be copied into the library; the browser fetched its package
        // and has no file to copy (web.rs, #29).
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        if self.keep {
            app.add_systems(OnEnter(AppScreen::Run), keep_opened.in_set(InRun));
        }
        app.init_resource::<Hovering>()
            // `drop_failed` reads it; tests add this plugin without `ShellPlugin`.
            .add_message::<StartFailed>()
            .add_systems(
                Update,
                (
                    track_hover,
                    draw_hover.after(track_hover),
                    open_dropped,
                    drop_failed,
                ),
            );
        // A second launch hands its file to this instance (#647); the browser has no such launch.
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        app.add_systems(Update, open_handed_over);
        app.init_resource::<Picker>().add_systems(Update, open_picked);
    }
}

/// The file picker behind Add game… (#2104): `pick` asks the player for a game file (the
/// system's open dialog, on a thread of its own so the window keeps drawing); the answer opens as
/// a drop does. A test swaps `pick` for a stub.
#[derive(Resource)]
pub struct Picker {
    pub pick: fn() -> Option<PathBuf>,
    arriving: Option<std::sync::Mutex<std::sync::mpsc::Receiver<Option<PathBuf>>>>,
}

impl Default for Picker {
    fn default() -> Self {
        Picker {
            pick: system_dialog,
            arriving: None,
        }
    }
}

/// Whether this build can show a file picker (the browser cannot: no Add game… there).
pub const CAN_PICK: bool = cfg!(not(all(target_arch = "wasm32", target_os = "unknown")));

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn system_dialog() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(crate::locale::text("select_add_game_title"))
        .add_filter("IWBTG", &[iwbtg_format::iwbz::EXTENSION])
        .pick_file()
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn system_dialog() -> Option<PathBuf> {
    None
}

/// Opens the file picker, unless it is already open.
pub fn ask_for_file(world: &mut World) {
    let Some(mut picker) = world.get_resource_mut::<Picker>() else {
        return;
    };
    if picker.arriving.is_some() {
        return;
    }
    let pick = picker.pick;
    let (tx, rx) = std::sync::mpsc::channel();
    if std::thread::Builder::new()
        .name("iwbtg-file-picker".to_owned())
        .spawn(move || {
            let _ = tx.send(pick());
        })
        .is_ok()
    {
        picker.arriving = Some(std::sync::Mutex::new(rx));
    }
}

/// The picked file opens as a dropped one: an `.iwbz` goes into the library and game select picks
/// it; anything else is refused with the drop's notice.
fn open_picked(mut picker: ResMut<Picker>, mut commands: Commands) {
    let Some(rx) = &picker.arriving else {
        return;
    };
    let got = rx.lock().ok().and_then(|rx| match rx.try_recv() {
        Ok(path) => Some(path),
        Err(std::sync::mpsc::TryRecvError::Empty) => None,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(None),
    });
    let Some(path) = got else {
        return;
    };
    picker.arriving = None;
    if let Some(path) = path {
        commands.queue(move |world: &mut World| {
            if let Err(refused) = open_in_place(world, &path) {
                storage::console_warn(&refused.log);
                notice::post(notice::Kind::Drop, &refused.notice);
            }
        });
    }
}

/// A run opened from an `.iwbz` file: the file goes into the library.
fn keep_opened(loaded: Res<LoadedPackage>) {
    let opened = &loaded.path;
    if !package::is_iwbz(opened) {
        return;
    }
    let Some(store) = Store::data() else { return };
    let saved = std::fs::read(opened)
        .map_err(|e| e.to_string())
        .and_then(|bytes| remember(&store, &loaded.pkg.def.id, &bytes));
    if let Err(e) = saved {
        storage::warn(&format!("could not add {} to the library: {e}", opened.display()));
    }
}

/// The library file of a package.
pub fn library_name(id: &str) -> String {
    format!("library/{id}.{}", iwbtg_format::iwbz::EXTENSION)
}

/// The imported packages in `store`'s library, by file name. Empty on the web, whose store has
/// no folder (the browser's library was fetched, not copied, #29) and for a store with nothing
/// imported.
pub fn library_packages(store: &Store) -> Vec<PathBuf> {
    let Some(root) = store.root() else {
        return Vec::new();
    };
    let Ok(read) = std::fs::read_dir(root.join("library")) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = read
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| package::is_iwbz(p))
        .collect();
    out.sort();
    out
}

/// [`library_packages`] in the data store this machine has.
pub fn library_from_data() -> Vec<PathBuf> {
    Store::data().map_or_else(Vec::new, |s| library_packages(&s))
}

/// Whether `path` is the client's copy of a game in the data library (the only games game
/// select's `Delete` may remove: the player's own folder is theirs, not ours).
pub fn is_library(path: &Path) -> bool {
    Store::data().is_some_and(|store| is_library_in(&store, path))
}

fn is_library_in(store: &Store, path: &Path) -> bool {
    let Some(root) = store.root() else {
        return false;
    };
    path.parent().is_some_and(|dir| dir == root.join("library"))
}

/// Removes package `id`'s copy from the data library. The player's own file is untouched; the
/// save, stats and replays stay (they are keyed by the package id, and an imported game with the
/// same id finds them again).
pub fn forget(id: &str) -> Result<(), String> {
    let store = Store::data().ok_or("there is no data folder")?;
    store.remove(&library_name(id))
}

/// The bytes of package `id`'s copy in the data library, read before [`forget`] so a removal can
/// be undone.
pub fn library_bytes(id: &str) -> Option<Vec<u8>> {
    Store::data()?.read(&library_name(id)).ok().flatten()
}

/// Puts back a copy [`forget`] removed.
pub fn restore(id: &str, bytes: &[u8]) -> Result<(), String> {
    let store = Store::data().ok_or("there is no data folder")?;
    store.write(&library_name(id), bytes)
}

/// A file is held over the window.
#[derive(Resource, Default, Debug)]
struct Hovering(bool);

/// The card shown while a file is held over the window.
#[derive(Component)]
struct DropOverlay;

/// Reads the window's drag-and-drop events: a held file shows the card, leaving or dropping
/// takes it away. [`open_dropped`] reads the same events to open a dropped package.
fn track_hover(mut drops: MessageReader<FileDragAndDrop>, mut hovering: ResMut<Hovering>) {
    for drop in drops.read() {
        hovering.0 = matches!(drop, FileDragAndDrop::HoveredFile { .. });
    }
}

/// Shows the drop card over whatever is on screen while a file is held over the window.
fn draw_hover(mut commands: Commands, hovering: Res<Hovering>, shown: Query<Entity, With<DropOverlay>>) {
    if !hovering.0 {
        for entity in &shown {
            commands.entity(entity).despawn();
        }
        return;
    }
    if !shown.is_empty() {
        return;
    }
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(tokens::black(0.55)),
            GlobalZIndex(35),
            Pickable::IGNORE,
            DropOverlay,
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: Val::Px(8.0),
                    padding: UiRect::all(Val::Px(28.0)),
                    border: UiRect::all(Val::Px(2.0)),
                    border_radius: BorderRadius::all(Val::Px(14.0)),
                    ..default()
                },
                BackgroundColor(tokens::CARD_MID),
                BorderColor::all(tokens::RANKED),
            ))
            .with_children(|card| {
                card.spawn(text(
                    crate::locale::text("drop_title"),
                    Type::barlow(22.0, 700),
                    tokens::INK,
                ));
                card.spawn(text(
                    crate::locale::text("drop_body"),
                    Type::barlow(14.0, 400),
                    tokens::SOFT,
                ));
            });
        });
}

/// Stores `bytes` as the library copy of package `id`. Returns false when the same file was
/// already there (nothing written).
pub fn remember(store: &Store, id: &str, bytes: &[u8]) -> Result<bool, String> {
    let name = library_name(id);
    if store.read(&name)?.as_deref() == Some(bytes) {
        return Ok(false);
    }
    store.write(&name, bytes)?;
    Ok(true)
}

fn open_dropped(mut drops: MessageReader<FileDragAndDrop>, mut commands: Commands) {
    for drop in drops.read() {
        let FileDragAndDrop::DroppedFile { path_buf, .. } = drop else {
            continue;
        };
        let path = path_buf.clone();
        commands.queue(move |world: &mut World| {
            if let Err(refused) = open_in_place(world, &path) {
                storage::console_warn(&refused.log);
                notice::post(notice::Kind::Drop, &refused.notice);
            }
        });
    }
}

/// Opens a package a second launch handed over, as a drop does (#647).
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn open_handed_over(mut commands: Commands) {
    for path in crate::instance::take_pending() {
        commands.queue(move |world: &mut World| {
            if let Err(refused) = open_in_place(world, &path) {
                storage::console_warn(&refused.log);
                notice::post(notice::Kind::Drop, &refused.notice);
            }
        });
    }
}

/// Checks that `path` is a package, then asks the shell to stage and play it in place of what is
/// on screen (`shell::start_drop`): the open and sprite decode run off the UI thread, so the run
/// playing keeps ticking until the new one commits. A start that fails arrives as a
/// [`shell::StartFailed`] message and [`drop_failed`] posts the notice; a path that is not a
/// package is refused at once, so nothing changes.
///
/// A drop never throws a run away (#2111): during a run the run pauses and a confirm asks first.
/// Outside a run an `.iwbz` goes into the library and game select picks it, ready to play; it
/// does not start by itself. (A package folder, a developer's drop, still opens at once.)
fn open_in_place(world: &mut World, path: &Path) -> Result<(), Refused> {
    if !(package::is_iwbz(path) || path.join("game.toml").is_file()) {
        return Err(Refused::not_a_package(path));
    }
    let in_run = world
        .get_resource::<State<AppScreen>>()
        .is_some_and(|s| *s.get() == AppScreen::Run);
    if in_run {
        // The game holds while the player answers; either answer lets it go on (the new run
        // replaces it once staged, or the old one resumes).
        let paused = world
            .get_resource::<State<shell::RunScreen>>()
            .is_some_and(|s| *s.get() == shell::RunScreen::Playing);
        let set = move |w: &mut World, to: shell::RunScreen| {
            if paused && let Some(mut next) = w.get_resource_mut::<NextState<shell::RunScreen>>() {
                next.set(to);
            }
        };
        set(world, shell::RunScreen::Paused);
        let owned = path.to_owned();
        let mut commands = world.commands();
        crate::ui::confirm::ask_or(
            &mut commands,
            crate::locale::format("drop_open_ask", &[("file", &file_name(path))]),
            crate::locale::text("drop_open_ask_body").to_owned(),
            crate::locale::text("drop_open").to_owned(),
            move |w| {
                set(w, shell::RunScreen::Playing);
                shell::start_drop(w, &owned);
            },
            move |w| set(w, shell::RunScreen::Playing),
        );
        return Ok(());
    }
    if package::is_iwbz(path) {
        return add_to_library(world, path);
    }
    shell::start_drop(world, path);
    Ok(())
}

/// Copies the `.iwbz` at `path` into the library and has game select pick it (#2111).
fn add_to_library(world: &mut World, path: &Path) -> Result<(), Refused> {
    let pkg = package::open(path, false).map_err(|e| Refused::not_opened(path, &e))?;
    let id = pkg.def.id.clone();
    let title = pkg
        .files
        .get("game.toml")
        .and_then(|b| std::str::from_utf8(b).ok())
        .and_then(|t| iwbtg_format::manifest::Manifest::parse(t).ok())
        .map(|m| m.title.into_inner())
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| id.clone());
    if let Some(store) = Store::data() {
        let saved = std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| remember(&store, &id, &bytes));
        if let Err(e) = saved {
            storage::warn(&format!("could not add {} to the library: {e}", path.display()));
        }
    }
    crate::audio::ui::post(crate::audio::ui::UiSound::Select);
    notice::post(
        notice::Kind::Library,
        &crate::locale::format("drop_added", &[("game", &title)]),
    );
    // Game select reads the library again and picks the game (`select::OpenedGame`).
    world.insert_resource(shell::select::OpenedGame(id));
    if let Some(mut next) = world.get_resource_mut::<NextState<AppScreen>>() {
        next.set(AppScreen::Select);
    }
    Ok(())
}

/// A dropped package that was staged and then did not open or start: the run on screen is
/// unchanged (the shell never committed the start), and the notice says what a drop refused at
/// once says, naming the file rather than its path.
fn drop_failed(mut failed: MessageReader<StartFailed>) {
    for start in failed.read() {
        if start.source != StartSource::Drop {
            continue;
        }
        let refused = Refused::not_started(&start.error);
        storage::console_warn(&refused.log);
        notice::post(notice::Kind::Drop, &refused.notice);
    }
}

/// Why a dropped path did not open.
#[derive(Debug)]
struct Refused {
    /// The console line: the full path and every error.
    log: String,
    /// What the notice on screen says: the file's name and the reason, the first error of a
    /// broken package and how many there are (the notice cuts it to its length).
    notice: String,
}

impl Refused {
    fn not_a_package(path: &Path) -> Self {
        Self {
            log: format!(
                "{}: not a package (an .iwbz file or a folder with a game.toml)",
                path.display()
            ),
            notice: crate::locale::format("import_not_package", &[("file", &file_name(path))]),
        }
    }

    fn not_opened(path: &Path, e: &OpenError) -> Self {
        let name = file_name(path);
        let notice = match e {
            OpenError::Invalid(lines) => {
                // Errors first; a warning alone does not refuse a package. `file:line:col:
                // error: message` loses its `error:` on the card.
                let errors: Vec<String> = lines
                    .iter()
                    .filter(|l| l.contains(": error: "))
                    .map(|l| l.replacen(": error: ", ": ", 1))
                    .collect();
                let shown = if errors.is_empty() { lines.clone() } else { errors };
                // The first one, and how many more: in the narrow leaderboard column a
                // second path wraps into a wall of text.
                let first = shown.first().map_or("", String::as_str);
                match shown.len() {
                    0 | 1 => crate::locale::format("import_error", &[("file", &name), ("error", &first)]),
                    n => crate::locale::format(
                        "import_errors",
                        &[("file", &name), ("n", &n), ("error", &first)],
                    ),
                }
            }
            OpenError::Files(m) => {
                // The message starts with the full path; the card names the file only.
                let full = path.display().to_string();
                let reason = m
                    .strip_prefix(&full)
                    .and_then(|r| r.strip_prefix(": "))
                    .unwrap_or(m);
                crate::locale::format("import_unreadable", &[("file", &name), ("why", &reason)])
            }
        };
        Self {
            log: format!("{}: {e}", path.display()),
            notice,
        }
    }

    fn not_started(e: &StartError) -> Self {
        match &e.why {
            StartFailure::Open(open) => Self::not_opened(&e.path, open),
            StartFailure::Run(why) => Self {
                log: e.to_string(),
                notice: crate::locale::format(
                    "import_not_started",
                    &[("file", &file_name(&e.path)), ("why", why)],
                ),
            },
        }
    }
}

/// What the player reads when a start from game select fails: the file's name and why, in their
/// language, never the full path (the log has it, #2096).
pub fn start_failed_notice(e: &StartError) -> String {
    Refused::not_started(e).notice
}

/// What the player reads when `path` does not open: the file's name and why (#2096).
pub fn open_failed_notice(path: &Path, e: &OpenError) -> String {
    Refused::not_opened(path, e).notice
}

/// The last part of `path`, or all of it when it has none.
fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_library_keeps_one_copy_per_game() {
        let dir = std::env::temp_dir().join(format!("iwbtg-library-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::at(dir.clone());
        assert_eq!(remember(&store, "demo", b"one"), Ok(true));
        assert_eq!(
            remember(&store, "demo", b"one"),
            Ok(false),
            "same file: nothing written"
        );
        assert_eq!(
            remember(&store, "demo", b"two"),
            Ok(true),
            "a new version replaces it"
        );
        assert_eq!(std::fs::read(dir.join("library/demo.iwbz")).unwrap(), b"two");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_held_file_shows_the_drop_card() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_message::<FileDragAndDrop>()
            .add_plugins(ImportPlugin { keep: false });
        app.update();
        assert_eq!(cards(&mut app), 0, "nothing held: no card");

        app.world_mut().write_message(FileDragAndDrop::HoveredFile {
            window: Entity::PLACEHOLDER,
            path_buf: PathBuf::from("game.iwbz"),
        });
        app.update();
        assert_eq!(cards(&mut app), 1, "a held file says what a drop does");

        app.world_mut()
            .write_message(FileDragAndDrop::HoveredFileCanceled {
                window: Entity::PLACEHOLDER,
            });
        app.update();
        assert_eq!(cards(&mut app), 0, "leaving the window takes it away");
    }

    fn cards(app: &mut App) -> usize {
        let world = app.world_mut();
        world
            .query_filtered::<Entity, With<DropOverlay>>()
            .iter(world)
            .count()
    }

    #[test]
    fn the_library_lists_its_imported_packages() {
        let dir = std::env::temp_dir().join(format!("iwbtg-library-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("library")).unwrap();
        std::fs::write(dir.join("library/demo.iwbz"), b"one").unwrap();
        std::fs::write(dir.join("library/notes.txt"), b"x").unwrap();
        let store = Store::at(dir.clone());
        let paths = library_packages(&store);
        assert_eq!(paths, vec![dir.join("library/demo.iwbz")], "only .iwbz files");
        assert!(is_library_in(&store, &paths[0]));
        assert!(
            !is_library_in(&store, &dir.join("demo.iwbz")),
            "not the library's copy"
        );

        store.remove(&library_name("demo")).unwrap();
        assert!(library_packages(&store).is_empty(), "removed: no longer listed");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Add game… opens the picker on its thread; the picked file takes the drop's path (here a
    /// file that is not a game: the drop's notice says so). Cancelling does nothing.
    #[test]
    fn a_picked_file_opens_as_a_drop_does() {
        fn cargo_toml() -> Option<PathBuf> {
            Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
        }
        crate::ui::notice::clear_queue_for_tests();
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_message::<FileDragAndDrop>()
            .add_plugins(ImportPlugin { keep: false });
        app.world_mut().resource_mut::<Picker>().pick = cargo_toml;
        ask_for_file(app.world_mut());
        let refused = |app: &App| -> bool {
            let _ = app;
            crate::ui::notice::queued_for_tests()
                .iter()
                .any(|(k, m)| *k == notice::Kind::Drop && m.starts_with("Cargo.toml"))
        };
        for _ in 0..500 {
            app.update();
            if refused(&app) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(refused(&app), "the picked file was opened as a drop");
        assert!(
            app.world().resource::<Picker>().arriving.is_none(),
            "the picker is done"
        );
    }

    #[test]
    fn a_drop_that_is_not_a_package_is_refused() {
        let err = open_in_place(
            &mut World::new(),
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"),
        )
        .unwrap_err();
        assert!(err.log.contains("not a package"), "{err:?}");
        assert!(
            err.notice.starts_with("Cargo.toml is not a game package"),
            "the notice names the file, not its path: {err:?}"
        );
    }

    #[test]
    fn a_broken_package_shows_its_errors_without_warnings() {
        let path = Path::new("C:/games/broken.iwbz");
        let e = OpenError::Invalid(vec![
            "game.toml:1:1: warning: no credits".to_string(),
            "rooms/start.toml:3:5: error: unknown object kind \"spikee\"".to_string(),
            "rooms/start.toml:9:1: error: missing field `width`".to_string(),
        ]);
        let r = Refused::not_opened(path, &e);
        assert_eq!(
            r.notice,
            "broken.iwbz has 2 errors. The first: rooms/start.toml:3:5: unknown object kind \"spikee\""
        );
        assert!(
            r.log.contains("warning: no credits"),
            "the console keeps every line"
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_names_only_the_file() {
        let path = Path::new("C:/games/big.iwbz");
        let e = OpenError::Files(format!("{}: over 1 bytes", path.display()));
        assert_eq!(
            Refused::not_opened(path, &e).notice,
            "big.iwbz could not be read: over 1 bytes"
        );
    }
}
