//! The mod select sheet (#497, `ModSelect.dc.html`): the Mods button in game select's footer
//! opens it. It slides up (OutQuint, 400 ms) over the dimmed select screen; its columns group
//! `iwbtg_sim::mods::MODS` by kind, and its header says whether a run with the picked set
//! reaches a board and which one (docs/decisions/0006-product.md, Mods).
//!
//! The picked set is `mods::RunMods`, so the list's PBs and the loading card follow it. Back (or
//! Escape) puts back the set the sheet opened with; Done keeps the picks. The footer's
//! Auto-retry switch is the settings file's `[retry] auto` (#773).

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::picking::events::{PointerClick, PointerPress};
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use iwbtg_sim::mods::{MODS, Mod, ModDef, ModKind, ModSet};

use super::AppScreen;
use super::library::{Library, file_name};
use super::list::Selection;
use crate::loading::{RunKind, Standing, standing};
use crate::mods::{BUILT, RunMods};
use crate::practice::{SLOW_MAX, SLOW_MIN, SLOW_STEP, SlowSpeed};
use crate::ui::fonts::Type;
use crate::ui::motion::{Ease, OffsetY, Opacity, Tween};
use crate::ui::shape::{Shape, UiOpacity, Veil};
use crate::ui::tokens;
use crate::ui::widgets::{
    ButtonKind, Chip, ModCard, SearchField, Switch, button_with, chip, mod_card, pill, rich,
    selected_mod_pill, switch, text,
};

/// Where the sheet's top edge sits on the 1080 px page, and so how far it slides.
const SHEET_TOP: f32 = 300.0;
const SLIDE: f32 = 1080.0 - SHEET_TOP;

/// Whether the sheet is open. Closing it, however (Escape, Back, Done, a click outside, the Mods
/// button), keeps the picks, as osu!'s mod select (#2090).
#[derive(Resource, Debug, Default)]
pub struct Sheet {
    pub open: bool,
}

/// The whole overlay: hidden while the sheet is closed and slid away.
#[derive(Component)]
pub(super) struct Overlay;
/// The dim over game select.
#[derive(Component)]
pub(super) struct Dim;
/// The sheet itself, which slides.
#[derive(Component)]
pub(super) struct Panel;
/// The header's right side: the Ranked or Unranked pill and the board line.
#[derive(Component)]
pub(super) struct StandingBox;
/// The footer's selected mod pills.
#[derive(Component)]
pub(super) struct Chosen;
/// A card's mod.
#[derive(Component, Clone, Copy)]
pub(super) struct Card(pub(super) Mod);

impl Sheet {
    /// Opens the sheet (`select.mod-select` scene).
    pub fn open(&mut self) {
        set_open(self, true);
    }
}

/// The sheet's and the footer's buttons.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SheetButton {
    /// Game select's Mods button: opens the sheet.
    Mods,
    Back,
    Deselect,
    Done,
}

/// The Mods button's value (`none`, `SD+NB`).
#[derive(Component)]
pub(super) struct ModsValue;

/// The Auto-retry switch.
#[derive(Component)]
pub(super) struct AutoRetry;

/// The column colour of a kind.
pub fn kind_color(kind: ModKind) -> Color {
    match kind {
        ModKind::Challenge => tokens::MOD_CHALLENGE,
        ModKind::Visual => tokens::MOD_VISUAL,
        ModKind::Practice => tokens::MOD_PRACTICE,
    }
}

fn kind_name(kind: ModKind) -> &'static str {
    match kind {
        ModKind::Challenge => crate::locale::text("mods_kind_challenge"),
        ModKind::Visual => crate::locale::text("mods_kind_visual"),
        ModKind::Practice => crate::locale::text("mods_kind_practice"),
    }
}

/// The small capitals of the column heads and the footer's `Selected`: 13 px, 700, 0.14 em.
const CAPS: Type = Type {
    tracking: 0.14,
    caps: true,
    ..Type::barlow(13.0, 700)
};

/// The Mods button's value: `none` or the codes.
pub(super) fn button_value(set: ModSet) -> String {
    if set == ModSet::NONE {
        crate::locale::text("mods_none_value").to_owned()
    } else {
        set.codes()
    }
}

/// The header's pill and line for `set` on the picked map (`map`): Ranked and the board the run
/// counts for, or Unranked and why (the loading card's reason, `loading::standing`).
pub fn header(set: ModSet, slow_speed: u8, map: &str) -> (bool, String) {
    let run = RunKind {
        original: false,
        mods: set,
        slow_speed,
        practice: false,
    };
    match standing(run) {
        Standing::Unranked(why) => (false, why),
        Standing::Ranked(_) => {
            let mut board = map.to_owned();
            if set == ModSet::NONE {
                board.push_str(crate::locale::text("mods_no_mods"));
            }
            for d in set.iter() {
                board.push_str(" + ");
                board.push_str(d.code);
            }
            (true, board)
        }
    }
}

