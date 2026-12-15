//! Where the time went (m5 `I2_WhereTimeWent.dc.html`, #1656, #1576): the results page's second
//! block, one screen under the first (Down, the wheel or the footer's button; Up goes back). The
//! route line (E7) shows every stage's split against the PB at any game length; under it only the
//! three stages that decided the run, so a long game gets the same three rows. On the right, the
//! stage the run was lost in, with Practise that stage (unranked, from the stage's start) and
//! Watch your PB play it (the stored PB replay, seeked to the stage's start). Watching #1 waits
//! for online boards (#484) and leaderboard replay fetch (#64), so that button shows faded.
//!
//! Without a PB to compare (a first clear) the line reads deaths, the rows are the three stages
//! with the most deaths and the right side picks out the deadliest one.

use bevy::prelude::*;

use super::{Action, Summary, Verdict};
use crate::hud::leaderboard::fmt_delta;
use crate::locale;
use crate::stats::fmt_ticks;
use crate::ui::fonts::Type;
use crate::ui::hints::{self, hints};
use crate::ui::route::{Reading, Route, Section, route_line};
use crate::ui::shape::Shape;
use crate::ui::tokens;
use crate::ui::widgets::{ButtonKind, button_off, button_with, text};

/// The block's sizes in one of the page's two layouts (`page::Size`).
#[derive(Clone, Copy, Debug)]
pub struct Dims {
    /// Left and right padding, and the top of the columns under the title.
    pub pad: f32,
    pub top: f32,
    /// The left column (the route line's width) and the gap to the right one.
    pub left: f32,
    pub gap: f32,
    /// Text sizes scale by this (1 at 1920×1080).
    pub k: f32,
}

impl Dims {
    pub fn for_size(size: super::Size) -> Dims {
        match size {
            super::Size::Wide => Dims {
                pad: 80.0,
                top: 50.0,
                left: 1060.0,
                gap: 80.0,
                k: 1.0,
            },
            super::Size::Compact => Dims {
                pad: 24.0,
                top: 22.0,
                left: 560.0,
                gap: 32.0,
                k: 0.72,
            },
        }
    }
}

/// The route line for the run: splits against the PB, or deaths per stage on a first clear.
pub fn route(s: &Summary) -> Route {
    let rate = s.about.rate.max(1) as f32;
    let pb = s.has_pb();
    let sections = s
        .stages
        .iter()
        .map(|st| Section {
            name: super::bar_label(&st.name).to_owned(),
            weight: (st.segment as f32).max(1.0),
            landmark: false,
            delta: st.delta.map(|d| d as f32 / rate),
            deaths: st.deaths,
        })
        .collect();
    let total = s.stages.last().and_then(|st| st.delta);
    Route {
        reading: if pb { Reading::Splits } else { Reading::Deaths },
        sections,
        reached: s.stages.len(),
        finished: true,
        current: false,
        accent: tokens::ACCENT,
        label: locale::text(if pb {
            "route_splits"
        } else {
            "results_deaths_per_stage"
        })
        .to_owned(),
        summary: match total {
            Some(d) => fmt_delta(d, s.about.rate),
            None => locale::format("results_deaths_total", &[("n", &s.deaths)]),
        },
    }
}

/// `38:12.46 against your PB 37:48.62 · +23.84`, or the time and deaths of a first clear.
pub fn subtitle(s: &Summary) -> String {
    let t = |ticks| fmt_ticks(ticks, s.about.rate);
    match s.pb_before.filter(|_| s.has_pb()) {
        Some(pb) => locale::format(
            "results_where_against",
            &[
                ("time", &t(s.ticks)),
                ("pb", &t(pb)),
                ("delta", &fmt_delta(s.ticks as i64 - pb as i64, s.about.rate)),
            ],
        ),
        None => locale::format("results_where_first", &[("time", &t(s.ticks)), ("n", &s.deaths)]),
    }
}

/// What a decided row says about its stage.
pub fn why(s: &Summary, i: usize, verdict: Option<(usize, Verdict)>) -> String {
    let st = &s.stages[i];
    let worst = verdict.is_some_and(|(w, _)| w == i);
    let room = || s.heat(i).map(|h| (h.room, h.room_deaths));
    if !s.has_pb() {
        return match (worst, room()) {
            (true, Some((room, n))) => {
                locale::format("results_why_deadliest_room", &[("n", &n), ("room", &room)])
            }
            _ => locale::format(
                "results_why_took",
                &[("time", &fmt_ticks(st.segment, s.about.rate))],
            ),
        };
    }
    let delta = s.segment_delta(i).unwrap_or(0);
    if delta > 0 {
        match (worst, room()) {
            (true, Some((room, n))) => locale::format("results_why_lost_room", &[("n", &n), ("room", &room)]),
            (true, None) => locale::text("results_why_lost").to_owned(),
            _ => locale::text("results_why_slower").to_owned(),
        }
    } else if delta < 0 {
        let gained = locale::text("results_why_gained");
        if st.gold {
            format!("{gained} · {}", locale::text("results_why_gold"))
        } else {
            gained.to_owned()
        }
    } else {
        locale::text("results_why_even").to_owned()
    }
}

