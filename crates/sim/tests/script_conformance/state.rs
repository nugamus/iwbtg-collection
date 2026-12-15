//! Globals and progress flags in the script API (#1384): `global_get`, `global_set`, `flag`
//! and `set_flag` over the one global store (#997), with flags saved in the save slot. Part of
//! the conformance module, so it runs on every CI target.

use iwbtg_sim::rules::sound::SoundModel;
use std::collections::BTreeSet;

use iwbtg_sim::def::{GameDef, ScriptDef, ScriptId, VarId};
use iwbtg_sim::events::EventKind;
use iwbtg_sim::flags;
use iwbtg_sim::hash::state_hash;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::save::{Checkpoint, SavedPosition, load_into, save_now};
use iwbtg_sim::script::validate::validate;
use iwbtg_sim::script::{ScriptHost, ScriptRuntime};
use iwbtg_sim::world::{Ctx, InstId, SpawnInit, Value, World};

use crate::state_support::{G, game, with};

const SCRIPT: &str = r#"
fn user(n) {
    let n = to_int(n);
    if n == 0 {
        global_set("score", 5.0);
        set_flag("met", true);
    } else if n == 1 {
        this.res = global_get("score") + global.score;
    } else if n == 2 {
        this.res = if flag("met") { 1.0 } else { 0.0 };
    } else if n == 3 {
        set_flag("met", false);
    } else if n == 4 {
        set_flag("met", 1);
    } else if n == 5 {
        this.res = if flag("never") { 1.0 } else { 0.0 };
    } else if n == 6 {
        global_set("flag:raw", 1.0);
        this.res = if flag("raw") { 1.0 } else { 0.0 };
    }
}
"#;

const RES: VarId = VarId(90);

/// The fixture with the script on the block kind and a `res` variable to read results through.
fn scripted() -> (G, RunnerRules, ScriptRuntime) {
    let mut g = game(|_| {});
    g.def.scripts.push(ScriptDef {
        name: "scripts/state.rhai".into(),
        source: SCRIPT.into(),
    });
    g.def.kinds[g.block.0 as usize].script = Some(ScriptId(0));
    g.def.var_names.insert("res".into(), RES);
    let issues = validate(&g.def);
    assert!(
        issues.is_empty(),
        "the validator accepts the state API: {issues:?}"
    );
    let rules = RunnerRules::default();
    let scripts = ScriptRuntime::new(&g.def, &rules).expect("scripts compile");
    (g, rules, scripts)
}

fn user(
    def: &GameDef,
    rules: &RunnerRules,
    scripts: &ScriptRuntime,
    w: &mut World,
    me: InstId,
    n: u8,
) -> Result<(), String> {
    let mut ctx = Ctx {
        def,
        rules,
        w,
        scripts,
        sound_model: Some(SoundModel::Stub),
    };
    scripts
        .on_event(&mut ctx, me, &EventKind::User(n))
        .map(|_| ())
        .map_err(|e| e.message)
}

/// Spawns through the scripted runtime: the kind carries a script, so its Create needs the host.
fn spawn_scripted(
    g: &G,
    rules: &RunnerRules,
    scripts: &ScriptRuntime,
    w: &mut World,
    kind: iwbtg_sim::def::KindId,
    x: f64,
    y: f64,
) -> InstId {
    let mut ctx = Ctx {
        def: &g.def,
        rules,
        w,
        scripts,
        sound_model: Some(SoundModel::Stub),
    };
    ctx.spawn(
        kind,
        iwbtg_sim::num::Real::new(x),
        iwbtg_sim::num::Real::new(y),
        SpawnInit::default(),
    )
    .expect("spawn")
}

fn res(w: &World, me: InstId) -> f64 {
    match w.get(me).expect("block").vars.get(&RES) {
        Some(Value::Real(r)) => r.get(),
        other => panic!("no res: {other:?}"),
    }
}

/// #1384: `global_get`/`global_set` are the same store as `global.<name>`, so a write through
/// one form reads through the other.
#[test]
fn global_functions_share_the_dot_form() {
    let (g, rules, scripts) = scripted();
    let mut w = World::new(g.play, 1);
    let me = spawn_scripted(&g, &rules, &scripts, &mut w, g.block, 10.0, 10.0);
    user(&g.def, &rules, &scripts, &mut w, me, 0).expect("write");
    user(&g.def, &rules, &scripts, &mut w, me, 1).expect("read both forms");
    assert_eq!(res(&w, me), 10.0, "global_get and global.score read the same 5");
}

