//! The route line (m5 `Route.dc.html`, E7; #1656): a game's sections laid end to end on one line
//! of fixed width, each as long as its share of a typical clear. Up to [`MAX_BLOCKS`] sections
//! each get a sheared block and a label; past that they become thin ticks on one bar and only
//! landmarks (chapters, bosses) get a label and a pip, so 48 sections still read at a glance.
//! Three readings of the same line: [`Reading::Progress`] (Classic: how far you got),
//! [`Reading::Splits`] (Time Attack: ahead or behind, signed) and [`Reading::Deaths`] (where they
//! went, as heat).
//!
//! [`layout`] is the pure part: where every block, tick, pip and label goes for a width; the
//! tests pin it. [`route_line`] spawns it.

use bevy::prelude::*;

use crate::ui::fonts::Type;
use crate::ui::shape::Shape;
use crate::ui::tokens;
use crate::ui::widgets::text;

/// The most sections drawn as blocks; past this they are ticks.
pub const MAX_BLOCKS: usize = 12;
/// The line's inset from the widget's sides (the shear's overhang).
const INSET: f32 = 6.0;
/// The gap between blocks.
const GAP: f32 = 8.0;
/// The head row (label and summary) and the line's heights.
const HEAD_H: f32 = 26.0;
const BLOCK_H: f32 = 22.0;
const THIN_H: f32 = 12.0;
/// Room under the line for a label and its number.
const LABELS_H: f32 = 44.0;
/// A label's box: wide enough for any section name, centred or right-aligned on its point.
const LABEL_W: f32 = 160.0;

/// What the line reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    Progress,
    Splits,
    Deaths,
}

/// One section of the route.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub name: String,
    /// Its share of a typical clear (any unit; only the ratios count).
    pub weight: f32,
    /// A chapter or boss: ringed as a block, named and pipped on a thin line.
    pub landmark: bool,
    /// Splits: this section's split minus the PB's, in seconds (negative: ahead).
    pub delta: Option<f32>,
    /// Deaths: the deaths in it.
    pub deaths: u32,
}

/// The line to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub reading: Reading,
    pub sections: Vec<Section>,
    /// Sections done (before the current one).
    pub reached: usize,
    /// The finished game: every section done, none current.
    pub finished: bool,
    /// The section after the reached ones is being played (lit, `now`); off for a game not
    /// started yet.
    pub current: bool,
    /// The mode's accent (Time Attack red, Classic violet).
    pub accent: Color,
    /// The head row: the label (`SPLITS AGAINST YOUR PB`) and the summary on the right.
    pub label: String,
    pub summary: String,
}

/// One drawn section: a block, or a run of the thin bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Seg {
    pub x: f32,
    pub w: f32,
    pub color: Color,
    pub ring: bool,
    pub now: bool,
}

/// One label under the line: the name, its number (a delta, `now`, deaths) and colours.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    /// The point it hangs from: the block's middle, or a thin section's right end.
    pub x: f32,
    pub centred: bool,
    pub name: String,
    pub bright: bool,
    pub size: f32,
    pub note: String,
    pub note_color: Color,
}

/// Where everything goes for a width.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub blocks: bool,
    pub segs: Vec<Seg>,
    pub labels: Vec<Label>,
    /// Landmark pips (x, done) and the current-section marker's x on a thin line.
    pub pips: Vec<(f32, bool)>,
    pub here: Option<f32>,
    /// Ticks between thin sections (x).
    pub ticks: Vec<f32>,
    pub height: f32,
}

fn signed(v: f32) -> String {
    format!("{}{:.1}", if v < 0.0 { "−" } else { "+" }, v.abs())
}

