//! The HUD editor, opened by the settings' "HUD & interface" Customize button. The whole window
//! turns into a run: the backdrop at the game's dim and blur, the leaderboard in the left column
//! and run info in the right one, laid out by the real HUD layout at the window's size with
//! sample numbers. Where the game would be, the options: each HUD element on or off, the UI scale
//! and the backdrop blur. Every change shows at once around it and is saved like every setting.
//!
//! Up and Down move, Left and Right step a slider, Enter or Space switches an element (or Done),
//! Escape closes the editor and leaves the settings open. The mouse clicks, and drags a slider.

use bevy::input::keyboard::KeyCode;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{Pressed, RelativeCursorPosition};
use bevy::ui_widgets::{Activate, Button};
use bevy::window::PrimaryWindow;

use super::Id;
use crate::hud::layout::{self, Options};
use crate::hud::{leaderboard, run_info};
use crate::locale;
use crate::settings;
use crate::ui::fonts::Type;
use crate::ui::shape::Shape;
use crate::ui::tokens;
use crate::ui::widgets::text;

/// The elements, in keyboard order, with the column they sit in (false: left).
pub const ELEMENTS: [(&str, &str, bool); 7] = [
    ("leaderboard", "set_hud_leaderboard", false),
    ("timer", "set_hud_timer", true),
    ("deaths", "set_hud_deaths", true),
    ("stage", "set_hud_stage", true),
    ("stage_deaths", "set_hud_stage_deaths", true),
    ("input", "set_hud_input", true),
    ("mods", "set_hud_mods", true),
];

/// The sliders after the elements, in keyboard order.
const SLIDERS: [Id; 2] = [Id::UiScale, Id::BackdropBlur];
/// The keyboard's stops: the elements, the sliders, Done.
const STOPS: usize = ELEMENTS.len() + SLIDERS.len() + 1;

/// The game the preview lays out around (the classic 800 x 608).
const VIEW: Vec2 = Vec2::new(800.0, 608.0);

/// Whether the editor is open, and the stop under the keys.
#[derive(Resource, Debug, Default)]
pub struct Editor {
    pub open: bool,
    pub at: usize,
    /// The backdrop's dim before the editor took it.
    dim: Option<f32>,
}

impl Editor {
    pub fn open(&mut self) {
        self.open = true;
        self.at = 0;
    }
}

/// Whether the editor is closed (the settings overlay's keys wait while it is open).
pub fn closed(e: Option<Res<Editor>>) -> bool {
    !e.is_some_and(|e| e.open)
}

/// The preview (backdrop and HUD columns), built for the shown elements, the UI scale and the
/// window.
#[derive(Component, PartialEq, Clone)]
struct Preview((Vec<bool>, u32, UVec2));

/// The options in the game's place, built for the shown elements and the cursor.
#[derive(Component, PartialEq, Clone)]
struct Panel((Vec<bool>, usize));

/// A clickable stop.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Element(usize),
    Slider(usize),
    Done,
}

/// The parts of a slider that move with its value, in place.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum Part {
    Fill(usize),
    Knob(usize),
    Value(usize),
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Editor>()
        // The sample numbers' home (the HUD's plugin adds it too, in a full client).
        .init_resource::<run_info::RunInfo>()
        .add_observer(on_activate)
        .add_systems(
            Update,
            (
                keys,
                drag,
                take_backdrop,
                draw,
                sliders,
                super::settings_looks,
                run_info::show,
            )
                .chain()
                .after(super::calibrate::Systems)
                .run_if(|e: Res<Editor>, roots: Query<(), With<Preview>>| e.open || !roots.is_empty()),
        );
}

/// Which elements show now, in [`ELEMENTS`] order.
fn shown() -> Vec<bool> {
    let mut show = settings::get().hud_show;
    ELEMENTS
        .iter()
        .map(|(name, ..)| show.get_mut(name).is_some_and(|b| *b))
        .collect()
}

/// Shows or hides element `i`, saves it and applies it to the HUD.
fn switch(world: &mut World, i: usize) {
    let Some((name, ..)) = ELEMENTS.get(i) else {
        return;
    };
    settings::update(|s| {
        if let Some(b) = s.hud_show.get_mut(name) {
            *b = !*b;
        }
    });
    let s = settings::get();
    if let Some(mut hud) = world.get_resource_mut::<crate::hud::Shown>() {
        hud.0 = s.hud_show;
    }
}

