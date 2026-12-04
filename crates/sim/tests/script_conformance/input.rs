//! The input API in the script host (#1185): `input.held`, `input.pressed` and
//! `input.released` read the latched [`InputFrame`] over the shared [`Action`] table. Part of
//! the conformance module, so it runs on every CI target.

use iwbtg_sim::def::{GameDef, ScriptDef, ScriptId, VarId};
use iwbtg_sim::events::EventKind;
use iwbtg_sim::input::{Action, InputFrame, KEY_WORDS, MouseButton, vk};
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::rules::sound::SoundModel;
use iwbtg_sim::script::validate::validate;
use iwbtg_sim::script::{ScriptHost, ScriptRuntime};
use iwbtg_sim::world::{Ctx, InstId, SpawnInit, Value, World};

use crate::state_support::{G, game};

const SCRIPT: &str = r#"
fn user(n) {
    let n = to_int(n);
    if n == 0 { this.res = if input.held("jump") { 1.0 } else { 0.0 }; }
    else if n == 1 { this.res = if input.pressed("jump") { 1.0 } else { 0.0 }; }
    else if n == 2 { this.res = if input.released("jump") { 1.0 } else { 0.0 }; }
    else if n == 3 { let bad = "jup" + "m"; this.res = if input.held(bad) { 1.0 } else { 0.0 }; }
    else if n == 4 { this.res = if input.held("JUMP") { 1.0 } else { 0.0 }; }
    else if n == 5 { this.res = input.mouse_x(); }
    else if n == 6 { this.res = input.mouse_y(); }
    else if n == 7 { this.res = input.last_key(); }
    else if n == 8 { this.res = if input.any_key_pressed() { 1.0 } else { 0.0 }; }
    else if n == 9 { this.res = input.binding("jump"); }
    else if n == 10 { input.bind("jump", 75.0); }
    else if n == 11 { input.bind("jump", 0.0); }
    else if n == 12 { this.res = if input.mouse_pressed("left") { 1.0 } else { 0.0 }; }
    else if n == 13 { this.res = if input.mouse_released("right") { 1.0 } else { 0.0 }; }
    else if n == 14 { this.res = if input.mouse_held("left") { 1.0 } else { 0.0 }; }
    else if n == 15 { let bad = "ba" + "d"; this.res = if input.mouse_pressed(bad) { 1.0 } else { 0.0 }; }
}
"#;

const RES: VarId = VarId(91);