/// Spawns the sheet, closed.
pub(super) fn spawn(commands: &mut Commands, camera: Entity, set: ModSet, slow_speed: u8, auto_retry: bool) {
    let flat = |fill: Color| Shape {
        shear: 0.0,
        radius: 0.0,
        ..Shape::fill(fill)
    };
    let glass = flat(Color::NONE)
        .with_veil(Veil {
            stops: [
                tokens::SHEET_TOP,
                tokens::SHEET_TOP.mix(&tokens::SHEET_BOTTOM, 0.5),
                tokens::SHEET_BOTTOM,
            ],
            mid: 0.5,
            vertical: true,
        })
        .with_shadow(-30.0, 80.0, tokens::black(0.5));
    let accent_line = flat(Color::NONE).with_veil(Veil::across(
        tokens::ACCENT,
        tokens::ACCENT.with_alpha(0.0),
        tokens::ACCENT.with_alpha(0.0),
        0.6,
    ));
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                top: Val::Px(0.0),
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            GlobalZIndex(20),
            Visibility::Hidden,
            Overlay,
            UiTargetCamera(camera),
            DespawnOnExit(AppScreen::Select),
        ))
        .with_children(|o| {
            o.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                flat(tokens::SHEET_DIM),
                UiOpacity(0.0),
                Tween::<Opacity>::at_rest(0.0, tokens::motion::PANEL, Ease::OutQuint),
                Dim,
            ));
            o.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    right: Val::Px(0.0),
                    top: Val::Px(SHEET_TOP),
                    bottom: Val::Px(0.0),
                    ..default()
                },
                glass,
                UiTransform::from_translation(Val2::px(0.0, SLIDE)),
                Tween::<OffsetY>::at_rest(SLIDE, tokens::motion::PANEL, Ease::OutQuint),
                Panel,
            ))
            .with_children(|p| {
                p.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(0.0),
                        right: Val::Px(0.0),
                        top: Val::Px(0.0),
                        height: Val::Px(3.0),
                        ..default()
                    },
                    accent_line,
                ));
                spawn_header(p);
                spawn_columns(p, set, slow_speed);
                spawn_footer(p, auto_retry);
            });
        });
}

fn spawn_header(p: &mut ChildSpawnerCommands) {
    p.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(64.0),
        right: Val::Px(64.0),
        top: Val::Px(34.0),
        align_items: AlignItems::FlexEnd,
        justify_content: JustifyContent::SpaceBetween,
        ..default()
    })
    .with_children(|h| {
        h.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(6.0),
                ..default()
            },
            children![
                text(
                    crate::locale::text("select_mods"),
                    Type::condensed(54.0, 700).italic(),
                    tokens::INK
                ),
                text(
                    crate::locale::text("mods_note"),
                    Type::barlow(16.0, 400),
                    tokens::SOFT
                ),
            ],
        ));
        h.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexEnd,
                row_gap: Val::Px(6.0),
                ..default()
            },
            StandingBox,
        ));
    });
}

fn spawn_columns(p: &mut ChildSpawnerCommands, set: ModSet, slow_speed: u8) {
    p.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(54.0),
        right: Val::Px(64.0),
        top: Val::Px(150.0),
        display: Display::Grid,
        grid_template_columns: RepeatedGridTrack::flex(3, 1.0),
        column_gap: Val::Px(40.0),
        ..default()
    })
    .with_children(|g| {
        for kind in [ModKind::Challenge, ModKind::Visual, ModKind::Practice] {
            let color = kind_color(kind);
            g.spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(8.0),
                // The artboard's 10 px card margin, for the head too.
                padding: UiRect::left(Val::Px(10.0)),
                min_width: Val::Px(0.0),
                ..default()
            })
            .with_children(|c| {
                c.spawn(Node {
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(10.0),
                    padding: UiRect::bottom(Val::Px(6.0)),
                    ..default()
                })
                .with_children(|head| {
                    head.spawn((
                        Node {
                            width: Val::Px(18.0),
                            height: Val::Px(4.0),
                            ..default()
                        },
                        Shape {
                            shear: 0.0,
                            radius: 2.0,
                            ..Shape::fill(color)
                        },
                    ));
                    head.spawn(text(kind_name(kind), CAPS, tokens::INK));
                    if kind == ModKind::Practice {
                        head.spawn(text(
                            crate::locale::text("mods_never_ranked"),
                            Type::barlow(13.0, 600),
                            tokens::AMBER,
                        ));
                    }
                });
                // Unbuilt mods (Mirror, #1574) take no room until they exist.
                for d in MODS.iter().filter(|d| d.kind == kind && BUILT.contains(&d.id)) {
                    spawn_card(c, d, color, set.contains(d.id), slow_speed);
                }
            });
        }
    });
}

