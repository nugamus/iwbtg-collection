//! The owner's room check (developer mode only): play any room of the ported games and record
//! whether it looks and plays like the original.
//!
//! Settings → General → Owner room check opens the panel (the row shows only in developer mode,
//! on a native build). It lists the games in the folder `IWBTG_GAMES` names (the games repo:
//! each `<game>/package/`, or a package folder directly) and, for the picked game, every room but
//! the boot room with what was recorded for it. Enter (or a click) plays the room as an unranked
//! practice run from its start; while it plays, a strip at the top names the room. Escape → Back
//! to game select comes back to the panel, which asks how the room was: Looks right (Enter),
//! Something is wrong (W, then a typed note and Enter) or Skip (S or Escape). A verdict is written
//! at once to `<game>/room-check.toml`, which the games repo's `tools/progress.py` scores, and the
//! focus moves to the next room.
//!
//! While the panel is open the screens behind it take no keys (`settings_screen::closed`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use iwbtg_sim::def::{RoomId, RoomRole};
use iwbtg_sim::room::StartPoint;
use serde::{Deserialize, Serialize};

use crate::locale;
use crate::shell::AppScreen;
use crate::ui::fonts::Type;
use crate::ui::shape::Shape;
use crate::ui::tokens;
use crate::ui::widgets::{ButtonKind, button, pill, text};

/// The environment variable naming the games folder (the room-check launcher sets it).
pub const GAMES_VAR: &str = "IWBTG_GAMES";
/// The file a game's verdicts are written to, in the game's folder.
pub const FILE: &str = "room-check.toml";
/// How many rows of a list show at once; the list scrolls with the focus.
const WINDOW: usize = 14;
const ROW_H: f32 = 34.0;

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Whether this run offers the room check (developer mode on a native build).
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// What was recorded for one room.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    /// `ok` or `wrong`.
    pub result: String,
    pub date: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// A game's `room-check.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdicts {
    #[serde(default)]
    pub rooms: BTreeMap<String, Verdict>,
}

const HEADER: &str = "# The owner's room check, written by the client (Settings > Owner room check, developer\n\
# mode). tools/progress.py scores it. result: ok or wrong.\n\n";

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
}

/// One game in the folder.
#[derive(Clone, Debug, PartialEq)]
pub struct GameEntry {
    /// Where its `room-check.toml` lives (the game's folder).
    pub dir: PathBuf,
    /// Its package folder (the one with `game.toml`).
    pub package: PathBuf,
    pub title: String,
}

/// One room of the picked game.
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
            Some(GameEntry {
                dir: d,
                package,
                title,
            })
        })
        .collect()
}

/// Every room a player can see: all but the engine's boot room.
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

/// Which list the arrows move in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Column {
    #[default]
    Games,
    Rooms,
}

/// The panel's state.
#[derive(Resource, Debug, Default)]
pub struct RoomCheck {
    pub open: bool,
    pub games_dir: Option<PathBuf>,
    pub games: Vec<GameEntry>,
    pub game: usize,
    pub rooms: Vec<RoomEntry>,
    pub room: usize,
    pub column: Column,
    pub verdicts: Verdicts,
    /// The room just played, waiting for a verdict.
    pub rate: Option<String>,
    /// The note being typed for a `wrong` verdict.
    pub note: Option<String>,
    /// The room a Play started: (room name, whether its run was seen open).
    playing: Option<(String, bool)>,
    /// The game whose rooms are listed.
    loaded: Option<usize>,
}

impl RoomCheck {
    /// The room list's game, the verdicts and the rooms: `rooms` from its package (`Err`: why it
    /// does not open).
    fn pick_game(&mut self, i: usize, trace_mode: bool) -> Result<(), String> {
        let Some(game) = self.games.get(i).cloned() else {
            return Ok(());
        };
        self.game = i;
        if self.loaded == Some(i) {
            return Ok(());
        }
        self.verdicts = Verdicts::read(&game.dir);
        self.rooms.clear();
        self.room = 0;
        self.loaded = Some(i);
        let pkg = crate::package::open(&game.package, trace_mode).map_err(|e| e.to_string())?;
        self.rooms = rooms_of(&pkg.def);
        // Start at the first room with no verdict yet.
        self.room = self
            .rooms
            .iter()
            .position(|r| !self.verdicts.rooms.contains_key(&r.name))
            .unwrap_or(0);
        Ok(())
    }

