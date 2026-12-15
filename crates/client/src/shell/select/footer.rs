//! Game select's footer (#148; m5 `A3_SelectTimeAttack`): a solid bar along the bottom, under
//! the list, with Back and Options at its left edge; Random, Practice and Mods (the accent
//! button, with the picked codes), then the wide, low player card at its right edge.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use iwbtg_sim::mods::ModSet;

use super::AppScreen;
use super::list::{Selection, Shown};
use super::mod_sheet::{ModsValue, SheetButton, button_value};
use crate::card::{COLLECTION_GAMES, Card, Variant, card, profile_name};
use crate::ui::fonts::Type;
use crate::ui::icons::{Icon, icon};
use crate::ui::tokens;
use crate::ui::widgets::{ButtonKind, button_with, text};

/// What a footer button does (Practice and Mods have their own markers).
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FooterButton {
    Back,
    Options,
    /// Opens the file picker to add a game (#2104).
    AddGame,
    Random,
    /// Classic's Play: the picked game, as made.
    Play,
}

/// The bar's height, design px: the list ends above it.
pub const BAR: f32 = 96.0;
/// The buttons and the card keep this far from the window's sides.
const EDGE: f32 = 24.0;

/// The footer bar, so a mode switch can build it again (#2107).
#[derive(Component)]
pub(super) struct Bar;

/// The footer bar along the bottom; `entering`: it rises into place as the screen opens.
pub(super) fn spawn(
    commands: &mut Commands,
    camera: Entity,
    set: ModSet,
    player: Card,
    classic: bool,
    entering: bool,
) {
    let rise = if entering { BAR } else { 0.0 };
    let secondary = |label: &'static str, icon_kind: Option<Icon>| {
        button_with(
            ButtonKind::Secondary,
            52.0,
            26.0,
            (
                Node {
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(10.0),
                    ..default()
                },
                Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
                    if let Some(k) = icon_kind {
                        c.spawn(icon(k, 14.0, tokens::INK));
                    }
                    c.spawn(text(label, Type::BUTTON, tokens::INK));
                })),
            ),
        )
    };
    // The bar: solid, a hairline on top and a shadow up over the list's last row; the buttons
    // and the card sit in it.
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            right: Val::Px(0.0),
            bottom: Val::Px(0.0),
            height: Val::Px(BAR),
            border: UiRect::top(Val::Px(1.0)),
            padding: UiRect::horizontal(Val::Px(EDGE)),
            align_items: AlignItems::Center,
            column_gap: Val::Px(12.0),
            ..default()
        },
        BackgroundColor(tokens::CARD_SOLID.with_alpha(0.96)),
        BorderColor::all(tokens::white(0.08)),
        BoxShadow::new(
            tokens::black(0.35),
            Val::Px(0.0),
            Val::Px(-6.0),
            Val::Px(0.0),
            Val::Px(18.0),
        ),
        // It rises into place as the screen opens.
        Bar,
        UiTransform::from_translation(Val2::px(0.0, rise)),
        crate::ui::motion::Tween::<crate::ui::motion::OffsetY>::new(
            rise,
            0.0,
            tokens::motion::SCREEN,
            crate::ui::motion::Ease::OutQuint,
        ),
        UiTargetCamera(camera),
        DespawnOnExit(AppScreen::Select),
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn((
                secondary(crate::locale::text("menu_back"), Some(Icon::Back)),
                FooterButton::Back,
            ));
            c.spawn((
                secondary(crate::locale::text("select_options"), None),
                FooterButton::Options,
            ));
            if crate::import::CAN_PICK {
                c.spawn((
                    secondary(crate::locale::text("select_add_game"), None),
                    FooterButton::AddGame,
                ));
            }
            c.spawn((
                Node {
                    flex_grow: 1.0,
                    ..default()
                },
                Pickable::IGNORE,
            ));
            c.spawn((
                secondary(crate::locale::text("select_random"), Some(Icon::Random)),
                FooterButton::Random,
            ));
            if classic {
                // Classic: no mods or practice, the game as made; Play starts it.
                c.spawn((
                    button_with(
                        ButtonKind::Primary,
                        52.0,
                        34.0,
                        text(crate::locale::text("select_play"), Type::PRIMARY, tokens::INK),
                    ),
                    FooterButton::Play,
                ));
            } else {
                c.spawn((
                    secondary(crate::locale::text("practice_title"), None),
                    super::practice::OpenButton,
                ));
                c.spawn((
                    button_with(
                        ButtonKind::Primary,
                        52.0,
                        28.0,
                        (
                            Node {
                                align_items: AlignItems::Baseline,
                                column_gap: Val::Px(10.0),
                                ..default()
                            },
                            children![
                                text(crate::locale::text("select_mods"), Type::PRIMARY, tokens::INK),
                                (
                                    text(
                                        &button_value(set),
                                        Type::barlow(13.0, 600),
                                        tokens::INK.with_alpha(0.85)
                                    ),
                                    ModsValue
                                ),
                            ],
                        ),
                    ),
                    SheetButton::Mods,
                ));
            }
            c.spawn((
                Node {
                    margin: UiRect::left(Val::Px(10.0)),
                    ..default()
                },
                children![crate::profile::openable(card(&player, Variant::Footer))],
            ));
        })),
    ));
}

