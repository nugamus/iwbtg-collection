//! The ghost card in the left HUD column (m5 I1, #64): the ghost's label and time, the signed
//! gap at the last room both runs entered, and the last five room changes.
//!
//! The card is its own HUD element, not part of the leaderboard: it shows whatever
//! `[hud.show] leaderboard` is. Full and Compact draw it; Small hides it. [`build`] runs once per
//! shape (a room change bumps `GhostState::revision`); [`show`] rewrites the gap and the
//! who-entered-first line every tick without rebuilding the panel.

use bevy::prelude::*;
use bevy::ui::UiTransform;

use crate::ghost::{Gap, GhostState};
use crate::hud::layout::Density;
use crate::hud::leaderboard::fmt_delta;
use crate::locale;
use crate::stats::fmt_ticks;
use crate::ui::fonts::Type;
use crate::ui::motion::{Ease, OffsetX, Tween};
use crate::ui::tokens;
use crate::ui::widgets::text;

/// The two lines [`show`] rewrites: the signed gap and who entered the last room first.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    Gap,
    First,
}

/// The card `width` UI px wide for `ghost`.
pub(crate) fn build(width: f32, density: Density, ghost: &GhostState) -> impl Bundle + use<> {
    let label = ghost.label.clone();
    let badge = ghost.badge.clone();
    let detail = format!(
        "{} · {}",
        fmt_ticks(ghost.time, ghost.rate),
        crate::hud::leaderboard::date_short(ghost.finished_at)
    );
    let gap = ghost.gap;
    let gap_room = ghost.gap_room.clone();
    let rate = ghost.rate;
    let marks = ghost.marks.clone();
    let gap_size = match density {
        Density::Full => 34.0,
        _ => 28.0,
    };
    (
        Node {
            width: Val::Px(width),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(12.0),
            ..default()
        },
        UiTransform::default(),
        // `I1_PbGhost.dc.html`: a 400 ms OutQuint slide-in.
        // shortcut: a room change rebuilds the card (so it slides again) but the gap line does
        // not flash for 300 ms; upgrade when the flash is checked against the mockup.
        Tween::<OffsetX>::new(-12.0, 0.0, 0.4, Ease::OutQuint),
        Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
            c.spawn(text(locale::text("ghost_card_title"), Type::LABEL, tokens::MUTED));
            c.spawn(Node {
                align_items: AlignItems::Center,
                column_gap: Val::Px(10.0),
                ..default()
            })
            .with_children(|c| {
                c.spawn((
                    Node {
                        width: Val::Px(36.0),
                        height: Val::Px(36.0),
                        flex_shrink: 0.0,
                        border_radius: BorderRadius::all(Val::Px(9.0)),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                    BackgroundColor(tokens::CHIP),
                    children![text(&badge, Type::condensed(17.0, 700), tokens::INK)],
                ));
                c.spawn(Node {
                    flex_direction: FlexDirection::Column,
                    ..default()
                })
                .with_children(|c| {
                    c.spawn(text(&label, Type::barlow(16.0, 700), tokens::INK));
                    c.spawn(text(&detail, Type::barlow(13.0, 500), tokens::MUTED));
                });
            });
            c.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: Val::Px(2.0),
                    ..default()
                },
                children![
                    text(
                        locale::text("ghost_card_at_room_change"),
                        Type::barlow(13.0, 500),
                        tokens::SOFT
                    ),
                    (
                        text(
                            &gap.map_or_else(String::new, |g| fmt_delta(g.ticks, rate)),
                            Type::barlow(gap_size, 600),
                            gap_color(gap)
                        ),
                        Field::Gap
                    ),
                    (
                        text(
                            &first_line(gap, &gap_room, &label),
                            Type::barlow(13.0, 500),
                            tokens::MUTED
                        ),
                        Field::First
                    ),
                ],
            ));
            c.spawn(Node {
                column_gap: Val::Px(6.0),
                ..default()
            })
            .with_children(|c| {
                for mark in &marks {
                    let ink = match mark {
                        -1 => tokens::AHEAD,
                        1 => tokens::BEHIND,
                        _ => tokens::SOFT,
                    };
                    c.spawn((
                        Node {
                            flex_grow: 1.0,
                            height: Val::Px(22.0),
                            border_radius: BorderRadius::all(Val::Px(6.0)),
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                        BackgroundColor(tokens::CHIP),
                        children![text(mark_text(*mark), Type::barlow(14.0, 700), ink)],
                    ));
                }
            });
            c.spawn(text(
                locale::text("ghost_card_last_five"),
                Type::barlow(12.0, 500),
                tokens::MUTED,
            ));
        })),
    )
}

/// Rewrites the two changing lines; the rest of the card is fixed until its shape changes.
pub(crate) fn show(
    ghost: Option<Res<GhostState>>,
    mut fields: Query<(&Field, &mut Text, Option<&mut TextColor>)>,
) {
    let Some(ghost) = ghost else { return };
    if !ghost.is_changed() {
        return;
    }
    for (field, mut line, color) in &mut fields {
        let (want, ink) = match field {
            Field::Gap => (
                ghost
                    .gap
                    .map_or_else(String::new, |g| fmt_delta(g.ticks, ghost.rate)),
                gap_color(ghost.gap),
            ),
            Field::First => (
                first_line(ghost.gap, &ghost.gap_room, &ghost.label),
                tokens::MUTED,
            ),
        };
        if line.0 != want {
            line.0 = want;
        }
        if let Some(mut color) = color
            && color.0 != ink
        {
            color.0 = ink;
        }
    }
}

/// The line under the gap: who entered the room first.
fn first_line(gap: Option<Gap>, room: &str, label: &str) -> String {
    match gap {
        Some(gap) if gap.ticks <= 0 => locale::format("ghost_card_you_first", &[("room", &room)]),
        Some(_) => locale::format("ghost_card_they_first", &[("name", &label), ("room", &room)]),
        None => String::new(),
    }
}

/// Green when you are ahead (the gap is negative), red when behind, soft on a tie.
fn gap_color(gap: Option<Gap>) -> Color {
    match gap {
        Some(Gap { ticks, .. }) if ticks < 0 => tokens::AHEAD,
        Some(Gap { ticks, .. }) if ticks > 0 => tokens::BEHIND,
        _ => tokens::SOFT,
    }
}

fn mark_text(mark: i8) -> &'static str {
    match mark {
        -1 => "−",
        1 => "+",
        _ => "=",
    }
}