fn spawn_card(c: &mut ChildSpawnerCommands, d: &ModDef, color: Color, on: bool, slow_speed: u8) {
    // The card's key (osu!'s rows: Challenge on Q, Visual on A, Practice on Z); Flashlight is
    // new with the m5 sheet (D9).
    let key = hotkey(d.id).map(key_name);
    let tag = match (d.id == Mod::Flashlight, key) {
        (true, Some(k)) => Some(format!("{} · {k}", crate::locale::text("mods_new"))),
        (_, Some(k)) => Some(k.to_owned()),
        (true, None) => Some(crate::locale::text("mods_new").to_owned()),
        (false, None) => None,
    };
    let mut card = c.spawn((
        mod_card(
            d.code,
            crate::mods::name(d),
            crate::mods::description(d),
            color,
            on,
            &[],
            tag.as_deref(),
        ),
        Card(d.id),
    ));
    // Slow motion's speed is a slider at the card's right end (osu!'s rate mods: a speed slider
    // in the mod's own settings).
    if d.id == Mod::SlowMotion {
        card.with_children(|c| {
            c.spawn(slow_slider(slow_speed, color));
        });
    }
}

/// The slow motion slider's track (click or drag it).
#[derive(Component)]
pub(super) struct SlowTrack;

/// The parts of the slider that follow the speed.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) enum SlowPart {
    Fill,
    Knob,
    Value,
}

/// The slider is being dragged (a press on its track until the button is released).
#[derive(Resource, Default)]
pub(super) struct SlowDrag(bool);

/// Where `speed` sits on the track, 0 to 1.
fn slow_fraction(speed: u8) -> f32 {
    f32::from(speed.clamp(SLOW_MIN, SLOW_MAX) - SLOW_MIN) / f32::from(SLOW_MAX - SLOW_MIN)
}

/// The speed at `f` (0 to 1) along the track, on a step.
fn slow_at(f: f32) -> u8 {
    let steps = f32::from((SLOW_MAX - SLOW_MIN) / SLOW_STEP);
    SLOW_MIN + (f.clamp(0.0, 1.0) * steps).round() as u8 * SLOW_STEP
}

/// The slider: a track in the column's colour with a knob, and the speed.
fn slow_slider(speed: u8, color: Color) -> impl Bundle {
    let f = slow_fraction(speed);
    (
        Node {
            width: Val::Px(210.0),
            flex_shrink: 0.0,
            column_gap: Val::Px(12.0),
            align_items: AlignItems::Center,
            ..default()
        },
        children![
            (
                SlowTrack,
                crate::ui::cursor::Drags::Sideways,
                bevy::ui::RelativeCursorPosition::default(),
                Node {
                    flex_grow: 1.0,
                    height: Val::Px(28.0),
                    align_items: AlignItems::Center,
                    ..default()
                },
                children![(
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Px(6.0),
                        border_radius: BorderRadius::all(Val::Px(3.0)),
                        ..default()
                    },
                    BackgroundColor(tokens::white(0.16)),
                    Pickable::IGNORE,
                    children![
                        (
                            SlowPart::Fill,
                            Node {
                                width: Val::Percent(100.0 * f),
                                height: Val::Percent(100.0),
                                border_radius: BorderRadius::all(Val::Px(3.0)),
                                ..default()
                            },
                            BackgroundColor(color),
                            Pickable::IGNORE,
                        ),
                        (
                            SlowPart::Knob,
                            Node {
                                position_type: PositionType::Absolute,
                                left: Val::Percent(100.0 * f),
                                top: Val::Px(-7.0),
                                margin: UiRect::left(Val::Px(-7.0)),
                                width: Val::Px(14.0),
                                height: Val::Px(20.0),
                                border_radius: BorderRadius::all(Val::Px(5.0)),
                                ..default()
                            },
                            BackgroundColor(Color::WHITE),
                            BoxShadow::new(
                                tokens::black(0.4),
                                Val::ZERO,
                                Val::Px(2.0),
                                Val::ZERO,
                                Val::Px(4.0)
                            ),
                            Pickable::IGNORE,
                        ),
                    ],
                )],
            ),
            (
                Node {
                    width: Val::Px(44.0),
                    justify_content: JustifyContent::FlexEnd,
                    flex_shrink: 0.0,
                    ..default()
                },
                Pickable::IGNORE,
                children![(
                    SlowPart::Value,
                    text(&format!("{speed}%"), Type::barlow(16.0, 700), tokens::INK)
                )],
            ),
        ],
    )
}