/// Moves slider `k` by `step` notches, or to `fraction` of its track; saves and applies it.
fn set_slider(world: &mut World, k: usize, step: i32, fraction: Option<f32>) {
    let id = SLIDERS[k];
    let before = settings::get();
    let after = match fraction {
        Some(f) => super::change_fraction(before.clone(), id, f),
        None => super::change(before.clone(), id, step, None),
    };
    if after == before {
        return;
    }
    settings::set_memory(|s| *s = after.clone());
    super::apply_live(world, &after, id);
    if fraction.is_none() {
        settings::flush();
    }
}

/// Picks stop `at`: an element switches, a slider does nothing (Left and Right move it), Done
/// closes.
fn pick(world: &mut World, at: usize) {
    if at < ELEMENTS.len() {
        switch(world, at);
    } else if at == STOPS - 1 {
        world.resource_mut::<Editor>().open = false;
    }
}

fn keys(world: &mut World) {
    if !world.resource::<Editor>().open {
        return;
    }
    let Some(keys) = world.get_resource::<ButtonInput<KeyCode>>() else {
        return;
    };
    let down = keys.just_pressed(KeyCode::ArrowDown);
    let up = keys.just_pressed(KeyCode::ArrowUp);
    let side =
        i32::from(keys.just_pressed(KeyCode::ArrowRight)) - i32::from(keys.just_pressed(KeyCode::ArrowLeft));
    let enter = keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter, KeyCode::Space]);
    let close = keys.just_pressed(KeyCode::Escape);
    let mut editor = world.resource_mut::<Editor>();
    if close {
        editor.open = false;
        return;
    }
    if down {
        editor.at = (editor.at + 1) % STOPS;
    }
    if up {
        editor.at = (editor.at + STOPS - 1) % STOPS;
    }
    let at = editor.at;
    if side != 0 && (ELEMENTS.len()..ELEMENTS.len() + SLIDERS.len()).contains(&at) {
        set_slider(world, at - ELEMENTS.len(), side, None);
    }
    if enter {
        pick(world, at);
    }
}

fn on_activate(activate: On<Activate>, stops: Query<&Stop>, mut commands: Commands) {
    let Ok(&stop) = stops.get(activate.entity) else {
        return;
    };
    commands.queue(move |world: &mut World| match stop {
        Stop::Element(i) => {
            world.resource_mut::<Editor>().at = i;
            switch(world, i);
        }
        Stop::Slider(k) => world.resource_mut::<Editor>().at = ELEMENTS.len() + k,
        Stop::Done => world.resource_mut::<Editor>().open = false,
    });
}

/// A press on a slider's track moves it there, and a drag follows the pointer; the file is
/// written on release.
fn drag(world: &mut World, mut held: Local<bool>) {
    if !world.resource::<Editor>().open {
        return;
    }
    let pressed: Option<(usize, f32)> = world
        .query::<(&Stop, &RelativeCursorPosition, Has<Pressed>)>()
        .iter(world)
        .find_map(
            |(stop, cursor, pressed)| match (*stop, pressed, cursor.normalized) {
                (Stop::Slider(k), true, Some(p)) => Some((k, p.x + 0.5)),
                _ => None,
            },
        );
    match pressed {
        Some((k, f)) => {
            *held = true;
            world.resource_mut::<Editor>().at = ELEMENTS.len() + k;
            set_slider(world, k, 0, Some(f));
        }
        None if *held => {
            *held = false;
            settings::flush();
        }
        None => {}
    }
}

/// While open, the backdrop wears the game's dim, and the HUD's numbers are a sample run's; on
/// closing both go back.
fn take_backdrop(world: &mut World) {
    let open = world.resource::<Editor>().open;
    let had = world.resource::<Editor>().dim;
    match (open, had) {
        (true, None) => {
            let mut b = world.resource_mut::<crate::ui::backdrop::Backdrop>();
            let was = b.dim;
            b.dim = crate::ui::backdrop::dim::GAMEPLAY;
            world.resource_mut::<Editor>().dim = Some(was);
            if let Some(mut info) = world.get_resource_mut::<run_info::RunInfo>() {
                *info = sample_info();
            }
        }
        (false, Some(was)) => {
            world.resource_mut::<crate::ui::backdrop::Backdrop>().dim = was;
            world.resource_mut::<Editor>().dim = None;
            if let Some(mut info) = world.get_resource_mut::<run_info::RunInfo>() {
                *info = run_info::RunInfo::default();
            }
        }
        _ => {}
    }
}

