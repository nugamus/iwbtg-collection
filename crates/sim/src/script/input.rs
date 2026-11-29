//! The input API of the script engine (#1185): `input.held("jump")`, `input.pressed("jump")`
//! and `input.released("jump")`.
//!
//! Scripts read the same [`Action`] table the sim reads ([`crate::input::InputFrame`], "the one
//! contract", #1155): an action name is the lowercase name in [`Action::ALL`], never a virtual-key
//! code, and a script can neither set an action bit nor renumber one. The three functions read
//! this tick's frame through [`crate::input_state::InputState::held`],
//! [`pressed`](crate::input_state::InputState::pressed) and
//! [`released`](crate::input_state::InputState::released), so they are readers only: they never
//! derive an edge from held state, never touch the `keyboard_check_direct` latch and never clear
//! the frame.
//!
//! `input` is the fourth handle a script knows by name (`global`, `this`, `d`): the engine's
//! variable resolver hands out [`InputHandle`] for it when no local of that name shadows it, and
//! the compile scope carries the same marker so strict variables accept it.

use std::rc::Rc;

use rhai::{Dynamic, Engine, ImmutableString};

use super::api::runtime_error;
use super::docs::Docs;
use super::host::Shared;
use crate::input::Action;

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

/// Registers the `input` handle's three readers and their descriptions.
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
}

/// The `input` handle in the engine's variable resolver: `Dynamic::from(InputHandle)`.
pub fn dynamic() -> Dynamic {
    Dynamic::from(InputHandle)
}