    /// Records `result` for the room being rated, writes the file and moves to the next room.
    pub fn record(&mut self, result: &str, note: &str) -> std::io::Result<()> {
        let Some(room) = self.rate.take() else {
            return Ok(());
        };
        self.note = None;
        let Some(game) = self.games.get(self.game) else {
            return Ok(());
        };
        self.verdicts.rooms.insert(
            room.clone(),
            Verdict {
                result: result.to_owned(),
                date: chrono::Local::now().format("%Y-%m-%d").to_string(),
                note: note.trim().to_owned(),
            },
        );
        if let Some(i) = self.rooms.iter().position(|r| r.name == room) {
            self.room = (i + 1).min(self.rooms.len().saturating_sub(1));
        }
        self.verdicts.write(&game.dir)
    }

    /// How many of the picked game's rooms have a verdict.
    fn checked(&self) -> usize {
        self.rooms
            .iter()
            .filter(|r| self.verdicts.rooms.contains_key(&r.name))
            .count()
    }
}

/// Whether the panel is closed (the screens behind take keys again).
pub fn closed(r: Option<Res<RoomCheck>>) -> bool {
    !r.is_some_and(|r| r.open)
}

/// Opens the panel (Settings → Owner room check): the settings overlay closes under it.
pub(crate) fn open(world: &mut World) {
    if let Some(mut o) = world.get_resource_mut::<crate::settings_screen::Overlay>() {
        o.open = false;
    }
    let trace_mode = trace_mode(world);
    let Some(mut r) = world.get_resource_mut::<RoomCheck>() else {
        return;
    };
    r.open = true;
    r.games = r.games_dir.as_deref().map(list_games).unwrap_or_default();
    r.loaded = None;
    let game = r.game.min(r.games.len().saturating_sub(1));
    if let Err(e) = r.pick_game(game, trace_mode) {
        fail(&r, &e);
    }
}

fn trace_mode(world: &World) -> bool {
    world
        .get_resource::<crate::shell::Shell>()
        .is_some_and(|s| s.trace_mode())
}

fn fail(r: &RoomCheck, error: &str) {
    let game = r.games.get(r.game).map(|g| g.title.as_str()).unwrap_or("");
    crate::ui::notice::post(
        crate::ui::notice::Kind::Drop,
        &locale::format("room_check_load_failed", &[("game", &game), ("error", &error)]),
    );
}

/// Plays the focused room as an unranked practice run from its start.
fn play(world: &mut World) {
    let Some(mut r) = world.get_resource_mut::<RoomCheck>() else {
        return;
    };
    let (Some(game), Some(room)) = (r.games.get(r.game).cloned(), r.rooms.get(r.room).cloned()) else {
        return;
    };
    r.open = false;
    r.rate = None;
    r.note = None;
    r.playing = Some((room.name.clone(), false));
    crate::shell::start_practice(
        world,
        &game.package,
        None,
        StartPoint::Room {
            room: room.id,
            difficulty: 0,
        },
    );
}

/// The `settings.room-check` scene: the focused room waits for a verdict, as after its run.
#[cfg(test)]
pub(crate) fn preview_rate(world: &mut World) {
    if let Some(mut r) = world.get_resource_mut::<RoomCheck>() {
        r.column = Column::Rooms;
        r.rate = r.rooms.get(r.room).map(|room| room.name.clone());
    }
}