/// A run 40 minutes in, on stage 3 of 5.
fn sample_info() -> run_info::RunInfo {
    run_info::RunInfo {
        ticks: leaderboard::Sample::Local.ticks(50),
        rate: 50,
        deaths: 1284,
        stage: 3,
        stages: 5,
        stage_deaths: 41,
        held: 0,
        paused: false,
    }
}

/// Builds the preview and the panel while open (each again when what it shows changes) and
/// takes them down when it closes.
fn draw(world: &mut World) {
    let open = world.resource::<Editor>().open;
    let Some((window, dpi)) = world
        .query_filtered::<&Window, With<PrimaryWindow>>()
        .iter(world)
        .next()
        .map(|w| (w.physical_size(), w.scale_factor()))
    else {
        return;
    };
    let s = settings::get();
    let preview_key = (shown(), s.ui_scale, window);
    let panel_key = (shown(), world.resource::<Editor>().at);
    let previews: Vec<(Entity, bool)> = world
        .query::<(Entity, &Preview)>()
        .iter(world)
        .map(|(e, p)| (e, p.0 == preview_key))
        .collect();
    let panels: Vec<(Entity, bool)> = world
        .query::<(Entity, &Panel)>()
        .iter(world)
        .map(|(e, p)| (e, p.0 == panel_key))
        .collect();
    let preview_ok = open && previews.iter().any(|p| p.1);
    let panel_ok = open && panels.iter().any(|p| p.1);
    let first = previews.is_empty();
    if !preview_ok {
        for (e, _) in previews {
            world.entity_mut(e).despawn();
        }
    }
    if !panel_ok {
        for (e, _) in panels {
            world.entity_mut(e).despawn();
        }
    }
    if !open {
        return;
    }
    let ui = world.resource::<UiScale>().0.max(0.01);
    let area = Rect::new(0.0, 0.0, window.x as f32, window.y as f32);
    let l = layout::compute(
        area,
        dpi,
        VIEW,
        Options {
            shown: true,
            ui_scale: s.ui_scale as f32 / 100.0,
            integer: false,
        },
    );
    // Physical px to the editor's UI px.
    let to_ui = |r: Rect| Rect {
        min: r.min / (dpi * ui),
        max: r.max / (dpi * ui),
    };
    if !preview_ok {
        let backdrop = crate::ui::backdrop::front_material(world);
        let fade = first
            && !world
                .get_resource::<crate::ui::motion::ReducedMotion>()
                .is_some_and(|r| r.0);
        build_preview(world, preview_key, &l, dpi, ui, to_ui, backdrop, fade);
    }
    if !panel_ok {
        build_panel(world, panel_key, to_ui(l.game));
    }
}

/// A full-window node.
fn full() -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(0.0),
        top: Val::Px(0.0),
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        ..default()
    }
}

/// A node over `r` (UI px).
fn at(r: Rect) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(r.min.x),
        top: Val::Px(r.min.y),
        width: Val::Px(r.width()),
        height: Val::Px(r.height()),
        ..default()
    }
}

