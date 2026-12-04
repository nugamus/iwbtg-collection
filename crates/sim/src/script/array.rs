//! Stored arrays and globals in scripts (#997; docs/format/script-host.md, "Arrays and
//! globals").
//!
//! A variable that holds an array ([`Value::Array`]) reads as a [`VarArray`]: a copy of the
//! stored elements with the GM index rules (`this.pattern[3]`, `global.flags[i]`). Rhai's own
//! arrays read negative indices from the end and never grow, and Rhai does not let a host
//! replace their indexer, so a stored array is its own type. Writing an element through a
//! variable (`this.pattern[3] = 9.0`) changes the copy and Rhai writes the copy back through the
//! variable's setter; `let a = this.pattern; a[0] = 1.0;` changes only `a` (the GML 8 copy rule).
//!
//! `global` is a script variable bound to the [`Globals`] handle: `global.<name>` reads and
//! writes the run's globals (`World::globals`) by name.

use std::rc::Rc;

use rhai::{Array, Dynamic, Engine, FuncRegistration, ImmutableString};

use super::api::runtime_error;
use super::budget::cost;
use super::docs::Docs;
use super::host::{Host, Shared};
use super::inst::Inst;
use crate::def::script::{InitPolicy, ScriptRules, ValueModel};
use crate::error::SimError;
use crate::num::Real;
use crate::world::{MAX_ARRAY_SIZE, Value, World, assign_bare, set_element};

type Res<T> = Result<T, Box<rhai::EvalAltResult>>;

/// The name scripts use for the globals handle.
pub const GLOBAL: &str = "global";

/// The engine mechanic global scripts see through the `global` handle. `global.triggered` is the
/// `trigger` built-in's `global_last` model, kept in `MechGlobals` (kaenbyou).
const MECH_TRIGGERED: &str = "triggered";

/// The engine's difficulty (`RunGlobals::difficulty`): `global.difficulty` reads and writes it,
/// not a separate copy in `World::globals` (#1742), so a Classic menu's choice reaches the
/// built-ins that read the difficulty, and a save load or warp shows the value it set.
const ENGINE_DIFFICULTY: &str = "difficulty";

/// The save slot (`RunGlobals::slot`): `global.savenum` reads and writes it, not a separate copy
/// in `World::globals`, so a menu's chosen slot reaches `load_game`/`delete_save` and the next
/// save point (#100).
const ENGINE_SAVENUM: &str = "savenum";

/// A stored array as a script sees it: a copy of the elements, indexed by the GM rules.
///
/// It carries the run's [`Shared`] and script rules so a `for v in a` loop converts each element
/// exactly as an index read does (#1383): the init policy for an unset element, and the copy
/// charge for a nested array. `push`/`pop` use the same conversion.
#[derive(Clone)]
pub struct VarArray {
    /// The copied elements.
    pub items: Vec<Value>,
    /// The run's host, for converting an element while iterating or popping it.
    shared: Rc<Shared>,
    /// The run's script rules, saved so iteration needs no fallible host lookup.
    rules: ScriptRules,
}

impl std::fmt::Debug for VarArray {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("VarArray").field(&self.items).finish()
    }
}

/// `for v in a` over a stored array (#1383). Each element is converted as an index read, so an
/// unset element follows the init policy and a nested array's copy is charged when reached.
pub struct VarArrayIter {
    items: std::vec::IntoIter<Value>,
    shared: Rc<Shared>,
    rules: ScriptRules,
    next: usize,
}

impl Iterator for VarArrayIter {
    type Item = Res<Dynamic>;

    fn next(&mut self) -> Option<Self::Item> {
        let v = self.items.next()?;
        let i = self.next;
        self.next += 1;
        Some(value_to_dynamic(
            &self.shared,
            Some(&v),
            self.rules,
            &format!("array element {i}"),
        ))
    }
}

impl IntoIterator for VarArray {
    type Item = Res<Dynamic>;
    type IntoIter = VarArrayIter;

    fn into_iter(self) -> Self::IntoIter {
        VarArrayIter {
            items: self.items.into_iter(),
            shared: self.shared,
            rules: self.rules,
            next: 0,
        }
    }
}

/// The handle behind `global`: reads and writes go to the run's globals.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Globals;

fn sim_err(e: SimError) -> Box<rhai::EvalAltResult> {
    runtime_error(e.to_string())
}

/// All elements of `items`, nested arrays included: what copying it costs.
fn deep_len(items: &[Value]) -> u64 {
    items
        .iter()
        .map(|v| 1 + v.as_array().map_or(0, deep_len))
        .fold(0u64, u64::saturating_add)
}

