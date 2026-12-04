//! Game select's Details and Ranking tabs under the stage strip (#151; m5
//! `A3_SelectTimeAttack`, m4 `Main.dc.html`, `SelectNoClears.dc.html`).
//!
//! Ranking lists the board of the picked map with the mods set now: in the Local scope your
//! own runs from the stats book, fastest first, #1 in gold and your PB marked; the Global scope
//! waits for the online boards (#484) and says so. Details holds the folder, the keys and the
//! collections until its own design lands (#498).
//!
//! The list is a `ui::live` part keyed on the rows it shows, so moving through the game list
//! rebuilds it only when the board differs.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use super::library::Library;
use super::list::Selection;
use crate::ui::fonts::Type;
use crate::ui::tokens;
use crate::ui::widgets::{ellipsis_text, text};

/// A ranking row's height and the gap under it (osu!'s leaderboard scores: a rounded panel
/// each, rank, avatar, name over the date, the time big on the right over the deaths).
const ROW_H: f32 = 54.0;
const ROW_GAP: f32 = 6.0;
/// The most rows the tab shows (the board keeps more).
const MAX_ROWS: usize = 6;

/// Which tab shows.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    Details,
    #[default]
    Ranking,
}

/// Whose runs the Ranking tab lists.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    Global,
    #[default]
    Local,
}

/// One row of the Ranking tab.
#[derive(Clone, Debug, PartialEq)]
pub struct RankRow {
    pub rank: usize,
    pub name: String,
    pub time: String,
    pub deaths: String,
    pub date: String,
    pub pb: bool,
}

/// What the Ranking tab shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Board {
    Rows(Vec<RankRow>),
    /// Nobody has cleared the map on this board.
    Empty,
    /// The Global scope, before the online boards.
    Offline,
    /// Classic: the game as made, never ranked.
    Classic,
}

/// The rows for `runs` (fastest first): at most [`MAX_ROWS`], your name on each.
pub fn rows(runs: &[crate::stats::Run], rate: u32, name: &str) -> Board {
    if runs.is_empty() {
        return Board::Empty;
    }
    Board::Rows(
        runs.iter()
            .take(MAX_ROWS)
            .enumerate()
            .map(|(i, r)| RankRow {
                rank: i + 1,
                name: name.to_owned(),
                time: crate::stats::fmt_ticks(r.ticks, rate),
                deaths: crate::card::grouped(u64::from(r.deaths)),
                date: crate::hud::leaderboard::date_short(r.finished_at),
                pb: i == 0,
            })
            .collect(),
    )
}

/// A tab header, the scope switch and the panels.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::shell) enum Part {
    TabButton(Tab),
    /// The Local / Global switch, and each of its two choices.
    ScopeSwitch,
    ScopeChoice(Scope),
    RankingPanel,
    DetailsPanel,
}

