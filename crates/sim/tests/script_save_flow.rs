//! The game's own save in a script (#100): `save_exists`, `delete_save` and `load_game`, the
//! three calls a Classic game's menu uses. A hand-built game with a menu room whose script calls
//! them, run through the real tick pipeline.

use iwbtg_sim::rules::sound::SoundModel;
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
use iwbtg_sim::save::{SavePrecision, SaveSlot, SaveSlots};
use iwbtg_sim::script::ScriptRuntime;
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
            sound_model: Some(SoundModel::Stub),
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
            saves: SaveSlots {
                slots: [Some(slot(RoomId(1))), None, None],
            },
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
            saves: SaveSlots {
                slots: [Some(slot(RoomId(1))), None, None],
            },
        },
    );
    assert!(s.world().save().is_some(), "installed before the tick");
    s.step(InputFrame::EMPTY);
    assert_eq!(s.world().save(), None, "the script deleted it");
}

#[test]
fn load_game_enters_the_saved_room_at_the_saved_spot() {
    let mut s = sim(
        "fn step() { load_game(); }",
        StartPoint::RoomWithSave {
            room: RoomId(0),
            difficulty: 0,
            saves: SaveSlots {
                slots: [Some(slot(RoomId(1))), None, None],
            },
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

/// #100: `global.savenum` names the slot `load_game` reads. Three installed slots, each with its
/// own difficulty, deaths and position; slot 2 is loaded and the other two do not leak in.
#[test]
fn load_game_reads_the_slot_global_savenum_names() {
    let mut first = slot(RoomId(1));
    first.x = Real::new(11.0);
    first.difficulty = 1;
    first.deaths = 1;
    let mut second = slot(RoomId(1));
    second.x = Real::new(22.0);
    second.difficulty = 2;
    second.deaths = 2;
    let mut third = slot(RoomId(1));
    third.x = Real::new(33.0);
    third.difficulty = 3;
    third.deaths = 3;
    let mut s = sim(
        "fn step() { global.savenum = 2; load_game(); }",
        StartPoint::RoomWithSave {
            room: RoomId(0),
            difficulty: 0,
            saves: SaveSlots {
                slots: [Some(first), Some(second), Some(third)],
            },
        },
    );
    s.step(InputFrame::EMPTY);
    assert_eq!(s.world().engine.run.difficulty, 2, "slot 2's difficulty");
    assert_eq!(s.world().engine.run.deaths, 2, "slot 2's counters");
    let kid = s.world().kid(&s.rules().tick).expect("the load spawned the kid");
    assert_eq!(
        s.world().get(kid).expect("kid").m.x().get(),
        22.0,
        "slot 2's position"
    );
}

/// #100: `save_info(slot)` is the snapshot a file select draws, for any of the three slots. An
/// empty slot reads as the original's uninitialised values.
#[test]
fn save_info_reads_any_slot_and_an_empty_slot_reads_zero() {
    let mut second = slot(RoomId(1));
    second.deaths = 7;
    second.clear = true;
    let mut s = sim(
        "fn step() { \
             this.hp = save_info(2).deaths + (if save_info(2).clear { 100.0 } else { 0.0 }); \
             if save_info(3).room != \"\" { this.hp = -1.0; } \
         }",
        StartPoint::RoomWithSave {
            room: RoomId(0),
            difficulty: 0,
            saves: SaveSlots {
                slots: [None, Some(second), None],
            },
        },
    );
    s.step(InputFrame::EMPTY);
    assert_eq!(menu_hp(&s), Some(107.0), "slot 2's snapshot");
    assert_eq!(
        s.world().status,
        SimStatus::Running,
        "an empty slot reads as a map with zero fields"
    );
}

/// #100/#1987: `save_info(slot)` also carries the slot's 16 boss and item flags, which a file
/// select draws (bit `k` is `global.boss[k]`); an empty slot reads all false.
#[test]
fn save_info_reads_the_boss_and_item_flags() {
    let mut first = slot(RoomId(1));
    first.bosses = 0b0000_0101;
    first.items = 0b1000_0000;
    let mut s = sim(
        "fn step() { \
             let a = save_info(1); \
             this.hp = if a.bosses[0] { 1.0 } else { 0.0 }; \
             this.hp = this.hp + (if a.bosses[1] { 10.0 } else { 0.0 }); \
             this.hp = this.hp + (if a.bosses[2] { 100.0 } else { 0.0 }); \
             this.hp = this.hp + (if a.items[7] { 1000.0 } else { 0.0 }); \
             if save_info(1).bosses[8] { this.hp = -1.0; } \
             if save_info(2).bosses[0] { this.hp = -1.0; } \
         }",
        StartPoint::RoomWithSave {
            room: RoomId(0),
            difficulty: 0,
            saves: SaveSlots {
                slots: [Some(first), None, None],
            },
        },
    );
    s.step(InputFrame::EMPTY);
    assert_eq!(menu_hp(&s), Some(1101.0), "slot 1's boss and item flags");
}

/// #100: `delete_save` clears the slot `global.savenum` names, not the others.
#[test]
fn delete_save_uses_the_slot_savenum_names() {
    let mut s = sim(
        "fn step() { global.savenum = 2; delete_save(); }",
        StartPoint::RoomWithSave {
            room: RoomId(0),
            difficulty: 0,
            saves: SaveSlots {
                slots: [Some(slot(RoomId(1))), Some(slot(RoomId(1))), None],
            },
        },
    );
    s.step(InputFrame::EMPTY);
    assert!(s.world().saves.slots[0].is_some(), "slot 1 is untouched");
    assert!(s.world().saves.slots[1].is_none(), "slot 2 was deleted");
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
