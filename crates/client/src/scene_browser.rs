//! `iwbtg-client --scenes`: the scene browser (#1867), a dev menu over every UI scene in
//! `ui-scenes.toml`, in the spirit of osu!lazer's test scene browser. Each row names the scene
//! and the last `ui-shots` report's status for it; Enter opens the selected scene with its
//! manifest flags in a new client process, and the menu comes back when that process closes.
//! Escape quits. The page's `?scenes` lists the same rows as links to `?scene=<id>`.
//!
//! A hidden flag: the scene arguments are checked-in, workspace-relative paths, so it is a
//! development tool (a release build without the source tree still opens the pure-UI scenes).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;
use bevy::window::WindowResolution;

use crate::registration::{ClientModule, Startup};
use crate::ui::fonts::Type;
use crate::ui::widgets::text;
use crate::ui::{UiKitPlugin, tokens};

/// The design page, scaled to the window as the gallery is.
const DESIGN: Vec2 = Vec2::new(1920.0, 1080.0);
/// The scene manifest, embedded so the menu and the web page list the same scenes.
const SCENES: &str = include_str!("../ui-scenes.toml");

/// The browser's flag.
#[derive(clap::Args, Debug, Default)]
pub struct ScenesArgs {
    /// Open the scene browser: every UI scene with its last shot status (#1867).
    #[arg(long, hide = true)]
    pub scenes: bool,
}

/// The module's place in the module list (main.rs).
pub struct Registration;

impl ClientModule for Registration {
    type Args = ScenesArgs;

    fn standalone(args: &ScenesArgs, startup: &Startup) -> Option<Result<(), String>> {
        args.scenes.then(|| run(startup))
    }
}

/// One row: the scene, its manifest flags and the last report's status (`None` when untested).
#[derive(Clone, Debug)]
struct Entry {
    id: String,
    args: Vec<String>,
    ok: Option<bool>,
}

#[derive(Resource)]
struct Menu {
    rows: Vec<Entry>,
    index: usize,
    summary: String,
}

/// The scene chosen with Enter, for the process that ran the menu to launch. A static because
/// `App::run` moves the app into the runner: nothing can read a resource after it returns.
static CHOSEN: Mutex<Option<Vec<String>>> = Mutex::new(None);

fn take_chosen() -> Option<Vec<String>> {
    CHOSEN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
}

/// A row's place in `Menu::rows`.
#[derive(Component)]
struct Row(usize);

/// The selected row's flags.
#[derive(Component)]
struct Footer;

/// Opens the menu, then the chosen scene, until the menu is closed (#1867).
fn run(startup: &Startup) -> Result<(), String> {
    loop {
        let chosen = menu(startup.screenshot.clone(), startup.window)?;
        let Some(args) = chosen else {
            return Ok(());
        };
        let exe = std::env::current_exe().map_err(|e| format!("scene browser: {e}"))?;
        // The scene args' package paths are relative to the workspace root, as `ui-shots` runs
        // them (the client crate is two levels below it).
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let status = Command::new(&exe)
            .args(&args)
            .current_dir(&root)
            .status()
            .map_err(|e| format!("{}: {e}", exe.display()))?;
        if !status.success() {
            // The child printed its own error; show the menu again.
            eprintln!("scene browser: the scene exited with {status}");
        }
        if startup.screenshot.is_some() {
            return Ok(());
        }
    }
}

/// Runs the menu app until it exits, and returns the chosen scene's flags.
fn menu(
    screenshot: Option<PathBuf>,
    window: Option<(u32, u32)>,
) -> Result<Option<Vec<String>>, String> {
    let resolution = window
        .map(|(w, h)| WindowResolution::new(w, h).with_scale_factor_override(1.0))
        .unwrap_or_else(|| (1280, 900).into());
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins.set(crate::logging::log_plugin()).set(WindowPlugin {
            primary_window: Some(Window {
                title: "IWBTG Collection: scenes".to_string(),
                resolution,
                ..default()
            }),
            ..default()
        }),
    )
    .add_plugins((crate::render_fix::plugin, UiKitPlugin))
    .insert_resource(ClearColor(tokens::GROUND));
    add(&mut app);
    if let Some(path) = screenshot {
        let size = window.map(|(w, h)| UVec2::new(w, h));
        crate::view::add_screenshot(&mut app, path, size);
    }
    app.run();
    Ok(take_chosen())
}