/// Spawns the tab bar and the two panels into `side`, the left side's column under the stage
/// strip; `details` is the Details panel's content. The bar: the tabs on the left (an accent
/// line under the shown one) and the scope as a two-way switch on the right, both centred on one
/// 36 px line. The panel takes the rest of the column; only the shown one is laid out.
pub(super) fn spawn(commands: &mut Commands, side: Entity, details: impl Bundle) {
    let tab = |t: Tab, label: &'static str| {
        (
            Part::TabButton(t),
            bevy::ui_widgets::Button,
            bevy::picking::hover::Hovered::default(),
            Node {
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                row_gap: Val::Px(5.0),
                height: Val::Px(36.0),
                ..default()
            },
            children![
                (text(label, Type::barlow(17.0, 600), tokens::MUTED), TabLabel(t)),
                (
                    Node {
                        height: Val::Px(3.0),
                        width: Val::Percent(100.0),
                        border_radius: BorderRadius::all(Val::Px(2.0)),
                        ..default()
                    },
                    BackgroundColor(Color::NONE),
                    TabLine(t),
                ),
            ],
        )
    };
    let choice = |s: Scope, label: &'static str| {
        (
            Part::ScopeChoice(s),
            bevy::ui_widgets::Button,
            bevy::picking::hover::Hovered::default(),
            Node {
                height: Val::Px(28.0),
                padding: UiRect::horizontal(Val::Px(14.0)),
                align_items: AlignItems::Center,
                ..default()
            },
            crate::ui::shape::Shape {
                shear: 0.0,
                radius: 7.0,
                ..crate::ui::shape::Shape::fill(Color::NONE)
            },
            children![(text(label, Type::barlow(14.0, 600), tokens::MUTED), ScopeLabel(s))],
        )
    };
    let panel = |part: Part, display: Display| {
        (
            part,
            Node {
                display,
                flex_grow: 1.0,
                min_height: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(ROW_GAP),
                overflow: Overflow::clip(),
                ..default()
            },
        )
    };
    commands.entity(side).with_children(|c| {
        c.spawn(Node {
            align_items: AlignItems::Center,
            column_gap: Val::Px(28.0),
            // The tabs line up with the cards' content.
            padding: UiRect::left(Val::Px(18.0)),
            flex_shrink: 0.0,
            ..default()
        })
        .with_children(|c| {
            c.spawn(tab(Tab::Details, crate::locale::text("select_tab_details")));
            c.spawn(tab(Tab::Ranking, crate::locale::text("select_tab_ranking")));
            c.spawn(Node {
                flex_grow: 1.0,
                ..default()
            });
            c.spawn((
                Part::ScopeSwitch,
                Node {
                    padding: UiRect::all(Val::Px(3.0)),
                    column_gap: Val::Px(2.0),
                    ..default()
                },
                crate::ui::shape::Shape {
                    shear: 0.0,
                    radius: 9.0,
                    ..crate::ui::shape::Shape::fill(tokens::black(0.3)).with_ring(1.0, tokens::white(0.06))
                },
                children![
                    choice(Scope::Local, crate::locale::text("select_scope_local")),
                    choice(Scope::Global, crate::locale::text("select_scope_global")),
                ],
            ));
        });
        c.spawn(panel(Part::RankingPanel, Display::Flex));
        c.spawn((
            panel(Part::DetailsPanel, Display::None),
            children![(
                Node {
                    padding: UiRect::axes(Val::Px(18.0), Val::Px(14.0)),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
                super::hero::card(),
                children![details],
            )],
        ));
    });
}

/// A tab's label and the accent line under the shown one.
#[derive(Component, Clone, Copy)]
pub(super) struct TabLabel(Tab);
#[derive(Component, Clone, Copy)]
pub(super) struct TabLine(Tab);
/// A scope choice's label.
#[derive(Component)]
pub(super) struct ScopeLabel(Scope);

/// A click on a tab shows it; on the scope switch flips Local and Global.
pub(super) fn on_activate(
    activate: On<Activate>,
    parts: Query<&Part>,
    tab: Option<ResMut<Tab>>,
    scope: Option<ResMut<Scope>>,
) {
    match parts.get(activate.entity) {
        Ok(Part::TabButton(t)) => {
            if let Some(mut tab) = tab
                && *tab != *t
            {
                *tab = *t;
            }
        }
        Ok(Part::ScopeChoice(to)) => {
            if let Some(mut s) = scope
                && *s != *to
            {
                *s = *to;
            }
        }
        _ => {}
    }
}