/// The paragraph under the decisive stage's name.
pub fn verdict_note(s: &Summary, i: usize, verdict: Verdict) -> String {
    let st = &s.stages[i];
    let mut note = match verdict {
        Verdict::Lost => locale::format(
            "results_lost_note",
            &[
                ("delta", &fmt_delta(s.segment_delta(i).unwrap_or(0), s.about.rate)),
                ("n", &st.deaths),
                ("total", &s.deaths),
            ],
        ),
        Verdict::Deaths => locale::format(
            "results_deadliest_note",
            &[
                ("n", &st.deaths),
                ("total", &s.deaths),
                ("time", &fmt_ticks(st.segment, s.about.rate)),
            ],
        ),
    };
    if let Some(h) = s.heat(i).filter(|h| h.room_deaths > 0) {
        note.push(' ');
        note.push_str(&locale::format(
            "results_most_in_room",
            &[("n", &h.room_deaths), ("room", &h.room)],
        ));
    }
    note
}

/// The block, filling its parent (one page height).
pub fn block(s: &Summary, size: super::Size) -> impl Bundle + use<> {
    let d = Dims::for_size(size);
    let s = s.clone();
    (
        Node {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            padding: UiRect {
                left: Val::Px(d.pad),
                right: Val::Px(d.pad),
                top: Val::Px(d.top),
                bottom: Val::Px(d.top * 0.6),
            },
            row_gap: Val::Px(40.0 * d.k),
            ..default()
        },
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            head(c, &s, &d);
            c.spawn(Node {
                flex_grow: 1.0,
                min_height: Val::Px(0.0),
                column_gap: Val::Px(d.gap),
                ..default()
            })
            .with_children(|c| {
                left(c, &s, &d);
                right(c, &s, &d);
            });
            foot(c, &s, &d);
        })),
    )
}

fn head(c: &mut ChildSpawner, s: &Summary, d: &Dims) {
    c.spawn(Node {
        align_items: AlignItems::Baseline,
        column_gap: Val::Px(24.0 * d.k),
        flex_wrap: FlexWrap::Wrap,
        ..default()
    })
    .with_children(|c| {
        c.spawn((
            text(
                locale::text("results_where_title"),
                Type::condensed(64.0 * d.k, 700).italic(),
                tokens::INK,
            ),
            TextLayout::no_wrap(),
        ));
        c.spawn((
            text(&subtitle(s), Type::barlow(18.0 * d.k, 400), tokens::SOFT),
            TextLayout::no_wrap(),
        ));
    });
}

fn left(c: &mut ChildSpawner, s: &Summary, d: &Dims) {
    let verdict = s.verdict();
    let k = d.k;
    c.spawn(Node {
        width: Val::Px(d.left),
        flex_shrink: 0.0,
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(34.0 * k),
        ..default()
    })
    .with_children(|c| {
        c.spawn(route_line(&route(s), d.left));
        c.spawn(Node {
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(8.0),
            ..default()
        })
        .with_children(|c| {
            c.spawn(text(locale::text("results_decided"), Type::LABEL, tokens::MUTED));
            for i in s.decided() {
                row(c, s, i, verdict, d);
            }
            let foot = if s.has_pb() {
                "results_decided_note"
            } else {
                "results_decided_deaths_note"
            };
            c.spawn((
                text(locale::text(foot), Type::barlow(14.0 * k, 400), tokens::MUTED),
                Node {
                    padding: UiRect::new(Val::Px(18.0 * k), Val::ZERO, Val::Px(6.0), Val::ZERO),
                    ..default()
                },
            ));
        });
    });
}