#[allow(clippy::too_many_arguments, reason = "the preview's inputs")]
fn build_preview(
    world: &mut World,
    key: (Vec<bool>, u32, UVec2),
    l: &layout::Layout,
    dpi: f32,
    ui: f32,
    to_ui: impl Fn(Rect) -> Rect,
    backdrop: Option<Handle<crate::ui::backdrop::BackdropMaterial>>,
    fade: bool,
) {
    let on = key.0.clone();
    // The HUD's own scale against the editor's: its panels are built in HUD px and scaled.
    let k = l.content / ui;
    let hud_px = |r: Rect| r.width() / (dpi * l.content);
    let (left, right, game) = (to_ui(l.left), to_ui(l.right), to_ui(l.game));
    let lead_w = hud_px(l.left) * 0.92;
    let info_w = hud_px(l.right) * 0.84;
    let density = l.density;
    let mut live = leaderboard::Live::frozen(
        leaderboard::Sample::Local.entries(50),
        50,
        leaderboard::Sample::Local.ticks(50),
    );
    live.frozen = false;
    let look = run_info::Look {
        show: settings::get().hud_show,
        ..run_info::Look::default()
    };
    let mut root = world.spawn((
        Preview(key),
        full(),
        GlobalZIndex(70),
        crate::pause::OverPause,
        BackgroundColor(tokens::GROUND),
    ));
    if fade {
        root.insert((
            crate::ui::shape::UiOpacity(0.0),
            crate::ui::motion::Tween::<crate::ui::motion::Opacity>::new(
                0.0,
                1.0,
                tokens::motion::SCREEN,
                crate::ui::motion::Ease::OutQuint,
            ),
        ));
    }
    root.with_children(|c| {
        // The backdrop as a run shows it: the same material, so the blur follows the slider.
        if let Some(m) = backdrop {
            c.spawn((full(), bevy::ui_render::prelude::MaterialNode(m)));
        }
        // The game's shadow and frame.
        c.spawn((
            at(game),
            BackgroundColor(tokens::black(0.55)),
            BoxShadow::new(
                tokens::black(0.6),
                Val::Px(0.0),
                Val::Px(0.0),
                Val::Px(0.0),
                Val::Px(60.0),
            ),
        ));
        let column = |c: &mut ChildSpawner,
                      r: Rect,
                      hidden: bool,
                      panel: Box<dyn FnOnce(&mut ChildSpawner) + Send + Sync>| {
            c.spawn(Node {
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..at(r)
            })
            .with_children(|c| {
                if hidden {
                    c.spawn(text(
                        locale::text("hud_editor_hidden"),
                        Type::barlow(13.0, 600),
                        tokens::MUTED,
                    ));
                    return;
                }
                c.spawn((Node::default(), UiTransform::from_scale(Vec2::splat(k))))
                    .with_children(|c| panel(c));
            });
        };
        let lead_on = on.first().copied().unwrap_or(true);
        column(
            c,
            left,
            !lead_on,
            Box::new(move |c: &mut ChildSpawner| {
                c.spawn(leaderboard::build(lead_w, density, &live));
            }),
        );
        let info_hidden = !on.iter().skip(1).any(|b| *b);
        column(
            c,
            right,
            info_hidden,
            Box::new(move |c: &mut ChildSpawner| {
                c.spawn(run_info::build(info_w, density, look));
            }),
        );
    });
}

fn build_panel(world: &mut World, key: (Vec<bool>, usize), game: Rect) {
    let (on, cursor) = key.clone();
    let s = settings::get();
    let sliders: Vec<(String, f32, String)> = SLIDERS
        .iter()
        .map(|id| {
            let row = id.row(&s);
            match row.kind {
                super::Kind::Slider(f, v) => (row.label, f, v),
                _ => (row.label, 0.0, String::new()),
            }
        })
        .collect();
    let accent = crate::ui::mode::accent(world.get_resource::<crate::ui::mode::Mode>());
    world.spawn((
        Panel(key),
        Node {
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            padding: UiRect::all(Val::Px(24.0)),
            ..at(game)
        },
        GlobalZIndex(71),
        crate::pause::OverPause,
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn((
                Node {
                    width: Val::Px(560.0),
                    max_width: Val::Percent(100.0),
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(14.0),
                    padding: UiRect::all(Val::Px(26.0)),
                    ..default()
                },
                Shape {
                    shear: 0.0,
                    radius: 14.0,
                    ..Shape::fill(tokens::CARD_SOLID.with_alpha(0.94))
                        .with_ring(1.0, tokens::white(0.1))
                        .with_shadow(10.0, 40.0, tokens::black(0.5))
                },
            ))
            .with_children(|c| {
                c.spawn(text(
                    locale::text("hud_editor_title"),
                    Type::condensed(36.0, 700).italic(),
                    tokens::INK,
                ));
                c.spawn(text(
                    locale::text("hud_editor_hint"),
                    Type::barlow(14.0, 500),
                    tokens::MUTED,
                ));
                c.spawn(section(locale::text("hud_editor_elements")));
                // The elements, two to a line.
                c.spawn(Node {
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: Val::Px(8.0),
                    row_gap: Val::Px(8.0),
                    ..default()
                })
                .with_children(|c| {
                    for (i, (_, label, _)) in ELEMENTS.iter().enumerate() {
                        c.spawn(element(i, locale::text(label), on[i], cursor == i, accent));
                    }
                });
                c.spawn(section(locale::text("hud_editor_interface")));
                for (k, (label, f, value)) in sliders.iter().enumerate() {
                    c.spawn(slider(k, label, *f, value, cursor == ELEMENTS.len() + k, accent));
                }
                c.spawn(Node {
                    justify_content: JustifyContent::FlexEnd,
                    margin: UiRect::top(Val::Px(6.0)),
                    ..default()
                })
                .with_children(|c| {
                    let mut done = c.spawn((
                        Stop::Done,
                        crate::ui::widgets::button_with(
                            crate::ui::widgets::ButtonKind::Primary,
                            44.0,
                            26.0,
                            text(locale::text("hud_editor_done"), Type::PRIMARY, tokens::INK),
                        ),
                    ));
                    if cursor == STOPS - 1 {
                        done.insert(crate::ui::focus::shape_ring(2.0, Color::WHITE))
                            .insert(crate::ui::focus::Focused(true));
                    }
                });
            });
        })),
    ));
}