/// Charges the copy of `items` to the tick budget (`budget::COSTS`, `index$get$`).
fn charge_copy(s: &Shared, items: &[Value]) -> Res<()> {
    s.charge(cost("index$get$").1.saturating_mul(deep_len(items)))
}

fn script_rules(s: &Shared) -> Res<ScriptRules> {
    s.host
        .get()
        .map(|h| h.script_rules)
        .ok_or_else(|| runtime_error("arrays need a game (no script host)"))
}

/// The value of a variable or an element for a script. `what` names it in an error
/// ("variable `hp`", "array element 3"). An unset one follows the run's init policy.
pub(super) fn value_to_dynamic(
    s: &Rc<Shared>,
    v: Option<&Value>,
    rules: ScriptRules,
    what: &str,
) -> Res<Dynamic> {
    match v {
        Some(Value::Real(r)) => Ok(Dynamic::from_float(r.get())),
        Some(Value::Str(s)) => Ok(Dynamic::from(ImmutableString::from(s.as_str()))),
        Some(Value::Inst(i)) => Ok(Dynamic::from(Inst(*i))),
        Some(Value::None) | None => match rules.init {
            InitPolicy::Zero => Ok(Dynamic::from_float(0.0)),
            InitPolicy::Error => Err(runtime_error(format!("{what} is not set"))),
        },
        Some(Value::Array(items)) => {
            charge_copy(s, items)?;
            Ok(Dynamic::from(VarArray {
                items: items.clone(),
                shared: Rc::clone(s),
                rules,
            }))
        }
    }
}

/// A script value as a stored [`Value`]. `name` names the variable in an error. A Rhai array
/// and a [`VarArray`] become [`Value::Array`], at most [`MAX_ARRAY_SIZE`] elements.
pub(super) fn dynamic_to_value(s: &Shared, d: &Dynamic, rules: ScriptRules, name: &str) -> Res<Value> {
    if d.is_unit() {
        return Ok(Value::None);
    }
    if let Ok(b) = d.as_bool() {
        return match rules.values {
            // GM8 has no bool value: a bool is the real 1.0/0.0 (Confirmed).
            ValueModel::Gm8 => Ok(Value::Real(if b { Real::ONE } else { Real::ZERO })),
            // The standard model keeps the bool as a bool. The value model cannot carry it
            // yet (world instance state is the entity-model seat's, #1175), so `standard`
            // refuses the silent erasure instead of turning the value into a real.
            ValueModel::Typed => Err(runtime_error(format!(
                "variable `{name}` cannot hold a bool yet under `standard`; \
                 write 1.0/0.0 and test it with gm_bool until the typed value model lands"
            ))),
        };
    }
    if let Ok(f) = super::inst::num(d, name) {
        let r = Real::new(f);
        if !r.is_finite() {
            return Err(sim_err(SimError::non_finite(name.to_owned())));
        }
        return Ok(Value::Real(r));
    }
    if let Some(s) = d.clone().try_cast::<ImmutableString>() {
        return Ok(Value::Str(s.to_string()));
    }
    if let Some(i) = d.clone().try_cast::<Inst>() {
        return Ok(Value::Inst(i.0));
    }
    if let Some(a) = d.read_lock::<VarArray>() {
        charge_copy(s, &a.items)?;
        return Ok(Value::Array(a.items.clone()));
    }
    if let Some(a) = d.read_lock::<Array>() {
        let items = a
            .iter()
            .enumerate()
            .map(|(i, x)| dynamic_to_value(s, x, rules, &format!("{name}[{i}]")))
            .collect::<Res<Vec<Value>>>()?;
        s.charge(cost("index$set$").1.saturating_mul(items.len() as u64))?;
        return Value::array(items).map_err(sim_err);
    }
    if d.is_map() {
        // No stored maps (#791): GM8 has no map variable and no converted game calls `ds_*`.
        return Err(runtime_error(format!(
            "variable `{name}` cannot hold a map: a map lives only inside one call; \
             store an array or one variable per key"
        )));
    }
    Err(runtime_error(format!(
        "variable `{name}` cannot hold a {}",
        d.type_name()
    )))
}

