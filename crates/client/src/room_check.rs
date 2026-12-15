//! The owner's room check (developer mode only): go through every room of a ported game and
//! record whether it looks and plays like the original, as fast as playing allows.
//!
//! The flow, built around never leaving the run:
//!
//! 1. **Board.** `launchers/room-check.bat` starts the client with `IWBTG_ROOM_CHECK=1`, which
//!    opens the board at once (Settings → General → Owner room check opens it too). One card per
//!    game in the `IWBTG_GAMES` folder (the games repo's `<game>/package/`, or package folders),
//!    each with its checked, wrong and unchecked rooms. Arrows and Enter (or a click) start one.
//! 2. **In the game.** The run opens in the first unchecked room, as an unranked practice run.
//!    The dock takes the HUD's columns: the room list on the left (click a room to jump), and on
//!    the right the room, the game's progress bar, the verdict keys, the custom objects in the
//!    room and the object under the mouse.
//!    - **F7**: looks right. Saved, then the run jumps to the next unchecked room.
//!    - **F8**: something is wrong. The game holds while you type what; a click on the game adds
//!      the objects under the mouse to the note. Enter saves and jumps on, Escape cancels.
//!    - **PageUp / PageDown**: the previous / next room, without a verdict.
//!    - Walking into another room by playing makes it the room the keys rate.
//!    - The game's own keys stay: the quick-retry key restarts the room, F5/F6 save and load a
//!      state, Escape pauses. A jump is a new sim from the loaded package (`retry::restart_at`):
//!      no load screen.
//! 3. **Back.** Leaving the run (pause → Back to game select) returns to the board.
//!
//! Every verdict is written at once to `<game>/room-check.toml` (the game's folder), which the
//! games repo's `tools/progress.py` scores and `tools/room_check_sync.py` lands as a PR when the
//! launcher's client closes. While the board is open the screens behind it take no keys
//! (`settings_screen::closed`); while a note is typed, nothing behind the dock sees a key.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use iwbtg_sim::def::{RoomId, RoomRole};
use iwbtg_sim::room::StartPoint;
use serde::{Deserialize, Serialize};

use crate::locale;
use crate::shell::{AppScreen, RunScreen};
use crate::ui::fonts::Type;
use crate::ui::shape::Shape;
use crate::ui::tokens;
use crate::ui::widgets::{ButtonKind, pill, text};

/// The environment variable naming the games folder (the room-check launcher sets it).
pub const GAMES_VAR: &str = "IWBTG_GAMES";
/// Set to `1` by the launcher: the board opens at start.
pub const START_VAR: &str = "IWBTG_ROOM_CHECK";
/// The file a game's verdicts are written to, in the game's folder.
pub const FILE: &str = "room-check.toml";

const KEY_OK: KeyCode = KeyCode::F7;
const KEY_WRONG: KeyCode = KeyCode::F8;
const KEY_PREV: KeyCode = KeyCode::PageUp;
const KEY_NEXT: KeyCode = KeyCode::PageDown;

const CARD_W: f32 = 270.0;
const CARD_GAP: f32 = 14.0;
/// Rooms the left list shows at once, around the current one.
const LIST: usize = 22;

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Whether this run offers the room check (developer mode on a native build).
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

// ---------------------------------------------------------------- data

/// What was recorded for one room.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    /// `ok` or `wrong`.
    pub result: String,
    pub date: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl Verdict {
    fn ok(&self) -> bool {
        self.result == "ok"
    }
}

/// A game's `room-check.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdicts {
    #[serde(default)]
    pub rooms: BTreeMap<String, Verdict>,
}

const HEADER: &str = "# The owner's room check, written by the client (developer mode, launchers/room-check.bat).\n\
# tools/progress.py scores it. result: ok or wrong.\n\n";

impl Verdicts {
    /// The file in `dir`, or none recorded when it is missing or unreadable.
    pub fn read(dir: &Path) -> Verdicts {
        std::fs::read_to_string(dir.join(FILE))
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Writes the file in `dir`.
    pub fn write(&self, dir: &Path) -> std::io::Result<()> {
        let body = toml::to_string(self).map_err(std::io::Error::other)?;
        std::fs::write(dir.join(FILE), format!("{HEADER}{body}"))
    }

    /// (looks right, wrong) among `rooms`.
    pub fn count<'a>(&self, rooms: impl IntoIterator<Item = &'a str>) -> (usize, usize) {
        let mut out = (0, 0);
        for r in rooms {
            match self.rooms.get(r) {
                Some(v) if v.ok() => out.0 += 1,
                Some(_) => out.1 += 1,
                None => {}
            }
        }
        out
    }
}

/// One game in the folder.
#[derive(Clone, Debug, PartialEq)]
pub struct GameEntry {
    /// Where its `room-check.toml` lives (the game's folder).
    pub dir: PathBuf,
    /// Its package folder (the one with `game.toml`).
    pub package: PathBuf,
    pub title: String,
    /// Its rooms a player sees (all but `boot`), by file name: enough to count without loading.
    pub rooms: Vec<String>,
}

/// One room of the game being checked, in the package's room order.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomEntry {
    pub name: String,
    pub role: RoomRole,
    pub id: RoomId,
}

/// The games in `dir`, by folder name: `<game>/package/game.toml` (the games repo) or
/// `<game>/game.toml` (a package folder).
pub fn list_games(dir: &Path) -> Vec<GameEntry> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    dirs.into_iter()
        .filter_map(|d| {
            let package = if d.join("package").join("game.toml").is_file() {
                d.join("package")
            } else if d.join("game.toml").is_file() {
                d.clone()
            } else {
                return None;
            };
            let title = std::fs::read_to_string(package.join("game.toml"))
                .ok()
                .and_then(|t| t.parse::<toml::Table>().ok())
                .and_then(|t| t.get("title").and_then(|v| v.as_str()).map(str::to_owned))
                .unwrap_or_else(|| d.file_name().unwrap_or_default().to_string_lossy().into_owned());
            let rooms = room_files(&package);
            Some(GameEntry {
                dir: d,
                package,
                title,
                rooms,
            })
        })
        .collect()
}

