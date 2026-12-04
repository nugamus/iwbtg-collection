//! The input API of the script engine (#1185, #1954): `input.held("jump")`,
//! `input.pressed("jump")`, `input.released("jump")`, the raw keys and mouse, and a package's own
//! key bindings.
//!
//! Scripts read the same [`Action`] table the sim reads ([`crate::input::InputFrame`], "the one
//! contract", #1155): an action name is the lowercase name in [`Action::ALL`], never a virtual-key
//! code, and a script cannot set an action bit or renumber one. The three action readers read this
//! tick's frame through [`crate::input_state::InputState::held`],
//! [`pressed`](crate::input_state::InputState::pressed) and
//! [`released`](crate::input_state::InputState::released); the raw-key and mouse readers read the
//! frame's `keyboard_lastkey`/`vk_anykey` and mouse values. All readers are readers: they never
//! derive an edge from held state, never touch the `keyboard_check_direct` latch and never clear
//! the frame.
//!
//! `input.bind(action, key)` is the one writer (#1954): it stores the key a package's controls
//! screen chose for an action in [`crate::input::InputBindings`], which row 0 reads from the next
//! tick on. Persisting the choice is the package's: its save model (`[save] globals`) or a script
//! reads it back at boot.
//!
//! `input` is the fourth handle a script knows by name (`global`, `this`, `d`): the engine's
//! variable resolver hands out [`InputHandle`] for it when no local of that name shadows it, and
//! the compile scope carries the same marker so strict variables accept it.

use std::rc::Rc;

use rhai::{Dynamic, Engine, ImmutableString};

use super::api::runtime_error;
use super::docs::Docs;
use super::host::Shared;
use crate::input::{Action, MouseButton};

type Res<T> = Result<T, Box<rhai::EvalAltResult>>;

/// The name scripts use for the input handle.
pub const INPUT: &str = "input";

/// The script-visible input handle. A unit marker: the frame lives in the world, which the
/// registered functions reach through [`Shared::with_world`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct InputHandle;

/// Every action name, in [`Action::ALL`] order, for an error message.
#[must_use]
pub fn action_names() -> String {
    let names: Vec<&str> = Action::ALL.iter().map(|a| a.name()).collect();
    names.join(", ")
}

/// The action a script named, or a runtime error that lists every action.
///
/// The validator rejects an unknown *literal* name at load time; this is the run-time half for a
/// name a script computes.
pub(crate) fn action_of(name: &str) -> Res<Action> {
    Action::from_name(name).ok_or_else(|| {
        runtime_error(format!(
            "unknown input action \"{name}\": the actions are {}",
            action_names()
        ))
    })
}

/// Every mouse button name, in [`MouseButton::ALL`] order, for an error message.
#[must_use]
pub fn button_names() -> String {
    let names: Vec<&str> = MouseButton::ALL.iter().map(|b| b.name()).collect();
    names.join(", ")
}

/// The mouse button a script named, or a runtime error that lists every button.
pub(crate) fn button_of(name: &str) -> Res<MouseButton> {
    MouseButton::from_name(name).ok_or_else(|| {
        runtime_error(format!(
            "unknown mouse button \"{name}\": the buttons are {}",
            button_names()
        ))
    })
}

/// A key code a script passed to `input.bind` (0 clears the binding).
fn key_of(value: i64) -> Res<u8> {
    u8::try_from(value).map_err(|_| key_error(value))
}

/// [`key_of`] for the float form (a GML number).
#[allow(
    clippy::float_cmp,
    clippy::cast_possible_truncation,
    reason = "a key is a whole virtual-key code from 0 to 255; the range check is just above"
)]
fn float_key(value: f64) -> Res<u8> {
    if !value.is_finite() || value.fract() != 0.0 || !(0.0..=255.0).contains(&value) {
        return Err(key_error(value));
    }
    Ok(value as u8)
}

/// The `input.bind` error for a key outside the whole-number range.
fn key_error(value: impl std::fmt::Display) -> Box<rhai::EvalAltResult> {
    runtime_error(format!(
        "input.bind: the key must be a whole number from 0 to 255, not {value}"
    ))
}