/// A small capital heading over a group of options.
fn section(label: &str) -> impl Bundle + use<> {
    (
        Node {
            margin: UiRect::top(Val::Px(4.0)),
            ..default()
        },
        children![text(label, crate::ui::notice::HEADING, tokens::MUTED)],
    )
}

/// An element's switch: its name and a pill that says whether it shows.
fn element(i: usize, label: &str, on: bool, focused: bool, accent: Color) -> impl Bundle + use<> {
    let fill = if on {
        tokens::over(accent, 0.22, tokens::CARD_SOLID)
    } else {
        tokens::white(0.05)
    };
    let label = label.to_owned();
    let state = locale::text(if on {
        "hud_editor_shown"
    } else {
        "hud_editor_hidden"
    })
    .to_owned();
    (
        Button,
        Hovered::default(),
        Stop::Element(i),
        super::look(fill),
        Node {
            width: Val::Px(250.0),
            height: Val::Px(42.0),
            padding: UiRect::horizontal(Val::Px(14.0)),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::SpaceBetween,
            ..default()
        },
        Shape {
            shear: 0.0,
            radius: 8.0,
            ..if focused {
                Shape::fill(fill).with_ring(2.0, Color::WHITE)
            } else {
                Shape::fill(fill)
            }
        },
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn(text(
                &label,
                Type::barlow(15.0, 600),
                if on { tokens::INK } else { tokens::MUTED },
            ));
            c.spawn(text(
                &state,
                Type::barlow(12.0, 700),
                if on { accent } else { tokens::MUTED },
            ));
        })),
    )
}

/// A slider: its name, the track (click or drag) and the value.
fn slider(k: usize, label: &str, f: f32, value: &str, focused: bool, accent: Color) -> impl Bundle + use<> {
    let (label, value) = (label.to_owned(), value.to_owned());
    let f = f.clamp(0.0, 1.0);
    (
        Node {
            height: Val::Px(40.0),
            padding: UiRect::horizontal(Val::Px(14.0)),
            align_items: AlignItems::Center,
            column_gap: Val::Px(16.0),
            ..default()
        },
        Shape {
            shear: 0.0,
            radius: 8.0,
            ..if focused {
                Shape::fill(tokens::white(0.06)).with_ring(2.0, Color::WHITE)
            } else {
                Shape::fill(tokens::white(0.03))
            }
        },
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn((
                Node {
                    width: Val::Px(150.0),
                    flex_shrink: 0.0,
                    ..default()
                },
                children![text(&label, Type::barlow(15.0, 600), tokens::INK)],
            ));
            c.spawn((
                Button,
                Hovered::default(),
                Stop::Slider(k),
                RelativeCursorPosition::default(),
                Node {
                    flex_grow: 1.0,
                    height: Val::Px(24.0),
                    align_items: AlignItems::Center,
                    ..default()
                },
            ))
            .with_children(|c| {
                c.spawn((
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Px(6.0),
                        border_radius: BorderRadius::all(Val::Px(3.0)),
                        ..default()
                    },
                    BackgroundColor(tokens::white(0.14)),
                    Pickable::IGNORE,
                ))
                .with_children(|c| {
                    c.spawn((
                        Part::Fill(k),
                        Node {
                            width: Val::Percent(100.0 * f),
                            height: Val::Percent(100.0),
                            border_radius: BorderRadius::all(Val::Px(3.0)),
                            ..default()
                        },
                        BackgroundColor(accent),
                        Pickable::IGNORE,
                    ));
                    c.spawn((
                        Part::Knob(k),
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Percent(100.0 * f),
                            top: Val::Px(-6.0),
                            margin: UiRect::left(Val::Px(-6.0)),
                            width: Val::Px(12.0),
                            height: Val::Px(18.0),
                            border_radius: BorderRadius::all(Val::Px(4.0)),
                            ..default()
                        },
                        BackgroundColor(Color::WHITE),
                        Pickable::IGNORE,
                    ));
                });
            });
            c.spawn((
                Node {
                    width: Val::Px(52.0),
                    justify_content: JustifyContent::FlexEnd,
                    flex_shrink: 0.0,
                    ..default()
                },
                children![(Part::Value(k), text(&value, Type::barlow(15.0, 600), tokens::INK))],
            ));
        })),
    )
}