/// A press on the slider's track starts a drag there; neither it nor its click reaches the card
/// under it (which would flip the mod).
pub(super) fn on_slow_press(
    mut press: On<PointerPress>,
    tracks: Query<(), With<SlowTrack>>,
    drag: Option<ResMut<SlowDrag>>,
) {
    if tracks.contains(press.entity) {
        press.propagate(false);
        if let Some(mut drag) = drag {
            drag.0 = true;
        }
    }
}

pub(super) fn on_slow_click(mut click: On<PointerClick>, tracks: Query<(), With<SlowTrack>>) {
    if tracks.contains(click.entity) {
        click.propagate(false);
    }
}

/// While dragged the speed follows the pointer (and slow motion turns on); the release writes
/// `[practice] slow_speed`, so the next start keeps it (#904).
pub(super) fn slow_drag(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    mut drag: ResMut<SlowDrag>,
    tracks: Query<&bevy::ui::RelativeCursorPosition, With<SlowTrack>>,
    mut speed: ResMut<SlowSpeed>,
    mut mods: ResMut<RunMods>,
) {
    if !drag.0 {
        return;
    }
    if let Some(p) = tracks.iter().find_map(|r| r.normalized) {
        let s = slow_at(p.x + 0.5);
        if speed.0 != s {
            speed.0 = s;
        }
    }
    if !mods.0.contains(Mod::SlowMotion) {
        mods.0 = toggle(mods.0, Mod::SlowMotion);
    }
    if !mouse.is_some_and(|m| m.pressed(MouseButton::Left)) {
        drag.0 = false;
        let s = speed.0;
        crate::settings::update(|settings| settings.slow_speed = s);
    }
}

/// The slider follows the speed.
pub(super) fn slow_looks(
    speed: Res<SlowSpeed>,
    mut nodes: Query<(&SlowPart, &mut Node)>,
    mut texts: Query<(&SlowPart, &mut Text), Without<Node>>,
) {
    if !speed.is_changed() {
        return;
    }
    let f = Val::Percent(100.0 * slow_fraction(speed.0));
    for (part, mut node) in &mut nodes {
        match part {
            SlowPart::Fill if node.width != f => node.width = f,
            SlowPart::Knob if node.left != f => node.left = f,
            _ => {}
        }
    }
    let want = format!("{}%", speed.0);
    for (_, mut t) in &mut texts {
        if t.0 != want {
            t.0 = want.clone();
        }
    }
}

fn spawn_footer(p: &mut ChildSpawnerCommands, auto_retry: bool) {
    // The note over the footer (m5 D9).
    p.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(64.0),
            right: Val::Px(64.0),
            bottom: Val::Px(96.0),
            ..default()
        },
        children![text(
            crate::locale::text("mods_footnote"),
            Type::barlow(14.0, 400),
            tokens::MUTED
        )],
    ));
    p.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(64.0),
        right: Val::Px(64.0),
        bottom: Val::Px(26.0),
        align_items: AlignItems::Center,
        column_gap: Val::Px(14.0),
        ..default()
    })
    .with_children(|f| {
        f.spawn((
            button_with(
                ButtonKind::Secondary,
                52.0,
                26.0,
                text(crate::locale::text("menu_back"), Type::BUTTON, tokens::INK),
            ),
            SheetButton::Back,
        ));
        f.spawn((
            switch(
                crate::locale::text("mods_auto_retry"),
                crate::locale::text("mods_auto_retry_hint"),
                auto_retry,
            ),
            AutoRetry,
        ));
        ghost_switch(f, crate::settings::get().ghost);
        f.spawn(Node {
            flex_grow: 1.0,
            ..default()
        });
        // `Selected` and the pills, 14 px apart; the artboard's 10 px margin before Deselect all.
        f.spawn((
            Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(14.0),
                margin: UiRect::right(Val::Px(10.0)),
                ..default()
            },
            children![text(crate::locale::text("mods_selected"), CAPS, tokens::MUTED)],
            Chosen,
        ));
        f.spawn((
            button_with(
                ButtonKind::Secondary,
                52.0,
                22.0,
                text(
                    crate::locale::text("mods_deselect_all"),
                    Type::BUTTON,
                    tokens::INK,
                ),
            ),
            SheetButton::Deselect,
        ));
        f.spawn((
            button_with(
                ButtonKind::Primary,
                52.0,
                30.0,
                text(crate::locale::text("mods_done"), Type::PRIMARY, tokens::INK),
            ),
            SheetButton::Done,
        ));
    });
}