/// The room files of a package that are not the boot room, by name.
fn room_files(package: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(package.join("rooms")) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let stem = name.strip_suffix(".toml")?;
            if stem.ends_with(".tiles") {
                return None;
            }
            let text = std::fs::read_to_string(e.path()).unwrap_or_default();
            let boot = text.lines().any(|l| l.replace(' ', "") == "role=\"boot\"");
            (!boot).then(|| stem.to_owned())
        })
        .collect();
    out.sort();
    out
}

/// Every room a player can see, in the package's order: all but the engine's boot room.
pub fn rooms_of(def: &iwbtg_sim::def::GameDef) -> Vec<RoomEntry> {
    def.rooms
        .iter()
        .enumerate()
        .filter(|(_, r)| r.role != RoomRole::Boot)
        .map(|(i, r)| RoomEntry {
            name: r.name.clone(),
            role: r.role,
            id: RoomId(u32::try_from(i).unwrap_or(u32::MAX)),
        })
        .collect()
}

/// The first room after `from` (wrapping) with no verdict, if any is left.
pub fn next_unchecked(rooms: &[RoomEntry], verdicts: &Verdicts, from: usize) -> Option<usize> {
    let n = rooms.len();
    (1..=n)
        .map(|k| (from + k) % n)
        .find(|&i| !verdicts.rooms.contains_key(&rooms[i].name))
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

// ---------------------------------------------------------------- the board

/// The board: the games and how far each is checked.
#[derive(Resource, Debug, Default)]
pub struct Board {
    pub open: bool,
    pub games_dir: Option<PathBuf>,
    pub games: Vec<GameEntry>,
    verdicts: Vec<Verdicts>,
    pub at: usize,
    /// Cards per row as last laid out, for Up and Down.
    cols: usize,
}

impl Board {
    fn refresh(&mut self) {
        self.games = self.games_dir.as_deref().map(list_games).unwrap_or_default();
        self.verdicts = self.games.iter().map(|g| Verdicts::read(&g.dir)).collect();
        self.at = self.at.min(self.games.len().saturating_sub(1));
    }
}

/// Whether the board is closed (the screens behind take keys again).
pub fn closed(b: Option<Res<Board>>) -> bool {
    !b.is_some_and(|b| b.open)
}

/// Opens the board (Settings → Owner room check, or the launcher): the settings overlay closes
/// under it.
pub(crate) fn open(world: &mut World) {
    if let Some(mut o) = world.get_resource_mut::<crate::settings_screen::Overlay>() {
        o.open = false;
    }
    if let Some(mut b) = world.get_resource_mut::<Board>() {
        b.refresh();
        b.open = true;
    }
}

fn trace_mode(world: &World) -> bool {
    world
        .get_resource::<crate::shell::Shell>()
        .is_some_and(|s| s.trace_mode())
}

/// Starts checking game `i`: loads its rooms, then plays the first unchecked one.
fn start(world: &mut World, i: usize) {
    let trace = trace_mode(world);
    let Some(game) = world.resource::<Board>().games.get(i).cloned() else {
        return;
    };
    let pkg = match crate::package::open(&game.package, trace) {
        Ok(pkg) => pkg,
        Err(e) => {
            crate::ui::notice::post(
                crate::ui::notice::Kind::Drop,
                &locale::format(
                    "room_check_load_failed",
                    &[("game", &game.title), ("error", &e.to_string())],
                ),
            );
            return;
        }
    };
    let rooms = rooms_of(&pkg.def);
    if rooms.is_empty() {
        return;
    }
    let verdicts = Verdicts::read(&game.dir);
    let at = if verdicts.rooms.contains_key(&rooms[0].name) {
        next_unchecked(&rooms, &verdicts, 0).unwrap_or(0)
    } else {
        0
    };
    let room = rooms[at].id;
    let path = game.package.clone();
    world.resource_mut::<Board>().open = false;
    world.insert_resource(Session {
        game,
        rooms,
        verdicts,
        at,
        note: None,
        flash: None,
        kinds: Vec::new(),
    });
    crate::shell::start_practice(world, &path, None, StartPoint::Room { room, difficulty: 0 });
}

/// A board card.
#[derive(Component, Clone, Copy)]
struct Card(usize);

/// The board's root.
#[derive(Component)]
struct BoardRoot;

fn board_keys(mut keys: ResMut<ButtonInput<KeyCode>>, mut board: ResMut<Board>, mut commands: Commands) {
    if !board.open {
        return;
    }
    let n = board.games.len();
    let cols = board.cols.max(1);
    let pressed = |k| keys.just_pressed(k);
    let mut at = board.at;
    if n > 0 {
        if pressed(KeyCode::ArrowRight) {
            at = (at + 1) % n;
        }
        if pressed(KeyCode::ArrowLeft) {
            at = (at + n - 1) % n;
        }
        if pressed(KeyCode::ArrowDown) {
            at = (at + cols).min(n - 1);
        }
        if pressed(KeyCode::ArrowUp) {
            at = at.saturating_sub(cols);
        }
    }
    let close = pressed(KeyCode::Escape);
    let go = pressed(KeyCode::Enter) && n > 0;
    if at != board.at {
        board.at = at;
    }
    if close {
        board.open = false;
    } else if go {
        let i = board.at;
        commands.queue(move |world: &mut World| start(world, i));
    }
    // Every key the board saw stays with it.
    keys.reset_all();
}

fn on_card(activate: On<Activate>, cards: Query<&Card>, mut commands: Commands) {
    if let Ok(&Card(i)) = cards.get(activate.entity) {
        commands.queue(move |world: &mut World| {
            world.resource_mut::<Board>().at = i;
            start(world, i);
        });
    }
}

fn draw_board(
    mut board: ResMut<Board>,
    roots: Query<Entity, With<BoardRoot>>,
    window: Option<Single<&Window, With<bevy::window::PrimaryWindow>>>,
    ui_scale: Option<Res<UiScale>>,
    mut commands: Commands,
) {
    // Cards per row from the window, for the keys.
    let width = window.map_or(1920.0, |w| w.width()) / ui_scale.map_or(1.0, |u| u.0).max(0.01);
    let panel = (width * 0.94).min(1200.0) - 2.0 * 28.0;
    let cols = (((panel + CARD_GAP) / (CARD_W + CARD_GAP)).floor() as usize).max(1);
    if board.cols != cols {
        board.cols = cols;
    }
    if !board.is_changed() {
        return;
    }
    for e in &roots {
        commands.entity(e).despawn();
    }
    if !board.open {
        return;
    }
    let cards: Vec<(String, usize, usize, usize, bool)> = board
        .games
        .iter()
        .zip(&board.verdicts)
        .enumerate()
        .map(|(i, (g, v))| {
            let (ok, wrong) = v.count(g.rooms.iter().map(String::as_str));
            (g.title.clone(), g.rooms.len(), ok, wrong, i == board.at)
        })
        .collect();
    let total: usize = cards.iter().map(|c| c.1).sum();
    let ok: usize = cards.iter().map(|c| c.2).sum();
    let wrong: usize = cards.iter().map(|c| c.3).sum();
    let folder = board
        .games_dir
        .as_ref()
        .and_then(|d| d.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let empty = board.games.is_empty();
    commands
        .spawn((
            BoardRoot,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.035, 0.04, 0.06, 0.97)),
            GlobalZIndex(90),
        ))
        .with_children(|c| {
            c.spawn(Node {
                width: Val::Px(1200.0),
                max_width: Val::Percent(94.0),
                max_height: Val::Percent(94.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(16.0),
                padding: UiRect::all(Val::Px(28.0)),
                overflow: Overflow::clip(),
                ..default()
            })
            .with_children(|p| {
                p.spawn(Node {
                    column_gap: Val::Px(18.0),
                    align_items: AlignItems::Baseline,
                    flex_wrap: FlexWrap::Wrap,
                    ..default()
                })
                .with_children(|h| {
                    h.spawn(text(
                        locale::text("room_check_title"),
                        Type::condensed(46.0, 700),
                        tokens::INK,
                    ));
                    h.spawn(text(
                        &locale::format(
                            "room_check_board_total",
                            &[("ok", &ok), ("wrong", &wrong), ("all", &total), ("dir", &folder)],
                        ),
                        Type::barlow(17.0, 500),
                        tokens::MUTED,
                    ));
                });
                p.spawn(Node {
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: Val::Px(CARD_GAP),
                    row_gap: Val::Px(CARD_GAP),
                    ..default()
                })
                .with_children(|grid| {
                    for (i, (title, rooms, ok, wrong, picked)) in cards.into_iter().enumerate() {
                        card(grid, i, &title, rooms, (ok, wrong), picked);
                    }
                });
                if empty {
                    p.spawn(text(
                        locale::text("room_check_no_games"),
                        Type::BODY,
                        tokens::AMBER,
                    ));
                }
                p.spawn(text(
                    locale::text("room_check_board_keys"),
                    Type::barlow(15.0, 500),
                    tokens::MUTED,
                ));
            });
        });
}

/// One game's card: its title, a bar of looks-right, wrong and unchecked rooms, and the counts.
fn card(
    c: &mut ChildSpawnerCommands,
    i: usize,
    title: &str,
    rooms: usize,
    (ok, wrong): (usize, usize),
    picked: bool,
) {
    let fill = if picked {
        Color::srgb_u8(0x2c, 0x31, 0x45)
    } else {
        tokens::CARD_SOLID
    };
    let mut e = c.spawn((
        Card(i),
        bevy::ui_widgets::Button,
        Node {
            width: Val::Px(CARD_W),
            height: Val::Px(112.0),
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::SpaceBetween,
            padding: UiRect::all(Val::Px(14.0)),
            ..default()
        },
        if picked {
            Shape::fill(fill).with_ring(2.0, tokens::ACCENT)
        } else {
            Shape::fill(fill)
        },
    ));
    e.with_children(|card| {
        card.spawn(text(title, Type::barlow(18.0, 700), tokens::INK));
        let left = rooms.saturating_sub(ok + wrong);
        card.spawn(Node {
            height: Val::Px(8.0),
            width: Val::Percent(100.0),
            ..default()
        })
        .with_children(|bar| {
            for (n, color) in [
                (ok, tokens::AHEAD),
                (wrong, tokens::BEHIND),
                (left, tokens::white(0.12)),
            ] {
                if n > 0 {
                    bar.spawn((
                        Node {
                            flex_grow: n as f32,
                            flex_basis: Val::Px(0.0),
                            height: Val::Percent(100.0),
                            ..default()
                        },
                        BackgroundColor(color),
                    ));
                }
            }
        });
        let line = if ok + wrong == 0 {
            locale::format("room_check_card_new", &[("all", &rooms)])
        } else if left == 0 && wrong == 0 {
            locale::format("room_check_card_done", &[("all", &rooms)])
        } else {
            locale::format(
                "room_check_card_line",
                &[("n", &(ok + wrong)), ("all", &rooms), ("wrong", &wrong)],
            )
        };
        let color = if wrong > 0 {
            tokens::ACCENT_LIGHT
        } else if left == 0 {
            tokens::AHEAD
        } else {
            tokens::MUTED
        };
        card.spawn(text(&line, Type::barlow(14.0, 600), color));
    });
}

// ---------------------------------------------------------------- the session (in the game)

/// The game being checked, while its run is open.
#[derive(Resource, Debug)]
pub struct Session {
    pub game: GameEntry,
    pub rooms: Vec<RoomEntry>,
    pub verdicts: Verdicts,
    /// The room the keys rate: where the run is.
    pub at: usize,
    /// The note being typed for a `wrong` verdict; the game holds while it is `Some`.
    pub note: Option<String>,
    /// What the last key did ("room_3 looks right"), and whether it was good news.
    pub flash: Option<(String, bool)>,
    /// The custom objects placed in the room, with how many.
    pub kinds: Vec<(String, usize)>,
}

impl Session {
    fn room(&self) -> Option<&RoomEntry> {
        self.rooms.get(self.at)
    }

    /// Records a verdict for the current room and writes the file.
    pub fn rate(&mut self, ok: bool, note: &str) -> std::io::Result<()> {
        let Some(room) = self.room().map(|r| r.name.clone()) else {
            return Ok(());
        };
        self.verdicts.rooms.insert(
            room.clone(),
            Verdict {
                result: if ok { "ok" } else { "wrong" }.to_owned(),
                date: today(),
                note: note.trim().to_owned(),
            },
        );
        self.note = None;
        let key = if ok {
            "room_check_saved_ok"
        } else {
            "room_check_saved_wrong"
        };
        self.flash = Some((locale::format(key, &[("room", &room)]), ok));
        self.verdicts.write(&self.game.dir)
    }
}

/// The session follows the run: the room the kid is in (also after walking into another one),
/// and the custom objects placed there.
fn follow_room(game: Option<NonSend<crate::view::Game>>, session: Option<ResMut<Session>>) {
    let (Some(game), Some(mut s)) = (game, session) else {
        return;
    };
    let world = game.sim.world();
    let Some(i) = s.rooms.iter().position(|r| r.id == world.room) else {
        return;
    };
    let def = game.sim.def();
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for inst in world.instances().iter().filter(|i| i.alive) {
        if let Some(k) = def.kind(inst.kind)
            && k.name.starts_with('@')
        {
            *kinds.entry(k.name.clone()).or_default() += 1;
        }
    }
    let mut kinds: Vec<(String, usize)> = kinds.into_iter().collect();
    kinds.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    if s.at != i {
        s.at = i;
    }
    if s.kinds != kinds {
        s.kinds = kinds;
    }
}

/// Jumps the run to room `i` of the session (a new sim from the loaded package).
fn jump(world: &mut World, i: usize) {
    let Some(mut s) = world.get_resource_mut::<Session>() else {
        return;
    };
    let Some(room) = s.rooms.get(i).map(|r| r.id) else {
        return;
    };
    s.at = i;
    s.note = None;
    crate::retry::restart_at(world, StartPoint::Room { room, difficulty: 0 });
}

/// Rates the current room, then jumps to the next unchecked one (or stays when none is left).
fn rate_and_go(world: &mut World, ok: bool, note: String) {
    let next = {
        let Some(mut s) = world.get_resource_mut::<Session>() else {
            return;
        };
        if let Err(e) = s.rate(ok, &note) {
            crate::ui::notice::post(crate::ui::notice::Kind::Storage, &e.to_string());
        }
        let next = next_unchecked(&s.rooms, &s.verdicts, s.at);
        if next.is_none() {
            s.flash = Some((locale::text("room_check_all_done").to_owned(), true));
        }
        next
    };
    if let Some(i) = next {
        jump(world, i);
    }
}

/// What a dock button or a session key does.
#[derive(Component, Clone, Debug, PartialEq)]
enum Hit {
    Ok,
    Wrong,
    SaveNote,
    Cancel,
    Prev,
    Next,
    Room(usize),
}

fn act(world: &mut World, hit: Hit) {
    let Some(s) = world.get_resource::<Session>() else {
        return;
    };
    let n = s.rooms.len().max(1);
    let at = s.at;
    match hit {
        Hit::Ok => rate_and_go(world, true, String::new()),
        Hit::Wrong => {
            world.resource_mut::<Session>().note = Some(String::new());
        }
        Hit::SaveNote => {
            let note = world.resource::<Session>().note.clone().unwrap_or_default();
            rate_and_go(world, false, note);
        }
        Hit::Cancel => {
            world.resource_mut::<Session>().note = None;
        }
        Hit::Prev => jump(world, (at + n - 1) % n),
        Hit::Next => jump(world, (at + 1) % n),
        Hit::Room(i) => jump(world, i),
    }
}

fn on_hit(
    activate: On<Activate>,
    hits: Query<&Hit>,
    focus: Option<ResMut<InputFocus>>,
    mut commands: Commands,
) {
    if let Ok(hit) = hits.get(activate.entity) {
        // The dock's buttons never keep the focus: Space and Enter are the game's.
        if let Some(mut focus) = focus {
            focus.clear();
        }
        let hit = hit.clone();
        commands.queue(move |world: &mut World| act(world, hit));
    }
}

/// The session's keys. While a note is typed every key is the note's, and the game holds.
#[allow(
    clippy::too_many_arguments,
    reason = "the keys, the note and the click that names objects"
)]
fn session_keys(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut typed: MessageReader<KeyboardInput>,
    mouse: Option<ResMut<ButtonInput<MouseButton>>>,
    session: Option<ResMut<Session>>,
    hover: Res<Hover>,
    screen: Option<Res<State<RunScreen>>>,
    mut commands: Commands,
) {
    let Some(mut s) = session else {
        typed.clear();
        return;
    };
    if screen.is_none_or(|s| *s.get() != RunScreen::Playing) {
        typed.clear();
        return;
    }
    let mut hit = None;
    if let Some(note) = s.note.clone() {
        let mut note = note;
        for ev in typed.read().filter(|e| e.state.is_pressed()) {
            match &ev.logical_key {
                Key::Enter => hit = Some(Hit::SaveNote),
                Key::Escape => hit = Some(Hit::Cancel),
                Key::Backspace => {
                    note.pop();
                }
                Key::Space => note.push(' '),
                Key::Character(c) if !c.chars().any(char::is_control) => note.push_str(c),
                _ => {}
            }
        }
        // A click on the game names what is under the mouse.
        if let Some(mut mouse) = mouse
            && mouse.just_pressed(MouseButton::Left)
            && !hover.0.is_empty()
        {
            if !note.is_empty() && !note.ends_with(' ') {
                note.push(' ');
            }
            note.push_str(&format!("[{}]", hover.0.join(", ")));
            mouse.clear_just_pressed(MouseButton::Left);
        }
        if s.note.as_ref() != Some(&note) {
            s.note = Some(note);
        }
        keys.reset_all();
    } else {
        typed.clear();
        for (key, h) in [
            (KEY_OK, Hit::Ok),
            (KEY_WRONG, Hit::Wrong),
            (KEY_PREV, Hit::Prev),
            (KEY_NEXT, Hit::Next),
        ] {
            if keys.just_pressed(key) {
                keys.clear_just_pressed(key);
                hit = Some(h);
            }
        }
    }
    if let Some(hit) = hit {
        commands.queue(move |world: &mut World| act(world, hit));
    }
}

