//! Path following (docs/ARCHITECTURE.md, M8; UNKNOWN U9, U-MECH-4). Tier 2.
//!
//! One system in the R30 tick scheduler: `TimingRules::paths` declares the path clock to be
//! ticks, and [`advance`] moves the position once, inside automatic motion.
//!
//! [`advance`] is the only path rule. What the spec has (CLONE_SPEC motion U9, Confirmed
//! (recorder) by `traces/rely-the-needle-4-2/t-evo-1.csv`): a probe on a 40 px path at path speed
//! 4 moves 4 px and +0.1 path_position per tick, its `speed` reads 0 throughout, the position
//! reads `0.9999999999999999` after ten ticks, and End of Path fires on the next tick, when the
//! position reads 1.0 and x stays at the end.
//!
//! Smooth paths and speed factors (#1802), matched to `traces/kaenbyou/num-alarm-half.csv` (the
//! boss on the smooth closed `p_boss1`, factors 100 and 75) to within 1e-12 px over 300 ticks
//! and two laps:
//! - a smooth path is a polyline. Each point `b` with neighbours `a` and `c` gives one quadratic
//!   piece from the middle of `a b` to the middle of `b c` with `b` as its control point; the
//!   piece is cut in half `precision` times, and only the cut points are kept (`(a + 2b + c) / 4`
//!   at each level), never the piece's two ends. A half whose control point is one of its ends
//!   (next to a repeated point, as `p_boss1` closes on its first point) is not cut again. A closed path wraps the neighbours and joins the
//!   last cut point to the first; an open one keeps its first and last points and makes pieces
//!   only for the inner points. The speed factor is smoothed the same way.
//! - each tick the position moves by `path_speed * (factor / 100) / length`, with the factor read
//!   at the position before the move (linear between the polyline's points).
//!
//! OPEN: the last few ULPs (the trace drifts up to 10 ULP from this float order), whether the
//! no-cut rule is exact equality or a small distance, and the open-path rule (no open smooth path
//! is traced).
//! Everything else is the M8 default (Design, OPEN until TR-MECH-02): straight segments between
//! the points, a closed path's last point joined to its first.

use serde::{Deserialize, Serialize};

use crate::def::{GameDef, PathDef, PathId};
use crate::error::SimError;
use crate::motion::Motion;
use crate::num::{self, Real};

/// A running path on one instance.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct PathRun {
    /// The path.
    pub path: PathId,
    /// GM `path_position`, 0 to 1.
    pub position: Real,
    /// GM `path_positionprevious`: `position` at the start of the last [`advance`].
    pub position_previous: Real,
    /// GM `path_speed`.
    pub speed: Real,
    /// What happens at the end.
    pub end_action: PathEnd,
    /// Absolute (true) or relative to the start position.
    pub absolute: bool,
    /// GM `path_scale`.
    pub scale: Real,
    /// GM `path_orientation`, degrees. The M8 default: the path's points rotate about its first
    /// point before the relative anchor and scale apply (docs/ARCHITECTURE.md, OPEN
    /// until TR-MECH-02).
    pub orientation: Real,
    /// Start position for a relative path.
    pub xstart: Real,
    /// Start position for a relative path.
    pub ystart: Real,
}

/// GM `path_endaction`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum PathEnd {
    /// Stop.
    Stop,
    /// Restart from the beginning.
    Restart,
    /// Continue from the current position.
    Continue,
    /// Reverse.
    Reverse,
}

/// GML `path_start`: a run at position 0 with scale 1, anchored at the instance's current
/// position for a relative path. The instance does not move until the next [`advance`]
/// (M8, OPEN: whether an absolute path places the instance at its start at once).
///
/// Errors with `SimError::NonFinite` on a non-finite speed.
pub fn start(
    m: &Motion,
    path: PathId,
    speed: Real,
    end_action: PathEnd,
    absolute: bool,
) -> Result<PathRun, SimError> {
    if !speed.is_finite() {
        return Err(SimError::non_finite("path_speed"));
    }
    Ok(PathRun {
        path,
        position: Real::ZERO,
        position_previous: Real::ZERO,
        speed,
        end_action,
        absolute,
        scale: Real::ONE,
        orientation: Real::ZERO,
        xstart: m.x(),
        ystart: m.y(),
    })
}

