//! Progress flags (#1384; docs/architecture/sim/scripts.md, "State").
//!
//! A flag is a named boolean a script sets once and reads later. Flags are progress, so they
//! live in the save slot: a save carries the names of the true flags, and a load sets them
//! again. The value itself lives in the one global store (#997), as an ordinary global named
//! `flag:<name>`: a GML identifier cannot contain `:`, so a package variable can never collide
//! with a flag, and the flag is hashed, carried across rooms and cleared by the same rules as
//! any global. A second store would be a second source of truth, so there is none.
//!
//! `set_flag(name, true)` writes `flag:<name>` = 1; `set_flag(name, false)` removes it, so the
//! global table holds exactly the true flags and a save scans it for [`names`]. GM8 has no
//! boolean value (`Value` is `Real`, `Str`, `Inst`, `None` or `Array`), so a set flag is 1.0,
//! the GM8 representation of true.

use std::collections::BTreeSet;

use crate::def::GameDef;
use crate::error::SimError;
use crate::num::Real;
use crate::world::{Value, World};

/// The reserved prefix of a flag's global name. `:` cannot appear in a GML identifier, so no
/// package variable collides with a flag.
pub const PREFIX: &str = "flag:";

/// The most flags one save carries. Like the array cap, this bounds a hostile or runaway script
/// instead of letting it grow the save without limit; a port with more progress flags than this
/// needs the cap raised with the reason.
pub const MAX_FLAGS: usize = 1024;

/// The global name a flag is stored under.
#[must_use]
pub fn global_name(flag: &str) -> String {
    format!("{PREFIX}{flag}")
}

/// Whether a stored value is a true flag. `set_flag` writes 1.0; any stored value that is not
/// the unset marker counts, and an absent global is false.
fn truthy(v: Option<&Value>) -> bool {
    matches!(
        v,
        Some(Value::Real(_) | Value::Str(_) | Value::Inst(_) | Value::Array(_))
    )
}

/// Whether the named flag is set.
#[must_use]
pub fn get(def: &GameDef, w: &World, flag: &str) -> bool {
    crate::room::known_var(def, w, &global_name(flag))
        .and_then(|id| w.globals.get(&id))
        .is_some_and(|v| truthy(Some(v)))
}

/// Sets the named flag true or false. A false flag is removed from the store. An empty name or a
/// new flag past [`MAX_FLAGS`] is a script error.
pub fn set(def: &GameDef, w: &mut World, flag: &str, on: bool) -> Result<(), SimError> {
    if flag.is_empty() {
        return Err(SimError::Script {
            message: "a flag name is empty".to_owned(),
        });
    }
    let global = global_name(flag);
    if on {
        if crate::room::known_var(def, w, &global).is_none() && count(def, w) >= MAX_FLAGS {
            return Err(SimError::Script {
                message: format!("more than {MAX_FLAGS} flags"),
            });
        }
        let id = crate::room::run_time_var(def, w, &global)?;
        w.globals.insert(id, Value::Real(Real::ONE));
    } else if let Some(id) = crate::room::known_var(def, w, &global) {
        w.globals.remove(&id);
    }
    Ok(())
}

/// The set flags' names, sorted: what the save slot persists.
#[must_use]
pub fn names(def: &GameDef, w: &World) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (name, id) in def.var_names.iter().chain(w.var_names.iter()) {
        let Some(flag) = name.strip_prefix(PREFIX) else {
            continue;
        };
        if flag.is_empty() {
            continue;
        }
        if w.globals.get(id).is_some_and(|v| truthy(Some(v))) {
            out.insert(flag.to_owned());
        }
    }
    out
}

/// How many flags are set.
fn count(def: &GameDef, w: &World) -> usize {
    names(def, w).len()
}

/// Replaces the world's flags with `flags`, as a load does: a flag the save does not carry is
/// cleared, like the boss and item words. The names come from this build's own writer, so they
/// are already valid.
pub fn restore(def: &GameDef, w: &mut World, flags: &BTreeSet<String>) -> Result<(), SimError> {
    let current = names(def, w);
    for flag in current.difference(flags) {
        set(def, w, flag, false)?;
    }
    for flag in flags {
        set(def, w, flag, true)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flag_global_name_is_namespaced() {
        assert_eq!(global_name("boss_1"), "flag:boss_1");
        assert!(global_name("x").starts_with(PREFIX));
    }

    #[test]
    fn an_absent_or_unset_value_is_false() {
        assert!(!truthy(None));
        assert!(!truthy(Some(&Value::None)));
        assert!(truthy(Some(&Value::Real(Real::ONE))));
    }
}