/// The line for a widget `width` wide. With neither label nor summary the head row is left
/// out (a screen that titles the line itself, the shelf's Your progress).
pub fn layout(route: &Route, width: f32) -> Drawing {
    let s = &route.sections;
    let n = s.len();
    let blocks = n <= MAX_BLOCKS;
    let inner = (width - 2.0 * INSET).max(1.0);
    let gap = if blocks { GAP } else { 0.0 };
    let usable = (inner - gap * n.saturating_sub(1) as f32).max(1.0);
    let total: f32 = s.iter().map(|x| x.weight.max(0.0)).sum::<f32>().max(f32::EPSILON);
    let most = s.iter().map(|x| x.deaths).max().unwrap_or(0).max(1);
    let current = (route.current && !route.finished && route.reached < n).then_some(route.reached);
    let mut x = 0.0;
    let (mut segs, mut labels, mut pips, mut ticks) = (vec![], vec![], vec![], vec![]);
    let mut here = None;
    for (i, sec) in s.iter().enumerate() {
        let w = usable * sec.weight.max(0.0) / total;
        let done = i < route.reached || route.finished;
        let now = current == Some(i);
        let color = match route.reading {
            Reading::Deaths => route
                .accent
                .with_alpha(0.12 + 0.88 * sec.deaths as f32 / most as f32),
            Reading::Splits if done => match sec.delta {
                Some(d) if d < 0.0 => tokens::AHEAD.with_alpha(0.55),
                Some(d) if d > 0.0 => tokens::BEHIND.with_alpha(0.55),
                _ => tokens::white(0.3),
            },
            Reading::Splits if now => tokens::white(0.9),
            Reading::Progress if done && sec.landmark => route.accent,
            Reading::Progress if done => route.accent.with_alpha(0.45),
            Reading::Progress if now => route.accent,
            _ => tokens::white(0.08),
        };
        segs.push(Seg {
            x,
            w: if blocks { w.max(4.0) } else { w.max(1.0) },
            color,
            ring: sec.landmark && blocks,
            now: now && route.reading != Reading::Deaths,
        });
        if !blocks && i > 0 && !s[i - 1].landmark {
            ticks.push(x);
        }
        if blocks || sec.landmark {
            let (note, note_color) = match route.reading {
                Reading::Splits if done => match sec.delta {
                    Some(d) if d != 0.0 => (signed(d), if d < 0.0 { tokens::AHEAD } else { tokens::BEHIND }),
                    _ => (String::new(), tokens::MUTED),
                },
                Reading::Splits if now => (crate::locale::text("route_now").to_owned(), tokens::INK),
                Reading::Deaths => (
                    crate::card::grouped(u64::from(sec.deaths)),
                    if sec.deaths == most {
                        tokens::INK
                    } else {
                        tokens::MUTED
                    },
                ),
                Reading::Progress if now && !blocks => {
                    (crate::locale::text("route_you_are_here").to_owned(), tokens::INK)
                }
                _ => (String::new(), tokens::MUTED),
            };
            labels.push(Label {
                x: INSET + if blocks { x + w / 2.0 } else { x + w },
                centred: blocks,
                name: sec.name.clone(),
                bright: done || now,
                size: if blocks { 16.0 } else { 14.0 },
                note,
                note_color,
            });
        }
        if !blocks && sec.landmark {
            pips.push((x + w, i < route.reached || route.finished));
        }
        if !blocks && now && route.reading != Reading::Deaths {
            here = Some(x + w / 2.0);
        }
        x += w + gap;
    }
    let line_h = if blocks { BLOCK_H } else { THIN_H };
    let top = if blocks { 6.0 } else { 18.0 };
    let head = if route.label.is_empty() && route.summary.is_empty() {
        0.0
    } else {
        HEAD_H
    };
    Drawing {
        blocks,
        segs,
        labels,
        pips,
        here,
        ticks,
        height: head + top + line_h + LABELS_H,
    }
}

