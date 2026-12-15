//! WP9.2 (#342): the script host and the instance API. Scripted kinds on a hand-built world:
//! Create, Step, Alarm and Collision handlers, custom variables, spawn and destroy, errors with
//! a position, the nesting and budget limits, and determinism.

use iwbtg_sim::def::script::ScriptRules;
use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{
    Builtin, ClassMask, GameDef, GroupId, KindDef, KindId, NameId, RoomDef, RoomId, ScriptDef, ScriptId,
    SpriteId, VarId,
};
use iwbtg_sim::events::EventSet;
use iwbtg_sim::hash::state_hash;
use iwbtg_sim::input::InputFrame;
use iwbtg_sim::num::Real;
use iwbtg_sim::output::OutputEvent;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::rules::sound::SoundModel;
use iwbtg_sim::script::{ScriptOutput, ScriptRuntime};
use iwbtg_sim::test_support::tick;
use iwbtg_sim::world::{Ctx, InstId, SimStatus, SpawnInit, Value, World};

struct Fx {
    def: GameDef,
    rules: RunnerRules,
    scripts: ScriptRuntime,
    w: World,
}

/// Kinds: 0 `walker` (script), 1 `target` (script, class package 0), 2 `plain`.
fn fx(source: &str, walker_events: bool) -> Fx {
    fx_rules(source, walker_events, ScriptRules::gm8(true))
}

/// The same fixture under `script_rules` (decision 0005).
fn fx_rules(source: &str, walker_events: bool, script_rules: ScriptRules) -> Fx {
    let mut b = GameDefBuilder::new("wp9");
    let room = b.room(RoomDef::new("room", 320, 240));
    let spr = b.sprite_rect((16, 16), (0, 0));
    // A second sprite and package ids, for the `sprite_index` property (#1724).
    let big = b.sprite_rect((24, 24), (0, 0));
    b.name_sprite(spr, "small");
    b.name_sprite(big, "big");
    // A four-frame sprite, for the draw frame wrap (#1385).
    let four = b.sprite_rect((8, 8), (0, 0));
    b.sprite_frames(four, 4);
    b.name_sprite(four, "four");
    let mut walker = KindDef::new("walker", Builtin::Block);
    walker.script = Some(ScriptId(0));
    walker.sprite = Some(spr);
    let mut target = KindDef::new("target", Builtin::Block);
    target.script = Some(ScriptId(0));
    target.sprite = Some(spr);
    target.classes = ClassMask::package(0).expect("class");
    let plain = KindDef::new("plain", Builtin::Block);
    b.kind(walker);
    b.kind(target);
    b.kind(plain);
    b.start_room(room);
    let mut def = b.build().expect("def");
    def.scripts.push(ScriptDef {
        name: "scripts/walker.rhai".into(),
        source: source.into(),
    });
    def.var_names.insert("hp".into(), VarId(0));
    // Declared but never assigned, so an unset read is not an unknown-name error.
    def.var_names.insert("missing".into(), VarId(1));
    // Room-file instance name and group tables (the read-only `name`/`group` properties).
    def.names.push("walker_a".into());
    def.groups.push("wave_1".into());
    let rules = RunnerRules::default();
    let scripts = ScriptRuntime::new_with_script_rules(&def, &rules, script_rules).expect("scripts compile");
    if walker_events {
        let mut set: EventSet = scripts.event_set(ScriptId(0));
        set.collisions.push(ClassMask::package(0).expect("class"));
        def.kinds[0].events = set.clone();
        def.kinds[1].events = scripts.event_set(ScriptId(0));
    }
    Fx {
        def,
        rules,
        scripts,
        w: World::new(RoomId(0), 42),
    }
}

/// Kinds: 0 `zone` (base `trigger`, script), 1 `kidlike` (inert, class `KID`).
///
/// The trigger built-in's own event set is the kid collision, so that is the event the script's
/// `trigger(name)` runs from. The room-file name table holds `"zone_a"` at [`NameId(0)`].
fn trigger_fx(source: &str) -> Fx {
    let mut b = GameDefBuilder::new("wp9-trigger");
    let room = b.room(RoomDef::new("room", 320, 240));
    let spr = b.sprite_rect((16, 16), (0, 0));
    let mut zone = KindDef::new("zone", Builtin::Trigger);
    zone.script = Some(ScriptId(0));
    zone.sprite = Some(spr);
    zone.events = iwbtg_sim::builtins::event_set(Builtin::Trigger, &zone);
    let mut kidlike = KindDef::new("kidlike", Builtin::Inert);
    kidlike.sprite = Some(spr);
    kidlike.classes = ClassMask::KID;
    b.kind(zone);
    b.kind(kidlike);
    b.start_room(room);
    let mut def = b.build().expect("def");
    def.scripts.push(ScriptDef {
        name: "scripts/zone.rhai".into(),
        source: source.into(),
    });
    def.var_names.insert("hp".into(), VarId(0));
    def.names.push("zone_a".into());
    let rules = RunnerRules::default();
    let scripts = ScriptRuntime::new(&def, &rules).expect("scripts compile");
    Fx {
        def,
        rules,
        scripts,
        w: World::new(RoomId(0), 42),
    }
}