/// After a room's run (or a start that failed), the panel opens again and asks how it was.
fn come_back(world: &mut World) {
    let in_run = world
        .get_resource::<State<AppScreen>>()
        .is_some_and(|s| *s.get() == AppScreen::Run);
    // A start still loading, or committed and about to enter the run.
    let pending = world.contains_resource::<crate::shell::PendingStart>()
        || world
            .get_resource::<NextState<AppScreen>>()
            .is_some_and(|n| matches!(n, NextState::Pending(_) | NextState::PendingIfDifferent(_)));
    let Some(mut r) = world.get_resource_mut::<RoomCheck>() else {
        return;
    };
    let Some((room, seen)) = r.playing.clone() else {
        return;
    };
    if in_run {
        if !seen {
            r.playing = Some((room, true));
        }
        return;
    }
    if pending {
        return;
    }
    r.playing = None;
    r.open = true;
    // A start that failed has its own notice; only a played room is rated.
    if seen {
        r.rate = Some(room);
    }
}

/// The panel's buttons and rows.
#[derive(Component, Clone, Debug, PartialEq)]
enum Hit {
    Game(usize),
    Room(usize),
    Ok,
    Wrong,
    Skip,
    SaveNote,
    Play,
    Close,
}

/// The panel's root.
#[derive(Component)]
struct Panel;

/// The strip naming the room during its run.
#[derive(Component)]
struct Banner;

fn act(world: &mut World, hit: Hit) {
    let trace_mode = trace_mode(world);
    let Some(mut r) = world.get_resource_mut::<RoomCheck>() else {
        return;
    };
    let mut start = false;
    let saved = match hit {
        Hit::Game(i) => {
            r.column = Column::Rooms;
            if let Err(e) = r.pick_game(i, trace_mode) {
                fail(&r, &e);
            }
            None
        }
        Hit::Room(i) => {
            r.room = i;
            r.column = Column::Rooms;
            start = r.rate.is_none();
            None
        }
        Hit::Play => {
            start = r.rate.is_none() && !r.rooms.is_empty();
            None
        }
        Hit::Ok => Some(r.record("ok", "")),
        Hit::Wrong => {
            r.note = Some(String::new());
            None
        }
        Hit::SaveNote => {
            let note = r.note.clone().unwrap_or_default();
            Some(r.record("wrong", &note))
        }
        Hit::Skip => {
            r.rate = None;
            r.note = None;
            None
        }
        Hit::Close => {
            r.open = false;
            r.rate = None;
            r.note = None;
            None
        }
    };
    if let Some(Err(e)) = saved {
        crate::ui::notice::post(crate::ui::notice::Kind::Storage, &e.to_string());
    }
    if start {
        play(world);
    }
}

fn on_activate(activate: On<Activate>, hits: Query<&Hit>, mut commands: Commands) {
    if let Ok(hit) = hits.get(activate.entity) {
        let hit = hit.clone();
        commands.queue(move |world: &mut World| act(world, hit));
    }
}

