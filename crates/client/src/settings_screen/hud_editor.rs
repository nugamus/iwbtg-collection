//! The HUD editor, opened by the settings' "HUD & interface" Customize button. The whole window
//! turns into a run: the backdrop at the game's dim and blur, the leaderboard in the left column
//! and run info in the right one, laid out by the real HUD layout at the window's size and at the
//! HUD's own scale (so its text is as sharp as in a run), with sample numbers. Where the game
//! would be, the options: each HUD element on or off, the UI scale and the backdrop blur. Every
//! change shows at once around it and is saved like every setting. A hidden element stays in
//! place as a faint ghost, and the element under the pointer or the keys is outlined in the HUD
//! (osu!'s skin editor marks the part being edited the same way).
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
use crate::hud::run_info::HudPart;
use crate::hud::{leaderboard, run_info};
use crate::locale;
use crate::settings;
use crate::ui::fonts::Type;
use crate::ui::motion::{Ease, Opacity, Tween};
use crate::ui::shape::Shape;
use crate::ui::shape::UiOpacity;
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
const SLIDERS: [Id; 2] = [Id::UiScale, Id::BackgroundDim];
/// The keyboard's stops: the elements, the sliders, Done.
const STOPS: usize = ELEMENTS.len() + SLIDERS.len() + 1;

/// The game the preview lays out around (the classic 800 x 608).
const VIEW: Vec2 = Vec2::new(800.0, 608.0);
/// A hidden element's opacity in the preview.
const GHOST: f32 = 0.16;
/// The options panel's size, UI px; it is scaled down to fit the game's place.
const PANEL_W: f32 = 620.0;
const PANEL_H: f32 = 600.0;

/// Whether the editor is open, and the stop under the keys.
#[derive(Resource, Debug, Default)]
pub struct Editor {
    pub open: bool,
    pub at: usize,
    /// The backdrop's dim before the editor took it.
    dim: Option<f32>,
    /// The UI scale before the editor set the HUD's own.
    ui_before: Option<f32>,
    /// The slider being dragged. While the UI scale's is, the preview is not rebuilt: its HUD
    /// scales in place ([`HudScale`]), and it is built once at the new scale on release.
    dragging: Option<usize>,
    /// When a key last moved the background dim (seconds): the options step aside a moment.
    dim_key_at: Option<f32>,
}

/// The background dim's slider, in [`SLIDERS`].
const DIM_SLIDER: usize = 1;
/// The UI scale's slider.
const SCALE_SLIDER: usize = 0;

/// A HUD column's content, built at this UI scale (percent); a drag scales it to the slider's.
#[derive(Component, Clone, Copy)]
struct HudScale(u32);

/// The game's place in the preview (it fades while the background dim is being set).
#[derive(Component)]
struct GameFrame;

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

/// The preview (backdrop and HUD columns), built for the UI scale and the window. It shows every
/// element; [`parts`] fades the hidden ones.
#[derive(Component, PartialEq, Clone)]
struct Preview((u32, UVec2));