/// The route line, `width` wide. A route with no sections draws only its head row.
pub fn route_line(route: &Route, width: f32) -> impl Bundle + use<> {
    let d = layout(route, width);
    let blocks = d.blocks;
    let line_h = if blocks { BLOCK_H } else { THIN_H };
    let headless = route.label.is_empty() && route.summary.is_empty();
    let head_h = if headless { 0.0 } else { HEAD_H };
    let line_top = head_h + if blocks { 6.0 } else { 18.0 };
    let label_top = line_top + line_h + 6.0;
    let label = route.label.clone();
    let summary = route.summary.clone();
    let accent = route.accent;
    let reading = route.reading;
    let empty = route.sections.is_empty();
    (
        Node {
            width: Val::Px(width),
            height: Val::Px(if empty { head_h } else { d.height }),
            flex_shrink: 0.0,
            ..default()
        },
        Children::spawn(bevy::ecs::spawn::SpawnWith(move |c: &mut ChildSpawner| {
            if !headless {
                c.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(0.0),
                        right: Val::Px(0.0),
                        top: Val::Px(0.0),
                        justify_content: JustifyContent::SpaceBetween,
                        align_items: AlignItems::Baseline,
                        column_gap: Val::Px(16.0),
                        ..default()
                    },
                    children![
                        text(&label, Type::LABEL, tokens::MUTED),
                        text(&summary, Type::barlow(14.0, 400), tokens::SOFT),
                    ],
                ));
            }
            if empty {
                return;
            }
            c.spawn(Node {
                position_type: PositionType::Absolute,
                left: Val::Px(INSET),
                right: Val::Px(INSET),
                top: Val::Px(line_top),
                height: Val::Px(line_h),
                ..default()
            })
            .with_children(|line| {
                if !blocks {
                    line.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(0.0),
                            right: Val::Px(0.0),
                            height: Val::Px(line_h),
                            ..default()
                        },
                        Shape {
                            radius: 5.0,
                            ..Shape::fill(tokens::white(0.08))
                        },
                    ));
                }
                for seg in &d.segs {
                    let mut node = Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(seg.x),
                        width: Val::Px(seg.w),
                        height: Val::Px(line_h),
                        ..default()
                    };
                    if blocks {
                        let mut shape = Shape {
                            radius: 6.0,
                            ..Shape::fill(seg.color)
                        };
                        if seg.ring {
                            shape = shape.with_ring(2.0, tokens::white(0.55));
                        }
                        line.spawn((node, shape));
                    } else {
                        node.top = Val::Px(0.0);
                        line.spawn((node, BackgroundColor(seg.color)));
                    }
                }
                for &x in &d.ticks {
                    line.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(x),
                            top: Val::Px(-3.0),
                            width: Val::Px(1.0),
                            height: Val::Px(16.0),
                            ..default()
                        },
                        BackgroundColor(tokens::GROUND.with_alpha(0.85)),
                    ));
                }
                let pip = |line: &mut ChildSpawner, x: f32, y: f32, color: Color| {
                    line.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(x - 5.0),
                            top: Val::Px(y),
                            width: Val::Px(10.0),
                            height: Val::Px(10.0),
                            border_radius: BorderRadius::all(Val::Px(3.0)),
                            border: UiRect::all(Val::Px(2.0)),
                            ..default()
                        },
                        BackgroundColor(color),
                        BorderColor::all(tokens::GROUND),
                    ));
                };
                for &(x, done) in &d.pips {
                    pip(
                        line,
                        x,
                        -1.0,
                        if done { tokens::INK } else { tokens::white(0.35) },
                    );
                }
                if let Some(x) = d.here {
                    pip(
                        line,
                        x,
                        -14.0,
                        if reading == Reading::Splits {
                            tokens::INK
                        } else {
                            accent
                        },
                    );
                }
            });
            for l in &d.labels {
                c.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(if l.centred {
                            l.x - LABEL_W / 2.0
                        } else {
                            l.x - LABEL_W
                        }),
                        top: Val::Px(label_top),
                        width: Val::Px(LABEL_W),
                        flex_direction: FlexDirection::Column,
                        align_items: if l.centred {
                            AlignItems::Center
                        } else {
                            AlignItems::FlexEnd
                        },
                        row_gap: Val::Px(1.0),
                        ..default()
                    },
                    children![
                        (
                            text(
                                &l.name,
                                Type::condensed(l.size, 700),
                                if l.bright { tokens::INK } else { tokens::MUTED }
                            ),
                            TextLayout::no_wrap(),
                        ),
                        text(&l.note, Type::barlow(12.0, 600), l.note_color),
                    ],
                ));
            }
        })),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(n: usize, reading: Reading, reached: usize) -> Route {
        Route {
            reading,
            sections: (0..n)
                .map(|i| Section {
                    name: (i + 1).to_string(),
                    weight: 1.0,
                    landmark: i % 8 == 7,
                    delta: Some(if i % 2 == 0 { -1.5 } else { 2.0 }),
                    deaths: i as u32 * 10,
                })
                .collect(),
            reached,
            finished: false,
            current: true,
            accent: tokens::ACCENT,
            label: String::new(),
            summary: String::new(),
        }
    }

    /// Up to twelve sections are blocks that fill the width, each labelled; past that a thin bar
    /// with ticks, and only landmarks are named.
    #[test]
    fn blocks_up_to_twelve_then_ticks() {
        let d = layout(&route(7, Reading::Progress, 3), 640.0);
        assert!(d.blocks);
        assert_eq!(d.segs.len(), 7);
        assert_eq!(d.labels.len(), 7);
        let end = d.segs.last().map(|s| s.x + s.w).unwrap();
        assert!(
            (end - (640.0 - 2.0 * INSET)).abs() < 0.5,
            "they fill the line: {end}"
        );
        let d = layout(&route(48, Reading::Progress, 27), 640.0);
        assert!(!d.blocks);
        assert_eq!(d.labels.len(), 6, "only the six landmarks are named");
        assert_eq!(d.pips.len(), 6);
        assert!(d.here.is_some(), "the current section is marked");
        assert_eq!(
            d.ticks.len(),
            47 - 5,
            "no tick after a landmark: its pip marks it"
        );
    }

    /// Splits colour done sections green ahead and red behind with a signed delta; the current
    /// one is white and says `now`; the rest wait.
    #[test]
    fn splits_read_ahead_and_behind() {
        let d = layout(&route(7, Reading::Splits, 2), 640.0);
        assert_eq!(d.segs[0].color, tokens::AHEAD.with_alpha(0.55));
        assert_eq!(d.labels[0].note, "−1.5");
        assert_eq!(d.segs[1].color, tokens::BEHIND.with_alpha(0.55));
        assert_eq!(d.labels[1].note, "+2.0");
        assert_eq!(d.segs[2].color, tokens::white(0.9));
        assert!(d.segs[2].now);
        assert_eq!(d.segs[3].color, tokens::white(0.08));
        assert_eq!(d.labels[3].note, "");
    }

    /// Weights set the lengths: a section twice as heavy is twice as long.
    #[test]
    fn weights_set_the_lengths() {
        let mut r = route(2, Reading::Deaths, 0);
        r.sections[1].weight = 2.0;
        let d = layout(&r, 2.0 * INSET + GAP + 300.0);
        assert!(
            (d.segs[0].w - 100.0).abs() < 0.01 && (d.segs[1].w - 200.0).abs() < 0.01,
            "{:?}",
            d.segs
        );
        assert_eq!(d.labels[1].note, "10", "deaths read as numbers");
    }
}