/// Keys while the panel is open. Every key it sees stays with it: the screens behind wait
/// (`settings_screen::closed`), and the press that closes it reaches none of them.
fn keys(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut typed: MessageReader<KeyboardInput>,
    mut r: ResMut<RoomCheck>,
    mut commands: Commands,
) {
    if !r.open {
        typed.clear();
        return;
    }
    let pressed = |k: KeyCode| keys.just_pressed(k);
    let hit = if let Some(note) = &r.note {
        let mut note = note.clone();
        let mut hit = None;
        for ev in typed.read().filter(|e| e.state.is_pressed()) {
            match &ev.logical_key {
                Key::Enter => hit = Some(Hit::SaveNote),
                Key::Escape => hit = Some(Hit::Skip),
                Key::Backspace => {
                    note.pop();
                }
                Key::Space => note.push(' '),
                Key::Character(c) if !c.chars().any(char::is_control) => note.push_str(c),
                _ => {}
            }
        }
        if r.note.as_ref() != Some(&note) {
            r.note = Some(note);
        }
        hit
    } else if r.rate.is_some() {
        if pressed(KeyCode::Enter) {
            Some(Hit::Ok)
        } else if pressed(KeyCode::KeyW) {
            Some(Hit::Wrong)
        } else if pressed(KeyCode::KeyS) || pressed(KeyCode::Escape) {
            Some(Hit::Skip)
        } else {
            None
        }
    } else if pressed(KeyCode::Escape) {
        Some(Hit::Close)
    } else if pressed(KeyCode::Enter) {
        Some(match r.column {
            Column::Games => Hit::Game(r.game),
            Column::Rooms => Hit::Play,
        })
    } else {
        let step = i32::from(pressed(KeyCode::ArrowDown)) - i32::from(pressed(KeyCode::ArrowUp));
        let side = if pressed(KeyCode::ArrowRight) {
            Some(Column::Rooms)
        } else if pressed(KeyCode::ArrowLeft) {
            Some(Column::Games)
        } else {
            None
        };
        if let Some(side) = side
            && r.column != side
        {
            r.column = side;
        }
        let column = r.column;
        match column {
            Column::Games if step != 0 && !r.games.is_empty() => {
                let n = r.games.len() as i32;
                r.game = (r.game as i32 + step).rem_euclid(n) as usize;
            }
            Column::Rooms if step != 0 && !r.rooms.is_empty() => {
                let n = r.rooms.len() as i32;
                r.room = (r.room as i32 + step).rem_euclid(n) as usize;
            }
            _ => {}
        }
        None
    };
    typed.clear();
    keys.reset_all();
    if let Some(hit) = hit {
        commands.queue(move |world: &mut World| act(world, hit));
    }
}

/// The rows of a list that show: a window of [`WINDOW`] around `at`.
fn window(len: usize, at: usize) -> std::ops::Range<usize> {
    let start = at.saturating_sub(WINDOW / 2).min(len.saturating_sub(WINDOW));
    start..(start + WINDOW).min(len)
}

/// Builds the panel again whenever its state changes; despawns it when it closes.
fn draw(r: Res<RoomCheck>, panels: Query<Entity, With<Panel>>, mut commands: Commands) {
    if !r.is_changed() {
        return;
    }
    for e in &panels {
        commands.entity(e).despawn();
    }
    if r.open {
        View::of(&r).spawn(&mut commands);
    }
}

/// What the panel shows, taken from [`RoomCheck`] so the tree is built from plain data.
struct View {
    folder: String,
    games: Vec<(usize, String, bool)>,
    games_above: usize,
    games_below: usize,
    rooms: Vec<(usize, String, RoomRole, Option<Verdict>, bool)>,
    rooms_above: usize,
    rooms_below: usize,
    checked: (usize, usize),
    column: Column,
    rate: Option<String>,
    note: Option<String>,
}