/// The options in the game's place, built for the shown elements, the cursor and the game's
/// place (the window and the UI scale).
#[derive(Component, PartialEq, Clone)]
struct Panel((Vec<bool>, usize, u32, UVec2));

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
                parts,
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
    let mut s = settings::get();
    let on = s.hud_show.get_mut(name).is_some_and(|b| *b);
    crate::audio::ui::post(if on {
        crate::audio::ui::UiSound::ToggleOn
    } else {
        crate::audio::ui::UiSound::ToggleOff
    });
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
    super::post_change_sound(id, &before, &after);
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
        if at - ELEMENTS.len() == DIM_SLIDER {
            let now = world.get_resource::<Time>().map_or(0.0, Time::elapsed_secs);
            world.resource_mut::<Editor>().dim_key_at = Some(now);
        }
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
            let mut editor = world.resource_mut::<Editor>();
            editor.at = ELEMENTS.len() + k;
            editor.dragging = Some(k);
            set_slider(world, k, 0, Some(f));
        }
        None if *held => {
            *held = false;
            world.resource_mut::<Editor>().dragging = None;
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
            b.dim = settings::get().background_dim as f32 / 100.0;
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
/// takes them down when it closes. While open the editor lays out at the HUD's own scale (as a
/// run does), so the sample HUD is drawn at its real size and not magnified.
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
    // While the UI scale's slider is dragged, keep the scale the preview was built at.
    let built = world.query::<&Preview>().iter(world).next().map(|p| p.0.0);
    let ui_pct = match (world.resource::<Editor>().dragging, built) {
        (Some(SCALE_SLIDER), Some(b)) => b,
        _ => s.ui_scale,
    };
    let preview_key = (ui_pct, window);
    let panel_key = (shown(), world.resource::<Editor>().at, ui_pct, window);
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
        world.resource_mut::<Editor>().dragging = None;
        // The screen's own scale back (its scale system waits while the editor is open).
        if let Some(before) = world.resource_mut::<Editor>().ui_before.take() {
            world.resource_mut::<UiScale>().0 = before;
        }
        return;
    }
    let area = Rect::new(0.0, 0.0, window.x as f32, window.y as f32);
    let l = layout::compute(
        area,
        dpi,
        VIEW,
        Options {
            shown: true,
            ui_scale: ui_pct as f32 / 100.0,
            integer: false,
        },
    );
    let ui = l.content.max(0.01);
    if world.resource::<Editor>().ui_before.is_none() {
        let before = world.resource::<UiScale>().0;
        world.resource_mut::<Editor>().ui_before = Some(before);
    }
    if (world.resource::<UiScale>().0 - ui).abs() > 1e-4 {
        world.resource_mut::<UiScale>().0 = ui;
    }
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

/// Whether the editor is open: the screens' scale systems leave the UI scale to it meanwhile.
pub fn is_open(world: &World) -> bool {
    world.get_resource::<Editor>().is_some_and(|e| e.open)
}