/// The sliders follow their settings in place (a drag never rebuilds the panel under the
/// pointer).
fn sliders(mut nodes: Query<(&Part, &mut Node)>, mut texts: Query<(&Part, &mut Text)>, editor: Res<Editor>) {
    if !editor.open {
        return;
    }
    let s = settings::get();
    let values: Vec<(f32, String)> = SLIDERS
        .iter()
        .map(|id| match id.row(&s).kind {
            super::Kind::Slider(f, v) => (f.clamp(0.0, 1.0), v),
            _ => (0.0, String::new()),
        })
        .collect();
    for (part, mut node) in &mut nodes {
        match *part {
            Part::Fill(k) => {
                let want = Val::Percent(100.0 * values[k].0);
                if node.width != want {
                    node.width = want;
                }
            }
            Part::Knob(k) => {
                let want = Val::Percent(100.0 * values[k].0);
                if node.left != want {
                    node.left = want;
                }
            }
            Part::Value(_) => {}
        }
    }
    for (part, mut t) in &mut texts {
        if let Part::Value(k) = *part {
            let want = Type::barlow(15.0, 600).set(&values[k].1);
            if t.0 != want {
                t.0 = want;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Enter switches the element under the keys and the HUD follows at once; the arrows reach
    /// the sliders, Left and Right move them; Escape closes the editor only.
    #[test]
    fn keys_switch_elements_move_sliders_and_escape_closes() {
        // Settings in memory, no file.
        crate::testkit::init();
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .insert_resource(crate::hud::Shown(settings::get().hud_show))
            .insert_resource(crate::hud::HudOptions(Options::default()))
            .init_resource::<crate::ui::backdrop::Backdrop>()
            .add_systems(Update, keys);
        app.world_mut().init_resource::<Editor>();
        app.world_mut().resource_mut::<Editor>().open();
        let before = settings::get().hud_show.timer;
        let press = |app: &mut App, k: KeyCode| {
            app.world_mut().resource_mut::<ButtonInput<KeyCode>>().press(k);
            app.update();
            let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            input.release_all();
            input.clear();
        };
        press(&mut app, KeyCode::ArrowDown);
        assert_eq!(app.world().resource::<Editor>().at, 1, "on the timer");
        press(&mut app, KeyCode::Enter);
        assert_eq!(settings::get().hud_show.timer, !before);
        assert_eq!(
            app.world().resource::<crate::hud::Shown>().0.timer,
            !before,
            "the HUD follows"
        );
        press(&mut app, KeyCode::Enter);
        assert_eq!(settings::get().hud_show.timer, before);
        // Down to the UI scale.
        for _ in 0..ELEMENTS.len() - 1 {
            press(&mut app, KeyCode::ArrowDown);
        }
        let scale = settings::get().ui_scale;
        press(&mut app, KeyCode::ArrowRight);
        assert_eq!(settings::get().ui_scale, (scale + 5).min(150));
        assert_eq!(
            app.world().resource::<crate::hud::HudOptions>().0.ui_scale,
            settings::get().ui_scale as f32 / 100.0,
            "the HUD's scale follows"
        );
        press(&mut app, KeyCode::ArrowLeft);
        assert_eq!(settings::get().ui_scale, scale);
        press(&mut app, KeyCode::Escape);
        assert!(!app.world().resource::<Editor>().open);
    }
}
