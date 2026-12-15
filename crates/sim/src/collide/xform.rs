//! Masks under scale, mirror and rotation (docs/ARCHITECTURE.md, C3, C4).
//!
//! This is the transform of the **collision** mask, which is not the same as the reported
//! `bbox_*` box (`bbox::reported_box`): facing left, the kid collides on `x-5..x+5` while
//! `bbox_left` reads `x-7` (CLONE_SPEC collision, Confirmed (recorder), t-col-01-a, t-col-02,
//! mask-mirror).
//!
//! Default (engine_rev 0):
//!
//! - **Mirror** (C4): a pixel at offset `d` from the origin goes to `-d` (Confirmed (recorder)
//!   for the kid's rectangle mask; the precise mask under mirror is still UNKNOWN).
//! - **Rotation** (C3, COL-058, Confirmed (recorder): kaenbyou rot-mask-a/-b, 0 mismatched
//!   pixels over 28 configurations; famb-spike-mask; wanna mask-rotate): at any angle that is not
//!   a whole turn, a room pixel `(px, py)` maps back to the sprite by `dx = px - X`,
//!   `dy = py - Y` (`X`, `Y` the position rounded half to even), then
//!   `u = (dx cos a - dy sin a) / sx + ox` and `v = (dx sin a + dy cos a) / sy + oy` in binary64
//!   (no degree table: `sin 180` is about 1.2e-16, which is why OpenGMK's 180 and 270 degree
//!   spikes have 539 and 538 pixels, not 544), sampling `(floor(u), floor(v))`. The pixel counts
//!   only inside the instance's reported bbox ([`super::bbox::instance_box`] places that box).
//!   Angle 0 keeps the exact integer path below, which the same rule reduces to.
//! - **Scale** other than ±1 (C3, Design): a room pixel at offset `u` samples the sprite pixel
//!   `floor(u / |scale|)`, and the box is exactly the set of offsets that sample inside the
//!   mask. Scale 0 has no pixels. Order: scale and mirror first, then rotation.
//!

use crate::def::IRect;
use crate::error::SimError;
use crate::num::{Real, math, to_int_trunc};

/// Placement transform of one mask: integer origin in room space, sprite origin, scale, angle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Xform {
    /// Rounded room position of the instance origin.
    pub at: (i64, i64),
    /// Sprite origin.
    pub origin: (i32, i32),
    /// `image_xscale`.
    pub xscale: Real,
    /// `image_yscale`.
    pub yscale: Real,
    /// `image_angle`.
    pub angle: Real,
}

/// Whether `angle` is a whole number of turns (the exact integer path; any other angle samples
/// through the rotation of COL-058). Errors on a non-finite angle.
pub fn unrotated(angle: Real) -> Result<bool, SimError> {
    if !angle.is_finite() {
        return Err(SimError::non_finite("image_angle"));
    }
    Ok(angle.get().rem_euclid(360.0) == 0.0)
}

/// An integral f64 as i64, or `Overflow`.
pub(crate) fn int_of(v: f64, what: &str) -> Result<i64, SimError> {
    to_int_trunc(Real::new(v)).map_err(|_| SimError::overflow(what))
}

/// Checked `a + b`.
pub(crate) fn add(a: i64, b: i64) -> Result<i64, SimError> {
    a.checked_add(b)
        .ok_or_else(|| SimError::overflow("collision coordinate"))
}

/// Checked `a - b`.
pub(crate) fn sub(a: i64, b: i64) -> Result<i64, SimError> {
    a.checked_sub(b)
        .ok_or_else(|| SimError::overflow("collision coordinate"))
}

/// Checked `-a`.
fn neg(a: i64) -> Result<i64, SimError> {
    a.checked_neg()
        .ok_or_else(|| SimError::overflow("collision coordinate"))
}

/// True for a scale of exactly 1 or -1.
fn unit(s: Real) -> bool {
    s == Real::ONE || s == -Real::ONE
}