/// Fades each element of the preview to its state (shown, or a ghost) and outlines the one under
/// the pointer, or under the keys when the pointer is on none.
#[allow(
    clippy::type_complexity,
    clippy::too_many_arguments,
    reason = "the preview's parts"
)]
fn parts(
    mut commands: Commands,
    editor: Res<Editor>,
    mode: Option<Res<crate::ui::mode::Mode>>,
    roots: Query<(), With<Preview>>,
    parents: Query<&ChildOf>,
    stops: Query<(&Stop, &Hovered)>,
    mut hud: Query<(
        Entity,
        &HudPart,
        Option<&mut Tween<Opacity>>,
        Option<&mut Outline>,
    )>,
    time: Res<Time>,
    mut scaled: Query<(&HudScale, &mut UiTransform)>,
    mut panels: Query<&mut Tween<Opacity>, (With<Panel>, Without<HudPart>, Without<GameFrame>)>,
    mut frames: Query<&mut Tween<Opacity>, (With<GameFrame>, Without<HudPart>, Without<Panel>)>,
) {
    if !editor.open {
        return;
    }
    // A UI scale drag: the HUD scales in place, without a rebuild under the pointer.
    let pct = settings::get().ui_scale;
    for (HudScale(built), mut t) in &mut scaled {
        let want = Vec2::splat(pct as f32 / (*built).max(1) as f32);
        if t.scale != want {
            t.scale = want;
        }
    }
    // Setting the background dim: the options and the game's place step aside, so the whole
    // window shows the art at the new dim (osu! fades its settings while you set the background
    // dim before a play).
    let dim_hovered = stops
        .iter()
        .any(|(stop, h)| *stop == Stop::Slider(DIM_SLIDER) && h.get());
    let dim_key = editor.dim_key_at.is_some_and(|t| time.elapsed_secs() - t < 1.2);
    let peek = dim_hovered || editor.dragging == Some(DIM_SLIDER) || dim_key;
    for mut t in &mut panels {
        t.retarget(if peek { 0.25 } else { 1.0 });
    }
    for mut t in &mut frames {
        t.retarget(if peek { 0.0 } else { 1.0 });
    }
    let on = shown();
    let hovered = stops.iter().find_map(|(stop, h)| match stop {
        Stop::Element(i) if h.get() => Some(*i),
        _ => None,
    });
    let lit = hovered.or((editor.at < ELEMENTS.len()).then_some(editor.at));
    let accent = crate::ui::mode::accent(mode.as_deref());
    for (entity, part, tween, outline) in &mut hud {
        // Only the preview's parts: a run's own HUD may be under the pause menu.
        if !parents.iter_ancestors(entity).any(|a| roots.contains(a)) {
            continue;
        }
        let i = ELEMENTS.iter().position(|(name, ..)| *name == part.0);
        let to = if i.is_none_or(|i| on.get(i).copied().unwrap_or(true)) {
            1.0
        } else {
            GHOST
        };
        match tween {
            Some(mut t) => t.retarget(to),
            None => {
                commands.entity(entity).insert((
                    UiOpacity(to),
                    Tween::<Opacity>::at_rest(to, tokens::motion::PANEL, Ease::OutQuint),
                ));
            }
        }
        let want = if i.is_some() && i == lit {
            accent
        } else {
            Color::NONE
        };
        match outline {
            Some(mut o) => {
                if o.color != want {
                    o.color = want;
                }
            }
            None => {
                commands
                    .entity(entity)
                    .insert(Outline::new(Val::Px(2.0), Val::Px(4.0), want));
            }
        }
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
    key: (u32, UVec2),
    l: &layout::Layout,
    dpi: f32,
    ui: f32,
    to_ui: impl Fn(Rect) -> Rect,
    backdrop: Option<Handle<crate::ui::backdrop::BackdropMaterial>>,
    fade: bool,
) {
    // The editor lays out at the HUD's own scale: HUD px are its UI px.
    let hud_px = |r: Rect| r.width() / (dpi * ui);
    let (left, right, game) = (to_ui(l.left), to_ui(l.right), to_ui(l.game));
    // Sized and placed as `hud::place` does in a run: the leaderboard takes 92% of its column, 7%
    // from the game (all of it in a small window); run info takes 84%, 9% from the game.
    let small = density_small(l.density);
    let (lcol, rcol) = (hud_px(l.left), hud_px(l.right));
    let (lead_w, lead_gap) = if small {
        (lcol, 0.0)
    } else {
        (lcol * 0.92, lcol * 0.07)
    };
    let (info_w, info_gap) = (rcol * 0.84, rcol * 0.09);
    let density = l.density;
    let mut live = leaderboard::Live::frozen(
        leaderboard::Sample::Local.entries(50),
        50,
        leaderboard::Sample::Local.ticks(50),
    );
    live.frozen = false;
    // Every element, so a hidden one can stay as a ghost; a sample mod so the mod row shows.
    let look = run_info::Look {
        show: settings::HudShow::default(),
        mods: iwbtg_sim::mods::ModSet::parse("SD").unwrap_or(iwbtg_sim::mods::ModSet::NONE),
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
            UiOpacity(0.0),
            Tween::<Opacity>::new(0.0, 1.0, tokens::motion::SCREEN, Ease::OutQuint),
        ));
    }
    root.with_children(|c| {
        // The backdrop as a run shows it: the same material, so the blur follows the slider.
        if let Some(m) = backdrop {
            c.spawn((full(), bevy::ui_render::prelude::MaterialNode(m)));
        }
        // The game's place: dark, framed, its corners marked like a viewfinder.
        c.spawn((
            at(game),
            GameFrame,
            crate::ui::shape::Shape {
                shear: 0.0,
                radius: 0.0,
                ..crate::ui::shape::Shape::fill(tokens::black(0.55)).with_shadow(
                    0.0,
                    60.0,
                    tokens::black(0.6),
                )
            },
            UiOpacity(1.0),
            Tween::<Opacity>::at_rest(1.0, tokens::motion::PANEL, Ease::OutQuint),
            Outline::new(Val::Px(1.0), Val::Px(0.0), tokens::white(0.08)),
        ))
        .with_children(|c| {
            for (top, left) in [(true, true), (true, false), (false, true), (false, false)] {
                c.spawn(corner(top, left));
            }
        });
        let column = |c: &mut ChildSpawner,
                      r: Rect,
                      margin: f32,
                      panel: Box<dyn FnOnce(&mut ChildSpawner) + Send + Sync>| {
            c.spawn(Node {
                align_items: AlignItems::Center,
                ..at(r)
            })
            .with_children(|c| {
                c.spawn((
                    Node {
                        margin: UiRect::left(Val::Px(margin)),
                        ..default()
                    },
                    HudScale(key.0),
                    UiTransform::default(),
                ))
                .with_children(|c| panel(c));
            });
        };
        column(
            c,
            left,
            lcol - lead_w - lead_gap,
            Box::new(move |c: &mut ChildSpawner| {
                c.spawn((leaderboard::build(lead_w, density, &live), HudPart("leaderboard")));
            }),
        );
        column(
            c,
            right,
            info_gap,
            Box::new(move |c: &mut ChildSpawner| {
                c.spawn(run_info::build(info_w, density, look));
            }),
        );
    });
}

