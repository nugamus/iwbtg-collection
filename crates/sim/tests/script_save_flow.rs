//! The game's own save in a script (#100): `save_exists`, `delete_save` and `load_game`, the
//! three calls a Classic game's menu uses. A hand-built game with a menu room whose script calls
//! them, run through the real tick pipeline.

use std::sync::Arc;

use iwbtg_sim::builtins;
use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{
    Builtin, ClassMask, EngineKind, KidFamily, KindDef, RoomDef, RoomId, ScriptDef, ScriptId, VarId,
};
use iwbtg_sim::input::InputFrame;
use iwbtg_sim::kid::{self, presets};
use iwbtg_sim::num::Real;
use iwbtg_sim::room::StartPoint;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::save::{SavePrecision, SaveSlot};
use iwbtg_sim::script::ScriptRuntime;
use iwbtg_sim::sound::DllMode;
use iwbtg_sim::stripped::PlayMode;
use iwbtg_sim::world::{SimStatus, Value};
use iwbtg_sim::{Sim, SimOptions};

/// A slot at (40, 120) in `play`, difficulty 2.
fn slot(play: RoomId) -> SaveSlot {
    SaveSlot {
        room: play,
        x: Real::new(40.0),
        y: Real::new(120.0),
        precision: SavePrecision::XyBase100Bytes,
        point: None,
        flipped: false,
        facing: 1,
        difficulty: 2,
        deaths: 0,
        time: 0,
        bosses: 0,
        items: 0,
        clear: false,
        flags: Default::default(),
        saved_globals: Default::default(),
    }
}

/// Rooms: 0 `menu` (start, one scripted object), 1 `play`. The menu object's script is `source`.
/// The menu room has its own kid profile without the play timer, so a load that ran its Create in
/// the menu room (the old behaviour) leaves alarm 0 unset; the saved room's profile arms it.
fn sim(source: &str, start: StartPoint) -> Sim {
    let mut b = GameDefBuilder::new("script-save");
    let tile = b.sprite_rect((32, 32), (0, 0));
    let kid_sprite = b.sprite_rect((11, 21), (5, 12));

    let mut menu_physics = presets::defaults(KidFamily::A1);
    menu_physics.events.create.truncate(1); // create_defaults only: no play timer
    let menu_profile = b.room_physics(menu_physics);
    let mut menu_room = RoomDef::new("menu", 320, 240);
    menu_room.physics = Some(menu_profile);
    let menu_room = b.room(menu_room);
    b.room(RoomDef::new("play", 320, 240));
    b.start_room(menu_room);

    let mut kid_kind = KindDef::new("kid", Builtin::Kid);
    kid_kind.sprite = Some(kid_sprite);
    kid_kind.classes = ClassMask::KID;
    let kid_kind = b.kind(kid_kind);
    b.engine_kind(EngineKind::Kid, kid_kind);

    let mut menu = KindDef::new("menu", Builtin::Block);
    menu.script = Some(ScriptId(0));
    menu.sprite = Some(tile);
    let menu = b.kind(menu);
    b.place(menu_room, menu, 32.0, 32.0).expect("menu object");

    let mut physics = presets::defaults(KidFamily::A1);
    for sprite in [
        &mut physics.sprites.idle,
        &mut physics.sprites.running,
        &mut physics.sprites.jump,
        &mut physics.sprites.fall,
        &mut physics.sprites.sliding,
    ] {
        *sprite = Some(kid_sprite);
    }
    b.physics(physics.clone());

    let mut def = b.build().expect("def");
    def.scripts.push(ScriptDef {
        name: "scripts/menu.rhai".into(),
        source: source.into(),
    });
    def.var_names.insert("hp".into(), VarId(0));
    let rules = RunnerRules::default();
    let scripts = ScriptRuntime::new(&def, &rules).expect("scripts compile");
    for k in &mut def.kinds {
        k.events = if k.base == Builtin::Kid {
            kid::event_set(&physics)
        } else if k.name == "menu" {
            scripts.event_set(ScriptId(0))
        } else {
            builtins::event_set(k.base, &k.clone())
        };
    }

    Sim::new(
        Arc::new(def),
        SimOptions {
            start,
            seed: 1,
            dll_mode: DllMode::Stub,
            mode: PlayMode::Original,
            map: None,
        },
    )
    .expect("sim starts")
}

#[test]
fn save_exists_is_false_without_a_save_and_true_with_the_installed_one() {
    let source = "fn step() { if save_exists() { this.hp = 1.0; } else { this.hp = 2.0; } }";
    let mut none = sim(
        source,
        StartPoint::Room {
            room: RoomId(0),
            difficulty: 0,
        },
    );
    none.step(InputFrame::EMPTY);
    assert_eq!(menu_hp(&none), Some(2.0), "no save installed");

    let mut some = sim(
        source,
        StartPoint::RoomWithSave {
            room: RoomId(0),
            difficulty: 0,
            save: slot(RoomId(1)),
        },
    );
    some.step(InputFrame::EMPTY);
    assert_eq!(menu_hp(&some), Some(1.0), "the client installed a save");
}

#[test]
fn delete_save_drops_the_game_save() {
    let mut s = sim(
        "fn step() { delete_save(); }",
        StartPoint::RoomWithSave {
            room: RoomId(0),
            difficulty: 0,
            save: slot(RoomId(1)),
        },
    );
    assert!(s.world().save.is_some(), "installed before the tick");
    s.step(InputFrame::EMPTY);
    assert_eq!(s.world().save, None, "the script deleted it");
}

#[test]
fn load_game_enters_the_saved_room_at_the_saved_spot() {
    let mut s = sim(
        "fn step() { load_game(); }",
        StartPoint::RoomWithSave {
            room: RoomId(0),
            difficulty: 0,
            save: slot(RoomId(1)),
        },
    );
    s.step(InputFrame::EMPTY);
    assert_eq!(s.world().room, RoomId(1), "the saved room was entered");
    let kid = s.world().kid(&s.rules().tick).expect("the load spawned the kid");
    let inst = s.world().get(kid).expect("kid");
    assert_eq!(
        (inst.m.x().get(), inst.m.y().get()),
        (40.0, 120.0),
        "the kid is at the saved spot"
    );
    assert_eq!(
        s.world().engine.run.difficulty,
        2,
        "the save's difficulty is applied"
    );
    assert!(
        inst.alarms[0].get() > 0.0,
        "the kid's Create ran under the play room's profile (arm_play_timer), not the menu's"
    );
}

#[test]
fn load_game_without_a_save_halts() {
    let mut s = sim(
        "fn step() { load_game(); }",
        StartPoint::Room {
            room: RoomId(0),
            difficulty: 0,
        },
    );
    s.step(InputFrame::EMPTY);
    match &s.world().status {
        SimStatus::Halted(e) => assert!(e.to_string().contains("load_game"), "{e}"),
        other => panic!("load_game with no save did not halt: {other:?}"),
    }
}

/// The menu object's `hp` (the test scripts write it).
fn menu_hp(s: &Sim) -> Option<f64> {
    let id = s
        .world()
        .instances()
        .iter()
        .find(|i| s.def().kind(i.kind).is_some_and(|k| k.name == "menu"))
        .map(|i| i.id)?;
    match s.world().get(id)?.vars.get(&VarId(0)) {
        Some(Value::Real(r)) => Some(r.get()),
        _ => None,
    }
}