impl View {
    fn of(r: &RoomCheck) -> View {
        let gw = window(r.games.len(), r.game);
        let rw = window(r.rooms.len(), r.room);
        View {
            folder: r
                .games_dir
                .as_ref()
                .and_then(|d| d.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            games: gw
                .clone()
                .map(|i| (i, r.games[i].title.clone(), i == r.game))
                .collect(),
            games_above: gw.start,
            games_below: r.games.len() - gw.end,
            rooms: rw
                .clone()
                .map(|i| {
                    let room = &r.rooms[i];
                    (
                        i,
                        room.name.clone(),
                        room.role,
                        r.verdicts.rooms.get(&room.name).cloned(),
                        i == r.room,
                    )
                })
                .collect(),
            rooms_above: rw.start,
            rooms_below: r.rooms.len() - rw.end,
            checked: (r.checked(), r.rooms.len()),
            column: r.column,
            rate: r.rate.clone(),
            note: r.note.clone(),
        }
    }

    fn spawn(self, commands: &mut Commands) {
        commands
            .spawn((
                Panel,
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
                BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.7)),
                GlobalZIndex(70),
            ))
            .with_children(|c| {
                c.spawn((
                    Node {
                        width: Val::Px(980.0),
                        max_width: Val::Percent(96.0),
                        max_height: Val::Percent(94.0),
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(12.0),
                        padding: UiRect::all(Val::Px(26.0)),
                        overflow: Overflow::clip(),
                        ..default()
                    },
                    Shape::fill(tokens::CARD_SOLID).with_shadow(16.0, 48.0, tokens::black(0.55)),
                ))
                .with_children(|p| self.content(p));
            });
    }

    fn content(self, p: &mut ChildSpawnerCommands) {
        p.spawn(text(
            locale::text("room_check_title"),
            Type::condensed(36.0, 700),
            tokens::INK,
        ));
        p.spawn(text(
            &locale::format("room_check_help", &[("dir", &self.folder)]),
            Type::barlow(15.0, 500),
            tokens::MUTED,
        ));
        if let Some(room) = &self.rate {
            p.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(10.0),
                    padding: UiRect::all(Val::Px(14.0)),
                    ..default()
                },
                Shape::fill(tokens::white(0.06)),
            ))
            .with_children(|q| {
                q.spawn(text(
                    &locale::format("room_check_rate", &[("room", room)]),
                    Type::condensed(26.0, 700),
                    tokens::AMBER,
                ));
                match &self.note {
                    Some(note) => {
                        q.spawn(text(
                            locale::text("room_check_note"),
                            Type::barlow(15.0, 500),
                            tokens::MUTED,
                        ));
                        q.spawn((
                            Node {
                                min_height: Val::Px(40.0),
                                padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
                                ..default()
                            },
                            Shape::fill(tokens::white(0.1)),
                            children![text(&format!("{note}_"), Type::barlow(18.0, 500), tokens::INK)],
                        ));
                        buttons(
                            q,
                            &[
                                (
                                    locale::text("room_check_save"),
                                    ButtonKind::Primary,
                                    Hit::SaveNote,
                                ),
                                (locale::text("room_check_skip"), ButtonKind::Secondary, Hit::Skip),
                            ],
                        );
                    }
                    None => {
                        buttons(
                            q,
                            &[
                                (locale::text("room_check_ok"), ButtonKind::Primary, Hit::Ok),
                                (
                                    locale::text("room_check_wrong"),
                                    ButtonKind::Secondary,
                                    Hit::Wrong,
                                ),
                                (locale::text("room_check_skip"), ButtonKind::Secondary, Hit::Skip),
                            ],
                        );
                    }
                }
            });
        }
        let column = self.column;
        p.spawn(Node {
            column_gap: Val::Px(18.0),
            min_height: Val::Px(0.0),
            ..default()
        })
        .with_children(|cols| {
            cols.spawn(Node {
                width: Val::Px(330.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(4.0),
                ..default()
            })
            .with_children(|g| {
                g.spawn(text(locale::text("room_check_games"), Type::LABEL, tokens::MUTED));
                more(g, self.games_above);
                for (i, title, picked) in &self.games {
                    let focus = *picked && column == Column::Games;
                    g.spawn((
                        row_button(*picked, focus),
                        Hit::Game(*i),
                        children![text(title, Type::barlow(16.0, 600), tokens::INK)],
                    ));
                }
                more(g, self.games_below);
            });
            cols.spawn(Node {
                flex_grow: 1.0,
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(4.0),
                ..default()
            })
            .with_children(|g| {
                g.spawn(text(
                    &format!(
                        "{} · {}",
                        locale::text("room_check_rooms"),
                        locale::format(
                            "room_check_checked",
                            &[("n", &self.checked.0), ("all", &self.checked.1)]
                        )
                    ),
                    Type::LABEL,
                    tokens::MUTED,
                ));
                more(g, self.rooms_above);
                for (i, name, role, verdict, picked) in &self.rooms {
                    let focus = *picked && column == Column::Rooms;
                    let (mark, fill, ink) = match verdict.as_ref().map(|v| v.result.as_str()) {
                        Some("ok") => (
                            locale::text("room_check_mark_ok"),
                            tokens::AHEAD,
                            tokens::ON_LIGHT,
                        ),
                        Some("wrong") => (
                            locale::text("room_check_mark_wrong"),
                            tokens::BEHIND,
                            tokens::ON_LIGHT,
                        ),
                        _ => ("—", tokens::white(0.1), tokens::MUTED),
                    };
                    let note = verdict.as_ref().map(|v| v.note.clone()).unwrap_or_default();
                    let role = if *role == RoomRole::Play {
                        String::new()
                    } else {
                        format!("{role:?}").to_lowercase()
                    };
                    g.spawn((row_button(*picked, focus), Hit::Room(*i)))
                        .with_children(|row| {
                            row.spawn(pill(mark, Type::barlow(13.0, 700), fill, ink, 22.0, 10.0));
                            row.spawn(text(name, Type::barlow(16.0, 600), tokens::INK));
                            if !role.is_empty() {
                                row.spawn(text(&role, Type::barlow(13.0, 500), tokens::MUTED));
                            }
                            if !note.is_empty() {
                                row.spawn(text(&note, Type::barlow(13.0, 500), tokens::ACCENT_LIGHT));
                            }
                        });
                }
                more(g, self.rooms_below);
            });
        });
        if self.rate.is_none() {
            buttons(
                p,
                &[
                    (locale::text("room_check_play"), ButtonKind::Primary, Hit::Play),
                    (
                        locale::text("room_check_close"),
                        ButtonKind::Secondary,
                        Hit::Close,
                    ),
                ],
            );
        }
    }
}