fn density_small(d: crate::hud::layout::Density) -> bool {
    d == crate::hud::layout::Density::Small
}

/// One corner mark of the game's place: two 2 px strokes 22 px long.
fn corner(top: bool, left: bool) -> impl Bundle {
    let (len, w, inset) = (22.0, 2.0, 10.0);
    let place = |mut n: Node| {
        if top {
            n.top = Val::Px(inset);
        } else {
            n.bottom = Val::Px(inset);
        }
        if left {
            n.left = Val::Px(inset);
        } else {
            n.right = Val::Px(inset);
        }
        n.position_type = PositionType::Absolute;
        n
    };
    let stroke = |horizontal: bool| {
        let mut n = Node {
            position_type: PositionType::Absolute,
            width: Val::Px(if horizontal { len } else { w }),
            height: Val::Px(if horizontal { w } else { len }),
            ..default()
        };
        if top {
            n.top = Val::Px(0.0);
        } else {
            n.bottom = Val::Px(0.0);
        }
        if left {
            n.left = Val::Px(0.0);
        } else {
            n.right = Val::Px(0.0);
        }
        (n, BackgroundColor(tokens::white(0.32)), Pickable::IGNORE)
    };
    (
        place(Node {
            width: Val::Px(len),
            height: Val::Px(len),
            ..default()
        }),
        Pickable::IGNORE,
        children![stroke(true), stroke(false)],
    )
}