/// A point of the followed polyline: x, y and the speed factor (100 = full `path_speed`).
type Point = (Real, Real, Real);

/// One straight piece of a path: from, to, length.
type Segment = (Point, Point, Real);

/// The polyline a path is followed along: the points themselves, or for a smooth path the cut
/// points of its curve (module docs).
fn polyline(def: &PathDef) -> Vec<Point> {
    let points = &def.points;
    if !def.smooth || points.len() < 3 {
        return points.clone();
    }
    let n = points.len();
    let mid = |a: Point, b: Point| {
        let half = Real::new(0.5);
        ((a.0 + b.0) * half, (a.1 + b.1) * half, (a.2 + b.2) * half)
    };
    let mut out = Vec::new();
    if def.closed {
        for i in 0..n {
            let (a, b, c) = (points[i], points[(i + 1) % n], points[(i + 2) % n]);
            curve_piece(&mut out, def.precision, mid(a, b), b, mid(b, c));
        }
    } else {
        out.push(points[0]);
        for w in points.windows(3) {
            curve_piece(&mut out, def.precision, mid(w[0], w[1]), w[1], mid(w[1], w[2]));
        }
        out.push(points[n - 1]);
    }
    out
}

/// The cut points of the quadratic piece `a` (control `b`) `c`, cut in half `depth` times, in
/// order and without `a` and `c`.
fn curve_piece(out: &mut Vec<Point>, depth: u32, a: Point, b: Point, c: Point) {
    if depth == 0 {
        return;
    }
    let quarter = Real::new(0.25);
    let half = Real::new(0.5);
    let on = |a: Real, b: Real, c: Real| a * quarter + b * half + c * quarter;
    let m = (on(a.0, b.0, c.0), on(a.1, b.1, c.1), on(a.2, b.2, c.2));
    let ab = ((a.0 + b.0) * half, (a.1 + b.1) * half, (a.2 + b.2) * half);
    let bc = ((b.0 + c.0) * half, (b.1 + c.1) * half, (b.2 + c.2) * half);
    // A half whose control point sits on one of its ends is straight and is not cut further
    // (the original's piece into a repeated point; traced, see the module docs).
    if !same_spot(a, ab) && !same_spot(ab, m) {
        curve_piece(out, depth - 1, a, ab, m);
    }
    out.push(m);
    if !same_spot(m, bc) && !same_spot(bc, c) {
        curve_piece(out, depth - 1, m, bc, c);
    }
}

/// Whether two points are at the same place (exact: a repeated path point).
#[allow(clippy::float_cmp, reason = "a repeated point is bit-identical")]
fn same_spot(a: Point, b: Point) -> bool {
    // gm-compare: ok (a repeated point is bit-identical)
    a.0.get() == b.0.get() && a.1.get() == b.1.get()
}

/// The segments of a path as `(from, to, length)`, in order; a closed path adds the segment
/// from the last point back to the first.
fn segments(def: &PathDef) -> Vec<Segment> {
    let points = polyline(def);
    let mut out = Vec::with_capacity(points.len());
    for pair in points.windows(2) {
        out.push((pair[0], pair[1], seg_len(pair[0], pair[1])));
    }
    if def.closed
        && let (Some(&last), Some(&first)) = (points.last(), points.first())
        && points.len() > 1
    {
        out.push((last, first, seg_len(last, first)));
    }
    out
}

/// Length of one segment: `point_distance`.
fn seg_len(a: Point, b: Point) -> Real {
    num::point_distance(a.0, a.1, b.0, b.1)
}

/// The point at `distance` along the segments, with its speed factor: linear inside the
/// segment that contains it.
fn point_at(segs: &[Segment], distance: Real) -> Option<Point> {
    let mut walked = Real::ZERO;
    for (i, &(a, b, len)) in segs.iter().enumerate() {
        let last = i + 1 == segs.len();
        if distance.get() <= (walked + len).get() || last {
            if len.get() == 0.0 {
                return Some(a);
            }
            let t = (distance - walked) / len;
            return Some((
                a.0 + (b.0 - a.0) * t,
                a.1 + (b.1 - a.1) * t,
                a.2 + (b.2 - a.2) * t,
            ));
        }
        walked += len;
    }
    None
}