/// One of the Ghost switch's choices.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GhostChoice(pub(super) crate::settings::Ghost);

/// The Ghost switch (m5 D9, #64): Off, Your PB, Board #1. A ghost is drawn only, never ranked.
fn ghost_switch(f: &mut ChildSpawnerCommands, picked: crate::settings::Ghost) {
    use crate::settings::Ghost;
    f.spawn((
        Node {
            height: Val::Px(52.0),
            align_items: AlignItems::Center,
            column_gap: Val::Px(14.0),
            padding: UiRect::new(Val::Px(18.0), Val::Px(10.0), Val::Px(0.0), Val::Px(0.0)),
            ..default()
        },
        Shape::fill(tokens::white(0.06)),
    ))
    .with_children(|g| {
        g.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(1.0),
                margin: UiRect::right(Val::Px(14.0)),
                ..default()
            },
            children![
                text(
                    crate::locale::text("mods_ghost"),
                    Type::barlow(15.0, 700),
                    tokens::INK
                ),
                text(
                    crate::locale::text("mods_ghost_hint"),
                    Type::barlow(12.0, 400),
                    tokens::MUTED
                ),
            ],
        ));
        for (ghost, label) in [
            (Ghost::Off, crate::locale::text("mods_ghost_off")),
            (Ghost::Pb, crate::locale::text("pause_your_pb")),
            (Ghost::Top, crate::locale::text("mods_ghost_top")),
        ] {
            g.spawn((chip(label, ghost == picked), GhostChoice(ghost)));
        }
    });
}

/// A click on a ghost choice picks it and writes `[ghost] pick`.
pub(super) fn on_ghost(activate: On<Activate>, mut choices: Query<(&GhostChoice, &mut Chip)>) {
    let Ok((&GhostChoice(picked), _)) = choices.get(activate.entity) else {
        return;
    };
    crate::settings::update(|s| s.ghost = picked);
    for (choice, mut chip) in &mut choices {
        let on = choice.0 == picked;
        if chip.on != on {
            chip.on = on;
        }
    }
}

/// `set` with `m` flipped.
fn toggle(set: ModSet, m: Mod) -> ModSet {
    let bit = ModSet::NONE.with(m).bits();
    ModSet::from_bits(set.bits() ^ bit).unwrap_or(set)
}

/// The rows of mod keys, by kind: osu!'s mod select puts each kind on a keyboard row.
const KEY_ROWS: [(ModKind, [KeyCode; 4]); 3] = [
    (
        ModKind::Challenge,
        [KeyCode::KeyQ, KeyCode::KeyW, KeyCode::KeyE, KeyCode::KeyR],
    ),
    (
        ModKind::Visual,
        [KeyCode::KeyA, KeyCode::KeyS, KeyCode::KeyD, KeyCode::KeyF],
    ),
    (
        ModKind::Practice,
        [KeyCode::KeyZ, KeyCode::KeyX, KeyCode::KeyC, KeyCode::KeyV],
    ),
];

/// The key that flips `m` while the sheet is open: its kind's row, in card order.
fn hotkey(m: Mod) -> Option<KeyCode> {
    KEY_ROWS.iter().find_map(|(kind, keys)| {
        MODS.iter()
            .filter(|d| d.kind == *kind && BUILT.contains(&d.id))
            .position(|d| d.id == m)
            .and_then(|i| keys.get(i).copied())
    })
}

/// A letter key's name on its card.
fn key_name(key: KeyCode) -> &'static str {
    match key {
        KeyCode::KeyQ => "Q",
        KeyCode::KeyW => "W",
        KeyCode::KeyE => "E",
        KeyCode::KeyR => "R",
        KeyCode::KeyA => "A",
        KeyCode::KeyS => "S",
        KeyCode::KeyD => "D",
        KeyCode::KeyF => "F",
        KeyCode::KeyZ => "Z",
        KeyCode::KeyX => "X",
        KeyCode::KeyC => "C",
        _ => "V",
    }
}

/// Opens or closes the sheet; the picks stay either way.
fn set_open(sheet: &mut Sheet, open: bool) {
    sheet.open = open;
}

/// The Mods button opens the sheet; a card flips its mod; Back and Done close it, keeping the
/// picks; Deselect all clears the set.
pub(super) fn on_activate(
    activate: On<Activate>,
    buttons: Query<&SheetButton>,
    cards: Query<&Card>,
    sheet: Option<ResMut<Sheet>>,
    mods: Option<ResMut<RunMods>>,
) {
    let (Some(mut sheet), Some(mut mods)) = (sheet, mods) else {
        return;
    };
    if let Ok(card) = cards.get(activate.entity) {
        let set = mods.0;
        mods.0 = toggle(set, card.0);
        return;
    }
    match buttons.get(activate.entity) {
        Ok(SheetButton::Mods) => set_open(&mut sheet, true),
        Ok(SheetButton::Back | SheetButton::Done) => set_open(&mut sheet, false),
        Ok(SheetButton::Deselect) => mods.0 = ModSet::NONE,
        Err(_) => {}
    }
}