fn build_panel(world: &mut World, key: (Vec<bool>, usize, u32, UVec2), game: Rect) {
    let (on, cursor, ..) = key.clone();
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
    // Scaled down to fit the game's place, never up (text stays sharp).
    let fit = (game.height() / PANEL_H)
        .min(game.width() / (PANEL_W + 40.0))
        .min(1.0);
    world.spawn((
        Panel(key),
        UiOpacity(1.0),
        Tween::<Opacity>::at_rest(1.0, tokens::motion::PANEL, Ease::OutQuint),
        Node {
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..at(game)
        },
        GlobalZIndex(71),
        crate::pause::OverPause,
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn((
                Node {
                    width: Val::Px(PANEL_W),
                    flex_shrink: 0.0,
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(12.0),
                    ..default()
                },
                UiTransform::from_scale(Vec2::splat(fit)),
            ))
            .with_children(|c| {
                c.spawn(text(
                    locale::text("hud_editor_title"),
                    Type::condensed(40.0, 700).italic(),
                    tokens::INK,
                ));
                c.spawn(section(locale::text("hud_editor_elements")));
                // The elements, two to a line, each a switch.
                c.spawn(Node {
                    display: Display::Grid,
                    grid_template_columns: RepeatedGridTrack::flex(2, 1.0),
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
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(20.0),
                    margin: UiRect::top(Val::Px(8.0)),
                    ..default()
                })
                .with_children(|c| {
                    c.spawn((
                        Node {
                            flex_shrink: 1.0,
                            min_width: Val::Px(0.0),
                            ..default()
                        },
                        children![text(
                            locale::text("hud_editor_hint"),
                            Type::barlow(14.0, 500),
                            tokens::MUTED
                        )],
                    ));
                    let mut done = c.spawn((
                        Stop::Done,
                        crate::ui::widgets::button_with(
                            crate::ui::widgets::ButtonKind::Primary,
                            44.0,
                            30.0,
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
            margin: UiRect::top(Val::Px(6.0)),
            ..default()
        },
        children![text(label, crate::ui::notice::HEADING, tokens::MUTED)],
    )
}

/// The focus mark of a stop: an accent bar on its left edge, as the settings rows have.
fn focus_bar(on: bool, accent: Color) -> impl Bundle {
    (
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(10.0),
            bottom: Val::Px(10.0),
            width: Val::Px(3.0),
            border_radius: BorderRadius::all(Val::Px(2.0)),
            ..default()
        },
        BackgroundColor(if on { accent } else { Color::NONE }),
        Pickable::IGNORE,
    )
}

/// An element's switch: its name and a toggle like the settings' (accent when shown).
fn element(i: usize, label: &str, on: bool, focused: bool, accent: Color) -> impl Bundle + use<> {
    let fill = if focused {
        tokens::white(0.1)
    } else {
        tokens::white(0.045)
    };
    let label = label.to_owned();
    (
        Button,
        Hovered::default(),
        Stop::Element(i),
        super::look(fill),
        Node {
            height: Val::Px(46.0),
            padding: UiRect::horizontal(Val::Px(16.0)),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::SpaceBetween,
            ..default()
        },
        Shape {
            shear: 0.0,
            radius: 8.0,
            ..Shape::fill(fill)
        },
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn(focus_bar(focused, accent));
            c.spawn(text(
                &label,
                Type::barlow(16.0, 600),
                if on { tokens::INK } else { tokens::MUTED },
            ));
            c.spawn((
                Node {
                    width: Val::Px(40.0),
                    height: Val::Px(22.0),
                    flex_shrink: 0.0,
                    ..default()
                },
                Shape {
                    shear: 0.0,
                    radius: 11.0,
                    ..Shape::fill(if on { accent } else { tokens::white(0.18) })
                },
                Pickable::IGNORE,
                children![(
                    Node {
                        position_type: PositionType::Absolute,
                        top: Val::Px(3.0),
                        left: Val::Px(if on { 21.0 } else { 3.0 }),
                        width: Val::Px(16.0),
                        height: Val::Px(16.0),
                        border_radius: BorderRadius::all(Val::Px(8.0)),
                        ..default()
                    },
                    BackgroundColor(if on { Color::WHITE } else { tokens::SOFT }),
                    Pickable::IGNORE,
                )],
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
            height: Val::Px(46.0),
            padding: UiRect::horizontal(Val::Px(16.0)),
            align_items: AlignItems::Center,
            column_gap: Val::Px(16.0),
            ..default()
        },
        Shape {
            shear: 0.0,
            radius: 8.0,
            ..Shape::fill(if focused {
                tokens::white(0.1)
            } else {
                tokens::white(0.045)
            })
        },
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn(focus_bar(focused, accent));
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
        // Down to the background dim: Right darkens the art around the run at once.
        press(&mut app, KeyCode::ArrowDown);
        let dim = settings::get().background_dim;
        press(&mut app, KeyCode::ArrowRight);
        assert_eq!(
            settings::get().background_dim,
            (dim + 5).min(settings::MAX_BACKGROUND_DIM)
        );
        assert_eq!(
            app.world().resource::<crate::ui::backdrop::Backdrop>().dim,
            settings::get().background_dim as f32 / 100.0,
            "the backdrop follows while the editor is open"
        );
        press(&mut app, KeyCode::Escape);
        assert!(!app.world().resource::<Editor>().open);
    }
}