/// The game holds while a note is typed.
fn not_typing(s: Option<Res<Session>>) -> bool {
    s.is_none_or(|s| s.note.is_none())
}

/// The objects under the mouse, front first: the kind of each visible instance whose sprite
/// covers the cursor.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct Hover(pub Vec<String>);

fn hover(
    game: Option<NonSend<crate::view::Game>>,
    session: Option<Res<Session>>,
    window: Option<Single<&Window, With<bevy::window::PrimaryWindow>>>,
    camera: Option<Single<(&Camera, &GlobalTransform), With<crate::view::GameCamera>>>,
    room: Option<Res<crate::view::RoomSize>>,
    mut out: ResMut<Hover>,
) {
    let names = (|| {
        session.as_ref()?;
        let game = game?;
        let (camera, transform) = *camera?;
        let cursor = window?.cursor_position()?;
        let at = camera.viewport_to_world_2d(transform, cursor).ok()?;
        let room = room?.0;
        let (x, y) = (f64::from(at.x + room.x / 2.0), f64::from(room.y / 2.0 - at.y));
        if x < 0.0 || y < 0.0 || x > f64::from(room.x) || y > f64::from(room.y) {
            return None;
        }
        Some(under(&game.sim, x, y))
    })()
    .unwrap_or_default();
    if out.0 != names {
        out.0 = names;
    }
}

