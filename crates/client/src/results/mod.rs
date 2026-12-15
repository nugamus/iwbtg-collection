//! The results screen (#41; docs/decisions/0006-product.md, Results screen; docs/ARCHITECTURE.md):
//! one page after a cleared run, from the artboards `Results169`, `Results169Slower`, `Results43`
//! and `Results43Slower` (docs/design/mockups/m4).
//!
//! A clear that goes on a stats board (`stats.rs`: a run started as a new game) opens it: the
//! time, its local placement and what the run changed, the frozen leaderboard (`hud/leaderboard`),
//! the player card (`card/`), the splits against the PB and the deaths per stage. It is the run
//! screen `RunScreen::Results` (shell, #839): the sim does not tick, and `OnEnter` hides the game
//! and the HUD and gives the backdrop the results dim (`OnExit` undoes it and drops the page).
//! Back (or Escape) closes the run: back to game select, or out of the client with
//! `--exit-after-run`. A finished game is never resumed. Retry
//! (click, or hold R) starts a new run as the quick-retry key does; Save replay copies the run's
//! replay to `exports/` in the data area.
//! Watch replay opens the run's replay in the viewer (`viewer.rs`, #42), Upload replay for M7.
//!
//! Under the deaths per stage, the death timeline (each death a tick along the run), the pace
//! against the PB (cumulative delta over the run, 0 = the PB) and, when the `[results] heatmap`
//! setting is on, where you died in the stage hovered or clicked in the splits (`room.rs` draws
//! the room; #654). The row whose stage it shows is lit and the clicked
//! row carries the accent's mark (#705).
//!
//! [`Summary`] is everything the page shows, built from the stats book ([`Summary::new`]) or from
//! the artboards' sample ([`sample`], the `results.*` scenes); `page.rs` draws it.

mod page;
mod room;
pub mod sample;
mod time;

use std::collections::BTreeMap;

use bevy::camera::visibility::RenderLayers;
use bevy::input::mouse::MouseWheel;
use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::Pressed;
use bevy::ui_widgets::Activate;
use bevy::window::PrimaryWindow;
use iwbtg_format::manifest::Manifest;
use iwbtg_sim::replay::Replay;
use iwbtg_sim::stripped::PlayMode;

use crate::art::{ArtFiles, ArtImages};
use crate::card::{self, Card, RunChange};
use crate::hud::Suspended;
use crate::hud::leaderboard::{self, Entry};
use crate::locale;
use crate::shell::{self, InRun, RUN_ONLY, RunScreen};
use crate::stats::{Board, Cleared, Recorded, Run, Stats, fmt_ticks};
use crate::storage::Store;
use crate::ui::backdrop::{Backdrop, dim};
use crate::ui::filter::{self, FilterMaterial};
use crate::ui::motion::{Ease, TopPercent, Tween};
use crate::ui::tokens;
use crate::view::{Game, GameCamera, Textures};

pub use page::Size;

/// How long R is held to retry, in seconds.
pub const HOLD_TO_RETRY: f32 = 0.5;
/// The key held to retry.
pub const RETRY_KEY: KeyCode = KeyCode::KeyR;

/// The artboards' two states (`results.*` scenes' state).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scenario {
    /// `Results169`, `Results43`: a new PB.
    Pb,
    /// `Results169Slower`, `Results43Slower`: slower than the PB.
    Slower,
    /// A ranked run that reached `end` with required content missing (#1938): not a clear.
    NotClear,
}

/// The results' command-line flags (main.rs flattens each module's group, #530).
#[derive(clap::Args, Debug, Clone, Copy, Default)]
pub struct ResultsArgs {
    /// The `results.*` scenes: open the results at once with the artboards' sample run.
    #[arg(skip)]
    pub results_preview: Option<Scenario>,
    /// Show where you died in a stage on the results page (true or false; saved in the settings).
    #[arg(long, value_name = "BOOL")]
    pub results_heatmap: Option<bool>,
}

/// The results screen's place in the module list (main.rs): its flags and plugin.
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = ResultsArgs;

    fn add(app: &mut bevy::prelude::App, args: ResultsArgs, _startup: &crate::registration::Startup) {
        app.add_plugins(ResultsPlugin(args));
    }
}

/// One death of the run: its time, the segment it counted in and, when known, the room (package
/// room id) and the kid's position there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Death {
    pub ticks: u64,
    pub segment: usize,
    pub spot: Option<(String, i32, i32)>,
}

/// The timeline gathers deaths into this many slots along the run, so a run with thousands of
/// deaths still draws at most this many ticks.
pub const TIMELINE_SLOTS: usize = 480;

/// One tick of the death timeline: where along the run (0 to 1) and its height as a share of the
/// line's (one death 0.3, the busiest slot 0.8: the artboard's 12 to 32 of 40).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tick {
    pub at: f32,
    pub height: f32,
}

/// The heatmap's cells, in room pixels: deaths in one cell make one dot.
pub const HEAT_CELL: i32 = 32;
/// The most dots drawn (the busiest cells).
pub const HEAT_DOTS: usize = 48;

/// Where you died in one stage: its busiest room and the dots in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Heat {
    pub stage: usize,
    /// Package room id.
    pub room: String,
    /// Deaths in `room` with a known spot.
    pub room_deaths: u32,
    /// Quietest first, so the busiest draw on top.
    pub dots: Vec<Dot>,
}

/// One dot of the heatmap: the mean position of a cell's deaths (room pixels) and its weight (0
/// to 1, the busiest cell 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dot {
    pub x: f32,
    pub y: f32,
    pub weight: f32,
}

/// One segment of the run (a row of the splits table, a bar of the deaths chart).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stage {
    pub name: String,
    /// The segment's own length and the run's time at its end, in ticks.
    pub segment: u64,
    pub split: u64,
    /// This split minus the PB's (negative: ahead); `None` without a PB to compare with.
    pub delta: Option<i64>,
    /// The best this segment has ever been.
    pub gold: bool,
    pub deaths: u32,
}

/// One point of the pace graph: how far through the run (0 at the start, 1 at the finish) and the
/// cumulative delta against the PB there, in ticks (negative: ahead).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PacePoint {
    pub at: f32,
    pub delta: i64,
}

/// The run's pace against the PB over its length, for the performance graph: a point at the start
/// and one at each stage's split, and the stage boundaries drawn between them.
#[derive(Clone, Debug, PartialEq)]
pub struct Pace {
    pub points: Vec<PacePoint>,
    /// Stage boundaries as a share of the run, without the start and the finish.
    pub bounds: Vec<f32>,
}

/// What the header says and how the run counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct About {
    /// The game's title and the line beside it (map, mode, mods).
    pub title: String,
    pub subtitle: String,
    pub rate: u32,
    /// Ranked: not Play original, no mod that keeps it off the boards.
    pub ranked: bool,
}

/// Everything the results page shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub about: About,
    /// When the run finished, seconds since 1970 (UTC).
    pub finished_at: u64,
    pub ticks: u64,
    pub deaths: u32,
    /// The PB before this run; `None` on a first clear.
    pub pb_before: Option<u64>,
    pub is_pb: bool,
    /// This run's place among your runs on the board, from 1, and how many runs that is.
    pub place: usize,
    pub runs: usize,
    pub stages: Vec<Stage>,
    pub sum_of_best: Option<u64>,
    /// The other runs on the board, for the frozen leaderboard.
    pub others: Vec<Entry>,
    pub card: Card,
    /// The run's replay in the data area.
    pub replay: Option<String>,
    /// Each death in order (empty for a run without a death log).
    pub death_log: Vec<Death>,
    /// The board's PB, for Watch your PB (m5 I2, #1576).
    pub pb: Option<PbWatch>,
    /// Required content the run skipped; empty for a clear (#1938).
    pub missing: Vec<String>,
}

/// The board's PB, for the Watch your PB button (m5 I2, #1576): the PB's time and deaths for
/// the button's second line, and the replay's tick for each stage's start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PbWatch {
    /// The PB run's replay in the data area; `None` from before replays were kept (#476).
    pub replay: Option<String>,
    /// Each segment's own time on the PB.
    pub segments: Vec<u64>,
    /// Each segment's deaths on the PB.
    pub deaths: Vec<u32>,
    /// Where each segment starts in the replay (stage 0 at tick 0, stage `i` at split `i−1`);
    /// `None` when the PB's replay is not stored or does not decode, so the button stays faded.
    pub starts: Option<Vec<Option<u64>>>,
}