/// One tick of path following inside automatic motion (M8). Returns true when the path ended
/// this tick (End of Path).
///
/// The position moves by `speed * (factor / 100) / length`, the factor read where the instance
/// is before the move (module docs). Reaching 1 (or 0 with a negative speed, exact
/// compare) ends the path:
/// - `Stop`: the position stays at the end. The run keeps its speed, but a run already at its
///   end raises no further End of Path (Design: the caller may also drop it with [`end`]).
/// - `Restart`: the position wraps by one and the instance jumps back to the start.
/// - `Continue`: the position wraps, and a relative path is re-anchored so the next lap starts
///   where this one ended.
/// - `Reverse`: the speed changes sign and the position reflects back into the path.
///
/// Then the instance is placed at the point for the position: `xstart + (px - p0x) * scale` for
/// a relative path, the point itself for an absolute one (scale on absolute paths: OPEN).
///
/// Errors: `SimError::Invariant` for a path id that names nothing, `SimError::Unsupported` for a
/// path of zero length, `SimError::NonFinite` for a non-finite result.
pub fn advance(run: &mut PathRun, m: &mut Motion, def: &GameDef) -> Result<bool, SimError> {
    // GM `path_positionprevious`: the position the last step started from.
    run.position_previous = run.position;
    let pdef = run
        .path
        .index()
        .and_then(|i| def.paths.get(i))
        .ok_or_else(|| SimError::invariant(format!("path {:?} is not in the game", run.path)))?;
    let segs = segments(pdef);
    let length = segs.iter().fold(Real::ZERO, |acc, s| acc + s.2);
    if length.get() <= 0.0 || !length.is_finite() {
        return Err(SimError::unsupported(format!(
            "path {} has no length (M8)",
            pdef.name
        )));
    }

    let before = run.position;
    let (_, _, factor) = point_at(&segs, before * length)
        .ok_or_else(|| SimError::invariant(format!("path {} has no points", pdef.name)))?;
    // `factor / 100` is exactly 1 at the default factor, so a path without factors moves by
    // `speed / length` bit for bit.
    let next = before + run.speed * (factor / Real::new(100.0)) / length;
    if !next.is_finite() {
        return Err(SimError::non_finite("path_position"));
    }
    let one = Real::ONE;
    let forward = run.speed.get() > 0.0;
    let ended = (forward && next.get() >= 1.0) || (run.speed.get() < 0.0 && next.get() <= 0.0);
    let mut fired = false;
    if ended {
        match run.end_action {
            PathEnd::Stop => {
                let end = if forward { one } else { Real::ZERO };
                fired = if forward {
                    before.get() < 1.0
                } else {
                    before.get() > 0.0
                };
                run.position = end;
            }
            PathEnd::Restart | PathEnd::Continue => {
                run.position = if forward { next - one } else { next + one };
                fired = true;
                if run.end_action == PathEnd::Continue
                    && !run.absolute
                    && let (Some(first), Some(last)) = (point_at(&segs, Real::ZERO), point_at(&segs, length))
                {
                    let (dx, dy) = ((last.0 - first.0) * run.scale, (last.1 - first.1) * run.scale);
                    if forward {
                        run.xstart += dx;
                        run.ystart += dy;
                    } else {
                        run.xstart -= dx;
                        run.ystart -= dy;
                    }
                }
            }
            PathEnd::Reverse => {
                run.position = if forward { Real::new(2.0) - next } else { -next };
                run.speed = -run.speed;
                fired = true;
            }
        }
        // Keep the position inside the path even after a wrap by more than one lap.
        if run.position.get() < 0.0 || run.position.get() > 1.0 {
            run.position = num::clamp(run.position, Real::ZERO, one);
        }
    } else {
        run.position = next;
    }

    let (px, py, _) = point_at(&segs, run.position * length)
        .ok_or_else(|| SimError::invariant(format!("path {} has no points", pdef.name)))?;
    let (p0x, p0y, _) = point_at(&segs, Real::ZERO)
        .ok_or_else(|| SimError::invariant(format!("path {} has no points", pdef.name)))?;
    let (dx, dy) = rotated(px - p0x, py - p0y, run.orientation);
    let (x, y) = if run.absolute {
        // Scale on an absolute path is OPEN (M8); orientation still turns the path about its
        // first point.
        (p0x + dx, p0y + dy)
    } else {
        (run.xstart + dx * run.scale, run.ystart + dy * run.scale)
    };
    let (ox, oy) = (m.x(), m.y());
    m.place(x, y)?;
    // The follower faces where it went: `direction` is the move's `point_direction`, and hspeed
    // and vspeed follow it at the unchanged speed (signed zeros at speed 0; Confirmed (recorder),
    // traces/kaenbyou/num-alarm-half.csv). shortcut: a tick that does not move keeps the old
    // direction (no trace shows one); confirm with a paused path trace.
    if moved(ox, oy, x, y) {
        m.set_direction(num::point_direction(ox, oy, x, y))?;
    }
    Ok(fired)
}