/// One of the three rows: name, why, the stage's own delta (or time) and its deaths.
fn row(c: &mut ChildSpawner, s: &Summary, i: usize, verdict: Option<(usize, Verdict)>, d: &Dims) {
    let k = d.k;
    let st = &s.stages[i];
    let worst = verdict.is_some_and(|(w, _)| w == i);
    let shape = Shape {
        shear: 0.0,
        radius: 10.0,
        ..Shape::fill(if worst {
            tokens::BEHIND.with_alpha(0.16)
        } else {
            tokens::white(0.04)
        })
    };
    let shape = if worst {
        shape.with_ring(2.0, tokens::BEHIND.with_alpha(0.7))
    } else {
        shape
    };
    let (value, color) = match s.segment_delta(i) {
        Some(delta) => (
            fmt_delta(delta, s.about.rate),
            if delta > 0 {
                tokens::BEHIND
            } else if st.gold {
                tokens::GOLD
            } else {
                tokens::AHEAD
            },
        ),
        None => (fmt_ticks(st.segment, s.about.rate), tokens::INK),
    };
    let deaths = locale::format(
        "results_death_count",
        &[
            ("n", &st.deaths),
            (
                "unit",
                &locale::text(if st.deaths == 1 {
                    "results_death_one"
                } else {
                    "results_death_other"
                }),
            ),
        ],
    );
    c.spawn((
        Node {
            height: Val::Px(64.0 * k),
            align_items: AlignItems::Center,
            column_gap: Val::Px(18.0 * k),
            padding: UiRect::horizontal(Val::Px(18.0 * k)),
            ..default()
        },
        shape,
    ))
    .with_children(|c| {
        let cell = |w: f32, grow: bool, right: bool| Node {
            width: if grow { Val::Auto } else { Val::Px(w * k) },
            flex_grow: if grow { 1.0 } else { 0.0 },
            flex_shrink: if grow { 1.0 } else { 0.0 },
            min_width: Val::Px(0.0),
            overflow: Overflow::clip_x(),
            justify_content: if right {
                JustifyContent::FlexEnd
            } else {
                JustifyContent::FlexStart
            },
            ..default()
        };
        c.spawn(cell(150.0, false, false)).with_child((
            text(&st.name, Type::barlow(19.0 * k, 700), tokens::INK),
            TextLayout::no_wrap(),
        ));
        c.spawn(cell(0.0, true, false)).with_child((
            text(&why(s, i, verdict), Type::barlow(15.0 * k, 400), tokens::SOFT),
            TextLayout::no_wrap(),
        ));
        c.spawn(cell(120.0, false, true)).with_child((
            text(&value, Type::barlow(20.0 * k, 700), color),
            TextLayout::no_wrap(),
        ));
        c.spawn(cell(110.0, false, true)).with_child((
            text(&deaths, Type::barlow(15.0 * k, 400), tokens::SOFT),
            TextLayout::no_wrap(),
        ));
    });
}

fn right(c: &mut ChildSpawner, s: &Summary, d: &Dims) {
    let k = d.k;
    let Some((i, verdict)) = s.verdict() else {
        return;
    };
    let name = s.stages[i].name.clone();
    c.spawn(Node {
        flex_grow: 1.0,
        flex_basis: Val::Px(0.0),
        min_width: Val::Px(0.0),
        // The artboard's 620 px: wider windows leave the room at the right, not in the buttons.
        max_width: Val::Px(620.0),
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(16.0 * k),
        ..default()
    })
    .with_children(|c| {
        let label = match verdict {
            Verdict::Lost => "results_lost_here",
            Verdict::Deaths => "results_deadliest_here",
        };
        c.spawn(text(locale::text(label), Type::LABEL, tokens::MUTED));
        c.spawn(text(&name, Type::barlow(40.0 * k, 700), tokens::INK));
        c.spawn(text(
            &verdict_note(s, i, verdict),
            Type::barlow(17.0 * k, 400),
            tokens::SOFT,
        ));
        c.spawn(Node {
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(10.0 * k),
            margin: UiRect::top(Val::Px(10.0 * k)),
            ..default()
        })
        .with_children(|c| {
            let practise = locale::format("results_practise", &[("stage", &name)]);
            c.spawn((
                button_with(
                    ButtonKind::Primary,
                    62.0 * k,
                    26.0 * k,
                    two_lines(
                        &practise,
                        locale::text("results_practise_sub"),
                        Some("P"),
                        k,
                        true,
                    ),
                ),
                Action::Practise(i),
            ));
            let watch_one = locale::format("results_watch_first", &[("stage", &name)]);
            // #484 (online boards) and #64 (leaderboard replay fetch) have not landed: a
            // signpost, off, that says when it comes (#2097).
            c.spawn((
                button_off(
                    ButtonKind::Secondary,
                    56.0 * k,
                    26.0 * k,
                    two_lines(
                        &watch_one,
                        locale::text("results_watch_first_sub"),
                        None,
                        k,
                        false,
                    ),
                ),
                bevy::picking::hover::Hovered::default(),
                crate::ui::tooltip::Tooltip("soon_online"),
            ));
            let watch_pb = locale::format("results_watch_pb", &[("stage", &name)]);
            // The PB's own time and deaths on the stage (m5 I2, #1576).
            let sub = s.pb_stage(i).map_or_else(String::new, |(time, deaths)| {
                let unit = locale::text(if deaths == 1 {
                    "results_death_one"
                } else {
                    "results_death_other"
                });
                let deaths = locale::format("results_death_count", &[("n", &deaths), ("unit", &unit)]);
                locale::format(
                    "results_watch_pb_sub",
                    &[("time", &fmt_ticks(time, s.about.rate)), ("deaths", &deaths)],
                )
            });
            if s.watch_pb(i).is_some() {
                c.spawn((
                    button_with(
                        ButtonKind::Secondary,
                        56.0 * k,
                        26.0 * k,
                        two_lines(&watch_pb, &sub, None, k, false),
                    ),
                    Action::WatchPb(i),
                ));
            } else {
                c.spawn(button_off(
                    ButtonKind::Secondary,
                    56.0 * k,
                    26.0 * k,
                    two_lines(&watch_pb, &sub, None, k, false),
                ));
            }
        });
        if let Some(sob) = s.sum_of_best {
            c.spawn(text(
                &locale::format("results_gold_sum", &[("time", &fmt_ticks(sob, s.about.rate))]),
                Type::barlow(14.0 * k, 400),
                tokens::MUTED,
            ));
        }
    });
}