/// The keys hint over the footer's left half; while a staged start prepares it says `Opening
/// <name>…` (the select screen's `HintText`).
pub(super) fn hint(commands: &mut Commands, camera: Entity, hint: &str) {
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(64.0),
            right: Val::Px(super::list::FROM_RIGHT + 60.0),
            bottom: Val::Px(BAR + 14.0),
            ..default()
        },
        Pickable::IGNORE,
        UiTargetCamera(camera),
        DespawnOnExit(AppScreen::Select),
        children![(
            text(hint, Type::barlow(14.0, 500), tokens::MUTED),
            super::super::select::HintText
        )],
    ));
}

/// The player card for the footer, from the stats book.
pub(super) fn player(stats: Option<&crate::stats::Stats>, classic: bool) -> Card {
    let empty = crate::stats::Book::default();
    let book = stats.map_or(&empty, |s| &s.book);
    // The mode's own numbers.
    Card::from_book_mode(book, &profile_name(), COLLECTION_GAMES, !classic)
}

/// Back goes to the main menu, Options opens the settings, Random picks a game among those
/// shown and spins the list to it ([`Spin`]).
#[allow(clippy::too_many_arguments, reason = "one observer for the footer's buttons")]
pub(super) fn on_activate(
    activate: On<Activate>,
    mut commands: Commands,
    buttons: Query<&FooterButton>,
    shown: Option<Res<Shown>>,
    sel: Option<ResMut<Selection>>,
    lib: Option<Res<super::library::Library>>,
    next: Option<ResMut<NextState<AppScreen>>>,
    overlay: Option<ResMut<crate::settings_screen::Overlay>>,
    (reduced, mode): (
        Option<Res<crate::ui::motion::ReducedMotion>>,
        Option<Res<crate::ui::mode::Mode>>,
    ),
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    match button {
        FooterButton::Back => {
            if let Some(mut next) = next {
                next.set(AppScreen::Menu);
            }
        }
        FooterButton::Play => {
            if let (Some(sel), Some(lib)) = (sel.as_deref(), lib.as_deref())
                && let Some(game) = lib.games.get(sel.game)
            {
                super::play(
                    &mut commands,
                    game.path.clone(),
                    super::map_id(game, 0),
                    iwbtg_sim::stripped::PlayMode::Original,
                    None,
                );
            }
        }
        FooterButton::Options => {
            if let Some(mut o) = overlay {
                o.show();
            }
        }
        FooterButton::AddGame => commands.queue(crate::import::ask_for_file),
        FooterButton::Random => {
            if let (Some(shown), Some(mut sel), Some(lib)) = (shown, sel, lib) {
                let maps = super::list::map_counts(&lib, super::is_classic(mode.as_deref()));
                random(
                    &mut commands,
                    &shown.order(),
                    &maps,
                    &mut sel,
                    reduced.is_some_and(|r| r.0),
                );
            }
        }
    }
}