/// The kinds of the visible instances whose sprite covers room point `(x, y)`, front first, at
/// most four.
pub fn under(sim: &iwbtg_sim::Sim, x: f64, y: f64) -> Vec<String> {
    let def = sim.def();
    let mut hits: Vec<(f64, String)> = Vec::new();
    for inst in sim.world().instances().iter().filter(|i| i.alive && i.visible) {
        let Some(sprite) = inst.img.sprite().and_then(|s| def.sprite(s)) else {
            continue;
        };
        let (xs, ys) = (inst.img.xscale().get(), inst.img.yscale().get());
        let (ox, oy) = (f64::from(sprite.origin.0), f64::from(sprite.origin.1));
        let (w, h) = (f64::from(sprite.size.0), f64::from(sprite.size.1));
        let (ix, iy) = (inst.m.x().get(), inst.m.y().get());
        let (x0, x1) = sorted(ix - ox * xs, ix + (w - ox) * xs);
        let (y0, y1) = sorted(iy - oy * ys, iy + (h - oy) * ys);
        if x >= x0
            && x < x1
            && y >= y0
            && y < y1
            && let Some(k) = def.kind(inst.kind)
        {
            hits.push((inst.depth.get(), k.name.clone()));
        }
    }
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut names: Vec<String> = Vec::new();
    for (_, n) in hits {
        if !names.contains(&n) {
            names.push(n);
        }
    }
    names.truncate(4);
    names
}