/// A card's place in the grid: its kind's column and its row in that column.
fn grid_place(m: Mod) -> Option<(usize, usize)> {
    let kinds = [ModKind::Challenge, ModKind::Visual, ModKind::Practice];
    kinds.iter().enumerate().find_map(|(col, kind)| {
        MODS.iter()
            .filter(|d| d.kind == *kind && BUILT.contains(&d.id))
            .position(|d| d.id == m)
            .map(|row| (col, row))
    })
}

/// Where an arrow goes from `at` in a grid whose columns hold `lens` cards: Up and Down in the
/// column, Left and Right to the next column with cards, at the nearest row.
fn grid_step(at: (usize, usize), lens: [usize; 3], dx: i32, dy: i32) -> (usize, usize) {
    let (mut col, row) = at;
    if dx != 0 {
        let mut c = col as i32;
        loop {
            c += dx;
            if !(0..3).contains(&c) {
                break;
            }
            if lens[c as usize] > 0 {
                col = c as usize;
                break;
            }
        }
        return (col, row.min(lens[col].saturating_sub(1)));
    }
    let last = lens[col].saturating_sub(1) as i32;
    (col, (row as i32 + dy).clamp(0, last) as usize)
}

/// Escape on the open sheet closes it and keeps the picks; a mod's key flips it; the arrows move
/// the focus over the cards (Enter or Space flips the focused one, through its `Button`), and
/// Left and Right on the slow motion card step its speed (#2090).
#[allow(clippy::too_many_arguments, reason = "the sheet's keys")]
pub(super) fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut sheet: ResMut<Sheet>,
    mut mods: ResMut<RunMods>,
    cards: Query<(Entity, &Card)>,
    focus: Option<ResMut<InputFocus>>,
    visible: Option<ResMut<bevy::input_focus::InputFocusVisible>>,
    mut speed: Option<ResMut<SlowSpeed>>,
) {
    if !sheet.open {
        return;
    }
    let (dx, dy) = (
        i32::from(keys.just_pressed(KeyCode::ArrowRight)) - i32::from(keys.just_pressed(KeyCode::ArrowLeft)),
        i32::from(keys.just_pressed(KeyCode::ArrowDown)) - i32::from(keys.just_pressed(KeyCode::ArrowUp)),
    );
    if (dx, dy) != (0, 0)
        && let Some(mut focus) = focus
    {
        let on = focus.get().and_then(|e| cards.get(e).ok()).map(|(_, c)| c.0);
        if dx != 0
            && dy == 0
            && on == Some(Mod::SlowMotion)
            && let Some(speed) = speed.as_mut()
        {
            let s = (i32::from(speed.0) + dx * i32::from(SLOW_STEP))
                .clamp(i32::from(SLOW_MIN), i32::from(SLOW_MAX)) as u8;
            if speed.0 != s {
                speed.0 = s;
                crate::settings::update(|settings| settings.slow_speed = s);
                crate::audio::ui::post(crate::audio::ui::UiSound::Move);
            }
        } else {
            let mut lens = [0; 3];
            for (_, c) in &cards {
                if let Some((col, _)) = grid_place(c.0) {
                    lens[col] += 1;
                }
            }
            let to = match on.and_then(grid_place) {
                Some(at) => grid_step(at, lens, dx, dy),
                None => (lens.iter().position(|n| *n > 0).unwrap_or(0), 0),
            };
            if let Some((e, _)) = cards.iter().find(|(_, c)| grid_place(c.0) == Some(to))
                && focus.get() != Some(e)
            {
                focus.set(e, FocusCause::Navigated);
                crate::audio::ui::post(crate::audio::ui::UiSound::Move);
            }
            if let Some(mut v) = visible {
                v.0 = true;
            }
        }
    }
    if keys.just_pressed(KeyCode::Escape) {
        crate::audio::ui::post(crate::audio::ui::UiSound::Back);
        set_open(&mut sheet, false);
        return;
    }
    for d in MODS.iter().filter(|d| BUILT.contains(&d.id)) {
        if hotkey(d.id).is_some_and(|k| keys.just_pressed(k)) {
            crate::audio::ui::post(crate::audio::ui::UiSound::Select);
            mods.0 = toggle(mods.0, d.id);
        }
    }
}