/// Adds the menu to an app with the kit and a window. The headless `scenes.menu` scene calls this.
pub(crate) fn add(app: &mut App) {
    let (summary, status) = report_status();
    app.insert_resource(Menu {
        rows: entries(&status),
        index: 0,
        summary,
    })
    .add_systems(Startup, setup)
    .add_systems(Update, (keys, fit_to_window));
}

/// Every manifest scene, with its status from the report when it has one.
fn entries(status: &HashMap<String, bool>) -> Vec<Entry> {
    let Ok(doc) = SCENES.parse::<toml::Table>() else {
        return Vec::new();
    };
    doc.get("scenes")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter_map(|scene| {
            let id = scene.get("id")?.as_str()?.to_owned();
            let args = scene
                .get("args")
                .and_then(|v| v.as_array())
                .map(|list| {
                    list.iter()
                        .filter_map(|a| a.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let ok = status.get(&id).copied();
            Some(Entry { id, args, ok })
        })
        .collect()
}

/// The last shot report's summary and its per-scene status, from `target/ui/report.md` (best
/// effort: no report yet is not an error).
fn report_status() -> (String, HashMap<String, bool>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ui/report.md");
    match std::fs::read_to_string(path) {
        Ok(text) => parse_report(&text),
        Err(_) => (
            "No shot report yet: run `cargo xtask ui-shots --all`.".to_owned(),
            HashMap::new(),
        ),
    }
}

/// `(summary, scene -> all sizes ok)` from the report's table.
fn parse_report(text: &str) -> (String, HashMap<String, bool>) {
    let mut status = HashMap::new();
    for line in text.lines() {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        // | Scene | Size | Status | PNG | Overlaps |
        if cells.len() < 5 || cells[1] == "Scene" || cells[1].is_empty() {
            continue;
        }
        // The report bolds a failure (`**FAIL**`).
        let ok = match cells[3].trim_matches('*') {
            "ok" => true,
            "FAIL" => false,
            _ => continue,
        };
        status
            .entry(cells[1].to_owned())
            .and_modify(|all| *all &= ok)
            .or_insert(ok);
    }
    let summary = text
        .lines()
        .find(|line| line.contains(" shots, "))
        .map(|line| line.trim_start_matches("# ").to_owned())
        .unwrap_or_else(|| "Shot report has no summary line.".to_owned());
    (summary, status)
}

/// The status mark of a row.
fn mark(entry: &Entry) -> &'static str {
    match entry.ok {
        Some(true) => "[ok]",
        Some(false) => "[!!]",
        None => "[--]",
    }
}

/// A row's line: the selection caret, the report mark and the scene id.
fn row_line(entry: &Entry, selected: bool) -> String {
    format!("{} {}  {}", if selected { "▸" } else { " " }, mark(entry), entry.id)
}

/// The selected row is the accent; a failed scene is red; an untested one is muted.
fn row_color(selected: bool, entry: &Entry) -> Color {
    if selected {
        tokens::ACCENT
    } else if entry.ok == Some(false) {
        tokens::BEHIND
    } else if entry.ok.is_none() {
        tokens::MUTED
    } else {
        tokens::INK
    }
}

/// The chosen scene's flags, for the headless test that Enter opens the selected row.
#[cfg(test)]
pub(crate) fn chosen_for_tests() -> Option<Vec<String>> {
    take_chosen()
}

fn setup(mut commands: Commands, menu: Res<Menu>) {
    commands.spawn((Camera2d, IsDefaultUiCamera));
    let root = commands
        .spawn((
            Node {
                width: Val::Px(DESIGN.x),
                height: Val::Px(DESIGN.y),
                padding: UiRect::all(Val::Px(40.0)),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                ..default()
            },
            BackgroundColor(tokens::GROUND),
        ))
        .id();
    let mut children = vec![
        commands
            .spawn(text(
                &format!("UI scenes ({})", menu.rows.len()),
                Type::barlow(26.0, 700),
                tokens::INK,
            ))
            .id(),
        commands
            .spawn(text(&menu.summary, Type::barlow(14.0, 400), tokens::SOFT))
            .id(),
        commands
            .spawn(text(
                "↑↓ choose · Enter open · Esc quit",
                Type::barlow(14.0, 400),
                tokens::MUTED,
            ))
            .id(),
    ];
    for (i, entry) in menu.rows.iter().enumerate() {
        children.push(
            commands
                .spawn((
                    text(
                        &row_line(entry, i == menu.index),
                        Type::barlow(18.0, 500),
                        row_color(i == menu.index, entry),
                    ),
                    Row(i),
                ))
                .id(),
        );
    }
    children.push(
        commands
            .spawn((
                text(&footer_line(&menu), Type::barlow(13.0, 400), tokens::MUTED),
                Footer,
            ))
            .id(),
    );
    commands.entity(root).add_children(&children);
}

/// The selected scene's flags.
fn footer_line(menu: &Menu) -> String {
    menu.rows
        .get(menu.index)
        .map(|entry| {
            let args = if entry.args.is_empty() {
                "(no flags)".to_owned()
            } else {
                entry.args.join(" ")
            };
            format!("args: {args}")
        })
        .unwrap_or_default()
}

/// Up/Down (or W/S) choose, Enter opens the selected scene, Escape quits.
#[allow(clippy::too_many_arguments, reason = "one Bevy system over the menu")]
fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut menu: ResMut<Menu>,
    mut rows: Query<(&Row, &mut Text, &mut TextColor), Without<Footer>>,
    mut footer: Query<&mut Text, With<Footer>>,
    mut exit: MessageWriter<AppExit>,
) {
    if menu.rows.is_empty() {
        if keys.just_pressed(KeyCode::Escape) {
            exit.write(AppExit::Success);
        }
        return;
    }
    let len = menu.rows.len();
    let moved = if keys.any_just_pressed([KeyCode::ArrowDown, KeyCode::KeyS]) {
        menu.index = (menu.index + 1) % len;
        true
    } else if keys.any_just_pressed([KeyCode::ArrowUp, KeyCode::KeyW]) {
        menu.index = (menu.index + len - 1) % len;
        true
    } else {
        false
    };
    let open = keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]);
    if moved || open {
        for (row, mut line, mut color) in &mut rows {
            let selected = row.0 == menu.index;
            line.0 = row_line(&menu.rows[row.0], selected);
            color.0 = row_color(selected, &menu.rows[row.0]);
        }
        if let Ok(mut line) = footer.single_mut() {
            line.0 = footer_line(&menu);
        }
    }
    if open {
        *CHOSEN
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(menu.rows[menu.index].args.clone());
        exit.write(AppExit::Success);
    } else if keys.just_pressed(KeyCode::Escape) {
        exit.write(AppExit::Success);
    }
}

/// Scales the 1920x1080 layout to fit the window, as the gallery does.
fn fit_to_window(window: Single<&Window, Changed<Window>>, mut scale: ResMut<UiScale>) {
    let size = window.size();
    let fit = (size.x / DESIGN.x).min(size.y / DESIGN.y);
    if fit > 0.0 && (scale.0 - fit).abs() > 1e-4 {
        scale.0 = fit;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_status_is_per_scene_and_all_sizes() {
        let report = "# UI shot report\n\n32 shots, 32 ok\n\n\
             | Scene | Size | Status | PNG | Overlaps |\n\
             | a.b | 1920x1080 | ok | x | 0 |\n\
             | a.b | 960x540 | **FAIL** | y | 0 |\n\
             | c.d | 1920x1080 | ok | z | 0 |\n";
        let (summary, status) = parse_report(report);
        assert_eq!(summary, "32 shots, 32 ok");
        assert_eq!(status.get("a.b"), Some(&false));
        assert_eq!(status.get("c.d"), Some(&true));
        assert_eq!(status.get("missing"), None);
    }
}