impl Summary {
    /// `run`, which `board.add` recorded as `rec` (the board already holds it). `pb_splits` is
    /// the stored PB replay's `(stage index, tick)` splits, `None` when it cannot be read.
    pub fn new(
        about: About,
        run: &Run,
        rec: &Recorded,
        board: &Board,
        card: Card,
        pb_splits: Option<&[(u16, u64)]>,
    ) -> Summary {
        let mut others = board.runs.clone();
        match rec.place {
            Some(p) if p <= others.len() => {
                others.remove(p - 1);
            }
            _ => {}
        }
        let others = leaderboard::from_runs(&others, run.splits.len());
        let place = leaderboard::place(&others, run.ticks);
        let pb = &rec.pb_splits_before;
        let n = run.splits.len();
        let stages = run
            .segments()
            .into_iter()
            .enumerate()
            .map(|(i, segment)| Stage {
                name: stage_name(i, n),
                segment,
                split: run.splits[i],
                delta: (pb.len() == n).then(|| run.splits[i] as i64 - pb[i] as i64),
                gold: rec.gold.get(i).copied().unwrap_or(false),
                deaths: run.segment_deaths.get(i).copied().unwrap_or(0),
            })
            .collect();
        let pb_watch = board.pb().map(|p| PbWatch {
            replay: p.replay.clone(),
            segments: p.segments(),
            deaths: p.segment_deaths.clone(),
            starts: pb_splits.map(|splits| {
                (0..p.splits.len())
                    .map(|i| match i {
                        0 => Some(0),
                        _ => splits.iter().find(|s| usize::from(s.0) == i - 1).map(|s| s.1),
                    })
                    .collect()
            }),
        });
        Summary {
            about,
            finished_at: run.finished_at,
            ticks: run.ticks,
            deaths: run.deaths,
            pb_before: rec.pb_before,
            is_pb: rec.is_pb,
            place,
            runs: others.len() + 1,
            stages,
            sum_of_best: rec.sum_of_best,
            others,
            card,
            replay: run.replay.clone(),
            death_log: run
                .death_marks()
                .into_iter()
                .map(|d| Death {
                    ticks: d.ticks,
                    segment: d.segment,
                    spot: d.spot.map(|(room, x, y)| (room.to_owned(), x, y)),
                })
                .collect(),
            pb: pb_watch,
            missing: Vec::new(),
        }
    }

    /// A ranked run that reached `end` with required content missing: not a clear, so it shows
    /// what it skipped instead of a time and was not recorded on `board` (#1938).
    pub fn failed(about: About, run: &Run, board: &Board, card: Card, missing: Vec<String>) -> Summary {
        // Nothing was added to the board: no PB, no gold and no placement. The PB is the one
        // that stands, for the splits and Watch your PB.
        let rec = Recorded {
            pb_before: board.pb().map(|r| r.ticks),
            pb_splits_before: Vec::new(),
            is_pb: false,
            gold: vec![false; run.splits.len()],
            place: None,
            sum_of_best_before: board.sum_of_best(),
            sum_of_best: None,
        };
        let mut summary = Summary::new(about, run, &rec, board, card, None);
        summary.missing = missing;
        summary
    }

    /// Whether the run reached `end` with everything it required: false is "not a clear".
    pub fn is_clear(&self) -> bool {
        self.missing.is_empty()
    }

    /// The PB's own time and deaths for stage `i`, the Watch your PB button's second line.
    pub fn pb_stage(&self, i: usize) -> Option<(u64, u32)> {
        let pb = self.pb.as_ref()?;
        Some((*pb.segments.get(i)?, pb.deaths.get(i).copied().unwrap_or(0)))
    }

    /// The PB's replay and the tick stage `i` starts at; `None` leaves Watch your PB faded.
    pub fn watch_pb(&self, i: usize) -> Option<(&str, u64)> {
        let pb = self.pb.as_ref()?;
        Some((pb.replay.as_deref()?, (*pb.starts.as_ref()?.get(i)?)?))
    }

    /// The death timeline: a tick per slot of the run that has deaths (taller where more died),
    /// and the stage boundaries, each as a share of the run (0 to 1).
    pub fn timeline(&self) -> (Vec<Tick>, Vec<f32>) {
        let total = self.ticks.max(1) as f64;
        let share = |t: u64| (t as f64 / total).clamp(0.0, 1.0);
        let mut slots = vec![0u32; TIMELINE_SLOTS];
        for d in &self.death_log {
            let i = (share(d.ticks) * TIMELINE_SLOTS as f64) as usize;
            slots[i.min(TIMELINE_SLOTS - 1)] += 1;
        }
        let most = slots.iter().copied().max().unwrap_or(0);
        let ticks = slots
            .iter()
            .enumerate()
            .filter(|(_, n)| **n > 0)
            .map(|(i, &n)| Tick {
                at: (i as f32 + 0.5) / TIMELINE_SLOTS as f32,
                height: if most <= 1 {
                    0.3
                } else {
                    0.3 + 0.5 * ((n - 1) as f32 / (most - 1) as f32).sqrt()
                },
            })
            .collect();
        let bounds = self
            .stages
            .iter()
            .take(self.stages.len().saturating_sub(1))
            .map(|s| share(s.split) as f32)
            .collect();
        (ticks, bounds)
    }

    /// The stage the heatmap shows before one is hovered or clicked: the one with the most deaths
    /// (the brightest bar; the first of equals).
    pub fn busiest_stage(&self) -> Option<usize> {
        let most = self.stages.iter().map(|s| s.deaths).max()?;
        self.stages.iter().position(|s| s.deaths == most)
    }

    /// Where you died in `stage`: the room with the most deaths there (the first of equals) and a
    /// dot per [`HEAT_CELL`] with deaths. `None` when no death in the stage has a known spot.
    pub fn heat(&self, stage: usize) -> Option<Heat> {
        let spots = || {
            self.death_log
                .iter()
                .filter(move |d| d.segment == stage)
                .filter_map(|d| d.spot.as_ref())
        };
        let mut rooms: Vec<(&str, u32)> = Vec::new();
        for (room, _, _) in spots() {
            match rooms.iter_mut().find(|(r, _)| r == room) {
                Some((_, n)) => *n += 1,
                None => rooms.push((room, 1)),
            }
        }
        let most = rooms.iter().map(|(_, n)| *n).max()?;
        let room = rooms.iter().find(|(_, n)| *n == most)?.0;
        let mut cells: BTreeMap<(i32, i32), (i64, i64, u32)> = BTreeMap::new();
        for (_, x, y) in spots().filter(|(r, _, _)| r == room) {
            let cell = cells
                .entry((x.div_euclid(HEAT_CELL), y.div_euclid(HEAT_CELL)))
                .or_default();
            cell.0 += i64::from(*x);
            cell.1 += i64::from(*y);
            cell.2 += 1;
        }
        let mut cells: Vec<_> = cells.into_values().collect();
        // Busiest first to keep the top ones (stable: equals stay in cell order), then quietest
        // first to draw.
        cells.sort_by_key(|c| std::cmp::Reverse(c.2));
        cells.truncate(HEAT_DOTS);
        cells.reverse();
        let top = cells.last().map_or(1, |c| c.2) as f32;
        Some(Heat {
            stage,
            room: room.to_owned(),
            room_deaths: most,
            dots: cells
                .into_iter()
                .map(|(sx, sy, n)| Dot {
                    x: sx as f32 / n as f32,
                    y: sy as f32 / n as f32,
                    weight: (n as f32 / top).sqrt(),
                })
                .collect(),
        })
    }

    /// The final time as the hero shows it: `38:12` and `.46`; `Not a clear` for a run that
    /// skipped required content (#1938).
    pub fn hero(&self) -> (String, String) {
        if !self.is_clear() {
            return (locale::text("results_not_clear").to_owned(), String::new());
        }
        let full = fmt_ticks(self.ticks, self.about.rate);
        match full.rfind('.') {
            Some(dot) => (full[..dot].to_owned(), full[dot..].to_owned()),
            None => (full, String::new()),
        }
    }

    /// `Cleared 3 Nov 2026, 21:14` in the player's time zone, like the leaderboard's dates;
    /// `Not a clear` when the run skipped required content.
    pub fn cleared(&self) -> String {
        if !self.is_clear() {
            return locale::text("results_not_clear").to_owned();
        }
        self.cleared_at(leaderboard::local_offset(self.finished_at))
    }

    /// `cleared` for a zone `offset` seconds east of UTC.
    fn cleared_at(&self, offset: i32) -> String {
        let s = self.finished_at;
        let local = (s as i64 + i64::from(offset)).max(0) as u64;
        locale::format(
            "results_cleared",
            &[
                ("date", &leaderboard::date_at(s, offset)),
                ("hour", &format!("{:02}", local / 3600 % 24)),
                ("min", &format!("{:02}", local / 60 % 60)),
            ],
        )
    }

    /// The placement beside the time: `#1` in white for a PB, else in the soft colour; `None`
    /// for an unranked run (the Unranked pill instead) or one that is not a clear.
    pub fn placement(&self) -> Option<(String, Color)> {
        let ranked = self.about.ranked && self.is_clear();
        ranked.then(|| {
            let color = if self.is_pb { tokens::INK } else { tokens::SOFT };
            (format!("#{}", self.place), color)
        })
    }