/// Room offsets covered by sprite offsets `lo..=hi` under `scale`, or `None` when none are
/// (scale 0, or a fractional scale that maps the whole range below one pixel).
fn axis_range(lo: i64, hi: i64, scale: Real) -> Result<Option<(i64, i64)>, SimError> {
    if !scale.is_finite() {
        return Err(SimError::non_finite("image scale"));
    }
    let s = scale.get();
    if s == 0.0 {
        return Ok(None);
    }
    let (a, b) = if unit(scale) {
        (lo, hi)
    } else {
        let m = s.abs();
        let hi1 = add(hi, 1)?;
        // u samples floor(u / m); the u with floor(u / m) in [lo, hi] are
        // ceil(lo * m) ..= ceil((hi + 1) * m) - 1.
        let a = int_of((lo as f64 * m).ceil(), "scaled mask box")?;
        let b = sub(int_of((hi1 as f64 * m).ceil(), "scaled mask box")?, 1)?;
        if b < a {
            return Ok(None);
        }
        (a, b)
    };
    if s < 0.0 {
        Ok(Some((neg(b)?, neg(a)?)))
    } else {
        Ok(Some((a, b)))
    }
}

/// The sprite offset a room offset `u` samples on one axis (inverse of [`axis_range`]), or
/// `None` for scale 0.
fn axis_sample(u: i64, scale: Real) -> Result<Option<i64>, SimError> {
    if !scale.is_finite() {
        return Err(SimError::non_finite("image scale"));
    }
    let s = scale.get();
    if s == 0.0 {
        return Ok(None);
    }
    let u = if s < 0.0 { neg(u)? } else { u };
    if unit(scale) {
        return Ok(Some(u));
    }
    let v = (u as f64 / s.abs()).floor();
    Ok(Some(int_of(v, "scaled mask sample")?))
}

/// The offset box (relative to the placed origin) that a sprite-space box covers, or `None`
/// when it covers no pixel. Unrotated masks only: a rotated one is placed by its reported box
/// (`bbox::instance_box`, COL-058).
pub fn offset_box(b: IRect, xf: &Xform) -> Result<Option<IRect>, SimError> {
    if !unrotated(xf.angle)? {
        return Err(SimError::invariant("offset_box of a rotated mask"));
    }
    let ox = i64::from(xf.origin.0);
    let oy = i64::from(xf.origin.1);
    let Some(x) = axis_range(sub(b.left, ox)?, sub(b.right, ox)?, xf.xscale)? else {
        return Ok(None);
    };
    let Some(y) = axis_range(sub(b.top, oy)?, sub(b.bottom, oy)?, xf.yscale)? else {
        return Ok(None);
    };
    Ok(Some(IRect {
        left: x.0,
        top: y.0,
        right: x.1,
        bottom: y.1,
    }))
}

/// A sprite-space box mapped to room space. A box that covers no pixel (scale 0) comes back
/// with `left > right`.
pub fn map_box(b: IRect, xf: &Xform) -> Result<IRect, SimError> {
    match offset_box(b, xf)? {
        Some(o) => Ok(IRect {
            left: add(o.left, xf.at.0)?,
            top: add(o.top, xf.at.1)?,
            right: add(o.right, xf.at.0)?,
            bottom: add(o.bottom, xf.at.1)?,
        }),
        None => Ok(IRect {
            left: 0,
            top: 0,
            right: -1,
            bottom: -1,
        }),
    }
}

/// The sprite-space pixel that a room pixel samples, or `None` when no sprite pixel maps there
/// (scale 0). The caller checks the result against the mask's box.
pub fn map_pixel(x: i64, y: i64, xf: &Xform) -> Result<Option<(i64, i64)>, SimError> {
    let dx = sub(x, xf.at.0)?;
    let dy = sub(y, xf.at.1)?;
    if !unrotated(xf.angle)? {
        return rotated_sample(dx, dy, xf);
    }
    let (Some(su), Some(sv)) = (axis_sample(dx, xf.xscale)?, axis_sample(dy, xf.yscale)?) else {
        return Ok(None);
    };
    Ok(Some((
        add(su, i64::from(xf.origin.0))?,
        add(sv, i64::from(xf.origin.1))?,
    )))
}