/// Random's earlier picks, newest last: Shift+F2 goes back through them (osu!'s rewind).
#[derive(Resource, Default, Debug)]
pub struct RandomHistory(pub Vec<Selection>);

/// How many picks Shift+F2 can go back.
const HISTORY: usize = 20;

/// Picks a game other than the current one among `order`, then one of its maps, and spins the
/// list to it; the selection changes once, when the spin lands (#2113).
fn random(commands: &mut Commands, order: &[usize], maps: &[usize], sel: &mut Selection, reduced: bool) {
    let seed = crate::time::SystemTime::now()
        .duration_since(crate::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos() as usize);
    let Some(pick) = random_pick(order, maps, sel.game, seed) else {
        return;
    };
    let before = *sel;
    commands.queue(move |w: &mut World| {
        let mut h = w.get_resource_or_insert_with(RandomHistory::default);
        h.0.push(before);
        if h.0.len() > HISTORY {
            h.0.remove(0);
        }
    });
    let path = spin_path(order, pick.game);
    if reduced || path.len() < 2 {
        *sel = pick;
        return;
    }
    commands.insert_resource(Spin {
        path,
        pick,
        seconds: 0.0,
    });
}

/// A game of `order` other than `current` and one of its maps (`maps[g]`), picked by `seed`.
fn random_pick(order: &[usize], maps: &[usize], current: usize, seed: usize) -> Option<Selection> {
    let game = random_other(order, current, seed)?;
    let n = maps.get(game).copied().unwrap_or(0).max(1);
    Some(Selection {
        game,
        map: (seed / 7919) % n,
    })
}

/// F1 Mods, F2 Random, Shift+F2 back to the pick before Random, F3 Options (osu!'s song select
/// keys, #2113). Function keys type nothing, so they work while the search has the keyboard;
/// not while Settings or the practice picker is open.
#[allow(clippy::too_many_arguments, reason = "the footer's keys")]
pub(super) fn keys(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mut sheet: ResMut<super::mod_sheet::Sheet>,
    (shown, lib, mode): (
        Res<Shown>,
        Res<super::library::Library>,
        Option<Res<crate::ui::mode::Mode>>,
    ),
    mut sel: ResMut<Selection>,
    mut history: ResMut<RandomHistory>,
    reduced: Option<Res<crate::ui::motion::ReducedMotion>>,
) {
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if keys.just_pressed(KeyCode::F1) {
        crate::audio::ui::post(crate::audio::ui::UiSound::Select);
        sheet.open = !sheet.open;
    }
    if keys.just_pressed(KeyCode::F2) && !sheet.open {
        if shift {
            if let Some(back) = history.0.pop() {
                crate::audio::ui::post(crate::audio::ui::UiSound::Back);
                commands.remove_resource::<Spin>();
                *sel = back;
            }
        } else {
            crate::audio::ui::post(crate::audio::ui::UiSound::Select);
            let maps = super::list::map_counts(&lib, super::is_classic(mode.as_deref()));
            random(
                &mut commands,
                &shown.order(),
                &maps,
                &mut sel,
                reduced.is_some_and(|r| r.0),
            );
        }
    }
    if keys.just_pressed(KeyCode::F3) {
        crate::audio::ui::post(crate::audio::ui::UiSound::Select);
        commands.queue(|w: &mut World| {
            if let Some(mut o) = w.get_resource_mut::<crate::settings_screen::Overlay>() {
                o.show();
            }
        });
    }
}