fn sorted(a: f64, b: f64) -> (f64, f64) {
    if a <= b { (a, b) } else { (b, a) }
}

/// Leaving the run (or a start that never opened one) ends the session and opens the board.
fn end(world: &mut World) {
    if !world.contains_resource::<Session>() {
        return;
    }
    let in_run = world
        .get_resource::<State<AppScreen>>()
        .is_some_and(|s| *s.get() == AppScreen::Run);
    let pending = world.contains_resource::<crate::shell::PendingStart>()
        || world
            .get_resource::<NextState<AppScreen>>()
            .is_some_and(|n| matches!(n, NextState::Pending(_) | NextState::PendingIfDifferent(_)));
    if in_run || pending {
        return;
    }
    world.remove_resource::<Session>();
    open(world);
}

// ---------------------------------------------------------------- the dock

/// The dock's two columns.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Dock {
    Left,
    Right,
}

/// The text under "Under the mouse", written in place.
#[derive(Component)]
struct HoverText;

/// What the dock was built from; a change builds it again.
type BuiltKey = (
    usize,
    usize,
    Option<String>,
    Option<String>,
    Vec<(String, usize)>,
    u32,
    u32,
);

#[derive(Resource, Default, PartialEq)]
struct Built(Option<BuiltKey>);

/// A column of the dock in UI px: left, top, width, height.
type Place = (f32, f32, f32, f32);