/// Whether the follower left `(ox, oy)` (exact: any change counts).
#[allow(clippy::float_cmp, reason = "exact \"did not move\"")]
fn moved(ox: Real, oy: Real, x: Real, y: Real) -> bool {
    // gm-compare: ok (exact "did not move")
    x.get() != ox.get() || y.get() != oy.get()
}

/// Rotates a path offset by GM `path_orientation` (degrees, counter-clockwise with y down).
fn rotated(dx: Real, dy: Real, degrees: Real) -> (Real, Real) {
    // gm-compare: ok (an unrotated path is the exact common case)
    if degrees.get() == 0.0 {
        return (dx, dy);
    }
    let rad = num::degtorad(degrees);
    let (c, s) = (num::cos(rad), num::sin(rad));
    (dx * c + dy * s, dy * c - dx * s)
}

/// The point of `run`'s path at its `position` (GM `path_x`/`path_y`): the path's own point,
/// before scale, orientation and the relative anchor.
pub fn position_point(run: &PathRun, def: &GameDef) -> Result<(Real, Real), SimError> {
    let pdef = run
        .path
        .index()
        .and_then(|i| def.paths.get(i))
        .ok_or_else(|| SimError::invariant(format!("path {:?} is not in the game", run.path)))?;
    let segs = segments(pdef);
    let length = segs.iter().fold(Real::ZERO, |acc, s| acc + s.2);
    if length.get() <= 0.0 || !length.is_finite() {
        return Err(SimError::unsupported(format!(
            "path {} has no length (M8)",
            pdef.name
        )));
    }
    point_at(&segs, run.position * length)
        .map(|(x, y, _)| (x, y))
        .ok_or_else(|| SimError::invariant(format!("path {} has no points", pdef.name)))
}