/// How long Random's spin takes: under `tokens::motion::SCREEN` (0.3 s).
pub const SPIN_SECONDS: f32 = 0.28;
const _: () = assert!(SPIN_SECONDS < crate::ui::tokens::motion::SCREEN);
/// The most games the spin walks over, the pick included.
const SPIN_STEPS: usize = 6;

/// Random's spin (#1698): the list scrolls over the games before the pick in the list's order
/// and lands on it, each step longer than the one before; the selection changes once, on the
/// pick (#2113). Any key or click lands at once.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct Spin {
    /// The games it walks over, the pick's last.
    pub path: Vec<usize>,
    /// Where it lands.
    pub pick: Selection,
    /// Time spun so far.
    pub seconds: f32,
}

impl Spin {
    /// The step shown after `seconds`: the first at once, then step `i` of `n` (from 1) at
    /// `SPIN_SECONDS * (i/n)^2`, so the steps slow down toward the pick.
    pub fn step(&self, seconds: f32) -> usize {
        let n = self.path.len();
        let done = ((seconds / SPIN_SECONDS).max(0.0).sqrt() * n as f32).floor() as usize;
        done.saturating_sub(1).min(n - 1)
    }
}

/// The games the spin walks over to land on `pick`: the ones before it in `order`, wrapping, at
/// most [`SPIN_STEPS`] with the pick.
pub fn spin_path(order: &[usize], pick: usize) -> Vec<usize> {
    let Some(at) = order.iter().position(|g| *g == pick) else {
        return vec![pick];
    };
    let n = SPIN_STEPS.min(order.len());
    (0..n)
        .map(|j| order[(at + order.len() + 1 + j - n) % order.len()])
        .collect()
}

/// What the spin scrolls: the rows shown, the library and the list's scroll.
type SpinList<'w> = (
    Option<Res<'w, Shown>>,
    Option<Res<'w, super::library::Library>>,
    Option<ResMut<'w, super::list::ListScroll>>,
);

/// Walks the spin over the list (its scroll only); a key, a mouse button or the end lands it on
/// the pick, the one change to the selection.
#[allow(clippy::too_many_arguments, reason = "the spin and the list it scrolls")]
pub(super) fn spin(
    mut commands: Commands,
    time: Res<Time>,
    spin: Option<ResMut<Spin>>,
    sel: Option<ResMut<Selection>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    list: SpinList,
) {
    let (Some(mut spin), Some(mut sel)) = (spin, sel) else {
        return;
    };
    // Not on its first frame: the key that chose Random may still read as just pressed.
    let first = spin.seconds == 0.0;
    let pressed = !first
        && (keys.is_some_and(|k| k.get_just_pressed().next().is_some())
            || mouse.is_some_and(|m| m.get_just_pressed().next().is_some()));
    spin.seconds += time.delta_secs();
    let last = spin.path.len() - 1;
    let at = if pressed || spin.seconds >= SPIN_SECONDS {
        last
    } else {
        spin.step(spin.seconds)
    };
    if at == last {
        if *sel != spin.pick {
            *sel = spin.pick;
        }
        commands.remove_resource::<Spin>();
        return;
    }
    // The list scrolls to the step's game; the pick and its maps stay as they are.
    if let (Some(shown), Some(lib), Some(mut view)) = list {
        let maps = super::list::map_counts(&lib, false);
        let at_game = super::list::place(
            &shown.rows,
            &maps,
            Selection {
                game: spin.path[at],
                map: 0,
            },
        );
        let y = at_game.scroll();
        if (view.y - y).abs() > 0.5 {
            let dy = y - view.y;
            view.by(dy, false);
        }
    }
}