/// #1384: a flag is a global in the reserved `flag:` namespace — the one global store, not a
/// second one — so writing it through `global_set` makes `flag(name)` true.
#[test]
fn a_flag_is_a_global_in_the_reserved_namespace() {
    let (g, rules, scripts) = scripted();
    let mut w = World::new(g.play, 1);
    let me = spawn_scripted(&g, &rules, &scripts, &mut w, g.block, 10.0, 10.0);
    assert!(!flags::get(&g.def, &w, "met"), "unset is false");

    user(&g.def, &rules, &scripts, &mut w, me, 0).expect("set");
    assert!(flags::get(&g.def, &w, "met"));
    assert!(
        w.var_names.contains_key("flag:met"),
        "the flag is an interned global"
    );
    user(&g.def, &rules, &scripts, &mut w, me, 2).expect("read the flag");
    assert_eq!(res(&w, me), 1.0);

    let before = state_hash(&w);
    user(&g.def, &rules, &scripts, &mut w, me, 3).expect("clear");
    assert!(!flags::get(&g.def, &w, "met"), "false removes the global");
    assert_ne!(state_hash(&w), before, "flags are hashed state");

    // The number form follows the run's GML truth rule (1 is true).
    user(&g.def, &rules, &scripts, &mut w, me, 4).expect("number form");
    assert!(flags::get(&g.def, &w, "met"));
    // An untouched flag is false, not an init-policy error.
    user(&g.def, &rules, &scripts, &mut w, me, 5).expect("unset flag");
    assert_eq!(res(&w, me), 0.0);
    // A raw write to `flag:raw` through the globals API is the same flag.
    user(&g.def, &rules, &scripts, &mut w, me, 6).expect("raw global write");
    assert!(flags::get(&g.def, &w, "raw"));
    assert_eq!(res(&w, me), 1.0);
}

/// #1384: a save carries the true flags and a load sets them again; a flag set after the save
/// is not in the save and a load clears it, like the boss and item words.
#[test]
fn a_flag_survives_save_and_load() {
    let (g, rules, scripts) = scripted();
    let mut w = World::new(g.play, 1);
    let me = spawn_scripted(&g, &rules, &scripts, &mut w, g.block, 10.0, 10.0);
    let kid = spawn_scripted(&g, &rules, &scripts, &mut w, g.kid, 100.0, 200.0);
    user(&g.def, &rules, &scripts, &mut w, me, 0).expect("set met");
    user(&g.def, &rules, &scripts, &mut w, me, 6).expect("set raw");
    assert!(flags::get(&g.def, &w, "met") && flags::get(&g.def, &w, "raw"));

    with(&g, &mut w, |c| {
        save_now(c, kid, SavedPosition::XyBase100Bytes, None).expect("save")
    });
    let slot = w.save().cloned().expect("a slot");
    assert_eq!(
        slot.flags,
        BTreeSet::from(["met".to_owned(), "raw".to_owned()]),
        "the slot carries the true flag names"
    );

    // The checkpoint is what a save file or a replay's FromSave carries: it survives a round
    // trip through bytes, including a format 1 payload with no flags.
    let checkpoint = Checkpoint::from_slot(&g.def, &slot).expect("checkpoint");
    assert_eq!(checkpoint.flags, slot.flags);
    let decoded = Checkpoint::decode(&checkpoint.encode().expect("encode")).expect("decode");
    assert_eq!(decoded, checkpoint);
    let reloaded = decoded.to_slot(&g.def).expect("to_slot");
    assert_eq!(reloaded.flags, slot.flags);

    // A flag set after the save is not in the slot and a load drops it; a saved flag is set
    // again even when the loading world does not have it.
    flags::set(&g.def, &mut w, "late", true).expect("a flag after the save");
    assert!(flags::get(&g.def, &w, "late"));

    let mut w2 = World::new(g.play, 1);
    flags::set(&g.def, &mut w2, "late", true).expect("a stale flag in the loading world");
    assert!(!flags::get(&g.def, &w2, "met"));
    with(&g, &mut w2, |c| load_into(c, &reloaded).expect("load"));
    assert!(flags::get(&g.def, &w2, "met"), "the saved flag is back");
    assert!(flags::get(&g.def, &w2, "raw"));
    assert!(
        !flags::get(&g.def, &w2, "late"),
        "a flag the save lacks is cleared"
    );
}

/// #1384: `global_set` and `set_flag` change state, so the validator rejects them in a right
/// operand of `&&`/`||`; the reads are pure and stay allowed.
#[test]
fn the_validator_classifies_the_state_functions() {
    let (mut g, _, _) = scripted();
    for (call, why) in [
        (
            "if this.x > 1.0 || { set_flag(\"x\", true); true } { }",
            "set_flag",
        ),
        (
            "if this.x > 1.0 || { global_set(\"x\", 1.0); true } { }",
            "global_set",
        ),
    ] {
        g.def.scripts[0].source = format!("fn step() {{ {call} }}");
        let issues = validate(&g.def);
        assert!(
            issues
                .iter()
                .any(|i| i.message.contains(why) && i.message.contains("changes state")),
            "{call}: {issues:?}"
        );
    }
    g.def.scripts[0].source =
        "fn step() { if this.x > 1.0 || (flag(\"x\") || gm_eq(global_get(\"x\"), 1.0)) { } }".into();
    let issues = validate(&g.def);
    assert!(issues.is_empty(), "the reads are pure: {issues:?}");
}

/// #1384: an empty flag name and too many flags are script errors, not silent growth of the
/// save.
#[test]
fn flag_limits_are_script_errors() {
    let (g, _, _) = scripted();
    let mut w = World::new(g.play, 1);
    let e = flags::set(&g.def, &mut w, "", true).expect_err("empty");
    assert!(e.to_string().contains("flag name is empty"), "{e}");
    for i in 0..flags::MAX_FLAGS {
        flags::set(&g.def, &mut w, &format!("f{i}"), true).expect("within the cap");
    }
    let e = flags::set(&g.def, &mut w, "one_too_many", true).expect_err("past the cap");
    assert!(e.to_string().contains("more than 1024 flags"), "{e}");
    // Clearing an existing flag still works past the cap.
    flags::set(&g.def, &mut w, "f0", false).expect("clear");
}