fn spawn_named(f: &mut Fx, kind: u32, name: Option<NameId>) -> InstId {
    spawn_with(f, kind, name, None)
}

fn spawn_with(f: &mut Fx, kind: u32, name: Option<NameId>, group: Option<GroupId>) -> InstId {
    let mut c = f.ctx();
    c.spawn(
        KindId(kind),
        Real::new(0.0),
        Real::new(0.0),
        SpawnInit {
            name,
            group,
            ..Default::default()
        },
    )
    .expect("spawn")
}

fn hp(f: &Fx, id: InstId) -> Option<Real> {
    match f.w.get(id).expect("inst").vars.get(&VarId(0)) {
        Some(Value::Real(r)) => Some(*r),
        None => None,
        other => panic!("hp is {other:?}"),
    }
}

impl Fx {
    fn ctx(&mut self) -> Ctx<'_> {
        Ctx {
            def: &self.def,
            rules: &self.rules,
            w: &mut self.w,
            scripts: &self.scripts,
            sound_model: Some(SoundModel::Stub),
        }
    }

    fn spawn(&mut self, kind: u32, x: f64, y: f64) -> InstId {
        let mut c = self.ctx();
        c.spawn(KindId(kind), Real::new(x), Real::new(y), SpawnInit::default())
            .expect("spawn")
    }

    fn run(&mut self, n: u32) {
        for _ in 0..n {
            let mut c = self.ctx();
            tick::run_tick(&mut c, InputFrame::default()).expect("tick");
        }
    }

    fn x(&self, id: InstId) -> f64 {
        self.w.get(id).expect("inst").m.x().get()
    }

    fn halted(&self) -> Option<String> {
        match &self.w.status {
            SimStatus::Halted(e) => Some(e.to_string()),
            _ => None,
        }
    }
}

const WALKER: &str = r#"
fn create() {
    this.hp = 3.0;
    this.set_alarm(0, 5);
}
fn step() {
    this.x += 1.0;
}
fn alarm(n) {
    if n == 0 {
        this.hp = this.hp + 10;
        this.y = 100.0;
    }
}
fn collide(other) {
    other.x = 200.0;
    emit("hit");
}
"#;

fn run_walker() -> (f64, f64, [u8; 32]) {
    let mut f = fx(WALKER, true);
    let a = f.spawn(0, 10.0, 0.0);
    let b = f.spawn(1, 14.0, 0.0);
    f.run(8);
    assert_eq!(f.halted(), None);
    let hp = match f.w.get(a).expect("a").vars.get(&VarId(0)) {
        Some(iwbtg_sim::world::Value::Real(r)) => r.get(),
        other => panic!("hp is {other:?}"),
    };
    assert!(f.w.output.iter().any(|e| matches!(
        e,
        OutputEvent::Script(ScriptOutput::Emit { name }) if name == "hit"
    )));
    (f.x(b), hp, state_hash(&f.w))
}

#[test]
fn a_draw_is_output_only_and_never_state() {
    let drawing = "fn draw(d) { d.text(\"HI\", #{ x: 10.0, y: 20.0, size: 24.0, colour: \"#ff0000\", alpha: 0.5, align: \"center\" }); }";
    let quiet = "fn step() { }";
    let mut a = fx(drawing, true);
    let mut b = fx(quiet, true);
    a.spawn(0, 0.0, 0.0);
    b.spawn(0, 0.0, 0.0);
    a.run(1);
    b.run(1);

    let calls: Vec<&iwbtg_sim::draw::TextDraw> =
        a.w.output
            .iter()
            .filter_map(|e| match e {
                OutputEvent::Script(ScriptOutput::Draw(iwbtg_sim::draw::Draw::Text(t))) => Some(t),
                _ => None,
            })
            .collect();
    assert_eq!(calls.len(), 1, "one call this tick");
    let t = calls[0];
    assert_eq!(t.text, "HI");
    assert_eq!((t.x.get(), t.y.get(), t.size.get()), (10.0, 20.0, 24.0));
    assert_eq!((t.colour, t.alpha.get()), (0xff_0000, 0.5));
    assert_eq!(
        t.align,
        iwbtg_sim::draw::TextAlign::Centre,
        "the map's `align` is kept for the client; absent means left"
    );
    assert_eq!(
        state_hash(&a.w),
        state_hash(&b.w),
        "a draw is not part of the state"
    );

    a.w.output.clear();
    a.run(1);
    let again =
        a.w.output
            .iter()
            .filter(|e| matches!(e, OutputEvent::Script(ScriptOutput::Draw(_))))
            .count();
    assert_eq!(again, 1, "the next tick draws again and nothing is kept");
}