/// A game of `order` other than `current` (when there is another), picked by `seed`.
fn random_other(order: &[usize], current: usize, seed: usize) -> Option<usize> {
    let others: Vec<usize> = order.iter().copied().filter(|g| *g != current).collect();
    if others.is_empty() {
        return order.first().copied();
    }
    Some(others[seed % others.len()])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Random can land on any map of a game with several (#2113).
    #[test]
    fn random_picks_any_map() {
        let maps = [1, 3, 1];
        let mut seen = std::collections::BTreeSet::new();
        for seed in 0..200_000usize {
            if let Some(p) = random_pick(&[0, 1, 2], &maps, 0, seed * 7919 + 1)
                && p.game == 1
            {
                seen.insert(p.map);
            }
        }
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), [0, 1, 2]);
    }

    #[test]
    fn random_picks_another_game() {
        for seed in 0..10 {
            let g = random_other(&[0, 1, 2], 1, seed).unwrap();
            assert_ne!(g, 1);
        }
        assert_eq!(random_other(&[4], 4, 3), Some(4), "the only game stays");
        assert_eq!(random_other(&[], 0, 3), None);
    }

    /// The spin walks the games before the pick in the list's order, wrapping, and ends on it.
    #[test]
    fn the_spin_walks_to_the_pick_and_slows_down() {
        let order = [7, 3, 9, 1, 4, 8, 2];
        assert_eq!(spin_path(&order, 4), vec![2, 7, 3, 9, 1, 4]);
        assert_eq!(spin_path(&order, 7), vec![3, 9, 1, 4, 8, 2, 7][1..].to_vec());
        assert_eq!(spin_path(&[5, 6], 6), vec![5, 6]);
        assert_eq!(spin_path(&[5, 6], 0), vec![0], "not shown: no walk");
        let spin = Spin {
            path: spin_path(&order, 4),
            pick: Selection { game: 4, map: 0 },
            seconds: 0.0,
        };
        assert_eq!(spin.step(0.0), 0, "something moves at once");
        assert_eq!(spin.step(SPIN_SECONDS), 5, "the end is the pick");
        // Each step lasts longer than the one before.
        let at = |i: f32| SPIN_SECONDS * (i / 6.0).powi(2);
        let gaps: Vec<f32> = (1..6).map(|i| at(i as f32 + 1.0) - at(i as f32)).collect();
        assert!(gaps.windows(2).all(|w| w[1] > w[0]), "{gaps:?}");
    }

    /// The spin system walks the selection and lands on the pick by the end; a key lands it at
    /// once.
    #[test]
    fn the_spin_lands_on_the_pick_or_at_a_key() {
        use bevy::ecs::system::RunSystemOnce;
        let run = |press: bool, frames: usize| {
            let mut world = World::new();
            world.insert_resource(Time::<()>::default());
            world.insert_resource(Selection { game: 3, map: 1 });
            world.init_resource::<ButtonInput<KeyCode>>();
            world.insert_resource(Spin {
                path: vec![5, 6, 7, 8],
                pick: Selection { game: 8, map: 2 },
                seconds: 0.0,
            });
            let mut seen = vec![];
            for f in 0..frames {
                world
                    .resource_mut::<Time>()
                    .advance_by(std::time::Duration::from_millis(16));
                if press && f == 1 {
                    world
                        .resource_mut::<ButtonInput<KeyCode>>()
                        .press(KeyCode::ArrowDown);
                }
                world.run_system_once(spin).unwrap();
                seen.push(world.resource::<Selection>().game);
            }
            (
                seen,
                world.contains_resource::<Spin>(),
                *world.resource::<Selection>(),
            )
        };
        let (seen, spinning, sel) = run(false, 30);
        let changes = seen.windows(2).filter(|w| w[0] != w[1]).count() + usize::from(seen[0] != 3);
        assert_eq!(changes, 1, "the selection changes once (#2113): {seen:?}");
        assert_eq!(sel, Selection { game: 8, map: 2 }, "on the pick, its map too");
        assert!(!spinning, "done");
        let (seen, spinning, _) = run(true, 3);
        assert_eq!(seen[1], 8, "a key lands at once");
        assert!(!spinning);
    }
}