/// A tall button's content: its title over a line under it, and a key at the right.
fn two_lines(title: &str, sub: &str, key: Option<&str>, k: f32, primary: bool) -> impl Bundle + use<> {
    let (title, sub, key) = (title.to_owned(), sub.to_owned(), key.map(str::to_owned));
    let sub_ink = if primary {
        Color::srgb_u8(0xff, 0xe1, 0xe5)
    } else {
        tokens::MUTED
    };
    (
        Node {
            flex_grow: 1.0,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::SpaceBetween,
            column_gap: Val::Px(16.0 * k),
            ..default()
        },
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn(Node {
                flex_direction: FlexDirection::Column,
                ..default()
            })
            .with_children(|c| {
                c.spawn((
                    text(
                        &title,
                        Type::barlow((if primary { 19.0 } else { 17.0 }) * k, 700),
                        tokens::INK,
                    ),
                    TextLayout::no_wrap(),
                ));
                c.spawn((
                    text(&sub, Type::barlow(13.0 * k, 400), sub_ink),
                    TextLayout::no_wrap(),
                ));
            });
            if let Some(key) = key {
                c.spawn((
                    Node {
                        min_width: Val::Px(28.0 * k),
                        height: Val::Px(28.0 * k),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                    Shape {
                        shear: 0.0,
                        radius: 6.0,
                        ..Shape::fill(tokens::white(0.22))
                    },
                    children![text(&key, Type::barlow(13.0 * k, 700), tokens::INK)],
                ));
            }
        })),
    )
}

/// The bottom row: back up to the results, and the keys.
fn foot(c: &mut ChildSpawner, s: &Summary, d: &Dims) {
    let practise = s
        .verdict()
        .map(|(i, _)| locale::format("results_practise", &[("stage", &s.stages[i].name)]));
    let up = locale::text("results_up");
    let retry = locale::text("results_hold_retry");
    let back = locale::text("results_back");
    let retry_key = crate::ui::hints::key_of(super::RETRY_KEY);
    let mut items: Vec<(&str, &str)> = vec![(hints::UP, up), (retry_key.as_str(), retry)];
    if let Some(p) = &practise {
        items.push(("P", p));
    }
    items.push((hints::ESC, back));
    c.spawn(Node {
        align_items: AlignItems::Center,
        column_gap: Val::Px(24.0),
        flex_shrink: 0.0,
        ..default()
    })
    .with_children(|c| {
        let h = 48.0 * d.k.max(0.8);
        c.spawn((
            button_with(
                ButtonKind::Secondary,
                h,
                22.0,
                (
                    text(
                        &format!("↑  {up}"),
                        Type::barlow(17.0 * d.k.max(0.8), 600),
                        tokens::INK,
                    ),
                    TextLayout::no_wrap(),
                ),
            ),
            Action::Above,
        ));
        c.spawn(Node {
            flex_grow: 1.0,
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_child(hints(&items));
    });
}
