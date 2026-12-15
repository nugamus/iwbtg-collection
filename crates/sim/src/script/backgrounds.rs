//! Background layers in the script API (#570; docs/format/script-host.md).
//!
//! The GML background variables read and write `World::backgrounds`. A layer is indexed by its
//! place in the room's list (GM slot order); the sim seeds it from the room file on entry and
//! scrolls it once per tick. Like the views, a write changes hashed state, so a replay sees it.

use std::rc::Rc;

use rhai::{Dynamic, Engine};

use super::api::runtime_error;
use super::docs::Docs;
use super::host::Shared;
use super::inst::num;
use super::views::{bool_arg, finite};
use crate::background::Background;
use crate::num::Real;

type Res<T> = Result<T, Box<rhai::EvalAltResult>>;

/// A background index argument for a room with `len` layers.
fn index(d: &Dynamic, len: usize) -> Res<usize> {
    let f = num(d, "background")?;
    // gm-compare: ok (an index is exactly whole or not)
    let whole = crate::num::round::frac(Real::new(f)).get() == 0.0;
    if !Real::new(f).is_finite() || f < 0.0 || !whole {
        return Err(runtime_error(format!(
            "background index {f} is not a whole number"
        )));
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked to be a whole number from 0"
    )]
    let i = f as usize;
    if i >= len {
        return Err(runtime_error(if len == 0 {
            format!("the room has no background {i}")
        } else {
            format!("background {i} does not exist (0 to {})", len - 1)
        }));
    }
    Ok(i)
}

/// Registers `f` as a read `(index) -> real`.
fn real_get(engine: &mut Engine, shared: &Rc<Shared>, name: &'static str, f: fn(&Background) -> Real) {
    let s = Rc::clone(shared);
    engine.register_fn(name, move |i: Dynamic| -> Res<f64> {
        s.with_world(|w, _| {
            let i = index(&i, w.backgrounds.len())?;
            Ok(f(&w.backgrounds[i]).get())
        })?
    });
}

/// Registers `f` as a write `(index, real)`.
fn real_set(
    engine: &mut Engine,
    shared: &Rc<Shared>,
    name: &'static str,
    f: fn(&mut Background) -> &mut Real,
) {
    let s = Rc::clone(shared);
    engine.register_fn(name, move |i: Dynamic, v: Dynamic| -> Res<()> {
        s.with_world(|w, _| {
            let i = index(&i, w.backgrounds.len())?;
            *f(&mut w.backgrounds[i]) = finite(&v, name)?;
            Ok(())
        })?
    });
}

/// Registers the background API on `engine` (from `register_instance_api`, like the views).
#[allow(clippy::too_many_lines, reason = "one registration per script-visible name")]
pub fn register_background_api(engine: &mut Engine, shared: &Rc<Shared>, docs: &mut Docs) {
    for (name, doc, f) in [
        (
            "background_x",
            "`background_x(i)`: the background's top-left x in the room.",
            background_x as fn(&Background) -> Real,
        ),
        (
            "background_y",
            "`background_y(i)`: the background's top-left y in the room.",
            background_y,
        ),
        (
            "background_hspeed",
            "`background_hspeed(i)`: pixels the background moves horizontally per tick.",
            background_hspeed,
        ),
        (
            "background_vspeed",
            "`background_vspeed(i)`: pixels the background moves vertically per tick.",
            background_vspeed,
        ),
    ] {
        docs.add(name, doc);
        real_get(engine, shared, name, f);
    }
    docs.add(
        "background_visible",
        "`background_visible(i)`: whether the background is drawn.",
    );
    let s = Rc::clone(shared);
    engine.register_fn("background_visible", move |i: Dynamic| -> Res<bool> {
        s.with_world(|w, _| {
            let i = index(&i, w.backgrounds.len())?;
            Ok(w.backgrounds[i].visible)
        })?
    });

    for (name, doc, f) in [
        (
            "set_background_x",
            "`set_background_x(i, x)`: moves the background's left edge.",
            set_x as fn(&mut Background) -> &mut Real,
        ),
        (
            "set_background_y",
            "`set_background_y(i, y)`: moves the background's top edge.",
            set_y,
        ),
        (
            "set_background_hspeed",
            "`set_background_hspeed(i, speed)`: sets the background's horizontal speed.",
            set_hspeed,
        ),
        (
            "set_background_vspeed",
            "`set_background_vspeed(i, speed)`: sets the background's vertical speed.",
            set_vspeed,
        ),
    ] {
        docs.add(name, doc);
        real_set(engine, shared, name, f);
    }
    docs.add(
        "set_background_visible",
        "`set_background_visible(i, on)`: shows or hides the background.",
    );
    let s = Rc::clone(shared);
    engine.register_fn(
        "set_background_visible",
        move |i: Dynamic, v: Dynamic| -> Res<()> {
            s.with_world(|w, _| {
                let i = index(&i, w.backgrounds.len())?;
                w.backgrounds[i].visible = bool_arg(&v, "background_visible")?;
                Ok(())
            })?
        },
    );
}

fn background_x(b: &Background) -> Real {
    b.x
}
fn background_y(b: &Background) -> Real {
    b.y
}
fn background_hspeed(b: &Background) -> Real {
    b.hspeed
}
fn background_vspeed(b: &Background) -> Real {
    b.vspeed
}
fn set_x(b: &mut Background) -> &mut Real {
    &mut b.x
}
fn set_y(b: &mut Background) -> &mut Real {
    &mut b.y
}
fn set_hspeed(b: &mut Background) -> &mut Real {
    &mut b.hspeed
}
fn set_vspeed(b: &mut Background) -> &mut Real {
    &mut b.vspeed
}