/// An array index under the GM rules: a whole number from 0, below [`MAX_ARRAY_SIZE`].
/// A fractional or negative index is `Unsupported`: what GM8 does with one is OPEN (research
/// `creation-code.md`, "Global arrays"; trace request NUM-ARRAY-IDX).
pub(crate) fn array_index(d: &Dynamic) -> Res<usize> {
    let f = super::inst::num(d, "array index")?;
    if !Real::new(f).is_finite() {
        return Err(sim_err(SimError::non_finite("array index")));
    }
    if f < 0.0 {
        return Err(sim_err(SimError::unsupported(format!(
            "array index {f}: a negative index is OPEN in the GM8 spec (research#130)"
        ))));
    }
    // gm-compare: ok (exact test for a whole index; the fraction is exact, `num::frac`)
    let whole = crate::num::round::frac(Real::new(f)).get() == 0.0;
    if !whole {
        return Err(sim_err(SimError::unsupported(format!(
            "array index {f}: a fractional index is OPEN in the GM8 spec (research#130)"
        ))));
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "f is a whole number from 0; a huge one saturates and fails the cap below"
    )]
    let i = f as usize;
    if i >= MAX_ARRAY_SIZE {
        return Err(sim_err(crate::world::instance::array_cap_error()));
    }
    Ok(i)
}

/// The value of the global `name` for a script: the one read the `global.<name>` indexer and
/// `global_get(name)` share (#1384). An unset global follows the run's init policy.
pub(super) fn global_read(s: &Rc<Shared>, w: &World, host: &Host, name: &str) -> Res<Dynamic> {
    if name == MECH_TRIGGERED {
        // The `trigger` built-in's `global_last` model keeps the shared id in `MechGlobals`,
        // not in `w.globals`; scripts see the same value the trap built-ins read (kaenbyou
        // pathFree/multiplePath).
        return Ok(Dynamic::from_float(w.engine.mech.global_triggered.get()));
    }
    if name == ENGINE_DIFFICULTY {
        // The engine's own value (#1742): whatever a start point, the ranked start's globals,
        // room creation code, a warp or a save load set.
        return Ok(Dynamic::from_float(f64::from(w.engine.run.difficulty)));
    }
    if name == ENGINE_SAVENUM {
        // The slot `load_game`, `delete_save` and the next save point act on (#100).
        return Ok(Dynamic::from_float(f64::from(w.engine.run.slot)));
    }
    let v = crate::room::known_var(&host.def, w, name).and_then(|id| w.globals.get(&id));
    value_to_dynamic(s, v, host.script_rules, &format!("global `{name}`"))
}

/// Writes the global `name`, the one write the `global.<name>` indexer and `global_set(name, v)`
/// share (#1384). A new name gets a run-time id, as GML creates a global on assignment.
pub(super) fn global_write(s: &Rc<Shared>, w: &mut World, host: &Host, name: &str, v: &Dynamic) -> Res<()> {
    if name == MECH_TRIGGERED {
        let r = Real::new(super::inst::num(v, name)?);
        if !r.is_finite() {
            return Err(sim_err(SimError::non_finite(name.to_owned())));
        }
        w.engine.mech.global_triggered = r;
        return Ok(());
    }
    let value = dynamic_to_value(s, v, host.script_rules, name)?;
    if name == ENGINE_DIFFICULTY {
        // The same rule a ranked start's `difficulty` and room creation code's `set_global` use
        // (#568, #1742). Validate before interning a var id, so a refused write changes nothing.
        match crate::run_globals::difficulty_of(&value) {
            Some(d) => w.engine.run.difficulty = d,
            None => {
                return Err(runtime_error(
                    "global.difficulty sets the engine difficulty: a whole number from 0 to 255",
                ));
            }
        }
    }
    if name == ENGINE_SAVENUM {
        // The slot the save calls act on (#100). Validate before storing, like the difficulty.
        match &value {
            Value::Real(r) if r.get().fract() == 0.0 && (0.0..=255.0).contains(&r.get()) => {
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "checked whole and in 0..=255 just above"
                )]
                let slot = r.get() as u8;
                w.engine.run.slot = slot;
            }
            _ => {
                return Err(runtime_error(
                    "global.savenum sets the save slot: a whole number from 0 to 255",
                ));
            }
        }
    }
    let id = crate::room::run_time_var(&host.def, w, name).map_err(sim_err)?;
    match host.script_rules.values {
        ValueModel::Gm8 => assign_bare(&mut w.globals, id, value),
        ValueModel::Typed => {
            w.globals.insert(id, value);
        }
    }
    Ok(())
}