#[allow(
    clippy::too_many_arguments,
    reason = "the dock follows the session and the HUD layout"
)]
fn draw_dock(
    session: Option<Res<Session>>,
    layout: Option<Res<crate::hud::HudLayout>>,
    window: Option<Single<&Window, With<bevy::window::PrimaryWindow>>>,
    mut built: ResMut<Built>,
    mut docks: Query<(Entity, &Dock, &mut Node)>,
    hover: Res<Hover>,
    mut hover_text: Query<&mut Text, With<HoverText>>,
    hud: Option<Res<crate::hud::HudOptions>>,
    mut commands: Commands,
) {
    let Some(s) = session else {
        if built.0.is_some() {
            built.0 = None;
            for (e, ..) in &docks {
                commands.entity(e).despawn();
            }
        }
        return;
    };
    let l = layout.map(|l| l.0).unwrap_or_default();
    // No layout yet (a run's first frame): UI px are logical px.
    let content = if l.content > 0.0 { l.content } else { 1.0 };
    let px = (window.as_ref().map_or(1.0, |w| w.resolution.scale_factor()) * content).max(0.01);
    let win = window.map_or(Vec2::new(1920.0, 1080.0), |w| Vec2::new(w.width(), w.height()));
    let (right, left) = places(&l, px, win / content);
    let key = Some((
        s.at,
        s.verdicts.rooms.len(),
        s.note.clone(),
        s.flash.as_ref().map(|f| f.0.clone()),
        s.kinds.clone(),
        right.2.round() as u32,
        left.map_or(0, |l| l.3.round() as u32),
    ));
    if built.0 != key || docks.is_empty() {
        built.0 = key;
        for (e, ..) in &docks {
            commands.entity(e).despawn();
        }
        spawn_right(&mut commands, &s, &hover.0, right);
        if let Some(left) = left {
            spawn_left(&mut commands, &s, left);
        }
        return;
    }
    for (_, dock, mut node) in &mut docks {
        let r = match (dock, left) {
            (Dock::Right, _) => right,
            (Dock::Left, Some(l)) => l,
            (Dock::Left, None) => continue,
        };
        let want = (Val::Px(r.0), Val::Px(r.1), Val::Px(r.2), Val::Px(r.3));
        if (node.left, node.top, node.width, node.height) != want {
            (node.left, node.top, node.width, node.height) = want;
        }
        // Shift+Tab hides the HUD, and the dock with it: the whole game shows.
        let display = if hud.as_ref().is_none_or(|h| h.0.shown) {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    if hover.is_changed() {
        for mut t in &mut hover_text {
            **t = hover_line(&hover.0);
        }
    }
}

/// Where the dock's columns go: the HUD's columns, or, with no room beside the game, a strip
/// over the game's right edge and no room list.
fn places(l: &crate::hud::layout::Layout, px: f32, window: Vec2) -> (Place, Option<Place>) {
    let col = |r: Rect| {
        (
            r.min.x / px + 10.0,
            r.min.y / px,
            r.width() / px - 20.0,
            r.height() / px,
        )
    };
    let right = if l.right.width() / px >= 240.0 {
        col(l.right)
    } else {
        (window.x - 320.0, 10.0, 310.0, window.y - 20.0)
    };
    let left = (l.left.width() / px >= 160.0).then(|| col(l.left));
    (right, left)
}

fn hover_line(names: &[String]) -> String {
    if names.is_empty() {
        locale::text("room_check_hover_none").to_owned()
    } else {
        names.join("  ·  ")
    }
}

fn dock_node(dock: Dock, at: Place) -> impl Bundle {
    (
        dock,
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(at.0),
            top: Val::Px(at.1),
            width: Val::Px(at.2),
            height: Val::Px(at.3),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(10.0),
            padding: UiRect::all(Val::Px(16.0)),
            overflow: Overflow::clip(),
            ..default()
        },
        Shape::fill(tokens::black(0.55)),
        GlobalZIndex(40),
        crate::shell::RUN_ONLY,
    )
}

fn label(c: &mut ChildSpawnerCommands, key: &str) {
    c.spawn(text(locale::text(key), Type::LABEL, tokens::MUTED));
}

/// A dock button: the key in a small cap, then what it does, on one line.
fn key_button(c: &mut ChildSpawnerCommands, key: &str, label: &str, kind: ButtonKind, hit: Hit) {
    let tall = matches!(kind, ButtonKind::Primary | ButtonKind::Secondary);
    let content = (
        Node {
            column_gap: Val::Px(10.0),
            align_items: AlignItems::Center,
            ..default()
        },
        children![
            pill(
                key,
                Type::barlow(12.0, 700),
                tokens::black(0.35),
                tokens::INK,
                20.0,
                8.0
            ),
            text(
                label,
                Type::barlow(if tall { 16.0 } else { 14.0 }, 700),
                tokens::INK
            ),
        ],
    );
    c.spawn((
        crate::ui::widgets::button_with(kind, if tall { 44.0 } else { 34.0 }, 12.0, content),
        hit,
    ));
}

fn spawn_right(commands: &mut Commands, s: &Session, hover: &[String], at: Place) {
    let room = s.room().cloned();
    let (ok, wrong) = s.verdicts.count(s.rooms.iter().map(|r| r.name.as_str()));
    let verdict = room.as_ref().and_then(|r| s.verdicts.rooms.get(&r.name)).cloned();
    let inner = (at.2 - 32.0).max(80.0);
    commands.spawn(dock_node(Dock::Right, at)).with_children(|d| {
        label(d, "room_check_title");
        d.spawn(text(&s.game.title, Type::barlow(16.0, 600), tokens::SOFT));
        if let Some(room) = &room {
            d.spawn(Node {
                column_gap: Val::Px(10.0),
                align_items: AlignItems::Center,
                ..default()
            })
            .with_children(|row| {
                row.spawn(text(&room.name, Type::condensed(32.0, 700), tokens::INK));
                if room.role != RoomRole::Play {
                    row.spawn(pill(
                        &format!("{:?}", room.role).to_lowercase(),
                        Type::barlow(13.0, 600),
                        tokens::white(0.14),
                        tokens::INK,
                        22.0,
                        10.0,
                    ));
                }
            });
        }
        d.spawn(text(
            &locale::format(
                "room_check_progress",
                &[
                    ("n", &(s.at + 1)),
                    ("all", &s.rooms.len()),
                    ("ok", &ok),
                    ("wrong", &wrong),
                ],
            ),
            Type::barlow(14.0, 500),
            tokens::MUTED,
        ));
        // One segment per room: green looks right, red wrong, faint unchecked, a ring here.
        d.spawn(Node {
            height: Val::Px(10.0),
            width: Val::Percent(100.0),
            column_gap: Val::Px(if s.rooms.len() > 40 { 1.0 } else { 2.0 }),
            ..default()
        })
        .with_children(|bar| {
            for (i, r) in s.rooms.iter().enumerate() {
                let color = match s.verdicts.rooms.get(&r.name) {
                    Some(v) if v.ok() => tokens::AHEAD,
                    Some(_) => tokens::BEHIND,
                    None => tokens::white(0.16),
                };
                let mut seg = bar.spawn((
                    Node {
                        flex_grow: 1.0,
                        flex_basis: Val::Px(0.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    BackgroundColor(color),
                ));
                if i == s.at {
                    seg.insert(Outline::new(Val::Px(2.0), Val::Px(1.0), tokens::INK));
                }
            }
        });
        let (status, color) = match &verdict {
            Some(v) if v.ok() => (locale::text("room_check_status_ok").to_owned(), tokens::AHEAD),
            Some(v) if v.note.is_empty() => {
                (locale::text("room_check_status_wrong").to_owned(), tokens::BEHIND)
            }
            Some(v) => (
                locale::format("room_check_status_wrong_note", &[("note", &v.note)]),
                tokens::BEHIND,
            ),
            None => (locale::text("room_check_status_new").to_owned(), tokens::MUTED),
        };
        d.spawn((
            Node {
                width: Val::Px(inner),
                ..default()
            },
            children![text(&status, Type::barlow(15.0, 600), color)],
        ));
        match &s.note {
            Some(note) => {
                let name = room.as_ref().map(|r| r.name.clone()).unwrap_or_default();
                d.spawn(text(
                    &locale::format("room_check_note_title", &[("room", &name)]),
                    Type::barlow(18.0, 700),
                    tokens::AMBER,
                ));
                d.spawn((
                    Node {
                        min_height: Val::Px(70.0),
                        width: Val::Px(inner),
                        padding: UiRect::all(Val::Px(10.0)),
                        ..default()
                    },
                    Shape::fill(tokens::white(0.1)),
                    children![text(&format!("{note}|"), Type::barlow(17.0, 500), tokens::INK)],
                ));
                d.spawn((
                    Node {
                        width: Val::Px(inner),
                        ..default()
                    },
                    children![text(
                        locale::text("room_check_note_hint"),
                        Type::barlow(13.0, 500),
                        tokens::MUTED
                    )],
                ));
                d.spawn(Node {
                    column_gap: Val::Px(8.0),
                    flex_wrap: FlexWrap::Wrap,
                    row_gap: Val::Px(8.0),
                    ..default()
                })
                .with_children(|row| {
                    key_button(
                        row,
                        crate::ui::hints::ENTER,
                        locale::text("room_check_save"),
                        ButtonKind::Primary,
                        Hit::SaveNote,
                    );
                    key_button(
                        row,
                        crate::ui::hints::ESC,
                        locale::text("room_check_cancel"),
                        ButtonKind::Control,
                        Hit::Cancel,
                    );
                });
            }
            None => {
                d.spawn(Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(8.0),
                    ..default()
                })
                .with_children(|col| {
                    key_button(
                        col,
                        "F7",
                        locale::text("room_check_ok"),
                        ButtonKind::Primary,
                        Hit::Ok,
                    );
                    key_button(
                        col,
                        "F8",
                        locale::text("room_check_wrong"),
                        ButtonKind::Secondary,
                        Hit::Wrong,
                    );
                    key_button(
                        col,
                        "PgDn",
                        locale::text("room_check_next"),
                        ButtonKind::Control,
                        Hit::Next,
                    );
                    key_button(
                        col,
                        "PgUp",
                        locale::text("room_check_prev"),
                        ButtonKind::Control,
                        Hit::Prev,
                    );
                });
            }
        }
        if let Some((flash, good)) = &s.flash {
            d.spawn(text(
                flash,
                Type::barlow(14.0, 600),
                if *good { tokens::AHEAD } else { tokens::AMBER },
            ));
        }
        label(d, "room_check_in_room");
        let kinds = if s.kinds.is_empty() {
            locale::text("room_check_in_room_none").to_owned()
        } else {
            s.kinds
                .iter()
                .map(|(k, n)| if *n > 1 { format!("{k} ×{n}") } else { k.clone() })
                .collect::<Vec<_>>()
                .join("   ")
        };
        d.spawn((
            Node {
                width: Val::Px(inner),
                ..default()
            },
            children![text(&kinds, Type::barlow(14.0, 500), tokens::SOFT)],
        ));
        label(d, "room_check_hover");
        d.spawn((
            Node {
                width: Val::Px(inner),
                ..default()
            },
            children![(
                text(&hover_line(hover), Type::barlow(14.0, 600), tokens::INK),
                HoverText
            )],
        ));
        d.spawn((
            Node {
                width: Val::Px(inner),
                ..default()
            },
            children![text(
                locale::text("room_check_game_keys"),
                Type::barlow(13.0, 500),
                tokens::MUTED
            )],
        ));
    });
}

fn spawn_left(commands: &mut Commands, s: &Session, at: Place) {
    let rows = ((at.3 - 70.0) / 26.0).floor().clamp(4.0, LIST as f32) as usize;
    let n = s.rooms.len();
    let start = s.at.saturating_sub(rows / 2).min(n.saturating_sub(rows));
    let end = (start + rows).min(n);
    commands.spawn(dock_node(Dock::Left, at)).with_children(|d| {
        label(d, "room_check_rooms");
        if start > 0 {
            d.spawn(text(
                &locale::format("room_check_more", &[("n", &start)]),
                Type::barlow(13.0, 500),
                tokens::MUTED,
            ));
        }
        for i in start..end {
            let r = &s.rooms[i];
            let color = match s.verdicts.rooms.get(&r.name) {
                Some(v) if v.ok() => tokens::AHEAD,
                Some(_) => tokens::BEHIND,
                None => tokens::white(0.22),
            };
            let here = i == s.at;
            d.spawn((
                Hit::Room(i),
                bevy::ui_widgets::Button,
                Node {
                    height: Val::Px(24.0),
                    column_gap: Val::Px(8.0),
                    align_items: AlignItems::Center,
                    padding: UiRect::horizontal(Val::Px(8.0)),
                    ..default()
                },
                Shape::fill(if here {
                    tokens::white(0.16)
                } else {
                    tokens::white(0.0)
                }),
            ))
            .with_children(|row| {
                row.spawn((
                    Node {
                        width: Val::Px(10.0),
                        height: Val::Px(10.0),
                        ..default()
                    },
                    BackgroundColor(color),
                ));
                row.spawn(text(
                    &r.name,
                    Type::barlow(14.0, if here { 700 } else { 500 }),
                    if here { tokens::INK } else { tokens::SOFT },
                ));
            });
        }
        if end < n {
            d.spawn(text(
                &locale::format("room_check_more", &[("n", &(n - end))]),
                Type::barlow(13.0, 500),
                tokens::MUTED,
            ));
        }
    });
}

/// The `room-check.dock` scene: a session on `package` (verdicts in memory, nothing written),
/// its second room rated right and its first wrong with a note.
#[cfg(test)]
pub(crate) fn preview_session(world: &mut World, package: &Path) {
    let pkg = crate::package::open(package, false).expect("the scene's package opens");
    let rooms = rooms_of(&pkg.def);
    let mut verdicts = Verdicts::default();
    let wrong = Verdict {
        result: "wrong".into(),
        date: "2026-12-04".into(),
        note: "the spikes are a pixel too low [@spike_low]".into(),
    };
    if let Some(r) = rooms.first() {
        verdicts.rooms.insert(r.name.clone(), wrong);
    }
    if let Some(r) = rooms.get(1) {
        verdicts.rooms.insert(
            r.name.clone(),
            Verdict {
                result: "ok".into(),
                ..default()
            },
        );
    }
    world.insert_resource(Session {
        game: GameEntry {
            dir: package.to_owned(),
            package: package.to_owned(),
            title: "Clear fixture".into(),
            rooms: rooms.iter().map(|r| r.name.clone()).collect(),
        },
        rooms,
        verdicts,
        at: 0,
        note: None,
        flash: Some(("stage looks right".into(), true)),
        kinds: vec![("@spike_low".into(), 3), ("@warp_text".into(), 1)],
    });
}

/// Opens the board on the first frame when the launcher asked for it.
fn open_at_start(world: &mut World, mut done: Local<bool>) {
    if *done {
        return;
    }
    *done = true;
    if std::env::var(START_VAR).is_ok_and(|v| v == "1") {
        open(world);
    }
}

// ---------------------------------------------------------------- registration

/// The room check's place in the module list: no flags; its plugin in developer mode.
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = crate::registration::NoArgs;

    fn add(app: &mut App, _args: Self::Args, startup: &crate::registration::Startup) {
        if !startup.developer.is_on() || cfg!(target_arch = "wasm32") {
            return;
        }
        // The settings row reads this; tests never set it (they share one process).
        ENABLED.store(true, Ordering::Relaxed);
        add_to(app, std::env::var_os(GAMES_VAR).map(PathBuf::from));
        app.add_systems(Update, open_at_start);
    }
}

/// The room check's resources, observers and systems, listing the games in `games_dir`.
pub(crate) fn add_to(app: &mut App, games_dir: Option<PathBuf>) {
    app.insert_resource(Board {
        games_dir,
        ..default()
    })
    .init_resource::<Hover>()
    .init_resource::<Built>()
    .add_message::<KeyboardInput>()
    .add_observer(on_card)
    .add_observer(on_hit)
    .add_systems(
        PreUpdate,
        (board_keys, session_keys).after(bevy::input::InputSystems),
    )
    .configure_sets(FixedUpdate, crate::view::SimTick.run_if(not_typing))
    .add_systems(Update, (end, draw_board).chain())
    .add_systems(
        Update,
        (follow_room, hover, draw_dock)
            .chain()
            .run_if(in_state(AppScreen::Run)),
    );
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
    }

    /// A games folder in a fresh temporary folder: a copy of the `rooms.pkg` fixture as the game
    /// `rooms` (its verdicts are written there, never into the repo).
    pub(crate) fn games_folder(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("iwbtg-room-check-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        copy_dir(&fixtures().join("rooms.pkg"), &root.join("rooms"));
        root
    }

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let target = to.join(e.file_name());
            if e.path().is_dir() {
                copy_dir(&e.path(), &target);
            } else {
                std::fs::copy(e.path(), target).unwrap();
            }
        }
    }

    /// A folder of package folders lists each as a game with its rooms but the boot room; the
    /// games repo's `<game>/package` layout too.
    #[test]
    fn the_games_folder_lists_package_folders() {
        let games = list_games(&fixtures());
        let rooms = games
            .iter()
            .find(|g| g.dir.ends_with("rooms.pkg"))
            .expect("rooms.pkg");
        assert_eq!(
            rooms.package, rooms.dir,
            "a package folder is its own game folder"
        );
        assert!(!rooms.rooms.contains(&"boot".to_owned()), "{:?}", rooms.rooms);
        assert!(rooms.rooms.contains(&"stage".to_owned()), "{:?}", rooms.rooms);
        let tmp = std::env::temp_dir().join(format!("iwbtg-room-check-nest-{}", std::process::id()));
        let nested = tmp.join("some_game").join("package");
        std::fs::create_dir_all(nested.join("rooms")).unwrap();
        std::fs::write(nested.join("game.toml"), "title = \"Some game\"\n").unwrap();
        std::fs::write(nested.join("rooms/a.toml"), "role = \"play\"\n").unwrap();
        std::fs::write(nested.join("rooms/a.tiles.toml"), "").unwrap();
        let listed = list_games(&tmp);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].dir, tmp.join("some_game"));
        assert_eq!(
            (listed[0].title.as_str(), listed[0].rooms.clone()),
            ("Some game", vec!["a".to_owned()])
        );
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    /// The next unchecked room wraps past the end and skips checked rooms; none when all are.
    #[test]
    fn the_next_unchecked_room_skips_checked_ones() {
        let rooms: Vec<RoomEntry> = ["a", "b", "c"]
            .iter()
            .enumerate()
            .map(|(i, n)| RoomEntry {
                name: (*n).to_owned(),
                role: RoomRole::Play,
                id: RoomId(i as u32),
            })
            .collect();
        let mut v = Verdicts::default();
        assert_eq!(next_unchecked(&rooms, &v, 0), Some(1));
        v.rooms.insert("b".into(), Verdict::default());
        assert_eq!(next_unchecked(&rooms, &v, 0), Some(2));
        assert_eq!(next_unchecked(&rooms, &v, 2), Some(0));
        v.rooms.insert("a".into(), Verdict::default());
        v.rooms.insert("c".into(), Verdict::default());
        assert_eq!(next_unchecked(&rooms, &v, 1), None);
    }

    /// A verdict is written to the game's file with its note trimmed, and read back.
    #[test]
    fn a_verdict_is_saved_with_its_note() {
        let root = games_folder("verdict");
        let dir = root.join("rooms");
        let pkg = crate::package::open(&dir, false).unwrap();
        let mut s = Session {
            game: GameEntry {
                dir: dir.clone(),
                package: dir.clone(),
                title: "Rooms".into(),
                rooms: Vec::new(),
            },
            rooms: rooms_of(&pkg.def),
            verdicts: Verdicts::default(),
            at: 0,
            note: Some("x".into()),
            flash: None,
            kinds: Vec::new(),
        };
        let first = s.rooms[0].name.clone();
        s.rate(false, "  the stars look off ").unwrap();
        assert!(s.note.is_none());
        let back = Verdicts::read(&dir);
        let v = back.rooms.get(&first).expect("the verdict");
        assert_eq!(
            (v.result.as_str(), v.note.as_str()),
            ("wrong", "the stars look off")
        );
        assert_eq!(back.count([first.as_str()]), (0, 1));
        let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert!(text.starts_with("# The owner's room check"), "{text}");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