    /// The rank change under the time: the local placement (ranked only) and the PB; or the
    /// content the run skipped when it is not a clear (#1938).
    pub fn changes(&self) -> Vec<Change> {
        if !self.is_clear() {
            return vec![Change {
                label: locale::text("results_skipped"),
                value: self.missing.join(", "),
                note: locale::text("results_skipped_note").to_owned(),
                color: tokens::BEHIND,
            }];
        }
        let t = |ticks| fmt_ticks(ticks, self.about.rate);
        let delta = |d: i64| leaderboard::fmt_delta(d, self.about.rate);
        let mut out = Vec::new();
        if self.about.ranked {
            let unit = locale::text(if self.runs == 1 {
                "results_run_one"
            } else {
                "results_run_other"
            });
            out.push(Change {
                label: locale::text("results_local_placement"),
                value: format!("#{}", self.place),
                note: locale::format("results_placement_note", &[("n", &self.runs), ("unit", &unit)]),
                color: tokens::MUTED,
            });
        }
        let now = self.ticks as i64;
        out.push(match self.pb_before {
            None => Change {
                label: locale::text("results_personal_best"),
                value: t(self.ticks),
                note: locale::text("results_first_clear").to_owned(),
                color: tokens::AHEAD,
            },
            Some(before) if self.is_pb => Change {
                label: locale::text("results_personal_best"),
                value: format!("{} → {}", t(before), t(self.ticks)),
                note: delta(now - before as i64),
                color: tokens::AHEAD,
            },
            Some(pb) => Change {
                label: locale::text("results_personal_best"),
                value: locale::format("results_pb_stands", &[("time", &t(pb))]),
                note: locale::format("results_pb_this_run", &[("delta", &delta(now - pb as i64))]),
                color: tokens::BEHIND,
            },
        });
        out
    }

    /// The time the run could have taken with its best segments: the run minus the sum of best.
    pub fn time_save(&self) -> Option<u64> {
        self.sum_of_best.map(|s| self.ticks.saturating_sub(s))
    }

    /// Every split has the PB's to compare with.
    pub fn has_pb(&self) -> bool {
        !self.stages.is_empty() && self.stages.iter().all(|s| s.delta.is_some())
    }

    /// The run's pace against the PB, from the start to the finish; `None` on a first clear (no
    /// PB to compare with), which the page says instead of drawing a graph.
    pub fn pace(&self) -> Option<Pace> {
        if !self.has_pb() {
            return None;
        }
        let total = self.ticks.max(1) as f32;
        let at = |split: u64| (split as f32 / total).clamp(0.0, 1.0);
        let mut points = Vec::with_capacity(self.stages.len() + 1);
        points.push(PacePoint { at: 0.0, delta: 0 });
        points.extend(self.stages.iter().map(|s| PacePoint {
            at: at(s.split),
            delta: s.delta.unwrap_or(0),
        }));
        let bounds = self.stages[..self.stages.len().saturating_sub(1)]
            .iter()
            .map(|s| at(s.split))
            .collect();
        Some(Pace { points, bounds })
    }

    /// What stage `i` itself lost (+) or gained (−) against the PB, in ticks: its split's delta
    /// minus the one before it.
    pub fn segment_delta(&self, i: usize) -> Option<i64> {
        let delta = self.stages.get(i)?.delta?;
        let before = match i {
            0 => 0,
            _ => self.stages[i - 1].delta?,
        };
        Some(delta - before)
    }

    /// Where the time went has a block for a run of two stages or more (m5 I2).
    pub fn has_where(&self) -> bool {
        self.stages.len() >= 2
    }

    /// The stage that decided the run: the one that lost the most against the PB (the first of
    /// equals), else (no PB, or no stage slower than it) the one with the most deaths.
    pub fn verdict(&self) -> Option<(usize, Verdict)> {
        if !self.has_where() {
            return None;
        }
        if self.has_pb() {
            let (i, lost) = (0..self.stages.len())
                .map(|i| (i, self.segment_delta(i).unwrap_or(0)))
                .rev()
                .max_by_key(|(_, d)| *d)?;
            if lost > 0 {
                return Some((i, Verdict::Lost));
            }
        }
        self.busiest_stage().map(|i| (i, Verdict::Deaths))
    }

    /// The three stages that decided the run, whatever its length (m5 I2): the two that lost the
    /// most against the PB and the one that gained the most, filled up from the next most lost;
    /// without a PB the three with the most deaths.
    pub fn decided(&self) -> Vec<usize> {
        let n = self.stages.len();
        if !self.has_where() {
            return Vec::new();
        }
        let want = n.min(3);
        let mut order: Vec<usize> = (0..n).collect();
        if !self.has_pb() {
            order.sort_by_key(|&i| std::cmp::Reverse(self.stages[i].deaths));
            order.truncate(want);
            return order;
        }
        let d = |i: usize| self.segment_delta(i).unwrap_or(0);
        order.sort_by_key(|&i| std::cmp::Reverse(d(i)));
        let mut rows: Vec<usize> = order.iter().copied().filter(|&i| d(i) > 0).take(2).collect();
        let gained = order
            .iter()
            .rev()
            .copied()
            .find(|&i| d(i) < 0 && !rows.contains(&i));
        let room = want - usize::from(gained.is_some());
        for &i in &order {
            if rows.len() >= room {
                break;
            }
            if !rows.contains(&i) && Some(i) != gained {
                rows.push(i);
            }
        }
        rows.extend(gained);
        rows
    }
}

/// Why the decisive stage is picked out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// It lost the most time against the PB.
    Lost,
    /// It had the most deaths (a first clear, or no stage slower than the PB).
    Deaths,
}

/// One item of the rank change: label, value, the note under it and its colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub label: &'static str,
    pub value: String,
    pub note: String,
    pub color: Color,
}

/// Segment `i` of `n`: `Stage 1`, `Stage 2`, ...; a game without stages has one, `Run`.
pub fn stage_name(i: usize, n: usize) -> String {
    if n <= 1 {
        locale::text("results_stage_run").to_owned()
    } else {
        locale::format("results_stage_number", &[("n", &(i + 1))])
    }
}

/// The bar label of a stage: `Stage 3` as `3` (in the current language; the English sample
/// stages in `results::sample` still strip).
pub fn bar_label(name: &str) -> &str {
    for prefix in [locale::text("results_stage_prefix"), "Stage "] {
        if let Some(rest) = name.strip_prefix(prefix) {
            return rest;
        }
    }
    name
}

/// A button on the page.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Back,
    Retry,
    WatchReplay,
    SaveReplay,
    /// Down to Where the time went, and back up.
    Below,
    Above,
    /// Practise stage `.0` (unranked, from its start).
    Practise(usize),
    /// Watch the PB's replay from the start of stage `.0` (m5 I2, #1576).
    WatchPb(usize),
}

/// The results' state. `summary` is `Some` while the page shows (`RunScreen::Results`).
#[derive(Resource, Default)]
pub struct Results {
    summary: Option<Summary>,
    /// Bumped whenever what the page shows changes, so it is drawn again.
    generation: u32,
    /// The clear last shown, so each clear opens the page once.
    seen: Option<Cleared>,
    preview: Option<Scenario>,
    /// Seconds R has been held.
    held: f32,
    picked: Option<Action>,
    /// The replay was saved (the button says so).
    saved: bool,
    /// The splits row under the pointer and the one clicked, for the heatmap.
    hovered: Option<usize>,
    selected: Option<usize>,
    /// Scrolled down to Where the time went (`time.rs`).
    below: bool,
}

impl Results {
    /// The stage the heatmap shows: hovered, else clicked, else the one with the most deaths.
    fn heat_stage(&self) -> Option<usize> {
        let s = self.summary.as_ref()?;
        self.hovered.or(self.selected).or_else(|| s.busiest_stage())
    }
}

/// A retry (`retry.rs`) starts a new run: the page closes.
pub(crate) fn reset(world: &mut World) {
    if let Some(mut r) = world.get_resource_mut::<Results>() {
        r.summary = None;
        r.held = 0.0;
        r.picked = None;
    }
    if shell::run_screen(world) == Some(RunScreen::Results) {
        shell::go(world, RunScreen::Playing);
    }
}

/// Opens the page with the artboards' sample on the next frame of play, as the `results.*` scenes do
/// does at once (a clear without playing one).
#[cfg(test)]
pub(crate) fn preview_next(world: &mut World, scenario: Scenario) {
    world.resource_mut::<Results>().preview = Some(scenario);
}

pub struct ResultsPlugin(pub ResultsArgs);

impl Plugin for ResultsPlugin {
    fn build(&self, app: &mut App) {
        if let Some(on) = self.0.results_heatmap {
            crate::settings::update(|s| s.results_heatmap = on);
        }
        let preview = self.0.results_preview;
        shell::run_resource(app, move |_| Results { preview, ..default() });
        shell::run_resource(app, |_| room::Pictures::default());
        let on_page = in_state(RunScreen::Results);
        // The wheel scrolls the page; tests and headless runs have no input plugin to add it.
        app.add_message::<MouseWheel>();
        app.add_systems(OnEnter(RunScreen::Results), cover)
            .add_systems(OnExit(RunScreen::Results), uncover)
            .add_observer(on_activate)
            .add_observer(on_row_click)
            .add_systems(
                Update,
                (
                    // A clear opens the page from the game.
                    open.run_if(in_state(RunScreen::Playing)),
                    keys.run_if(on_page.clone()),
                    act.run_if(on_page.clone()),
                    show.run_if(on_page.clone()),
                    save_slot.run_if(on_page.clone()),
                    slide.run_if(on_page),
                    hover_rows,
                    heat,
                    light_rows,
                )
                    .chain()
                    .after(crate::screen::apply)
                    .in_set(InRun),
            );
    }
}