#[test]
fn a_scripted_draw_event_runs_in_the_draw_slot() {
    let source = "fn draw(d) {\n\
                  d.text(\"D\", #{ x: 1.0, y: 2.0 });\n\
                  d.sprite(\"four\", #{ frame: 5.0, x: 3.0, y: 4.0 });\n\
                  }";
    let mut f = fx(source, true);
    assert!(f.def.kinds[0].events.draw, "fixture event set has draw");
    let id = f.spawn(0, 0.0, 0.0);
    f.run(1);
    assert_eq!(f.halted(), None, "the draw tick halted");
    let texts: Vec<&str> = f
        .w
        .output
        .iter()
        .filter_map(|e| match e {
            OutputEvent::Script(ScriptOutput::Draw(iwbtg_sim::draw::Draw::Text(t))) => Some(t.text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, ["D"], "the draw event runs once in the tick's Draw slot");
    let sprites: Vec<&iwbtg_sim::draw::SpriteDraw> =
        f.w.output
            .iter()
            .filter_map(|e| match e {
                OutputEvent::Script(ScriptOutput::Draw(iwbtg_sim::draw::Draw::Sprite(s))) => Some(s),
                _ => None,
            })
            .collect();
    assert_eq!(sprites.len(), 1);
    assert_eq!((sprites[0].sprite, sprites[0].frame), (SpriteId(2), 1));
    assert_eq!(f.halted(), None);
    // Invisible instances are not drawn, as the engine's Draw event is.
    f.w.output.clear();
    f.w.get_mut(id).expect("walker").visible = false;
    f.run(1);
    assert!(
        !f.w.output
            .iter()
            .any(|e| matches!(e, OutputEvent::Script(ScriptOutput::Draw(_)))),
        "an invisible instance does not draw"
    );
}

#[test]
fn a_sprite_draw_is_output_only_and_wraps_its_frame() {
    let drawing = "fn draw(d) { d.sprite(\"four\", #{ frame: 5.0, x: 10.0, y: 20.0, xscale: 2.0, yscale: -1.0, angle: 90.0, colour: \"#00ff00\", alpha: 0.25 }); }";
    let quiet = "fn step() { }";
    let mut a = fx(drawing, true);
    let mut b = fx(quiet, true);
    a.spawn(0, 0.0, 0.0);
    b.spawn(0, 0.0, 0.0);
    a.run(1);
    b.run(1);

    let calls: Vec<&iwbtg_sim::draw::SpriteDraw> =
        a.w.output
            .iter()
            .filter_map(|e| match e {
                OutputEvent::Script(ScriptOutput::Draw(iwbtg_sim::draw::Draw::Sprite(s))) => Some(s),
                _ => None,
            })
            .collect();
    assert_eq!(calls.len(), 1, "one call this tick");
    let s = calls[0];
    assert_eq!(s.sprite, SpriteId(2), "the `four` sprite");
    assert_eq!(s.frame, 1, "frame 5 wraps into the four frames");
    assert_eq!((s.x.get(), s.y.get()), (10.0, 20.0));
    assert_eq!((s.xscale.get(), s.yscale.get(), s.angle.get()), (2.0, -1.0, 90.0));
    assert_eq!((s.colour, s.alpha.get()), (0x00_ff00, 0.25));
    assert_eq!(
        state_hash(&a.w),
        state_hash(&b.w),
        "a draw is not part of the state"
    );
}

#[test]
fn a_draw_with_a_bad_map_is_an_error() {
    for (source, message) in [
        ("fn draw(d) { d.text(\"a\", #{}); }", "`x`"),
        ("fn draw(d) { d.text(\"a\", #{ x: 0.0 }); }", "`y`"),
        (
            "fn draw(d) { d.text(\"a\", #{ x: 0.0, y: 0.0, colour: \"red\" }); }",
            "`colour`",
        ),
        (
            "fn draw(d) { d.text(\"a\", #{ x: 0.0, y: 0.0, size: 0.0 }); }",
            "`size`",
        ),
        (
            "fn draw(d) { d.text(\"a\", #{ x: 0.0, y: 0.0, align: \"middle\" }); }",
            "`align`",
        ),
        (
            "fn draw(d) { d.sprite(\"nope\", #{ x: 0.0, y: 0.0 }); }",
            "unknown sprite",
        ),
        ("fn draw(d) { d.sprite(\"small\", #{}); }", "`x`"),
        (
            "fn draw(d) { d.sprite(\"small\", #{ x: 0.0, y: 0.0, frame: 1.5 }); }",
            "`frame`",
        ),
        (
            "fn draw(d) { d.sprite(\"small\", #{ x: 0.0, y: 0.0, alpha: 2.0 }); }",
            "`alpha`",
        ),
    ] {
        let mut f = fx(source, true);
        f.spawn(0, 0.0, 0.0);
        f.run(1);
        let halted = f.halted().expect("a bad draw halts the sim");
        assert!(halted.contains(message), "{halted}");
    }
}

#[test]
fn create_step_alarm_and_collide_run_and_are_deterministic() {
    let (bx, hp, h1) = run_walker();
    // Collide moved `target` away on the first tick; its own step then added 1 per tick.
    assert!(bx >= 200.0, "target x = {bx}");
    assert_eq!(hp, 13.0, "Create set 3, alarm[0] added 10");
    let (_, _, h2) = run_walker();
    assert_eq!(h1, h2, "two runs hash the same");
}

#[test]
fn spawn_destroy_instances_and_exists() {
    let src = r#"
fn create() {
    let p = instance_create("plain", 5, 6, #{ });
    this.hp = p;
    let all = instances("plain");
    if all.len() != 1 { throw "instances"; }
    if !exists(p) { throw "exists"; }
    destroy(p);
    if exists(p) { throw "still exists"; }
}
fn step() { if this.kind != "walker" { throw "kind"; } }
"#;
    let mut f = fx(src, true);
    let a = f.spawn(0, 0.0, 0.0);
    assert_eq!(f.halted(), None);
    f.run(2);
    assert_eq!(f.halted(), None);
    assert!(f.w.exists(a));
}

#[test]
fn a_script_reads_the_room_file_name_and_group() {
    let src = r#"
fn create() {
    if this.name == "walker_a" && this.group == "wave_1" { this.hp = 5.0; }
}
"#;
    let mut f = fx(src, false);
    let id = spawn_with(&mut f, 0, Some(NameId(0)), Some(GroupId(0)));
    assert_eq!(f.halted(), None);
    assert_eq!(hp(&f, id), Some(Real::new(5.0)));
}

#[test]
fn an_instance_without_a_name_or_group_reads_unit() {
    let src = r#"
fn create() {
    if this.name == () && this.group == () { this.hp = 3.0; }
}
"#;
    let mut f = fx(src, false);
    let id = spawn_with(&mut f, 0, None, None);
    assert_eq!(f.halted(), None);
    assert_eq!(hp(&f, id), Some(Real::new(3.0)));
}

#[test]
fn a_named_trigger_runs_its_trigger_handler_with_the_name() {
    let src = "fn trigger(name) {\n    if name == \"zone_a\" { this.hp = 7.0; }\n}\n";
    let mut f = trigger_fx(src);
    let zone = spawn_named(&mut f, 0, Some(NameId(0)));
    let _kid = spawn_named(&mut f, 1, None);
    f.run(1);
    assert_eq!(f.halted(), None);
    assert_eq!(hp(&f, zone), Some(Real::new(7.0)));
}

#[test]
fn an_unnamed_trigger_has_no_name_to_pass() {
    let src = "fn trigger(name) { this.hp = 7.0; }";
    let mut f = trigger_fx(src);
    let zone = spawn_named(&mut f, 0, None);
    let _kid = spawn_named(&mut f, 1, None);
    f.run(1);
    assert_eq!(f.halted(), None);
    assert_eq!(hp(&f, zone), None);
}

#[test]
fn a_trigger_kid_collision_maps_to_trigger_not_collide() {
    let src = "fn trigger(name) { this.hp = 7.0; }\nfn collide(other) { this.hp = 99.0; }";
    let mut f = trigger_fx(src);
    let zone = spawn_named(&mut f, 0, Some(NameId(0)));
    let _kid = spawn_named(&mut f, 1, None);
    f.run(1);
    assert_eq!(f.halted(), None);
    assert_eq!(hp(&f, zone), Some(Real::new(7.0)));
}

#[test]
fn a_script_error_halts_with_file_line_and_column() {
    let src = "fn step() {\n    let a = 1.0;\n    this.hp2 = 3.0;\n}\n";
    let mut f = fx(src, true);
    f.spawn(0, 0.0, 0.0);
    f.run(1);
    let e = f.halted().expect("halted");
    assert!(e.contains("scripts/walker.rhai"), "{e}");
    assert!(e.contains("line 3"), "{e}");
    assert!(e.contains("walker"), "{e}");
    assert!(e.contains("tick"), "{e}");
}

#[test]
fn gm8_reads_an_unset_variable_as_zero() {
    let src = "fn create() { this.hp = this.missing + 4.0; }";
    let mut f = fx(src, false);
    let a = f.spawn(0, 0.0, 0.0);
    assert_eq!(f.halted(), None);
    assert_eq!(
        f.w.get(a).expect("a").vars.get(&VarId(0)),
        Some(&iwbtg_sim::world::Value::Real(Real::new(4.0)))
    );
}

#[test]
fn standard_unset_read_halts_with_the_source_span() {
    let src = "fn create() {\n    this.hp = this.missing + 4.0;\n}\n";
    let mut f = fx_rules(src, false, ScriptRules::standard());
    let mut c = f.ctx();
    let r = c.spawn(KindId(0), Real::new(0.0), Real::new(0.0), SpawnInit::default());
    assert!(r.is_err(), "Create must fail");
    let e = f.halted().expect("halted");
    assert!(e.contains("variable `missing` is not set"), "{e}");
    assert!(e.contains("scripts/walker.rhai"), "{e}");
    assert!(e.contains("line 2"), "{e}");
    assert!(e.contains("position"), "{e}");
}

#[test]
fn the_xia_switch_keeps_the_error_without_the_typed_model() {
    // `gm8` with `uninit_reads_zero = false` (xia) errors, as it did, and does not become
    // the standard model by accident.
    let mut f = fx_rules(
        "fn create() {\n    this.hp = this.missing + 4.0;\n}\n",
        false,
        ScriptRules::gm8(false),
    );
    let mut c = f.ctx();
    let r = c.spawn(KindId(0), Real::new(0.0), Real::new(0.0), SpawnInit::default());
    assert!(r.is_err(), "Create must fail");
    let e = f.halted().expect("halted");
    assert!(e.contains("variable `missing` is not set"), "{e}");
}

#[test]
fn gm8_stores_a_bool_as_a_real() {
    let src = "fn create() { this.hp = true; }";
    let mut f = fx(src, false);
    let a = f.spawn(0, 0.0, 0.0);
    assert_eq!(f.halted(), None);
    assert_eq!(
        f.w.get(a).expect("a").vars.get(&VarId(0)),
        Some(&iwbtg_sim::world::Value::Real(Real::ONE))
    );
}

/// `hp` holds [1, 2, 3]; a step script then writes the bare name `this.hp = 9.0`.
fn bare_write_over_an_array(rules: ScriptRules) -> Option<iwbtg_sim::world::Value> {
    use iwbtg_sim::world::Value;
    let src = "fn step() { this.hp = 9.0; }";
    let mut f = fx_rules(src, true, rules);
    let a = f.spawn(0, 0.0, 0.0);
    let arr = Value::array(vec![
        Value::Real(Real::ONE),
        Value::Real(Real::new(2.0)),
        Value::Real(Real::new(3.0)),
    ])
    .expect("array");
    f.w.get_mut(a).expect("a").vars.insert(VarId(0), arr);
    f.run(1);
    assert_eq!(f.halted(), None);
    f.w.get(a).expect("a").vars.get(&VarId(0)).cloned()
}

/// Contract `script/global-array-bare-write` (#1133, research `creation-code.md`, Global arrays,
/// Confirmed by recorder): under `gm8` a bare write to an instance variable that holds an array
/// writes element 0 and keeps the other elements.
#[test]
fn gm8_bare_write_keeps_the_other_array_elements() {
    use iwbtg_sim::world::Value;
    assert_eq!(
        bare_write_over_an_array(ScriptRules::gm8(true)),
        Some(Value::Array(vec![
            Value::Real(Real::new(9.0)),
            Value::Real(Real::new(2.0)),
            Value::Real(Real::new(3.0)),
        ]))
    );
}

/// The standard value model replaces the value, as assignment does everywhere else.
#[test]
fn standard_bare_write_replaces_an_array() {
    assert_eq!(
        bare_write_over_an_array(ScriptRules::standard()),
        Some(iwbtg_sim::world::Value::Real(Real::new(9.0)))
    );
}

#[test]
fn standard_refuses_to_silently_erase_a_bool_into_a_real() {
    let src = "fn create() { this.hp = true; }";
    let mut f = fx_rules(src, false, ScriptRules::standard());
    let mut c = f.ctx();
    let r = c.spawn(KindId(0), Real::new(0.0), Real::new(0.0), SpawnInit::default());
    assert!(r.is_err(), "Create must fail");
    let e = f.halted().expect("halted");
    assert!(e.contains("cannot hold a bool"), "{e}");
    assert!(e.contains("scripts/walker.rhai"), "{e}");
}

#[test]
fn a_real_is_not_a_condition_at_run_time() {
    // The validator cannot type a variable statically (a bool variable is a valid condition),
    // so the no-truthiness rule is enforced by the engine: a stored real is not a bool.
    let src = "fn create() { this.hp = 1.0; }\nfn step() { if this.hp { this.x = 5.0; } }";
    let mut f = fx_rules(src, true, ScriptRules::standard());
    f.spawn(0, 0.0, 0.0);
    f.run(1);
    let e = f.halted().expect("halted");
    assert!(e.contains("bool"), "{e}");
}

#[test]
fn a_destroyed_handle_is_an_error_not_a_crash() {
    let src = "fn create() { let p = instance_create(\"plain\", 0, 0); destroy(p); p.x = 1.0; }";
    let mut f = fx(src, true);
    let mut c = f.ctx();
    let r = c.spawn(KindId(0), Real::new(0.0), Real::new(0.0), SpawnInit::default());
    assert!(r.is_err(), "Create failed, so the spawn fails");
    let e = f.halted().expect("halted");
    assert!(e.contains("no longer exists"), "{e}");
}

#[test]
fn a_runaway_loop_halts_the_sim() {
    let src = "fn step() { let i = 0; while true { i += 1; } }";
    let mut f = fx(src, true);
    f.spawn(0, 0.0, 0.0);
    f.run(1);
    let e = f.halted().expect("halted");
    assert!(e.contains("budget"), "{e}");
}

#[test]
fn spawn_chains_stop_at_the_nesting_limit() {
    let src = "fn create() { instance_create(\"walker\", 0, 0); }";
    let mut f = fx(src, true);
    let mut c = f.ctx();
    let r = c.spawn(KindId(0), Real::new(0.0), Real::new(0.0), SpawnInit::default());
    assert!(r.is_err() || c.w.status != SimStatus::Running);
    let e = f.halted().expect("halted");
    assert!(e.contains("nest"), "{e}");
}

#[test]
fn the_rng_is_the_worlds() {
    let src = "fn create() { this.hp = random(1000.0); }";
    let mut f = fx(src, true);
    let a = f.spawn(0, 0.0, 0.0);
    let hp = match f.w.get(a).expect("a").vars.get(&VarId(0)) {
        Some(iwbtg_sim::world::Value::Real(r)) => r.get(),
        other => panic!("hp is {other:?}"),
    };
    let mut g = World::new(RoomId(0), 42);
    let expect = g.rng.random(Real::new(1000.0)).get();
    assert_eq!(hp, expect);
}

#[test]
fn instance_create_and_instances_charge_the_budget() {
    let src = "fn create() { let p = instance_create(\"plain\", 5, 6); let all = instances(\"plain\"); this.hp = to_float(all.len()); }";
    let mut f = fx(src, true);
    f.scripts.begin_tick();
    f.spawn(0, 0.0, 0.0);
    let used = f.scripts.engine().expect("engine").budget().used();
    // 50 for the spawn, 1 for the one instance returned, and a few operations.
    assert!((51..=90).contains(&used), "used {used}");
}

#[test]
fn a_call_may_create_256_instances_and_not_257() {
    let ok = "fn create() { for i in 0..256 { instance_create(\"plain\", 0, 0); } }";
    let mut f = fx(ok, true);
    f.spawn(0, 0.0, 0.0);
    assert_eq!(f.halted(), None);

    let over = "fn create() {\n    for i in 0..257 {\n        instance_create(\"plain\", 0, 0);\n    }\n}\n";
    let mut f = fx(over, true);
    let e = f
        .ctx()
        .spawn(KindId(0), Real::new(0.0), Real::new(0.0), SpawnInit::default())
        .expect_err("the cap stops Create")
        .to_string();
    assert!(
        e.contains("spawn cap exceeded") && e.contains("at most 256 instances"),
        "{e}"
    );
    assert!(
        e.contains("scripts/walker.rhai") && e.contains("line 3") && e.contains("tick 0"),
        "{e}"
    );
}

#[test]
fn the_scripts_may_create_4096_instances_per_tick_and_not_more() {
    let src = "fn step() { for i in 0..256 { instance_create(\"plain\", 0, 0); } }";
    // 16 calls of 256 are exactly 4,096.
    let mut f = fx(src, true);
    for _ in 0..16 {
        f.spawn(0, 0.0, 0.0);
    }
    f.run(1);
    assert_eq!(f.halted(), None);

    let mut f = fx(src, true);
    for _ in 0..17 {
        f.spawn(0, 0.0, 0.0);
    }
    f.run(1);
    let e = f.halted().expect("halted");
    assert!(
        e.contains("at most 4096 instances per tick") && e.contains("tick 0"),
        "{e}"
    );
}

#[test]
fn a_room_may_not_grow_past_50000_live_instances() {
    // 16 calls of 256 are 4,096 a tick, the most the scripts may spawn; 13 ticks pass 50,000.
    let src = "fn step() { for i in 0..256 { instance_create(\"plain\", 0, 0); } }";
    let mut f = fx(src, true);
    for _ in 0..16 {
        f.spawn(0, 0.0, 0.0);
    }
    f.run(12);
    assert_eq!(f.halted(), None, "12 ticks hold 49,152 + 16 instances");
    f.run(1);
    let e = f.halted().expect("halted");
    assert!(
        e.contains("instance cap exceeded") && e.contains("50000 live instances"),
        "{e}"
    );
}

#[test]
fn scripts_play_sounds_and_music_and_shake() {
    use iwbtg_sim::def::{SoundDef, SoundKind};
    use iwbtg_sim::sound::SoundOutput;
    let src = "fn step() { play_sound(\"boom\"); play_music(\"song\"); shake(5, 2.5); }\n\
               fn alarm(n) { stop_music(); }";
    let mut f = fx(src, true);
    for (name, kind) in [("boom", SoundKind::Normal), ("song", SoundKind::Multimedia)] {
        f.def.sounds.push(SoundDef {
            name: name.into(),
            kind,
            length_ticks: 100,
            volume: Real::new(1.0),
            pan: Real::new(0.0),
        });
    }
    f.scripts = ScriptRuntime::new(&f.def, &f.rules).expect("scripts compile");
    f.spawn(0, 0.0, 0.0);
    f.run(1);
    assert_eq!(f.halted(), None);
    let out = &f.w.output;
    assert!(
        out.iter()
            .any(|e| matches!(e, OutputEvent::Sound(SoundOutput::Play { looping: false, .. })))
    );
    assert!(
        out.iter()
            .any(|e| matches!(e, OutputEvent::Sound(SoundOutput::Play { looping: true, .. })))
    );
    assert!(
        out.iter()
            .any(|e| matches!(e, OutputEvent::Script(ScriptOutput::Shake { ticks: 5, .. })))
    );
    // An unknown name halts the sim with the name in the error.
    let mut f = fx("fn step() { play_sound(\"nope\"); }", true);
    f.spawn(0, 0.0, 0.0);
    f.run(1);
    assert!(f.halted().expect("halted").contains("unknown sound `nope`"));
}

/// `fx` with a second room `other` (#731).
fn fx_two_rooms(source: &str) -> Fx {
    let mut f = fx(source, true);
    f.def.rooms.push(RoomDef::new("other", 320, 240));
    f.scripts = ScriptRuntime::new(&f.def, &f.rules).expect("scripts compile");
    f
}

#[test]
fn scripts_request_room_changes() {
    for (src, room) in [
        ("fn step() { room_goto(\"other\"); }", 1),
        ("fn step() { room_goto_next(); }", 1),
        ("fn step() { room_restart(); }", 0),
    ] {
        let mut f = fx_two_rooms(src);
        f.spawn(0, 0.0, 0.0);
        f.run(1);
        assert_eq!(f.halted(), None, "{src}");
        assert_eq!(f.w.room, RoomId(room), "{src}");
        assert!(f.w.pending.is_empty(), "{src}: the change ran at row 15");
    }
    // From the second room, previous goes back to the first.
    let mut f = fx_two_rooms("fn step() { room_goto_previous(); }");
    f.w.room = RoomId(1);
    f.spawn(0, 0.0, 0.0);
    f.run(1);
    assert_eq!(f.halted(), None);
    assert_eq!(f.w.room, RoomId(0));
    // The last request of the handler wins (R13).
    let mut f = fx_two_rooms("fn step() { room_goto_next(); room_restart(); }");
    f.spawn(0, 0.0, 0.0);
    f.run(1);
    assert_eq!(f.w.room, RoomId(0));
    // No room before the first one fails the tick at row 15; an unknown room halts the sim.
    let mut f = fx_two_rooms("fn step() { room_goto_previous(); }");
    f.spawn(0, 0.0, 0.0);
    let mut c = f.ctx();
    let e = tick::run_tick(&mut c, InputFrame::default()).expect_err("no previous room");
    assert!(e.to_string().contains("no room before room 0"), "{e}");
    let mut f = fx_two_rooms("fn step() { room_goto(\"nope\"); }");
    f.spawn(0, 0.0, 0.0);
    f.run(1);
    assert!(f.halted().expect("halted").contains("unknown room `nope`"));
}

/// `room()` (#1789) reads the current room's package id and follows a room change.
#[test]
fn room_reads_the_current_room_name() {
    let mut f = fx_two_rooms("fn step() { this.hp = room(); }");
    let id = f.spawn(0, 0.0, 0.0);
    let name = |f: &Fx| match f.w.get(id).expect("inst").vars.get(&VarId(0)) {
        Some(Value::Str(s)) => s.clone(),
        other => panic!("the var is {other:?}"),
    };
    f.run(1);
    assert_eq!(f.halted(), None);
    assert_eq!(name(&f), "room", "the first room");
    f.w.room = RoomId(1);
    f.run(1);
    assert_eq!(f.halted(), None);
    assert_eq!(name(&f), "other", "the read follows the room change");
}

/// `global.triggered` is the engine's `MechGlobals` value (the `trigger` built-in's
/// `global_last` model, kaenbyou): a script reads and writes the same value the built-in keeps,
/// not a second copy in `World::globals`.
#[test]
fn global_triggered_is_the_engine_mechanic_global() {
    let src = "fn create() { global.triggered = 5.0; }\n\
               fn step() { this.hp = global.triggered; }";
    let mut f = fx(src, true);
    let id = f.spawn(0, 0.0, 0.0);
    assert_eq!(f.w.engine.mech.global_triggered, Real::new(5.0));
    f.run(1);
    assert_eq!(hp(&f, id), Some(Real::new(5.0)), "the step reads 5");
    // A trigger built-in's write is visible to the script on the next tick.
    f.w.engine.mech.global_triggered = Real::new(9.0);
    f.run(1);
    assert_eq!(hp(&f, id), Some(Real::new(9.0)));
    // There is one source of truth: no plain `triggered` global was interned by the write.
    assert!(
        !f.w.globals.values().any(|v| *v == Value::Real(Real::new(5.0))),
        "the write did not go to a second global"
    );
}

/// #1742: `global.difficulty` is the engine's `RunGlobals::difficulty`, so a Classic menu's
/// script choice reaches every built-in that reads the difficulty (bow gating, save points,
/// difficulty rows), and a script reads whatever a start point, a warp or a save load set.
#[test]
fn global_difficulty_is_the_engine_difficulty() {
    let src = "fn create() { global.difficulty = 2.0; }\n\
               fn step() { this.hp = global.difficulty; }";
    let mut f = fx(src, true);
    let id = f.spawn(0, 0.0, 0.0);
    assert_eq!(f.halted(), None);
    assert_eq!(f.w.engine.run.difficulty, 2);
    f.run(1);
    assert_eq!(hp(&f, id), Some(Real::new(2.0)));
    // One source of truth: a value another path sets is what the script reads.
    f.w.engine.run.difficulty = 3;
    f.run(1);
    assert_eq!(hp(&f, id), Some(Real::new(3.0)));
    // `global_set` is the same write.
    let src = "fn create() { global_set(\"difficulty\", 4.0); }";
    let mut f = fx(src, false);
    f.spawn(0, 0.0, 0.0);
    assert_eq!(f.halted(), None);
    assert_eq!(f.w.engine.run.difficulty, 4);
}

/// #1742: the script write uses the rule a ranked start's `difficulty` and room creation
/// code's `set_global` use — a whole number from 0 to 255 — and a refused value changes
/// neither the engine difficulty nor the global table.
#[test]
fn global_difficulty_refuses_a_value_the_engine_cannot_take() {
    for bad in ["1.5", "-1.0", "256.0"] {
        let src = format!("fn step() {{ global.difficulty = {bad}; }}");
        let mut f = fx(&src, true);
        f.spawn(0, 0.0, 0.0);
        f.run(1);
        let err = f.halted().expect("halted");
        assert!(
            err.contains("global.difficulty sets the engine difficulty: a whole number from 0 to 255"),
            "{bad}: {err}"
        );
        assert_eq!(f.w.engine.run.difficulty, 0, "{bad}");
        assert!(
            f.w.globals.is_empty(),
            "{bad}: the refused write interned a global"
        );
    }
}

/// #1724: `sprite_index` reads the kind's sprite as a package id and writes another one. The
/// setter is GML `sprite_index =`: an `image_index` at or past the new sprite's frame count
/// resets to 0, and clearing with `()` keeps the index.
#[test]
fn sprite_index_reads_the_kind_sprite_and_writes_another() {
    let src = r#"
fn create() {
    if this.sprite_index != "small" { throw "the kind's sprite"; }
    this.sprite_index = "big";
    if this.sprite_index != "big" { throw "the write did not stick"; }
    this.image_index = 5.0;
    this.sprite_index = "big";
    if this.image_index != 0.0 { throw "an index past the frame count did not reset"; }
    this.image_index = 2.0;
    this.sprite_index = ();
    if this.sprite_index != () || this.image_index != 2.0 { throw "clear keeps the index"; }
    this.sprite_index = "big";
}
"#;
    let mut f = fx(src, true);
    let id = f.spawn(0, 0.0, 0.0);
    assert_eq!(f.halted(), None);
    assert_eq!(
        f.w.get(id).expect("walker").img.sprite(),
        Some(SpriteId(1)),
        "the instance draws the sprite the script set"
    );
    // An unknown sprite is a script error.
    let mut f = fx("fn step() { this.sprite_index = \"nope\"; }", true);
    f.spawn(0, 0.0, 0.0);
    f.run(1);
    assert!(
        f.halted().expect("halted").contains("unknown sprite `nope`"),
        "{:?}",
        f.halted()
    );
}

/// #1724: `instance_create`'s map sets `sprite_index` before the new instance's Create runs, so
/// Create already reads it.
#[test]
fn instance_create_map_sets_sprite_index_before_create() {
    let src = r#"
fn create() {
    if this.kind == "walker" {
        instance_create("target", 5.0, 6.0, #{ sprite_index: "big" });
    } else if this.sprite_index == "big" {
        this.hp = 7.0;
    } else {
        throw "the map's sprite was not set before Create";
    }
}
"#;
    let mut f = fx(src, true);
    let walker = f.spawn(0, 0.0, 0.0);
    assert_eq!(f.halted(), None);
    let target =
        f.w.iter_alive()
            .map(|i| i.id)
            .find(|id| *id != walker)
            .expect("the spawned target");
    assert_eq!(hp(&f, target), Some(Real::new(7.0)));
    assert_eq!(f.w.get(target).expect("target").img.sprite(), Some(SpriteId(1)));
}

/// #1724: the sprite is part of the hashed instance state, so a run that changes it is
/// reproducible and a run that keeps another sprite cannot share its hash.
#[test]
fn sprite_index_is_hashed_and_deterministic() {
    let big = "fn step() { this.sprite_index = \"big\"; }";
    let small = "fn step() { this.sprite_index = \"small\"; }";
    let mut a = fx(big, true);
    let id = a.spawn(0, 0.0, 0.0);
    a.run(3);
    let mut b = fx(big, true);
    b.spawn(0, 0.0, 0.0);
    b.run(3);
    let mut c = fx(small, true);
    c.spawn(0, 0.0, 0.0);
    c.run(3);
    assert_eq!(a.halted(), None);
    assert_eq!(a.w.get(id).expect("walker").img.sprite(), Some(SpriteId(1)));
    assert_eq!(state_hash(&a.w), state_hash(&b.w), "the same run hashes the same");
    assert_ne!(
        state_hash(&a.w),
        state_hash(&c.w),
        "the sprite is part of the instance state"
    );
}