fn scripted() -> (G, RunnerRules, ScriptRuntime) {
    let mut g = game(|_| {});
    g.def.scripts.push(ScriptDef {
        name: "scripts/input.rhai".into(),
        source: SCRIPT.into(),
    });
    g.def.kinds[g.block.0 as usize].script = Some(ScriptId(0));
    g.def.var_names.insert("res".into(), RES);
    let issues = validate(&g.def);
    assert!(
        issues.is_empty(),
        "the validator accepts the input API: {issues:?}"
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

fn spawn(g: &G, rules: &RunnerRules, scripts: &ScriptRuntime, w: &mut World) -> InstId {
    let mut ctx = Ctx {
        def: &g.def,
        rules,
        w,
        scripts,
        sound_model: Some(SoundModel::Stub),
    };
    ctx.spawn(
        g.block,
        iwbtg_sim::num::Real::new(10.0),
        iwbtg_sim::num::Real::new(10.0),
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

/// The three readers see the same frame the sim reads: held, pressed and released are the
/// frame's own bits, not edges the script derives.
#[test]
fn the_readers_see_the_latched_frame() {
    let (g, rules, scripts) = scripted();
    let mut w = World::new(g.play, 1);
    let me = spawn(&g, &rules, &scripts, &mut w);

    w.input.latch(InputFrame {
        held: Action::Jump.bit(),
        pressed: Action::Jump.bit(),
        released: 0,
        ..InputFrame::EMPTY
    });
    user(&g.def, &rules, &scripts, &mut w, me, 0).expect("held");
    assert_eq!(res(&w, me), 1.0, "jump is held");
    user(&g.def, &rules, &scripts, &mut w, me, 1).expect("pressed");
    assert_eq!(res(&w, me), 1.0, "jump was pressed this tick");
    user(&g.def, &rules, &scripts, &mut w, me, 2).expect("released");
    assert_eq!(res(&w, me), 0.0, "jump was not released");

    w.input.latch(InputFrame {
        held: 0,
        pressed: 0,
        released: Action::Jump.bit(),
        ..InputFrame::EMPTY
    });
    user(&g.def, &rules, &scripts, &mut w, me, 2).expect("released");
    assert_eq!(res(&w, me), 1.0, "jump was released this tick");
    user(&g.def, &rules, &scripts, &mut w, me, 0).expect("held");
    assert_eq!(res(&w, me), 0.0, "jump is up");
}

/// A reader is a reader: reading `pressed` does not consume the `keyboard_check_direct` latch,
/// which only a built-in's direct read takes.
#[test]
fn the_readers_do_not_consume_the_direct_latch() {
    let (g, rules, scripts) = scripted();
    let mut w = World::new(g.play, 1);
    let me = spawn(&g, &rules, &scripts, &mut w);
    w.input.latch(InputFrame {
        held: Action::Jump.bit(),
        pressed: Action::Jump.bit(),
        released: 0,
        ..InputFrame::EMPTY
    });
    user(&g.def, &rules, &scripts, &mut w, me, 0).expect("held");
    user(&g.def, &rules, &scripts, &mut w, me, 1).expect("pressed");
    user(&g.def, &rules, &scripts, &mut w, me, 1).expect("pressed again");
    assert!(
        w.input.direct(Action::Jump),
        "the latch is still there for the next direct read"
    );
}

/// An action name is one of [`Action::ALL`]: a computed name that matches nothing is a runtime
/// error that lists every action, and the match ignores ASCII case like `Action::from_name`.
#[test]
fn an_unknown_action_is_an_error_that_lists_every_action() {
    let (g, rules, scripts) = scripted();
    let mut w = World::new(g.play, 1);
    let me = spawn(&g, &rules, &scripts, &mut w);
    w.input.latch(InputFrame {
        held: Action::Jump.bit(),
        pressed: 0,
        released: 0,
        ..InputFrame::EMPTY
    });
    let e = user(&g.def, &rules, &scripts, &mut w, me, 3).expect_err("jupm is no action");
    assert!(e.contains("unknown input action \"jupm\""), "{e}");
    for a in Action::ALL {
        assert!(e.contains(a.name()), "the error lists `{}`: {e}", a.name());
    }
    user(&g.def, &rules, &scripts, &mut w, me, 4).expect("case-insensitive");
    assert_eq!(res(&w, me), 1.0, "`JUMP` is `jump`");
}

/// The validator refuses an unknown *literal* action at load time, with the same list.
#[test]
fn the_validator_refuses_an_unknown_literal_action() {
    let (mut g, _, _) = scripted();
    for src in [
        "fn step() { if input.held(\"jupm\") { } }",
        "fn step() { if input.pressed(\"jupm\") { } }",
        "fn step() { if input.released(\"jupm\") { } }",
    ] {
        g.def.scripts[0].source = src.into();
        let issues = validate(&g.def);
        let hit = issues
            .iter()
            .find(|i| i.message.contains("unknown input action"))
            .unwrap_or_else(|| panic!("{src}: {issues:?}"));
        for a in Action::ALL {
            assert!(hit.message.contains(a.name()), "{src}: {}", hit.message);
        }
    }
    // Every action name is accepted and a computed name is left to the runtime check.
    let all: Vec<String> = Action::ALL.iter().map(|a| format!("\"{}\"", a.name())).collect();
    g.def.scripts[0].source = format!(
        "fn step() {{ let n = \"jump\"; if input.held({}) && input.pressed(n) {{ }} }}",
        all.join(") || input.held(")
    );
    let issues = validate(&g.def);
    assert!(issues.is_empty(), "every action name is valid: {issues:?}");
}

/// The world still starts with an empty frame, so a title room's first tick sees nothing held.
#[test]
fn a_fresh_world_has_no_action_down() {
    let (g, rules, scripts) = scripted();
    let mut w = World::new(g.play, 1);
    let me = spawn(&g, &rules, &scripts, &mut w);
    for n in 0..=2 {
        user(&g.def, &rules, &scripts, &mut w, me, n).expect("read");
        assert_eq!(res(&w, me), 0.0);
    }
}

/// #1954: the raw-key and mouse readers see the frame the client built, in the same room space
/// as `this.x`/`this.y`. They are readers: the frame and the direct latch are unchanged.
#[test]
fn the_mouse_and_raw_key_readers_see_the_frame() {
    let (g, rules, scripts) = scripted();
    let mut w = World::new(g.play, 1);
    let me = spawn(&g, &rules, &scripts, &mut w);
    let mut keys = [0u64; KEY_WORDS];
    keys[75 / 64] |= 1u64 << (75 % 64);
    w.input.latch(InputFrame {
        keys_pressed: keys,
        last_key: 75,
        mouse_x: 120,
        mouse_y: 45,
        mouse_down: MouseButton::Left.bit(),
        mouse_pressed: MouseButton::Left.bit(),
        mouse_released: MouseButton::Right.bit(),
        ..InputFrame::EMPTY
    });
    for (n, expected) in [
        (5, 120.0),
        (6, 45.0),
        (7, 75.0),
        (8, 1.0),
        (12, 1.0),
        (13, 1.0),
        (14, 1.0),
    ] {
        user(&g.def, &rules, &scripts, &mut w, me, n).expect("read");
        assert_eq!(res(&w, me), expected, "user({n})");
    }
    // A bad computed button is a runtime error that lists the buttons.
    let e = user(&g.def, &rules, &scripts, &mut w, me, 15).expect_err("no such button");
    assert!(e.contains("unknown mouse button \"bad\""), "{e}");
    for b in MouseButton::ALL {
        assert!(e.contains(b.name()), "the error lists `{}`: {e}", b.name());
    }
}

/// #1954: `input.binding` reads the key an action has (the engine default until a script binds
/// one) and `input.bind` sets the package's key. Row 0 derives the action from the raw key.
#[test]
fn binding_reads_the_key_and_bind_sets_the_packages_key() {
    let (g, rules, scripts) = scripted();
    let mut w = World::new(g.play, 1);
    let me = spawn(&g, &rules, &scripts, &mut w);
    user(&g.def, &rules, &scripts, &mut w, me, 9).expect("read binding");
    assert_eq!(res(&w, me), f64::from(vk::SHIFT), "jump defaults to Shift");
    user(&g.def, &rules, &scripts, &mut w, me, 10).expect("bind");
    assert_eq!(w.input_bindings.key(Action::Jump), Some(75));
    user(&g.def, &rules, &scripts, &mut w, me, 9).expect("read binding");
    assert_eq!(res(&w, me), 75.0, "the script binding wins");
    user(&g.def, &rules, &scripts, &mut w, me, 11).expect("clear");
    assert_eq!(w.input_bindings.key(Action::Jump), Some(vk::SHIFT));
    assert!(!w.input_bindings.is_bound(Action::Jump), "0 gives it back");
}

/// The validator refuses a literal action or button that names nothing for the new functions.
#[test]
fn the_validator_refuses_unknown_binding_and_button_names() {
    let (mut g, _, _) = scripted();
    for (src, needle) in [
        (
            "fn step() { input.bind(\"jupm\", 75.0); }",
            "unknown input action",
        ),
        (
            "fn step() { let k = input.binding(\"jupm\"); }",
            "unknown input action",
        ),
        (
            "fn step() { if input.mouse_held(\"mid\") { } }",
            "unknown mouse button",
        ),
        (
            "fn step() { if input.mouse_pressed(\"mid\") { } }",
            "unknown mouse button",
        ),
        (
            "fn step() { if input.mouse_released(\"mid\") { } }",
            "unknown mouse button",
        ),
    ] {
        g.def.scripts[0].source = src.into();
        let issues = validate(&g.def);
        assert!(
            issues.iter().any(|i| i.message.contains(needle)),
            "{src}: {issues:?}"
        );
    }
}