/// The header's title: the package's `title`, else the game's id.
fn game_title(files: Option<&ArtFiles>, id: &str) -> String {
    files
        .and_then(|f| f.0.get("game.toml"))
        .and_then(|b| std::str::from_utf8(b).ok())
        .and_then(|t| Manifest::parse(t).ok())
        .map(|m| m.title.into_inner())
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| id.to_owned())
}

/// The names of map `map`'s `n` segments (#2116): a stage's `name` labels the segment its split
/// ends (docs/format/game.md, Timing triggers); a segment without one, the last (which `end`
/// ends) included, reads `Stage N`, and a game of one segment `Run`.
pub fn segment_names(files: Option<&iwbtg_format::PackageFiles>, map: &str, n: usize) -> Vec<String> {
    let names: Vec<String> = files
        .and_then(|f| f.get("game.toml"))
        .and_then(|b| std::str::from_utf8(b).ok())
        .and_then(|t| Manifest::parse(t).ok())
        .map(|m| {
            let own = m
                .maps
                .iter()
                .find(|e| e.id.get_ref() == map)
                .and_then(|e| e.stages.clone());
            own.unwrap_or_else(|| m.timing.get_ref().stages.clone())
                .iter()
                .map(|s| s.label.as_ref().unwrap_or(&s.name).get_ref().trim().to_owned())
                .collect()
        })
        .unwrap_or_default();
    (0..n)
        .map(|i| match names.get(i) {
            Some(name) if n > 1 && !name.is_empty() => name.clone(),
            _ => stage_name(i, n),
        })
        .collect()
}

/// Opens the page (`RunScreen::Results`) for a new clear on a board (or the preview at once).
fn open(
    game: NonSend<Game>,
    stats: Option<Res<Stats>>,
    files: Option<Res<ArtFiles>>,
    mods: Option<Res<crate::mods::RunMods>>,
    mut results: ResMut<Results>,
    mut next: ResMut<NextState<RunScreen>>,
) {
    if results.summary.is_some() {
        return;
    }
    if let Some(s) = results.preview.take() {
        // The sample's deaths fall in the room the package starts in, so the heatmap has a room.
        let sim = &game.sim;
        let room = sim
            .def()
            .room(sim.world().room)
            .map(|r| (r.name.clone(), Vec2::new(r.width as f32, r.height as f32)));
        show_summary(&mut results, sample::summary(s, room));
        next.set(RunScreen::Results);
        return;
    }
    let Some(stats) = stats else {
        return;
    };
    // A Classic ending shows the session summary instead (m5 A9, `session/`).
    if game.sim.options().mode == PlayMode::Original {
        return;
    }
    let Some(cleared) = &stats.cleared else {
        return;
    };
    if results.seen.as_ref() == Some(cleared) {
        return;
    }
    results.seen = Some(cleared.clone());
    let Some(board) = stats
        .book
        .map(&cleared.map)
        .and_then(|m| m.boards.get(&cleared.board))
    else {
        return;
    };
    let sim = &game.sim;
    let def = sim.def();
    let mods = mods.map_or(iwbtg_sim::mods::ModSet::NONE, |m| m.0);
    let original = sim.options().mode == PlayMode::Original;
    let title = game_title(files.as_deref(), &def.id);
    let mut subtitle = Vec::new();
    if def.maps.len() > 1 {
        subtitle.push(sim.map_id().to_owned());
    }
    subtitle.push(
        locale::text(if original {
            "mode_classic"
        } else {
            "mode_time_attack"
        })
        .to_owned(),
    );
    if mods != iwbtg_sim::mods::ModSet::NONE {
        subtitle.push(mods.codes());
    }
    let about = About {
        title: title.clone(),
        subtitle: subtitle.join(" · "),
        rate: def.tick_rate,
        ranked: !original && mods.unranked_by().is_none(),
    };
    let run = &cleared.run;
    let card = Card {
        run: Some(RunChange::new(
            &stats.book,
            &def.id,
            &title,
            def.maps.len().max(1),
            run,
            def.tick_rate,
        )),
        ..Card::from_book_mode(
            &stats.book,
            &card::profile_name(),
            card::COLLECTION_GAMES,
            !original,
        )
    };
    let mut summary = if cleared.missing.is_empty() {
        let Some(rec) = &stats.last else {
            return;
        };
        Summary::new(about, run, rec, board, card, pb_splits(board).as_deref())
    } else {
        Summary::failed(about, run, board, card, cleared.missing.clone())
    };
    // The package's own stage names (#2116).
    let names = segment_names(
        files.as_deref().map(|f| &*f.0),
        sim.map_id(),
        summary.stages.len(),
    );
    for (stage, name) in summary.stages.iter_mut().zip(names) {
        stage.name = name;
    }
    show_summary(&mut results, summary);
    next.set(RunScreen::Results);
}

/// The stored PB replay's `(stage index, tick)` splits, for Watch your PB (#1576). `None` when
/// the PB has no replay or it does not read or decode, which leaves the button faded.
fn pb_splits(board: &Board) -> Option<Vec<(u16, u64)>> {
    let name = board.pb()?.replay.as_deref()?;
    let bytes = Store::data()?.read(name).ok().flatten()?;
    Some(Replay::decode(&bytes).ok()?.trailer.splits)
}

fn show_summary(results: &mut Results, summary: Summary) {
    if summary.is_pb {
        crate::audio::ui::post(crate::audio::ui::UiSound::NewPb);
    }
    results.summary = Some(summary);
    results.generation = results.generation.wrapping_add(1);
    results.saved = false;
    results.held = 0.0;
    results.hovered = None;
    results.selected = None;
    results.below = false;
}

/// The pointer over a splits row shows that stage's heatmap; leaving it goes back to the clicked
/// stage.
fn hover_rows(rows: Query<(&page::StageRow, &Hovered), Changed<Hovered>>, mut results: ResMut<Results>) {
    for (row, hovered) in &rows {
        if hovered.get() {
            results.hovered = Some(row.0);
        } else if results.hovered == Some(row.0) {
            results.hovered = None;
        }
    }
}

/// With the heatmap on, lights the splits row whose stage it shows and marks the clicked one
/// (#705; the artboard has no design for this, so it is built from the kit's past-run row colour
/// and the accent's selection mark).
fn light_rows(
    results: Res<Results>,
    panels: Query<(), With<page::HeatPanel>>,
    mut lights: Query<(&page::RowLight, &mut BackgroundColor), Without<page::RowMark>>,
    mut marks: Query<(&page::RowMark, &mut BackgroundColor), Without<page::RowLight>>,
) {
    let on = !panels.is_empty();
    let shown = results.heat_stage().filter(|_| on);
    let selected = results.selected.filter(|_| on);
    for (light, mut bg) in &mut lights {
        let want = row_light(Some(light.0) == shown);
        if bg.0 != want {
            bg.0 = want;
        }
    }
    for (mark, mut bg) in &mut marks {
        let want = row_mark(Some(mark.0) == selected);
        if bg.0 != want {
            bg.0 = want;
        }
    }
}

/// The row light's colour: lit for the stage the heatmap shows.
fn row_light(lit: bool) -> Color {
    if lit { tokens::ROW_PAST } else { Color::NONE }
}

/// The selection mark's colour: the accent on the clicked row.
fn row_mark(on: bool) -> Color {
    if on { tokens::ACCENT } else { Color::NONE }
}

/// A click on a row keeps its heatmap after the pointer leaves. `Results` is run-only, and this
/// global observer also sees clicks on game select (#1467).
fn on_row_click(click: On<PointerClick>, rows: Query<&page::StageRow>, results: Option<ResMut<Results>>) {
    if let Some(mut results) = results
        && let Ok(row) = rows.get(click.entity)
    {
        results.selected = Some(row.0);
    }
}

/// A click (or Enter on a focused button) picks its action; nothing on game select (#1467).
fn on_activate(
    activate: On<Activate>,
    actions: Query<&Action>,
    results: Option<ResMut<Results>>,
    profile: Option<Res<crate::profile::Profile>>,
) {
    if profile.is_some_and(|p| p.open) {
        return;
    }
    if let Some(mut results) = results
        && let Ok(action) = actions.get(activate.entity)
        && results.summary.is_some()
    {
        results.picked = Some(*action);
    }
}