/// A click on the dim around the sheet closes it, keeping the picks (#2090).
pub(super) fn on_dim_click(
    click: On<bevy::picking::events::PointerClick>,
    dims: Query<(), With<Dim>>,
    sheet: Option<ResMut<Sheet>>,
) {
    if let Some(mut sheet) = sheet
        && sheet.open
        && dims.contains(click.entity)
    {
        crate::audio::ui::post(crate::audio::ui::UiSound::Back);
        set_open(&mut sheet, false);
    }
}

/// Whether the sheet is closed: game select's own keys run only then.
pub(super) fn closed(sheet: Option<Res<Sheet>>) -> bool {
    sheet.is_none_or(|s| !s.open)
}

/// What a part of the overlay took clicks with before the sheet closed (`None`: the default).
#[derive(Component)]
pub(super) struct WasPickable(Option<Pickable>);

/// Slides the sheet in or out and fades the dim; hides the overlay once it is out. Opening
/// takes the keyboard focus from the search field, closing gives it back. A closing sheet takes
/// no clicks: while it slides away, a click goes to game select under it (a click on Mods right
/// after Done used to land on the leaving dim and do nothing).
#[allow(
    clippy::type_complexity,
    clippy::too_many_arguments,
    reason = "one query per part"
)]
pub(super) fn slide(
    mut commands: Commands,
    sheet: Res<Sheet>,
    roots: Query<Entity, With<Overlay>>,
    children: Query<&Children>,
    picks: Query<Option<&Pickable>>,
    was: Query<&WasPickable>,
    mut overlay: Query<&mut Visibility, With<Overlay>>,
    mut dim: Query<&mut Tween<Opacity>, With<Dim>>,
    mut panel: Query<&mut Tween<OffsetY>, With<Panel>>,
    search: Query<Entity, With<SearchField>>,
    mut focus: ResMut<InputFocus>,
) {
    if sheet.is_changed() {
        for root in &roots {
            for e in std::iter::once(root).chain(children.iter_descendants(root)) {
                match (sheet.open, was.get(e)) {
                    (true, Ok(WasPickable(old))) => {
                        let mut entity = commands.entity(e);
                        entity.remove::<WasPickable>();
                        match old {
                            Some(p) => {
                                entity.insert(*p);
                            }
                            None => {
                                entity.remove::<Pickable>();
                            }
                        }
                    }
                    (false, Err(_)) => {
                        let old = picks.get(e).ok().flatten().copied();
                        commands.entity(e).insert((WasPickable(old), Pickable::IGNORE));
                    }
                    _ => {}
                }
            }
        }
        for mut d in &mut dim {
            d.retarget(if sheet.open { 1.0 } else { 0.0 });
        }
        for mut p in &mut panel {
            p.retarget(if sheet.open { 0.0 } else { SLIDE });
        }
        if sheet.open {
            focus.clear();
        } else if let Ok(field) = search.single() {
            focus.set(field, FocusCause::Navigated);
        }
    }
    let gone = panel.iter().all(|p| p.finished() && p.to == SLIDE);
    let want = if sheet.open || !gone {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    for mut v in &mut overlay {
        v.set_if_neq(want);
    }
}

/// The cards, the slow motion speeds, the header, the selected pills and the Mods button follow
/// the picked set, the speed and the picked map.
#[allow(clippy::too_many_arguments, reason = "every part that shows the set")]
pub(super) fn follow(
    mods: Res<RunMods>,
    speed: Res<SlowSpeed>,
    sel: Res<Selection>,
    lib: Res<Library>,
    mut cards: Query<(&Card, &mut ModCard)>,
    standing_box: Query<Entity, With<StandingBox>>,
    chosen: Query<Entity, With<Chosen>>,
    mut value_text: Query<&mut Text, With<ModsValue>>,
    mut commands: Commands,
) {
    if !mods.is_changed() && !speed.is_changed() && !sel.is_changed() && !lib.is_changed() {
        return;
    }
    let set = mods.0;
    for (card, mut look) in &mut cards {
        let on = set.contains(card.0);
        if look.on != on {
            look.on = on;
        }
    }
    let map = lib
        .games
        .get(sel.game)
        .map_or_else(String::new, |g| match g.maps.get(sel.map) {
            Some(m) => m.name.clone(),
            None => file_name(&g.path),
        });
    let (ranked, line) = header(set, speed.0, &map);
    // Each part is rebuilt only when what it shows changed (`ui::live`, #1685): moving through
    // the list keeps them unless the map's name or the standing changes.
    for e in &standing_box {
        crate::ui::live::queue_refresh(&mut commands, e, (ranked, line.clone()), |s, (ranked, line)| {
            let pill_style = Type {
                size: 13.0,
                ..Type::PILL_CAPS
            };
            let soft = Type::barlow(14.0, 400);
            if *ranked {
                s.spawn(pill(
                    crate::locale::text("pill_ranked"),
                    pill_style,
                    tokens::RANKED,
                    tokens::ON_RANKED,
                    30.0,
                    16.0,
                ));
                s.spawn(rich(vec![
                    (
                        crate::locale::text("mods_counts_for").to_owned(),
                        soft,
                        tokens::SOFT,
                    ),
                    (line.clone(), Type::barlow(14.0, 700), Color::WHITE),
                ]));
            } else {
                s.spawn(pill(
                    crate::locale::text("pill_unranked"),
                    Type {
                        tracking: 0.1,
                        ..pill_style
                    },
                    tokens::AMBER,
                    tokens::ON_AMBER,
                    30.0,
                    16.0,
                ));
                s.spawn(text(line, soft, tokens::SOFT));
            }
        });
    }
    for e in &chosen {
        crate::ui::live::queue_refresh(&mut commands, e, set, |c, set| {
            c.spawn(text(crate::locale::text("mods_selected"), CAPS, tokens::MUTED));
            if *set == ModSet::NONE {
                c.spawn(text(
                    crate::locale::text("mods_none"),
                    Type::barlow(15.0, 600),
                    tokens::MUTED,
                ));
            }
            for d in set.iter() {
                c.spawn(selected_mod_pill(d.code, kind_color(d.kind)));
            }
        });
    }
    for mut t in &mut value_text {
        t.0 = button_value(set);
    }
}

/// The Auto-retry switch writes `[retry] auto` (read by the next run, `retry.rs`).
pub(super) fn auto_retry(switches: Query<&Switch, (With<AutoRetry>, Changed<Switch>)>) {
    for s in &switches {
        let on = s.on;
        crate::settings::update(|settings| settings.auto_retry = on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slow_slider_maps_its_track_to_steps() {
        assert_eq!(slow_at(0.0), SLOW_MIN);
        assert_eq!(slow_at(1.0), SLOW_MAX);
        assert_eq!(slow_at(-3.0), SLOW_MIN, "past the left end");
        assert_eq!(slow_at(0.4), 70, "rounded to the nearest step");
        for s in (SLOW_MIN..=SLOW_MAX).step_by(usize::from(SLOW_STEP)) {
            assert_eq!(slow_at(slow_fraction(s)), s, "{s}% sits where it reads back");
            assert!(crate::practice::is_slow_speed(s));
        }
    }

    #[test]
    fn the_header_follows_the_ranked_rule() {
        let set = |codes: &str| ModSet::parse(codes).unwrap();
        assert_eq!(header(ModSet::NONE, 75, "Hard"), (true, "Hard · no mods".into()));
        assert_eq!(header(set("SD,NB"), 75, "Hard"), (true, "Hard + SD + NB".into()));
        let (ranked, why) = header(set("HB"), 75, "Hard");
        assert!(
            !ranked && why.starts_with("Hitboxes"),
            "a practice aid (#554): {why}"
        );
        assert_eq!(header(set("FL"), 75, "Hard"), (true, "Hard + FL".into()));
        let (ranked, why) = header(set("SD,SL"), 50, "Hard");
        assert!(!ranked);
        assert!(why.starts_with("Slow motion 50% is a practice assist"), "{why}");
        let (ranked, why) = header(set("FA"), 75, "Hard");
        assert!(
            !ranked && why.starts_with("Frame advance is a practice assist"),
            "{why}"
        );
    }

    #[test]
    fn the_button_shows_the_codes_or_none() {
        assert_eq!(button_value(ModSet::NONE), "none");
        assert_eq!(button_value(ModSet::parse("NB,SD").unwrap()), "SD+NB");
    }

    #[test]
    fn toggling_flips_one_mod() {
        let sd = ModSet::parse("SD").unwrap();
        assert_eq!(
            toggle(toggle(sd, Mod::NoBackground), Mod::SuddenDeath).codes(),
            "NB"
        );
    }

    /// Every built mod has its own key, on its kind's row.
    #[test]
    fn every_mod_has_a_key_of_its_own() {
        let keys: Vec<KeyCode> = BUILT.iter().filter_map(|m| hotkey(*m)).collect();
        assert_eq!(keys.len(), BUILT.len(), "a key each");
        let mut unique = keys.clone();
        unique.sort_by_key(|k| format!("{k:?}"));
        unique.dedup();
        assert_eq!(unique.len(), keys.len(), "no key twice");
        assert_eq!(hotkey(Mod::SuddenDeath), Some(KeyCode::KeyQ));
        assert_eq!(hotkey(Mod::NoBackground), Some(KeyCode::KeyA));
    }
}