/// A list row: a clickable strip, lit when picked and ringed when the keys are on it.
fn row_button(picked: bool, focus: bool) -> impl Bundle {
    let fill = if focus {
        tokens::white(0.18)
    } else if picked {
        tokens::white(0.09)
    } else {
        tokens::white(0.035)
    };
    (
        bevy::ui_widgets::Button,
        Node {
            height: Val::Px(ROW_H),
            column_gap: Val::Px(10.0),
            align_items: AlignItems::Center,
            padding: UiRect::horizontal(Val::Px(10.0)),
            overflow: Overflow::clip(),
            ..default()
        },
        Shape::fill(fill),
    )
}

/// "n more" above or below a list window.
fn more(c: &mut ChildSpawnerCommands, n: usize) {
    if n > 0 {
        c.spawn(text(
            &locale::format("room_check_more", &[("n", &n)]),
            Type::barlow(13.0, 500),
            tokens::MUTED,
        ));
    }
}

fn buttons(c: &mut ChildSpawnerCommands, list: &[(&str, ButtonKind, Hit)]) {
    c.spawn(Node {
        column_gap: Val::Px(10.0),
        align_items: AlignItems::Center,
        ..default()
    })
    .with_children(|row| {
        for (label, kind, hit) in list {
            row.spawn((button(label, *kind), hit.clone()));
        }
    });
}

/// The strip at the top of a room-check run: which room, and how to rate it.
fn banner(mut commands: Commands, r: Option<Res<RoomCheck>>) {
    let Some(room) = r
        .as_ref()
        .and_then(|r| r.playing.as_ref())
        .map(|(room, _)| room.clone())
    else {
        return;
    };
    commands.spawn((
        Banner,
        crate::shell::RUN_ONLY,
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(6.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        GlobalZIndex(50),
        Pickable::IGNORE,
        children![pill(
            &locale::format("room_check_banner", &[("room", &room)]),
            Type::barlow(14.0, 600),
            tokens::black(0.7),
            tokens::INK,
            28.0,
            12.0,
        )],
    ));
}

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
    }
}