/// Escape goes back; holding R retries (the Retry button shows pressed while it is held).
#[allow(clippy::too_many_arguments, reason = "one key pass over the results page")]
fn keys(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mut wheel: MessageReader<MouseWheel>,
    time: Res<Time>,
    mut results: ResMut<Results>,
    buttons: Query<(Entity, &Action, Has<Pressed>)>,
    viewer: Option<Res<crate::viewer::Viewer>>,
    profile: Option<Res<crate::profile::Profile>>,
    mut down: Local<bool>,
    mut tone_on: Local<bool>,
) {
    if viewer.as_deref().is_some_and(crate::viewer::Viewer::is_open) {
        return;
    }
    // The profile overlay is the top layer: the page waits under it.
    if profile.is_some_and(|p| p.open) {
        return;
    }
    if results.summary.is_none() {
        results.held = 0.0;
        *down = false;
        if *tone_on {
            *tone_on = false;
            crate::audio::ui::post(crate::audio::ui::UiSound::HoldStop);
        }
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        crate::audio::ui::post(crate::audio::ui::UiSound::Back);
        results.picked = Some(Action::Back);
    }
    // Down, Page Down or the wheel go to Where the time went; Up, Page Up or the wheel come back.
    let scroll: f32 = wheel.read().map(|w| w.y).sum();
    let has_where = results.summary.as_ref().is_some_and(Summary::has_where);
    if has_where && (keys.any_just_pressed([KeyCode::ArrowDown, KeyCode::PageDown]) || scroll < 0.0) {
        results.picked = Some(Action::Below);
    }
    if keys.any_just_pressed([KeyCode::ArrowUp, KeyCode::PageUp]) || scroll > 0.0 {
        results.picked = Some(Action::Above);
    }
    if keys.just_pressed(KeyCode::KeyP)
        && let Some((stage, _)) = results.summary.as_ref().and_then(Summary::verdict)
    {
        results.picked = Some(Action::Practise(stage));
    }
    let holding_key = keys.pressed(RETRY_KEY);
    if holding_key != *down {
        *down = holding_key;
        if holding_key {
            *tone_on = true;
            crate::audio::ui::post(crate::audio::ui::UiSound::HoldStart);
        } else if *tone_on {
            *tone_on = false;
            crate::audio::ui::post(crate::audio::ui::UiSound::HoldStop);
        }
    }
    results.held = if holding_key {
        results.held + time.delta_secs()
    } else {
        0.0
    };
    if results.held >= HOLD_TO_RETRY {
        results.held = 0.0;
        results.picked = Some(Action::Retry);
        if *tone_on {
            *tone_on = false;
            crate::audio::ui::post(crate::audio::ui::UiSound::HoldStop);
        }
    }
    let holding = holding_key;
    for (entity, action, pressed) in &buttons {
        if *action == Action::Retry && pressed != holding {
            if holding {
                commands.entity(entity).insert(Pressed);
            } else {
                commands.entity(entity).remove::<Pressed>();
            }
        }
    }
}

/// Does what was picked.
fn act(world: &mut World) {
    // While the replay viewer shows, the page is hidden and its keys are the viewer's.
    if world
        .get_resource::<crate::viewer::Viewer>()
        .is_some_and(crate::viewer::Viewer::is_open)
    {
        world.resource_mut::<Results>().picked = None;
        return;
    }
    let Some(action) = world.resource_mut::<Results>().picked.take() else {
        return;
    };
    match action {
        Action::Back => {
            // A finished game is finished (#1553): the page leaves the run for game select, or
            // exits with `--exit-after-run`. `shell::leave` decides; the run screen is gone with the run.
            if let Some(mut c) = world.get_resource_mut::<crate::input::Collector>() {
                c.take_frame();
            }
            shell::leave(world);
        }
        Action::Retry => crate::retry::request(world),
        Action::WatchReplay => {
            let name = world
                .resource::<Results>()
                .summary
                .as_ref()
                .and_then(|s| s.replay.clone());
            if let Some(name) = name {
                crate::viewer::open(world, &name);
            }
        }
        Action::Below => world.resource_mut::<Results>().below = true,
        Action::Above => world.resource_mut::<Results>().below = false,
        Action::Practise(stage) => practise(world, stage),
        Action::WatchPb(stage) => {
            let watch = world
                .resource::<Results>()
                .summary
                .as_ref()
                .and_then(|s| s.watch_pb(stage))
                .map(|(name, tick)| (name.to_owned(), tick));
            if let Some((name, tick)) = watch {
                crate::viewer::open_at(world, &name, tick);
            }
        }
        Action::SaveReplay => {
            let mut results = world.resource_mut::<Results>();
            let Some(name) = results.summary.as_ref().and_then(|s| s.replay.clone()) else {
                return;
            };
            match save_replay(&name) {
                Ok(to) => {
                    eprintln!("results: replay saved to {to}");
                    mark_saved(&mut results);
                }
                Err(e) => crate::storage::warn(&format!("results: replay not saved: {e}")),
            }
        }
    }
}

/// Practise `stage` of the run's map (m5 I2): an unranked Classic run from the stage's start
/// (`shell::start_practice`, as the pause menu's Practice this stage).
fn practise(world: &mut World, stage: usize) {
    let Some(path) = world
        .get_resource::<crate::shell::LoadedPackage>()
        .map(|l| l.path.clone())
    else {
        return;
    };
    let (map, start) = {
        let game = world.non_send::<Game>();
        let (def, w) = (game.sim.def(), game.sim.world());
        let map = (!def.maps.is_empty()).then(|| def.map_id(w.map).to_owned());
        (
            map,
            crate::pause::stage_start(def, w.map, stage, w.engine.run.difficulty),
        )
    };
    eprintln!("results: practise stage {} (unranked)", stage + 1);
    if let Some(mut c) = world.get_resource_mut::<crate::input::Collector>() {
        c.take_frame();
    }
    crate::shell::start_practice(world, &path, map.as_deref(), start);
}

/// Copies the replay `name` (in the data area) to `exports/`, where it is kept whatever the
/// replay pruning does. Returns where it went.
fn save_replay(name: &str) -> Result<String, String> {
    let store = Store::data().ok_or("there is no data folder")?;
    let bytes = store
        .read(name)?
        .ok_or_else(|| format!("{} is missing", store.describe(name)))?;
    let to = export_name(name);
    store.write(&to, &bytes)?;
    Ok(store.describe(&to))
}

/// `replays/kaenbyou/1793740440-0.iwbr` saves as `exports/kaenbyou-1793740440-0.iwbr`.
fn export_name(replay: &str) -> String {
    let rest = replay.strip_prefix("replays/").unwrap_or(replay);
    format!("exports/{}", rest.replace('/', "-"))
}

/// The page's root and what it was drawn for.
#[derive(Component)]
struct Root {
    size: Size,
    generation: u32,
}

/// The camera the page draws on: UI only, over everything.
#[derive(Component)]
struct ResultsCamera;

type RootParts = (Entity, &'static Root, &'static mut Node);

/// Entering the page: the game camera off, the HUD suspended, the backdrop at the results dim.
fn cover(
    mut game_cameras: Query<&mut Camera, With<GameCamera>>,
    suspended: Option<ResMut<Suspended>>,
    backdrop: Option<ResMut<Backdrop>>,
) {
    shell::cover_game(true, Some(dim::RESULTS), &mut game_cameras, suspended, backdrop);
}

/// Leaving the page (Back, a retry, the run closing): the page and its camera go, the game and
/// the HUD come back (`RunScreen::Playing` sets the gameplay dim).
fn uncover(
    mut commands: Commands,
    roots: Query<Entity, With<Root>>,
    cameras: Query<Entity, With<ResultsCamera>>,
    mut game_cameras: Query<&mut Camera, With<GameCamera>>,
    suspended: Option<ResMut<Suspended>>,
    backdrop: Option<ResMut<Backdrop>>,
    results: Option<ResMut<Results>>,
) {
    for entity in roots.iter().chain(&cameras) {
        commands.entity(entity).despawn();
    }
    if let Some(mut r) = results {
        r.summary = None;
    }
    shell::cover_game(false, None, &mut game_cameras, suspended, backdrop);
}

