//! #100: a Classic game whose start room is its own title and save select runs them as ordinary
//! scripted rooms. Jump on the title goes to the menu; Jump on the menu starts a new game when no
//! slot holds a save, and continues from the save when one does. A new-game start (what Time
//! Attack uses) skips the menus.

use iwbtg_sim::rules::sound::SoundModel;
use std::sync::Arc;

use iwbtg_sim::builtins;
use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{
    Builtin, ClassMask, EngineKind, KidFamily, KindDef, RoomDef, RoomId, ScriptDef, ScriptId,
};
use iwbtg_sim::input::{Action, InputFrame};
use iwbtg_sim::kid::{self, presets};
use iwbtg_sim::room::StartPoint;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::save::{SavePrecision, SaveSlot, SaveSlots};
use iwbtg_sim::script::ScriptRuntime;
use iwbtg_sim::stripped::PlayMode;
use iwbtg_sim::{Sim, SimOptions};

const TITLE: &str = "fn step() { if input.pressed(\"jump\") { room_goto(\"menu\"); } }";

/// The template's `menuSelect` on Jump: confirm `global.savenum`'s slot. Our fixture has no slot
/// cursor, so it always names slot 1 (the default).
const MENU: &str = "fn step() { \
                        if input.pressed(\"jump\") { \
                            if save_exists() { load_game(); } else { room_goto(\"room_1\"); } \
                        } \
                    }";

/// Rooms: 0 `title` (start), 1 `menu`, 2 `room_1` (the new game), 3 `play` (the saved room).
fn sim(start: StartPoint) -> Sim {
    let mut b = GameDefBuilder::new("menu-flow");
    let tile = b.sprite_rect((32, 32), (0, 0));
    let kid_sprite = b.sprite_rect((11, 21), (5, 12));

    let title = b.room(RoomDef::new("title", 320, 240));
    let menu = b.room(RoomDef::new("menu", 320, 240));
    let play_room = b.room(RoomDef::new("room_1", 320, 240));
    b.room(RoomDef::new("play", 320, 240));
    b.start_room(title);

    let mut kid_kind = KindDef::new("kid", Builtin::Kid);
    kid_kind.sprite = Some(kid_sprite);
    kid_kind.classes = ClassMask::KID;
    let kid_kind = b.kind(kid_kind);
    b.engine_kind(EngineKind::Kid, kid_kind);

    let mut title_object = KindDef::new("title_object", Builtin::Block);
    title_object.sprite = Some(tile);
    title_object.script = Some(ScriptId(0));
    let title_object = b.kind(title_object);
    let mut menu_object = KindDef::new("menu_object", Builtin::Block);
    menu_object.sprite = Some(tile);
    menu_object.script = Some(ScriptId(1));
    let menu_object = b.kind(menu_object);
    b.place(title, title_object, 32.0, 32.0).expect("title object");
    b.place(menu, menu_object, 32.0, 32.0).expect("menu object");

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
    def.new_game_room = play_room;
    for (name, source) in [("scripts/title.rhai", TITLE), ("scripts/menu.rhai", MENU)] {
        def.scripts.push(ScriptDef {
            name: name.into(),
            source: source.into(),
        });
    }
    let rules = RunnerRules::default();
    let scripts = ScriptRuntime::new(&def, &rules).expect("scripts compile");
    for k in &mut def.kinds {
        k.events = if k.base == Builtin::Kid {
            kid::event_set(&physics)
        } else if k.name == "title_object" {
            scripts.event_set(ScriptId(0))
        } else if k.name == "menu_object" {
            scripts.event_set(ScriptId(1))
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

/// A save in `play` at (40, 120), difficulty 2.
fn slot() -> SaveSlot {
    SaveSlot {
        room: RoomId(3),
        x: iwbtg_sim::num::Real::new(40.0),
        y: iwbtg_sim::num::Real::new(120.0),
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

fn jump() -> InputFrame {
    InputFrame {
        held: 0,
        pressed: Action::Jump.bit(),
        released: 0,
        ..InputFrame::EMPTY
    }
}

#[test]
fn an_empty_slot_runs_the_title_then_the_menu_then_the_new_game() {
    let mut s = sim(StartPoint::Room {
        room: RoomId(0),
        difficulty: 0,
    });
    s.step(jump());
    assert_eq!(s.world().room, RoomId(1), "Jump on the title opens the menu");
    s.step(jump());
    assert_eq!(
        s.world().room,
        RoomId(2),
        "an empty slot starts the new-game room"
    );
}

#[test]
fn an_occupied_slot_continues_from_its_save() {
    let mut s = sim(StartPoint::RoomWithSave {
        room: RoomId(0),
        difficulty: 0,
        saves: SaveSlots {
            slots: [Some(slot()), None, None],
        },
    });
    s.step(jump());
    assert_eq!(s.world().room, RoomId(1), "Jump on the title opens the menu");
    s.step(jump());
    assert_eq!(
        s.world().room,
        RoomId(3),
        "an occupied slot continues in its saved room"
    );
    let kid = s.world().kid(&s.rules().tick).expect("the load spawned the kid");
    assert_eq!(
        s.world().get(kid).expect("kid").m.x().get(),
        40.0,
        "at the saved spot"
    );
}

#[test]
fn a_new_game_skips_the_menus() {
    let s = sim(StartPoint::NewGame { difficulty: 0 });
    assert_eq!(
        s.world().room,
        RoomId(2),
        "a new-game start enters the new-game room, not the title"
    );
}