/// The tabs' looks, the panel shown and the Ranking rows for the pick.
#[allow(clippy::too_many_arguments, reason = "the tabs' sources and parts")]
pub(super) fn follow(
    tab: Res<Tab>,
    scope: Res<Scope>,
    sel: Res<Selection>,
    lib: Res<Library>,
    mods: Res<crate::mods::RunMods>,
    stats: Option<Res<crate::stats::Stats>>,
    mode: Option<Res<crate::ui::mode::Mode>>,
    mut labels: Query<(&TabLabel, &mut TextColor, &mut crate::ui::shape::Ink)>,
    mut lines: Query<(&TabLine, &mut BackgroundColor)>,
    mut scope_labels: Query<(&ScopeLabel, &mut TextColor, &mut crate::ui::shape::Ink), Without<TabLabel>>,
    mut panels: Query<(Entity, &Part, &mut Node, Option<&mut crate::ui::shape::Shape>)>,
    mut commands: Commands,
) {
    let stats_changed = stats.as_ref().is_some_and(|s| s.is_changed());
    let mode_changed = mode.as_ref().is_some_and(|m| m.is_changed());
    if !tab.is_changed()
        && !scope.is_changed()
        && !sel.is_changed()
        && !lib.is_changed()
        && !mods.is_changed()
        && !stats_changed
        && !mode_changed
    {
        return;
    }
    // Classic has no ranking: only Details shows, with no Ranking tab and no scope switch.
    let classic = super::is_classic(mode.as_deref());
    let tab = if classic { Tab::Details } else { *tab };
    let accent = crate::ui::mode::accent(mode.as_deref());
    for (TabLabel(t), mut color, mut ink) in &mut labels {
        let want = if *t == tab { tokens::INK } else { tokens::MUTED };
        color.0 = want;
        ink.0 = want;
    }
    for (TabLine(t), mut bg) in &mut lines {
        bg.0 = if *t == tab { accent } else { Color::NONE };
    }
    for (ScopeLabel(s), mut color, mut ink) in &mut scope_labels {
        let want = if *s == *scope { tokens::INK } else { tokens::MUTED };
        color.0 = want;
        ink.0 = want;
    }
    let board = match *scope {
        _ if super::is_classic(mode.as_deref()) => Board::Classic,
        Scope::Global => Board::Offline,
        Scope::Local => {
            let empty = crate::stats::Book::default();
            let book = stats.as_ref().map_or(&empty, |s| &s.book);
            lib.games
                .get(sel.game)
                .and_then(|g| {
                    let map = g.maps.get(sel.map)?;
                    let key = crate::stats::map_key(&g.id, &map.id);
                    let rate = book.map(&key).map_or(50, |m| m.tick_rate);
                    let b = book.board(&key, true, &mods.0.codes())?;
                    Some(rows(&b.runs, rate, &crate::card::profile_name()))
                })
                .unwrap_or(Board::Empty)
        }
    };
    for (e, part, mut node, shape) in &mut panels {
        let shown = match part {
            Part::RankingPanel => tab == Tab::Ranking,
            Part::DetailsPanel => tab == Tab::Details,
            Part::TabButton(Tab::Ranking) | Part::ScopeSwitch => !classic,
            Part::ScopeChoice(s) => {
                // The scope picked sits on a lit pill.
                if let Some(mut shape) = shape {
                    let want = if *s == *scope {
                        tokens::white(0.14)
                    } else {
                        Color::NONE
                    };
                    if shape.fill != want {
                        shape.fill = want;
                    }
                }
                continue;
            }
            _ => continue,
        };
        let want = if shown { Display::Flex } else { Display::None };
        if node.display != want {
            node.display = want;
        }
        if *part == Part::RankingPanel {
            crate::ui::live::queue_refresh(&mut commands, e, board.clone(), panel);
        }
    }
}

/// The Ranking panel: the rows, or why there are none (on a card, as the rows would be).
fn panel(c: &mut ChildSpawner, board: &Board) {
    let note = |c: &mut ChildSpawner, key: &str, style: Type, ink: Color| {
        c.spawn((
            Node {
                padding: UiRect::axes(Val::Px(18.0), Val::Px(16.0)),
                ..default()
            },
            super::hero::card(),
            children![text(crate::locale::text(key), style, ink)],
        ));
    };
    match board {
        Board::Classic => note(
            c,
            "select_classic_unranked",
            Type::barlow(15.0, 500),
            tokens::SOFT,
        ),
        Board::Offline => note(c, "select_global_later", Type::barlow(15.0, 500), tokens::MUTED),
        Board::Empty => note(c, "select_no_clears", Type::barlow(17.0, 600), tokens::SOFT),
        Board::Rows(rows) => {
            for r in rows {
                c.spawn(row(r));
            }
        }
    }
}

/// The medal colour of the top three ranks (gold, silver, bronze), others none.
fn medal(rank: usize) -> Option<Color> {
    match rank {
        1 => Some(tokens::GOLD),
        2 => Some(Color::srgb_u8(0xc9, 0xd1, 0xe0)),
        3 => Some(Color::srgb_u8(0xe0, 0x9a, 0x62)),
        _ => None,
    }
}