/// Registers the `input` handle's functions and their descriptions.
pub(crate) fn register_input_api(engine: &mut Engine, shared: &Rc<Shared>, docs: &mut Docs) {
    engine.register_type_with_name::<InputHandle>("Input");
    for (name, text, read) in [
        (
            "held",
            "`input.held(action)`: true while the action is down this tick (GML `keyboard_check` on the action's keys). `action` is an action name: left, right, up, down, jump, shoot, restart, suicide, skip, accept, back, menu, pause, mute, reset, extra1, extra2, extra3, extra4. Read only: it never changes the frame, the `keyboard_check_direct` latch or any other state.",
            (|s: &crate::input_state::InputState, a: Action| s.held(a))
                as fn(&crate::input_state::InputState, Action) -> bool,
        ),
        (
            "pressed",
            "`input.pressed(action)`: true on the tick the action's key went down (GML `keyboard_check_pressed` on the action's keys). `action` is an action name (see `held`). Read only; it does not consume the `keyboard_check_direct` latch.",
            (|s: &crate::input_state::InputState, a: Action| s.pressed(a))
                as fn(&crate::input_state::InputState, Action) -> bool,
        ),
        (
            "released",
            "`input.released(action)`: true on the tick the action's key went up (GML `keyboard_check_released` on the action's keys). `action` is an action name (see `held`). Read only.",
            (|s: &crate::input_state::InputState, a: Action| s.released(a))
                as fn(&crate::input_state::InputState, Action) -> bool,
        ),
    ] {
        docs.add(name, text);
        let s = Rc::clone(shared);
        engine.register_fn(
            name,
            move |_: InputHandle, action: ImmutableString| -> Res<bool> {
                let a = action_of(&action)?;
                s.with_world(|w, _| read(&w.input, a))
            },
        );
    }
    for (name, text, read) in [
        (
            "mouse_held",
            "`input.mouse_held(button)`: true while the mouse button is down this tick (GML `mouse_check_button`). `button` is `\"left\"` or `\"right\"`. Read only.",
            (|s: &crate::input_state::InputState, b: MouseButton| s.mouse_held(b))
                as fn(&crate::input_state::InputState, MouseButton) -> bool,
        ),
        (
            "mouse_pressed",
            "`input.mouse_pressed(button)`: true on the tick the mouse button went down (GML `mouse_check_button_pressed`). `button` is `\"left\"` or `\"right\"`. Read only.",
            (|s: &crate::input_state::InputState, b: MouseButton| s.mouse_pressed(b))
                as fn(&crate::input_state::InputState, MouseButton) -> bool,
        ),
        (
            "mouse_released",
            "`input.mouse_released(button)`: true on the tick the mouse button went up (GML `mouse_check_button_released`). `button` is `\"left\"` or `\"right\"`. Read only.",
            (|s: &crate::input_state::InputState, b: MouseButton| s.mouse_released(b))
                as fn(&crate::input_state::InputState, MouseButton) -> bool,
        ),
    ] {
        docs.add(name, text);
        let s = Rc::clone(shared);
        engine.register_fn(
            name,
            move |_: InputHandle, button: ImmutableString| -> Res<bool> {
                let b = button_of(&button)?;
                s.with_world(|w, _| read(&w.input, b))
            },
        );
    }
    for (name, text, position) in [
        (
            "mouse_x",
            "`input.mouse_x()`: the mouse's room x in pixels (GML `mouse_x`), the same room space as `this.x`. Read only.",
            (|s: &crate::input_state::InputState| f64::from(s.mouse_x()))
                as fn(&crate::input_state::InputState) -> f64,
        ),
        (
            "mouse_y",
            "`input.mouse_y()`: the mouse's room y in pixels (GML `mouse_y`), the same room space as `this.y`. Read only.",
            (|s: &crate::input_state::InputState| f64::from(s.mouse_y()))
                as fn(&crate::input_state::InputState) -> f64,
        ),
        (
            "last_key",
            "`input.last_key()`: the virtual-key code of the last raw key that went down this tick (GML `keyboard_lastkey`), 0 when none did. A package's controls screen pairs it with `any_key_pressed` to rebind a key. Read only.",
            (|s: &crate::input_state::InputState| f64::from(s.last_key()))
                as fn(&crate::input_state::InputState) -> f64,
        ),
    ] {
        docs.add(name, text);
        let s = Rc::clone(shared);
        engine.register_fn(name, move |_: InputHandle| -> Res<f64> {
            s.with_world(|w, _| position(&w.input))
        });
    }
    docs.add(
        "any_key_pressed",
        "`input.any_key_pressed()`: true when any raw key went down this tick, bound to an action or not (GML `keyboard_check_pressed(vk_anykey)`). Read only.",
    );
    let s = Rc::clone(shared);
    engine.register_fn("any_key_pressed", move |_: InputHandle| -> Res<bool> {
        s.with_world(|w, _| w.input.any_key_pressed())
    });
    docs.add(
        "binding",
        "`input.binding(action)`: the virtual-key code bound to `action` (see `held` for the names), 0 when it has none. A script binding set with `input.bind` wins; otherwise it is the engine's default key. Read only.",
    );
    let s = Rc::clone(shared);
    engine.register_fn(
        "binding",
        move |_: InputHandle, action: ImmutableString| -> Res<f64> {
            let a = action_of(&action)?;
            s.with_world(|w, _| f64::from(w.input_bindings.key(a).map_or(0, u8::from)))
        },
    );
    docs.add(
        "bind",
        "`input.bind(action, key)`: binds the virtual-key code `key` (0 to 255; 0 clears the binding) to `action`. The action's input now comes from that key from the next tick on, replacing whatever the player's client bindings gave it; an action without a binding keeps the client's map. This is how a package's own controls screen rebinds its keys. Persist the key in the package's save model if it must outlive the run.",
    );
    let s = Rc::clone(shared);
    engine.register_fn(
        "bind",
        move |_: InputHandle, action: ImmutableString, key: i64| -> Res<()> {
            let a = action_of(&action)?;
            let key = key_of(key)?;
            s.with_world(|w, _| w.input_bindings.bind(a, key))
        },
    );
    let s = Rc::clone(shared);
    engine.register_fn(
        "bind",
        move |_: InputHandle, action: ImmutableString, key: f64| -> Res<()> {
            let a = action_of(&action)?;
            let key = float_key(key)?;
            s.with_world(|w, _| w.input_bindings.bind(a, key))
        },
    );
}

/// The `input` handle in the engine's variable resolver: `Dynamic::from(InputHandle)`.
pub fn dynamic() -> Dynamic {
    Dynamic::from(InputHandle)
}