/// Draws the page at the window's UI scale (it is laid out at its artboard's size and scaled to
/// fit the window), again when its size class or content changed.
#[allow(
    clippy::too_many_arguments,
    reason = "one Bevy system reading what the page needs"
)]
fn show(
    mut commands: Commands,
    results: Res<Results>,
    fruit: Option<Res<crate::pause::Fruit>>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut ui_scale: ResMut<UiScale>,
    mut roots: Query<RootParts>,
    cameras: Query<Entity, With<ResultsCamera>>,
    viewer: Option<Res<crate::viewer::Viewer>>,
    notices: Option<ResMut<crate::ui::notice::Area>>,
) {
    let Some(summary) = &results.summary else {
        return;
    };
    // The replay viewer draws the game; the page steps aside until it closes.
    if viewer.as_deref().is_some_and(crate::viewer::Viewer::is_open) {
        for (entity, _, _) in &mut roots {
            commands.entity(entity).despawn();
        }
        return;
    }
    let win = window.size();
    if win.x < 1.0 || win.y < 1.0 {
        return;
    }
    let size = Size::for_window(win);
    let design = size.design();
    let scale = (win.x / design.x).min(win.y / design.y);
    if (ui_scale.0 - scale).abs() > 1e-4 {
        ui_scale.0 = scale;
    }
    // Notices go in the page's left column, above the footer (the HUD's column is covered).
    let area = Some(page::notice_area(size, win / scale));
    if let Some(mut notices) = notices
        && notices.0 != area
    {
        notices.0 = area;
    }
    let (w, h) = (Val::Px(win.x / scale), Val::Px(win.y / scale));
    let mut current = false;
    for (entity, root, mut node) in &mut roots {
        if root.size == size && root.generation == results.generation {
            current = true;
            if (node.width, node.height) != (w, h) {
                (node.width, node.height) = (w, h);
            }
        } else {
            commands.entity(entity).despawn();
        }
    }
    if current {
        return;
    }
    let camera = match cameras.iter().next() {
        Some(c) => c,
        None => commands
            .spawn((
                Camera2d,
                Camera {
                    order: 20,
                    clear_color: ClearColorConfig::None,
                    ..default()
                },
                RenderLayers::none(),
                ResultsCamera,
                RUN_ONLY,
            ))
            .id(),
    };
    let look = page::Look {
        size,
        fruit: fruit.map(|f| f.0.clone()),
        saved: results.saved,
        heatmap: crate::settings::get().results_heatmap,
    };
    let at = if results.below { -100.0 } else { 0.0 };
    let has_where = summary.has_where();
    let summary = summary.clone();
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            width: w,
            height: h,
            overflow: Overflow::clip(),
            ..default()
        },
        Root {
            size,
            generation: results.generation,
        },
        UiTargetCamera(camera),
        RUN_ONLY,
        children![(
            page_box(at),
            Pages,
            Tween::<TopPercent>::at_rest(at, tokens::motion::SCREEN, Ease::OutQuint),
            Children::spawn(SpawnWith(move |c: &mut ChildSpawner| {
                c.spawn(page_box(0.0)).with_child(page::page(&summary, &look));
                if has_where {
                    c.spawn(page_box(100.0)).with_child(time::block(&summary, size));
                }
            })),
        )],
    ));
}

/// The two pages, one window high each, the second under the first; `slide` moves them.
#[derive(Component)]
struct Pages;

/// A window-sized box `top` percent of the window down: the pages' holder and each page in it.
fn page_box(top: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(0.0),
        top: Val::Percent(top),
        width: Val::Percent(100.0),
        height: Val::Percent(100.0),
        ..default()
    }
}

/// Slides the pages to the one shown (`Results::below`), a screen's move (300 ms OutQuint).
fn slide(results: Res<Results>, mut pages: Query<&mut Tween<TopPercent>, With<Pages>>) {
    let to = if results.below { -100.0 } else { 0.0 };
    for mut tween in &mut pages {
        tween.retarget(to);
    }
}

/// The replay was saved: only the button changes (`save_slot`); the page stays.
fn mark_saved(results: &mut Results) {
    results.saved = true;
}

/// Rebuilds the Save replay button when the replay is saved (foundation rule 3).
fn save_slot(world: &mut World) {
    let saved = world.resource::<Results>().saved;
    let slots: Vec<(Entity, page::SaveSlot)> = world
        .query::<(Entity, &page::SaveSlot)>()
        .iter(world)
        .map(|(e, s)| (e, *s))
        .collect();
    for (entity, slot) in slots {
        crate::ui::live::refresh(world, entity, &saved, |c, saved| {
            page::save_button(c, slot, *saved)
        });
    }
}