/// COL-058: the sprite pixel a room offset `(dx, dy)` samples under rotation and scale, or
/// `None` for scale 0.
fn rotated_sample(dx: i64, dy: i64, xf: &Xform) -> Result<Option<(i64, i64)>, SimError> {
    let (sx, sy) = (xf.xscale, xf.yscale);
    if !sx.is_finite() || !sy.is_finite() {
        return Err(SimError::non_finite("image scale"));
    }
    if sx.get() == 0.0 || sy.get() == 0.0 {
        return Ok(None);
    }
    #[allow(clippy::cast_precision_loss, reason = "room offsets are far below 2^53")]
    let (dx, dy) = (Real::new(dx as f64), Real::new(dy as f64));
    let a = crate::num::degtorad(xf.angle);
    let (c, s) = (math::cos(a), math::sin(a));
    let ox = Real::new(f64::from(xf.origin.0));
    let oy = Real::new(f64::from(xf.origin.1));
    let u = (dx * c - dy * s) / sx + ox;
    let v = (dx * s + dy * c) / sy + oy;
    Ok(Some((
        int_of(u.get().floor(), "rotated mask sample")?,
        int_of(v.get().floor(), "rotated mask sample")?,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xf(scale: (f64, f64), angle: f64) -> Xform {
        Xform {
            at: (100, 200),
            origin: (17, 23),
            xscale: Real::new(scale.0),
            yscale: Real::new(scale.1),
            angle: Real::new(angle),
        }
    }

    const KID: IRect = IRect {
        left: 12,
        top: 11,
        right: 22,
        bottom: 31,
    };

    fn rect(l: i64, t: i64, r: i64, b: i64) -> IRect {
        IRect {
            left: l,
            top: t,
            right: r,
            bottom: b,
        }
    }

    #[test]
    fn mirror_keeps_the_kid_box() {
        assert_eq!(
            map_box(KID, &xf((1.0, 1.0), 0.0)).unwrap(),
            rect(95, 188, 105, 208)
        );
        assert_eq!(
            map_box(KID, &xf((-1.0, 1.0), 0.0)).unwrap(),
            rect(95, 188, 105, 208)
        );
        assert_eq!(
            map_box(KID, &xf((1.0, -1.0), 0.0)).unwrap(),
            rect(95, 192, 105, 212)
        );
    }

    /// COL-058: rotation samples through binary64 trig from the rounded position, `u` and `v`
    /// floored after the sprite origin is added.
    #[test]
    fn rotation_samples_through_binary64_trig() {
        let t = xf((1.0, 1.0), 90.0);
        assert_eq!(map_pixel(101, 200, &t).unwrap(), Some((17, 24)));
        let t = xf((1.0, 1.0), 180.0);
        assert_eq!(map_pixel(100, 201, &t).unwrap(), Some((17, 22)));
        let t = xf((2.0, 1.0), 45.0);
        // u = (4 cos 45 - 0) / 2 + 17 = 18.41..., v = (4 sin 45) + 23 = 25.82...
        assert_eq!(map_pixel(104, 200, &t).unwrap(), Some((18, 25)));
        assert_eq!(map_pixel(104, 200, &xf((0.0, 1.0), 45.0)).unwrap(), None);
        assert!(matches!(
            unrotated(Real::new(f64::NAN)),
            Err(SimError::NonFinite { .. })
        ));
        assert!(unrotated(Real::new(-360.0)).unwrap());
    }

    #[test]
    fn map_pixel_inverts_map_box_corners() {
        for scale in [
            (1.0, 1.0),
            (-1.0, 1.0),
            (1.0, -1.0),
            (-1.0, -1.0),
            (2.0, 0.5),
            (-0.5, 3.0),
        ] {
            for angle in [0.0, 360.0] {
                let t = xf(scale, angle);
                let b = map_box(KID, &t).unwrap();
                for y in b.top - 2..=b.bottom + 2 {
                    for x in b.left - 2..=b.right + 2 {
                        let inside = (b.left..=b.right).contains(&x) && (b.top..=b.bottom).contains(&y);
                        let (sx, sy) = map_pixel(x, y, &t).unwrap().unwrap();
                        let hits =
                            (KID.left..=KID.right).contains(&sx) && (KID.top..=KID.bottom).contains(&sy);
                        assert_eq!(inside, hits, "scale {scale:?} angle {angle} at ({x}, {y})");
                    }
                }
            }
        }
    }

    #[test]
    fn fractional_scale_and_zero_scale() {
        let spike = rect(0, 0, 31, 31);
        let t = Xform {
            at: (0, 0),
            origin: (0, 0),
            xscale: Real::new(0.5),
            yscale: Real::new(0.5),
            angle: Real::ZERO,
        };
        assert_eq!(map_box(spike, &t).unwrap(), rect(0, 0, 15, 15));
        assert_eq!(map_pixel(15, 15, &t).unwrap(), Some((30, 30)));
        let t2 = Xform {
            xscale: Real::new(2.0),
            ..t
        };
        assert_eq!(map_box(spike, &t2).unwrap(), rect(0, 0, 63, 15));
        let zero = Xform {
            xscale: Real::ZERO,
            ..t
        };
        let b = map_box(spike, &zero).unwrap();
        assert!(b.left > b.right);
        assert_eq!(map_pixel(0, 0, &zero).unwrap(), None);
    }
}