/// One score row, after osu!'s leaderboard: the rank (medal coloured for the top three), a square
/// avatar, the name over the date, and on the right the time, big, over the deaths. Your PB's
/// row is lit and edged in the accent.
fn row(r: &RankRow) -> impl Bundle + use<> {
    let medal = medal(r.rank);
    let accent = tokens::ACCENT;
    let shape = crate::ui::shape::Shape {
        shear: 0.0,
        radius: 10.0,
        ..if r.pb {
            crate::ui::shape::Shape::fill(tokens::over(accent, 0.16, tokens::CARD_SOLID))
                .with_ring(1.0, accent.with_alpha(0.55))
        } else {
            crate::ui::shape::Shape::fill(tokens::dark(tokens::GROUND, 0.7))
                .with_ring(1.0, tokens::white(0.06))
        }
    };
    let initial = r
        .name
        .chars()
        .next()
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect());
    let r = r.clone();
    (
        Node {
            height: Val::Px(ROW_H),
            flex_shrink: 0.0,
            padding: UiRect::horizontal(Val::Px(14.0)),
            column_gap: Val::Px(12.0),
            align_items: AlignItems::Center,
            ..default()
        },
        shape,
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn((
                Node {
                    width: Val::Px(44.0),
                    flex_shrink: 0.0,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                children![text(
                    &format!("#{}", r.rank),
                    Type::condensed(24.0, 700).italic(),
                    medal.unwrap_or(tokens::SOFT)
                )],
            ));
            c.spawn((
                Node {
                    width: Val::Px(38.0),
                    height: Val::Px(38.0),
                    flex_shrink: 0.0,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                crate::ui::shape::Shape {
                    shear: 0.0,
                    radius: 8.0,
                    ..crate::ui::shape::Shape::fill(tokens::AVATAR_FROM)
                },
                children![text(&initial, Type::barlow(16.0, 700), tokens::INK)],
            ));
            // The name (and YOUR PB) over the date. The name's box takes the spare width, so its
            // width never depends on the text it shows (a box sized to its own cut text
            // flickered between whole and cut).
            c.spawn(Node {
                flex_grow: 1.0,
                min_width: Val::Px(0.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(2.0),
                ..default()
            })
            .with_children(|c| {
                c.spawn(ellipsis_text(&r.name, Type::barlow(17.0, 700), tokens::INK))
                    .insert(Node {
                        min_width: Val::Px(0.0),
                        overflow: Overflow::clip_x(),
                        ..default()
                    });
                // The date, and YOUR PB beside it on your best run.
                c.spawn(Node {
                    column_gap: Val::Px(8.0),
                    align_items: AlignItems::Center,
                    ..default()
                })
                .with_children(|c| {
                    c.spawn(text(&r.date, Type::barlow(13.0, 500), tokens::MUTED));
                    if r.pb {
                        c.spawn((
                            Node {
                                flex_shrink: 0.0,
                                padding: UiRect::axes(Val::Px(6.0), Val::Px(1.0)),
                                ..default()
                            },
                            crate::ui::shape::Shape {
                                shear: 0.0,
                                radius: 4.0,
                                ..crate::ui::shape::Shape::fill(accent)
                            },
                            children![(
                                text(
                                    crate::locale::text("select_your_pb_tag"),
                                    Type::PILL_CAPS,
                                    tokens::INK
                                ),
                                TextLayout::no_wrap(),
                            )],
                        ));
                    }
                });
            });
            c.spawn(Node {
                flex_shrink: 0.0,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::FlexEnd,
                row_gap: Val::Px(1.0),
                ..default()
            })
            .with_children(|c| {
                c.spawn(text(&r.time, Type::condensed(24.0, 700), tokens::INK));
                c.spawn(text(
                    &crate::locale::format("select_row_deaths", &[("n", &r.deaths)]),
                    Type::barlow(13.0, 500),
                    tokens::SOFT,
                ));
            });
        })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(ticks: u64, deaths: u32) -> crate::stats::Run {
        crate::stats::Run {
            ticks,
            deaths,
            splits: vec![ticks],
            segment_deaths: vec![deaths],
            finished_at: 1_762_000_000,
            replay: None,
            death_log: Default::default(),
        }
    }

    #[test]
    fn the_board_lists_your_runs_fastest_first_with_the_pb_marked() {
        let Board::Rows(rows) = rows(&[run(5000, 12), run(6000, 40)], 50, "nugamus") else {
            panic!("rows");
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].rank, 1);
        assert!(rows[0].pb && !rows[1].pb);
        assert_eq!(rows[0].time, crate::stats::fmt_ticks(5000, 50));
        assert_eq!(rows[1].deaths, "40");
    }

    #[test]
    fn no_runs_is_the_empty_line_and_the_list_is_capped() {
        assert_eq!(rows(&[], 50, "x"), Board::Empty);
        let many: Vec<_> = (0..10).map(|i| run(1000 + i, 0)).collect();
        let Board::Rows(r) = rows(&many, 50, "x") else {
            panic!()
        };
        assert_eq!(r.len(), MAX_ROWS);
    }
}