/// Fills the heatmap panel with the shown stage's room and dots whenever that stage changes, and
/// drops the room pictures when the page closes.
#[allow(
    clippy::too_many_arguments,
    reason = "the picture needs the package's art and sprites"
)]
fn heat(
    mut commands: Commands,
    results: Res<Results>,
    game: NonSend<Game>,
    files: Option<Res<ArtFiles>>,
    textures: Option<Res<Textures>>,
    stills: Option<Res<crate::view::RoomStills>>,
    mut cache: Option<ResMut<ArtImages>>,
    mut images: ResMut<Assets<Image>>,
    mut filters: ResMut<Assets<FilterMaterial>>,
    mut pictures: ResMut<room::Pictures>,
    mut panels: Query<(Entity, &mut page::HeatPanel)>,
    viewer: Option<Res<crate::viewer::Viewer>>,
) {
    if viewer.as_deref().is_some_and(crate::viewer::Viewer::is_open) {
        pictures.clear(&mut commands);
        return;
    }
    let Some(summary) = &results.summary else {
        pictures.clear(&mut commands);
        return;
    };
    let stage = results.heat_stage();
    for (entity, mut panel) in &mut panels {
        if panel.drawn == Some(stage) {
            continue;
        }
        panel.drawn = Some(stage);
        let heat = stage.and_then(|i| summary.heat(i));
        let picture = match (&heat, &files, cache.as_deref_mut()) {
            (Some(h), Some(files), Some(cache)) => pictures.get_or_build(
                &mut commands,
                &room::Sources {
                    def: game.sim.def(),
                    files: &files.0,
                    textures: textures.as_deref(),
                    stills: stills.as_deref(),
                },
                &mut images,
                cache,
                &h.room,
            ),
            _ => None,
        };
        // The artboard dims the room with `filter: saturate(.4) brightness(.7)`.
        let picture = picture.map(|(image, size)| {
            let node = filter::filtered(
                &mut filters,
                image,
                tokens::HEAT_ROOM_SATURATE,
                tokens::HEAT_ROOM_BRIGHTNESS,
            );
            (node, size)
        });
        let stage = stage.and_then(|i| summary.stages.get(i));
        commands.entity(entity).despawn_children();
        commands
            .entity(entity)
            .with_child(page::heat_contents(stage, heat.as_ref(), picture));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stage's name labels the segment its split ends; the last segment and a package without
    /// names read `Stage N` (#2116).
    #[test]
    fn segments_take_the_package_stage_names() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/maps.pkg");
        let files = iwbtg_format::PackageFiles::load_dir(&dir).unwrap();
        assert_eq!(
            segment_names(Some(&files), "hard", 2),
            ["Goal room".to_owned(), stage_name(1, 2)],
            "a map without stages of its own takes [timing]'s"
        );
        assert_eq!(
            segment_names(None, "main", 2),
            [stage_name(0, 2), stage_name(1, 2)]
        );
        assert_eq!(
            segment_names(Some(&files), "hard", 1),
            [stage_name(0, 1)],
            "one segment: Run"
        );
        // A stage's `label` is what players read (#2116).
        let mut labelled = files.clone();
        let toml = std::str::from_utf8(files.get("game.toml").unwrap())
            .unwrap()
            .replace(
                "name = \"Goal room\",",
                "name = \"Goal room\", label = \"The climb\",",
            );
        labelled.insert("game.toml", toml.into_bytes()).unwrap();
        assert_eq!(
            segment_names(Some(&labelled), "hard", 2),
            ["The climb".to_owned(), stage_name(1, 2)]
        );
    }

    fn run(splits: &[u64], deaths: &[u32]) -> Run {
        Run {
            ticks: *splits.last().unwrap(),
            deaths: deaths.iter().sum(),
            splits: splits.to_vec(),
            segment_deaths: deaths.to_vec(),
            finished_at: 1_793_740_440,
            replay: None,
            death_log: Default::default(),
        }
    }

    fn about(ranked: bool) -> About {
        About {
            title: "Demo".into(),
            subtitle: "Ranked".into(),
            rate: 50,
            ranked,
        }
    }

    fn summary_after(board: &mut Board, r: &Run, ranked: bool) -> Summary {
        let rec = board.add(r.clone());
        Summary::new(
            about(ranked),
            r,
            &rec,
            board,
            crate::card::preview::sample(),
            None,
        )
    }

    /// Where the time went (m5 I2): each stage's own loss or gain, the two that lost the most and
    /// the one that gained the most, and the stage the run was lost in.
    #[test]
    fn where_the_time_went_picks_the_stages_that_decided_it() {
        let mut board = Board::default();
        // PB segments 100, 100, 100, 100, 100.
        let first = summary_after(
            &mut board,
            &run(&[100, 200, 300, 400, 500], &[1, 9, 2, 5, 0]),
            true,
        );
        // Without a PB: the three with the most deaths, the deadliest picked out.
        assert_eq!(first.decided(), vec![1, 3, 2]);
        assert_eq!(first.verdict(), Some((1, Verdict::Deaths)));
        assert_eq!(time::route(&first).reading, crate::ui::route::Reading::Deaths);
        // Segments 90, 130, 100, 120, 95: lost 30 and 20, gained 10 and 5.
        let second = summary_after(
            &mut board,
            &run(&[90, 220, 320, 440, 535], &[0, 4, 1, 2, 0]),
            true,
        );
        let own: Vec<i64> = (0..5).map(|i| second.segment_delta(i).unwrap()).collect();
        assert_eq!(own, vec![-10, 30, 0, 20, -5]);
        assert_eq!(second.decided(), vec![1, 3, 0]);
        assert_eq!(second.verdict(), Some((1, Verdict::Lost)));
        let line = time::route(&second);
        assert_eq!(line.reading, crate::ui::route::Reading::Splits);
        assert_eq!(line.sections.len(), 5);
        assert_eq!(line.summary, "+0.70");
        // Two stages: both rows, no third.
        let mut two = Board::default();
        summary_after(&mut two, &run(&[100, 200], &[0, 0]), true);
        let faster = summary_after(&mut two, &run(&[90, 180], &[3, 1]), true);
        assert_eq!(faster.decided(), vec![0, 1]);
        // Nothing lost: the deadliest stage instead.
        assert_eq!(faster.verdict(), Some((0, Verdict::Deaths)));
        // One stage: no block.
        let mut one = Board::default();
        let single = summary_after(&mut one, &run(&[100], &[0]), true);
        assert!(!single.has_where() && single.decided().is_empty() && single.verdict().is_none());
    }

    /// The pace graph: the start at zero and each stage's cumulative delta at its split; a first
    /// clear has no PB to compare with, and a one-stage run is the start and the finish.
    #[test]
    fn the_pace_curve_adds_up_the_delta_at_each_stage() {
        let mut board = Board::default();
        let first = summary_after(&mut board, &run(&[100, 200, 300], &[0, 0, 0]), true);
        assert_eq!(first.pace(), None, "a first clear has no PB");

        // 90, 200, 340 against the PB's 100, 200, 300: −10, 0, +40.
        let s = summary_after(&mut board, &run(&[90, 200, 340], &[0, 0, 0]), true);
        let pace = s.pace().expect("a PB to compare with");
        let deltas: Vec<i64> = pace.points.iter().map(|p| p.delta).collect();
        assert_eq!(deltas, [0, -10, 0, 40]);
        let ats: Vec<f32> = pace.points.iter().map(|p| p.at).collect();
        assert_eq!((ats[0], ats[3]), (0.0, 1.0));
        assert!((ats[1] - 90.0 / 340.0).abs() < 1e-6);
        assert!((ats[2] - 200.0 / 340.0).abs() < 1e-6);
        assert_eq!(pace.bounds.len(), 2, "the boundaries between three stages");
        assert!((pace.bounds[0] - 90.0 / 340.0).abs() < 1e-6);
        assert!((pace.bounds[1] - 200.0 / 340.0).abs() < 1e-6);

        // One stage: the start and the finish, no boundary between.
        let mut one = Board::default();
        summary_after(&mut one, &run(&[100], &[0]), true);
        let single = summary_after(&mut one, &run(&[90], &[0]), true);
        let pace = single.pace().expect("a PB");
        assert_eq!(pace.points.len(), 2);
        assert_eq!((pace.points[1].at, pace.points[1].delta), (1.0, -10));
        assert!(pace.bounds.is_empty());
    }

    /// Watch your PB (m5 I2, #1576): the PB replay opens at the stage's start — tick 0 for stage
    /// 0, the split for the stage before otherwise — and its second line is the PB's time and
    /// deaths there. No stored replay, or no split, leaves it faded.
    #[test]
    fn watch_pb_finds_the_stage_start_in_the_pb_replay() {
        let card = || crate::card::preview::sample();
        let mut board = Board::default();
        let mut pb = run(&[100, 200, 300], &[1, 2, 3]);
        pb.replay = Some("replays/demo/pb.iwbr".to_owned());
        board.add(pb);
        let r = run(&[120, 220, 320], &[0, 0, 0]);
        let rec = board.add(r.clone());
        // The start trigger fires at tick 5; stage 1 ends (stage 2 starts) at tick 700.
        let splits = [(0u16, 5u64), (1, 700)];
        let s = Summary::new(about(true), &r, &rec, &board, card(), Some(&splits[..]));
        assert_eq!(s.watch_pb(0), Some(("replays/demo/pb.iwbr", 0)));
        assert_eq!(s.watch_pb(1), Some(("replays/demo/pb.iwbr", 5)));
        assert_eq!(s.watch_pb(2), Some(("replays/demo/pb.iwbr", 700)));
        assert_eq!(s.pb_stage(1), Some((100, 2)));
        // No split for the stage before stage 3: faded.
        let s = Summary::new(about(true), &r, &rec, &board, card(), Some(&splits[..1]));
        assert_eq!(s.watch_pb(2), None);
        // A PB from before replays were kept still has its second line, but no watch.
        let mut board = Board::default();
        board.add(run(&[100, 200, 300], &[1, 2, 3]));
        let rec = board.add(r.clone());
        let s = Summary::new(about(true), &r, &rec, &board, card(), None);
        assert_eq!(s.watch_pb(0), None);
        assert_eq!(s.pb_stage(0), Some((100, 1)));
    }

    /// Down (or the footer button) slides to Where the time went and Up comes back; P practises
    /// the decisive stage; a one-stage run has nothing below.
    #[test]
    fn down_and_up_move_between_the_pages() {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Time>()
            .insert_resource(Results::default())
            .add_message::<MouseWheel>()
            .add_systems(Update, keys);
        let mut board = Board::default();
        summary_after(&mut board, &run(&[100, 200], &[0, 0]), true);
        let s = summary_after(&mut board, &run(&[100, 250], &[0, 3]), true);
        show_summary(&mut app.world_mut().resource_mut::<Results>(), s);
        let press = |app: &mut App, key: KeyCode| {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.reset_all();
            keys.press(key);
            app.update();
            app.world_mut().resource_mut::<Results>().picked.take()
        };
        assert_eq!(press(&mut app, KeyCode::ArrowDown), Some(Action::Below));
        assert_eq!(press(&mut app, KeyCode::ArrowUp), Some(Action::Above));
        assert_eq!(press(&mut app, KeyCode::KeyP), Some(Action::Practise(1)));
        let single = summary_after(&mut Board::default(), &run(&[100], &[0]), true);
        show_summary(&mut app.world_mut().resource_mut::<Results>(), single);
        assert_eq!(press(&mut app, KeyCode::ArrowDown), None);
    }

    /// The issue's user check: a run, then a faster one. The second is a new PB at #1, its
    /// splits ahead (negative) of the first, gold where it beat its best.
    #[test]
    fn a_faster_second_clear_is_a_new_pb_with_gold_segments() {
        let mut board = Board::default();
        let first = summary_after(&mut board, &run(&[100, 250, 400], &[1, 2, 3]), true);
        assert!(first.is_pb);
        assert_eq!(first.pb_before, None);
        assert_eq!((first.place, first.runs), (1, 1));
        assert!(first.others.is_empty(), "the run itself is not a rival");
        assert!(first.stages.iter().all(|s| s.gold && s.delta.is_none()));
        assert_eq!(first.changes()[1].note, "First clear");

        // 90, 170, 120: faster overall, the middle segment slower.
        let second = summary_after(&mut board, &run(&[90, 260, 380], &[0, 4, 0]), true);
        assert!(second.is_pb);
        assert_eq!((second.place, second.runs), (1, 2));
        assert_eq!(second.others.len(), 1);
        assert_eq!(second.others[0].ticks, 400);
        let golds: Vec<bool> = second.stages.iter().map(|s| s.gold).collect();
        assert_eq!(golds, [true, false, true]);
        let deltas: Vec<Option<i64>> = second.stages.iter().map(|s| s.delta).collect();
        assert_eq!(deltas, [Some(-10), Some(10), Some(-20)]);
        assert_eq!(second.stages[1].segment, 170);
        assert_eq!(second.stages[1].deaths, 4);
        assert_eq!(
            second.stages.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
            ["Stage 1", "Stage 2", "Stage 3"]
        );
        let c = second.changes();
        assert_eq!((c[0].value.as_str(), c[0].note.as_str()), ("#1", "of 2 runs"));
        assert_eq!(c[1].value, "0:08.00 → 0:07.60");
        assert_eq!((c[1].note.as_str(), c[1].color), ("−0.40", tokens::AHEAD));
        // Best segments 90, 150, 120.
        assert_eq!(second.sum_of_best, Some(360));
        assert_eq!(second.time_save(), Some(20));
    }

    #[test]
    fn a_slower_clear_is_not_a_pb_and_says_how_far_behind() {
        let mut board = Board::default();
        summary_after(&mut board, &run(&[100, 200], &[0, 0]), true);
        let s = summary_after(&mut board, &run(&[80, 260], &[0, 0]), true);
        assert!(!s.is_pb);
        assert_eq!((s.place, s.runs), (2, 2));
        assert_eq!(s.placement(), Some(("#2".to_owned(), tokens::SOFT)));
        let c = &s.changes()[1];
        assert_eq!(c.value, "0:04.00 stands");
        assert_eq!((c.note.as_str(), c.color), ("+1.20 this run", tokens::BEHIND));
        assert_eq!(s.stages[0].delta, Some(-20));
        assert!(s.stages[0].gold);
    }

    #[test]
    fn an_unranked_clear_shows_no_placement() {
        let mut board = Board::default();
        let s = summary_after(&mut board, &run(&[100], &[2]), false);
        assert_eq!(s.placement(), None);
        let c = s.changes();
        assert_eq!(c.len(), 1, "only the PB");
        assert_eq!(c[0].label, "Personal best");
        assert_eq!(s.stages[0].name, "Run");
    }

    #[test]
    fn the_header_and_hero_read_as_the_artboard_writes_them() {
        let mut board = Board::default();
        let s = summary_after(&mut board, &run(&[50 * 2292 + 23], &[0]), true);
        assert_eq!(s.hero(), ("38:12".to_owned(), ".46".to_owned()));
        assert_eq!(s.cleared_at(0), "Cleared 3 Nov 2026, 21:14");
        assert_eq!(s.cleared_at(3 * 3600), "Cleared 4 Nov 2026, 00:14");
        assert_eq!(s.cleared_at(-5 * 3600 - 1800), "Cleared 3 Nov 2026, 15:44");
        assert_eq!(bar_label("Stage 6"), "6");
        assert_eq!(bar_label("Boss"), "Boss");
        assert_eq!(
            export_name("replays/kaenbyou/1793740440-0.iwbr"),
            "exports/kaenbyou-1793740440-0.iwbr"
        );
    }

    /// A clear's death log reaches the page: the timeline puts each death where it fell in the
    /// run with the stage boundaries at the splits, and the heatmap of a stage shows its busiest
    /// room, deaths close together in one dot; hovering beats clicking beats the busiest stage.
    #[test]
    fn the_death_log_makes_the_timeline_and_the_heatmap() {
        let mut r = run(&[100, 400], &[1, 3]);
        r.death_log.push(50, Some(("room_1", 10, 10)));
        r.death_log.push(150, Some(("room_2", 100, 200)));
        r.death_log.push(160, Some(("room_2", 104, 206)));
        r.death_log.push(399, Some(("room_3", 5, 5)));
        let mut board = Board::default();
        let s = summary_after(&mut board, &r, true);
        assert_eq!(s.death_log.len(), 4);
        assert_eq!(s.death_log[1].segment, 1);
        let (ticks, bounds) = s.timeline();
        assert_eq!(bounds, [0.25]);
        assert_eq!(ticks.len(), 4, "four slots with a death");
        assert!((ticks[0].at - 0.125).abs() < 0.01);
        assert!(
            ticks.iter().all(|t| (t.height - 0.3).abs() < 1e-6),
            "one death each"
        );
        let heat = s.heat(1).unwrap();
        assert_eq!((heat.room.as_str(), heat.room_deaths), ("room_2", 2));
        assert_eq!(
            heat.dots,
            [Dot {
                x: 102.0,
                y: 203.0,
                weight: 1.0
            }]
        );
        assert_eq!(s.heat(0).unwrap().room, "room_1");
        assert_eq!(s.busiest_stage(), Some(1));

        let mut results = Results::default();
        show_summary(&mut results, s);
        assert_eq!(results.heat_stage(), Some(1), "the busiest stage first");
        results.selected = Some(0);
        assert_eq!(results.heat_stage(), Some(0));
        results.hovered = Some(1);
        assert_eq!(results.heat_stage(), Some(1));
    }

    /// With the heatmap on, the row it shows is lit and the clicked row marked; without it, no
    /// row is (#705).
    #[test]
    fn the_rows_show_which_stage_the_heatmap_shows() {
        let mut app = App::new();
        app.insert_resource(Results::default())
            .add_systems(Update, light_rows);
        let mut board = Board::default();
        let s = summary_after(&mut board, &run(&[100, 400], &[1, 3]), true);
        show_summary(&mut app.world_mut().resource_mut::<Results>(), s);
        let lights: Vec<Entity> = (0..2)
            .map(|i| {
                app.world_mut()
                    .spawn((page::RowLight(i), BackgroundColor(Color::NONE)))
                    .id()
            })
            .collect();
        let marks: Vec<Entity> = (0..2)
            .map(|i| {
                app.world_mut()
                    .spawn((page::RowMark(i), BackgroundColor(Color::NONE)))
                    .id()
            })
            .collect();
        let colours = |app: &App, of: &[Entity]| -> Vec<Color> {
            of.iter()
                .map(|e| app.world().get::<BackgroundColor>(*e).unwrap().0)
                .collect()
        };
        app.update();
        assert_eq!(colours(&app, &lights), [Color::NONE; 2], "heatmap off");

        app.world_mut().spawn(page::HeatPanel::default());
        app.update();
        assert_eq!(
            colours(&app, &lights),
            [Color::NONE, tokens::ROW_PAST],
            "the busiest stage"
        );
        assert_eq!(colours(&app, &marks), [Color::NONE; 2], "nothing clicked");

        app.world_mut().resource_mut::<Results>().selected = Some(0);
        app.world_mut().resource_mut::<Results>().hovered = Some(1);
        app.update();
        assert_eq!(colours(&app, &lights), [Color::NONE, tokens::ROW_PAST], "hovered");
        assert_eq!(colours(&app, &marks), [tokens::ACCENT, Color::NONE], "clicked");
    }

    /// Escape closes the page; holding R for the hold time retries, a short tap does not.
    #[test]
    fn escape_goes_back_and_holding_r_retries() {
        use std::time::Duration;
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Time>()
            .insert_resource(Results::default())
            .add_message::<MouseWheel>()
            .add_systems(Update, keys);
        let mut board = Board::default();
        let s = summary_after(&mut board, &run(&[100], &[0]), true);
        show_summary(&mut app.world_mut().resource_mut::<Results>(), s);
        crate::audio::ui::clear_queue_for_tests();
        let step = |app: &mut App, held: bool, secs: f32| {
            {
                let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
                input.clear();
                if held {
                    input.press(RETRY_KEY);
                } else {
                    input.release(RETRY_KEY);
                }
            }
            app.world_mut()
                .resource_mut::<Time>()
                .advance_by(Duration::from_secs_f32(secs));
            app.update();
            app.world_mut().resource_mut::<Results>().picked.take()
        };
        assert_eq!(step(&mut app, true, 0.2), None);
        assert_eq!(step(&mut app, false, 0.2), None, "let go: the hold starts over");
        assert_eq!(step(&mut app, true, 0.3), None);
        assert_eq!(step(&mut app, true, 0.3), Some(Action::Retry));
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Escape);
        app.update();
        assert_eq!(app.world().resource::<Results>().picked, Some(Action::Back));
        assert_eq!(
            crate::audio::ui::take_for_tests(),
            vec![
                crate::audio::ui::UiSound::HoldStart,
                crate::audio::ui::UiSound::HoldStop,
                crate::audio::ui::UiSound::HoldStart,
                crate::audio::ui::UiSound::HoldStop,
                crate::audio::ui::UiSound::Back,
            ],
            "the hold starts and stops, and Escape goes back"
        );
    }

    /// Foundation rules 1 and 3 (#1691): the page is built once; hovering or clicking a row,
    /// holding R and saving the replay change it in place. Only the heatmap panel's contents
    /// (rebuilt per shown stage by `heat`) and the Save replay slot are parts.
    #[test]
    fn the_page_is_built_once() {
        use bevy::window::PrimaryWindow;
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Time>()
            .init_resource::<UiScale>()
            .insert_resource(Results::default())
            .add_message::<MouseWheel>()
            .add_systems(Update, (keys, show, save_slot, hover_rows, light_rows).chain());
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        let mut board = Board::default();
        let mut s = summary_after(&mut board, &run(&[100, 400], &[1, 3]), true);
        s.replay = Some("demo.replay".into());
        show_summary(&mut app.world_mut().resource_mut::<Results>(), s);
        app.update();
        app.update();
        let parts = |app: &mut App| -> std::collections::BTreeSet<Entity> {
            let world = app.world_mut();
            let mut inside = std::collections::BTreeSet::new();
            let roots: Vec<Entity> = world
                .query_filtered::<Entity, Or<(With<page::HeatPanel>, With<page::SaveSlot>)>>()
                .iter(world)
                .collect();
            let mut stack = roots;
            while let Some(e) = stack.pop() {
                if let Some(children) = world.get::<Children>(e) {
                    inside.extend(children.iter());
                    stack.extend(children.iter());
                }
            }
            let mut all = crate::ui::latency::node_set(world);
            all.retain(|e| !inside.contains(e));
            all
        };
        let built = parts(&mut app);
        assert!(built.len() > 20, "the page is open");
        let saves = |app: &mut App| {
            let world = app.world_mut();
            world
                .query::<&Action>()
                .iter(world)
                .filter(|a| **a == Action::SaveReplay)
                .count()
        };
        assert_eq!(saves(&mut app), 1);

        app.world_mut().resource_mut::<Results>().hovered = Some(0);
        app.update();
        app.world_mut().resource_mut::<Results>().selected = Some(1);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(RETRY_KEY);
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .release(RETRY_KEY);
        app.update();
        assert_eq!(parts(&mut app), built, "rows and the hold");

        // What a save does (`act`, without writing the file).
        mark_saved(&mut app.world_mut().resource_mut::<Results>());
        app.update();
        assert_eq!(parts(&mut app), built, "a save");
        assert_eq!(saves(&mut app), 0, "the button says the replay was saved");
    }
}