/// Registers stored arrays (`VarArray`) and `global` (`Globals`).
/// The `index$get$`/`index$set$` descriptions are shared with the instance indexers (`inst.rs`).
pub fn register_array_api(engine: &mut Engine, shared: &Rc<Shared>, docs: &mut Docs) {
    engine.register_type_with_name::<VarArray>("VarArray");
    engine.register_type_with_name::<Globals>("Globals");
    // `for v in a` over a stored array (#1383).
    engine.register_iterator_result::<VarArray, Dynamic>();

    // ---- Stored arrays ----
    {
        let s = Rc::clone(shared);
        engine.register_indexer_get(move |a: &mut VarArray, i: Dynamic| -> Res<Dynamic> {
            let i = array_index(&i)?;
            let rules = script_rules(&s)?;
            value_to_dynamic(&s, a.items.get(i), rules, &format!("array element {i}"))
        });
        let s = Rc::clone(shared);
        engine.register_indexer_set(move |a: &mut VarArray, i: Dynamic, v: Dynamic| -> Res<()> {
            let i = array_index(&i)?;
            let rules = script_rules(&s)?;
            let value = dynamic_to_value(&s, &v, rules, &format!("array element {i}"))?;
            // The one growth rule, shared with room creation code (#1382).
            set_element(&mut a.items, i, value).map_err(sim_err)
        });
        docs.add(
            "len",
            "`a.len()` or `len(a)`: the number of elements of an array, a stored one included (an INT).",
        );
        #[allow(clippy::cast_possible_wrap, reason = "at most MAX_ARRAY_SIZE elements")]
        engine.register_fn("len", |a: &mut VarArray| a.items.len() as rhai::INT);
        docs.add(
            "push",
            "`a.push(v)`: appends `v` to a stored array, at most 10,000 elements (a script error past that). `this.pattern.push(v)` writes the grown array back through the variable, like an index assignment; a local copy (`let a = this.pattern`) must be assigned back.",
        );
        engine.register_fn("push", |a: &mut VarArray, v: Dynamic| -> Res<()> {
            if a.items.len() >= MAX_ARRAY_SIZE {
                return Err(sim_err(crate::world::instance::array_cap_error()));
            }
            let value = dynamic_to_value(&a.shared, &v, a.rules, "array element")?;
            a.items.push(value);
            Ok(())
        });
        docs.add(
            "pop",
            "`a.pop()`: removes and returns the last element of a stored array, or `()` when it is empty. `this.pattern.pop()` writes the shorter array back through the variable; a local copy must be assigned back.",
        );
        engine.register_fn("pop", |a: &mut VarArray| -> Res<Dynamic> {
            match a.items.pop() {
                Some(v) => value_to_dynamic(&a.shared, Some(&v), a.rules, "array element"),
                None => Ok(Dynamic::UNIT),
            }
        });
    }

    // ---- Globals: `global.<name>` ----
    {
        let s = Rc::clone(shared);
        engine.register_indexer_get(move |_: &mut Globals, name: ImmutableString| -> Res<Dynamic> {
            s.with_world(|w, host| global_read(&s, w, host, &name))?
        });
        let s = Rc::clone(shared);
        // Pure: `global` is a constant handle, and the write goes to the world, not to it.
        FuncRegistration::new_index_setter()
            .with_purity(true)
            .register_into_engine(
                engine,
                move |_: &mut Globals, name: ImmutableString, v: Dynamic| -> Res<()> {
                    s.with_world(|w, host| global_write(&s, w, host, &name, &v))?
                },
            );
    }
    #[allow(
        deprecated,
        reason = "Rhai marks the volatile variable resolver hook; the pin keeps it stable"
    )]
    engine.on_var(|name, index, _| {
        // `index` is 0 when the parser found no local of that name, so `let global = ..` (and
        // `let input = ..`) still shadows the handle.
        if index != 0 {
            return Ok(None);
        }
        Ok(match name {
            GLOBAL => Some(Dynamic::from(Globals)),
            super::input::INPUT => Some(super::input::dynamic()),
            _ => None,
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indices_follow_the_gm_rules() {
        assert_eq!(array_index(&Dynamic::from_int(3)).ok(), Some(3));
        assert_eq!(array_index(&Dynamic::from_float(3.0)).ok(), Some(3));
        for bad in [-1.0, 1.5, -0.5, 10_000.0, 1e300] {
            assert!(array_index(&Dynamic::from_float(bad)).is_err(), "{bad}");
        }
        assert!(array_index(&Dynamic::from_int(-1)).is_err());
        assert!(array_index(&Dynamic::from(ImmutableString::from("1"))).is_err());
    }

    /// The script path and the room path share one fill rule (#1382): a skipped slot is
    /// `Value::None`, so a read follows the init policy.
    #[test]
    fn a_write_past_the_end_grows_with_unset_elements() {
        let mut items = vec![Value::Real(Real::ONE)];
        set_element(&mut items, 3, Value::Real(Real::ZERO)).unwrap();
        assert_eq!(
            items,
            vec![
                Value::Real(Real::ONE),
                Value::None,
                Value::None,
                Value::Real(Real::ZERO)
            ]
        );
    }

    #[test]
    fn copy_cost_counts_nested_elements() {
        let inner = Value::Array(vec![Value::None, Value::None]);
        assert_eq!(deep_len(&[inner, Value::None]), 4);
    }
}