/// The room check's resource, observer and systems, listing the games in `games_dir`.
pub(crate) fn add_to(app: &mut App, games_dir: Option<PathBuf>) {
    app.insert_resource(RoomCheck {
        games_dir,
        ..default()
    })
    .add_observer(on_activate)
    .add_systems(PreUpdate, keys.after(bevy::input::InputSystems))
    .add_systems(Update, (come_back, draw).chain())
    .add_systems(OnEnter(AppScreen::Run), banner);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
    }

    /// A folder of package folders lists each as a game; the games repo's `<game>/package` too.
    #[test]
    fn the_games_folder_lists_package_folders() {
        let games = list_games(&fixtures());
        let maps = games
            .iter()
            .find(|g| g.dir.ends_with("maps.pkg"))
            .expect("maps.pkg");
        assert_eq!(maps.package, maps.dir, "a package folder is its own game folder");
        assert!(!maps.title.is_empty());
        let tmp = std::env::temp_dir().join(format!("iwbtg-room-check-{}", std::process::id()));
        let nested = tmp.join("some_game").join("package");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("game.toml"), "title = \"Some game\"\n").unwrap();
        let listed = list_games(&tmp);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].dir, tmp.join("some_game"));
        assert_eq!(listed[0].title, "Some game");
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    /// A verdict is written to the game's file, read back, and moves the focus to the next room.
    #[test]
    fn a_verdict_is_saved_and_moves_on() {
        let tmp = std::env::temp_dir().join(format!("iwbtg-room-check-v-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let pkg = crate::package::open(&fixtures().join("maps.pkg"), false).unwrap();
        let mut r = RoomCheck {
            games: vec![GameEntry {
                dir: tmp.clone(),
                package: fixtures().join("maps.pkg"),
                title: "Maps".into(),
            }],
            rooms: rooms_of(&pkg.def),
            ..default()
        };
        assert!(r.rooms.len() >= 2, "{:?}", r.rooms);
        let first = r.rooms[0].name.clone();
        r.rate = Some(first.clone());
        r.record("wrong", "  the stars look off ").unwrap();
        assert_eq!(r.room, 1, "the focus moves to the next room");
        assert!(r.rate.is_none());
        let back = Verdicts::read(&tmp);
        let v = back.rooms.get(&first).expect("the verdict");
        assert_eq!(
            (v.result.as_str(), v.note.as_str()),
            ("wrong", "the stars look off")
        );
        let text = std::fs::read_to_string(tmp.join(FILE)).unwrap();
        assert!(text.starts_with("# The owner's room check"), "{text}");
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    /// A played room comes back to the panel waiting for its verdict once the run is left; a
    /// start that never opened a run comes back without one.
    #[test]
    fn leaving_the_room_asks_for_its_verdict() {
        let mut world = World::new();
        world.insert_resource(State::new(AppScreen::Shelf));
        world.init_resource::<NextState<AppScreen>>();
        world.insert_resource(RoomCheck {
            playing: Some(("stage".into(), false)),
            ..default()
        });
        // No run and no start pending: the start failed, so the panel opens with nothing to rate.
        come_back(&mut world);
        let r = world.resource::<RoomCheck>();
        assert!(r.open && r.playing.is_none() && r.rate.is_none());

        world.insert_resource(RoomCheck {
            playing: Some(("stage".into(), false)),
            ..default()
        });
        world.insert_resource(State::new(AppScreen::Run));
        come_back(&mut world);
        assert_eq!(
            world.resource::<RoomCheck>().playing,
            Some(("stage".into(), true))
        );
        world.insert_resource(State::new(AppScreen::Shelf));
        come_back(&mut world);
        let r = world.resource::<RoomCheck>();
        assert!(r.open && r.playing.is_none());
        assert_eq!(r.rate.as_deref(), Some("stage"));
    }

    /// The list window keeps the focus in view and never runs past either end.
    #[test]
    fn the_list_window_follows_the_focus() {
        assert_eq!(window(5, 3), 0..5);
        assert_eq!(window(40, 0), 0..WINDOW);
        assert_eq!(window(40, 20), 13..13 + WINDOW);
        assert_eq!(window(40, 39), 40 - WINDOW..40);
    }
}