/// GML `path_end`: the instance stops following its path.
pub fn end(run: &mut Option<PathRun>) {
    *run = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(v: f64) -> Real {
        Real::new(v)
    }

    fn path(points: &[(f64, f64, f64)], closed: bool, smooth: bool, precision: u32) -> PathDef {
        PathDef {
            name: "p".into(),
            points: points.iter().map(|&(x, y, s)| (r(x), r(y), r(s))).collect(),
            closed,
            smooth,
            precision,
        }
    }

    fn game() -> GameDef {
        let mut b = crate::def::testing::GameDefBuilder::new("paths");
        let room = b.room(crate::def::RoomDef::new("room", 320, 240));
        b.start_room(room);
        b.build().expect("def")
    }

    fn xy(points: &[Point]) -> Vec<(f64, f64)> {
        points.iter().map(|p| (p.0.get(), p.1.get())).collect()
    }

    /// #1802: a closed smooth square at precision 1 keeps one cut point per corner, the curve's
    /// middle `(a + 2b + c) / 4`, and not the segment middles the pieces start and end on.
    #[test]
    fn a_closed_smooth_path_keeps_only_the_cut_points() {
        let square = [
            (0.0, 0.0, 100.0),
            (64.0, 0.0, 100.0),
            (64.0, 64.0, 100.0),
            (0.0, 64.0, 100.0),
        ];
        let p = path(&square, true, true, 1);
        assert_eq!(
            xy(&polyline(&p)),
            [(56.0, 8.0), (56.0, 56.0), (8.0, 56.0), (8.0, 8.0)]
        );
        // Precision 2 cuts each half again: three points per corner.
        let p = path(&square, true, true, 2);
        let pts = xy(&polyline(&p));
        assert_eq!(pts.len(), 12);
        assert_eq!(&pts[..3], [(46.0, 2.0), (56.0, 8.0), (62.0, 18.0)]);
    }

    /// #1802: a half next to a repeated point is straight and is not cut again; its middle cut
    /// point is still kept.
    #[test]
    fn a_half_into_a_repeated_point_is_not_cut() {
        let p = path(
            &[
                (0.0, 0.0, 100.0),
                (0.0, 64.0, 100.0),
                (0.0, 64.0, 100.0),
                (64.0, 64.0, 100.0),
            ],
            false,
            true,
            2,
        );
        // The first inner piece runs (0, 32) -> (0, 64) -> (0, 64): its left half is cut (46),
        // its right half is not. The second starts (0, 64) -> (0, 64): its left half is not cut.
        let pts = xy(&polyline(&p));
        assert_eq!(
            pts,
            [
                (0.0, 0.0),
                (0.0, 46.0),
                (0.0, 56.0),
                (8.0, 64.0),
                (18.0, 64.0),
                (64.0, 64.0)
            ]
        );
    }

    /// #1802: an open smooth path keeps its first and last points and curves only the inner ones.
    #[test]
    fn an_open_smooth_path_keeps_its_ends() {
        let p = path(
            &[(0.0, 0.0, 100.0), (64.0, 0.0, 100.0), (64.0, 64.0, 100.0)],
            false,
            true,
            1,
        );
        assert_eq!(xy(&polyline(&p)), [(0.0, 0.0), (56.0, 8.0), (64.0, 64.0)]);
        // Two points cannot curve: the path stays straight.
        let p = path(&[(0.0, 0.0, 100.0), (64.0, 0.0, 100.0)], false, true, 4);
        assert_eq!(xy(&polyline(&p)), [(0.0, 0.0), (64.0, 0.0)]);
    }

    /// #1802: the speed factor where the instance is scales the step; 100 keeps the old step bit
    /// for bit.
    #[test]
    fn the_speed_factor_scales_the_step() {
        let mut def = game();
        def.paths
            .push(path(&[(0.0, 0.0, 50.0), (100.0, 0.0, 50.0)], false, false, 4));
        def.paths
            .push(path(&[(0.0, 0.0, 100.0), (100.0, 0.0, 100.0)], false, false, 4));
        for (id, step) in [(0, 2.0), (1, 4.0)] {
            let mut m = Motion::new_at(r(0.0), r(0.0));
            let mut run = start(&m, PathId(id), r(4.0), PathEnd::Stop, true).expect("start");
            advance(&mut run, &mut m, &def).expect("advance");
            assert_eq!(m.x().get(), step);
            assert_eq!(run.position.get(), step / 100.0);
        }
    }

    /// #1802: following a smooth path no longer errors, and a closed one starts on its first cut
    /// point.
    #[test]
    fn a_smooth_path_is_followed() {
        let mut def = game();
        let square = [
            (0.0, 0.0, 100.0),
            (64.0, 0.0, 100.0),
            (64.0, 64.0, 100.0),
            (0.0, 64.0, 100.0),
        ];
        def.paths.push(path(&square, true, true, 1));
        let mut m = Motion::new_at(r(56.0), r(8.0));
        let mut run = start(&m, PathId(0), r(0.0), PathEnd::Restart, true).expect("start");
        advance(&mut run, &mut m, &def).expect("a smooth path advances");
        assert_eq!((m.x().get(), m.y().get()), (56.0, 8.0));
        run.speed = r(48.0);
        advance(&mut run, &mut m, &def).expect("advance");
        assert_eq!((m.x().get(), m.y().get()), (56.0, 56.0));
    }
}
