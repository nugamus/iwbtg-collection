//! Named public fixtures for feel contracts: small engine worlds built in code, with the same
//! [`GameDefBuilder`] and event wiring the golden courses use (`tests/golden/courses.rs`), so a
//! contract runs without the private repos and on every CI target.
//!
//! A fixture is a package in all but name: one play room with a floor, a kid start, and the
//! hazards a contract asks for. Nothing here is creator content.

use iwbtg_sim::builtins;
use iwbtg_sim::def::class::{default_classes, param_classes};
use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{
    Builtin, ClassMask, EngineKind, GameDef, KidFamily, KindDef, KindId, ParamValue, Params, PlacedInstance,
    RoomDef, RoomId, RoomRole, ScriptDef, ScriptId, SoundDef, SoundId, SoundKind, SpriteId,
};
use iwbtg_sim::events::EventSet;
use iwbtg_sim::kid::{self, presets};
use iwbtg_sim::num::Real;

/// The public fixtures a contract may name as `fixture:<name>`.
///
/// - `jump`: an empty floor room; the kid starts at its left end.
/// - `retry`: the same room with a save point under the kid (a retry restores it).
/// - `retry_reordered`: `retry` with a room inserted before the play room; the save key is
///   name-based, so it must not move (#1592).
/// - `retry_moved_save`: `retry` with its placed save moved one pixel; the old key is stale.
/// - `collision`: the same room with a spike and a killer overlapping on the floor, so a kid
///   walking right meets both on one tick.
/// - `lifecycle_retry`: the #1149 retry fixture: an engine Boot room, one play room with its
///   music object, and a checkpoint the contract supplies (`StartPoint::FromSave`).
/// - `lifecycle_retry_globals`: `lifecycle_retry` with `flag1`/`item1`/`boss1` declared as saved
///   package globals (#1775), so a contract can assert they survive a retry-from-save.
/// - `sound_unknown_length`: `sound_events` with a one-shot track (`loop = false`) whose package
///   gives no `length_ticks` (0, unknown; CR9), so it plays until stopped (#1173).
/// - `rng_effects`: the same room with a one-Step blood emitter, so its Step draws the blood's
///   frame/gravity and the emitter's direction/speed (four draws on the shared `gm8` stream).
/// - `autorun`: the same room with `autorun = 3`, so the kid runs right at 3 px/tick without
///   reading L/R from its second Step (#1792).
/// - `frozen_a3`: the same room with the A3 profile and a scripted `freezer` whose Room Start
///   sets the kid's `frozen`, so a contract can pin the A3 countdown (#1796).
/// - `warp_boss_gate`: the same room with a `boss_item` at the right and a warp to a second room
///   whose `gate_absent` waits for that kind (#895), so the warp stays hidden and inert until
///   the item is taken.
pub fn fixture(name: &str) -> Result<GameDef, String> {
    match name {
        "jump" => Ok(build("feel-jump", false, false, false, false)),
        "warp_boss_gate" => Ok(warp_boss_gate()),
        "retry" => Ok(build("feel-retry", true, false, false, false)),
        "retry_reordered" => Ok(reordered(build(
            "feel-retry-reordered",
            true,
            false,
            false,
            false,
        ))),
        "retry_moved_save" => Ok(moved_save(build(
            "feel-retry-moved-save",
            true,
            false,
            false,
            false,
        ))),
        "collision" => Ok(build("feel-collision", true, true, false, false)),
        "sound_events" => Ok(build("feel-sound", false, false, true, false)),
        "sound_unknown_length" => Ok(sound_unknown_length()),
        "rng_effects" => Ok(build("feel-rng-effects", false, false, false, true)),
        "autorun" => Ok(autorun()),
        "frozen_a3" => Ok(frozen_a3()),
        "lifecycle_retry" => Ok(lifecycle_retry()),
        "lifecycle_retry_globals" => Ok(with_saved_globals(lifecycle_retry())),
        other => Err(format!(
            "no public fixture named {other:?} (known: jump, retry, retry_reordered, retry_moved_save, collision, sound_events, sound_unknown_length, rng_effects, autorun, frozen_a3, lifecycle_retry, lifecycle_retry_globals, warp_boss_gate)"
        )),
    }
}

/// The retry fixture with a room inserted before the play room. The save key names the room, so
/// an index shift must not change it (#1592, #1297).
fn reordered(mut def: GameDef) -> GameDef {
    def.rooms.insert(0, RoomDef::new("before", 800, 608));
    def
}

/// The retry fixture with its placed save moved one pixel: the old `save.point` no longer resolves.
fn moved_save(mut def: GameDef) -> GameDef {
    let Some(save) = def.kinds.iter().position(|k| k.name == "save") else {
        return def;
    };
    for room in &mut def.rooms {
        for instance in &mut room.instances {
            if instance.kind.0 as usize == save {
                instance.x = Real::new(instance.x.get() + 1.0);
            }
        }
    }
    def
}

/// `sound_events` with the track a one-shot of unknown length (#1173).
fn sound_unknown_length() -> GameDef {
    let mut def = build("feel-sound-unknown-length", false, false, true, false);
    def.sounds[0].length_ticks = 0;
    let music = def
        .kinds
        .iter_mut()
        .find(|k| k.base == Builtin::Music)
        .expect("the sound fixture has a music kind");
    music.params.0.insert("loop".into(), ParamValue::Bool(false));
    def
}

/// The plain room with `autorun = 3`: the kid runs right every Step from its second Step in the
/// room without reading L/R (#1792, A2-101/A2-139).
fn autorun() -> GameDef {
    let mut def = build("feel-autorun", false, false, false, false);
    def.rooms[0].autorun = Some(Real::new(3.0));
    def
}

/// `build()` plus the `bossWarp` of #895: a `boss_item` on the floor and a warp to a second room
/// that is hidden and inert until no `boss_item` instance lives.
fn warp_boss_gate() -> GameDef {
    let mut def = build("feel-warp-boss-gate", false, false, false, false);
    let room = def.start_room;
    let next = RoomId(u32::try_from(def.rooms.len()).expect("few rooms"));
    def.rooms.push(RoomDef::new("next", 800, 608));
    let sprite = SpriteId(0);
    // The original kid is persistent, so the warp carries him into the next room.
    if let Some(kid) = def.engine_kinds.get(&EngineKind::Kid) {
        def.kinds[kid.index().expect("kid kind")].persistent = true;
    }

    let mut item = KindDef::new("bossitem", Builtin::BossItem);
    item.params
        .0
        .insert("boss_index".into(), ParamValue::Real(Real::ZERO));
    item.classes = default_classes(Builtin::BossItem);
    item.sprite = Some(sprite);
    item.events = builtins::event_set(item.base, &item);
    let item_id = KindId(u32::try_from(def.kinds.len()).expect("few kinds"));
    def.kinds.push(item);

    let mut warp = KindDef::new("warp", Builtin::Warp);
    for (key, value) in [
        ("room_to", ParamValue::Room(next)),
        ("gate_absent", ParamValue::Kind(item_id)),
        ("warp_x", ParamValue::Real(Real::new(40.0))),
        ("warp_y", ParamValue::Real(Real::new(540.0))),
    ] {
        warp.params.0.insert(key.into(), value);
    }
    warp.classes = default_classes(Builtin::Warp);
    warp.sprite = Some(sprite);
    warp.events = builtins::event_set(warp.base, &warp);
    let warp_id = KindId(u32::try_from(def.kinds.len()).expect("few kinds"));
    def.kinds.push(warp);

    // The kid walks right through the hidden warp at x 200, takes the item at x 400, and comes
    // back to the warp, which is open by then.
    let here = room.index().expect("room_0");
    def.rooms[here]
        .instances
        .push(PlacedInstance::at(warp_id, 0, Real::new(200.0), Real::new(544.0)));
    def.rooms[here]
        .instances
        .push(PlacedInstance::at(item_id, 0, Real::new(400.0), Real::new(544.0)));
    // A floor in the next room, so the carried kid lands where the warp put him.
    let block = KindId(
        u32::try_from(def.kinds.iter().position(|k| k.name == "block").expect("block")).expect("few kinds"),
    );
    let there = next.index().expect("next");
    for i in 0..25 {
        def.rooms[there].instances.push(PlacedInstance::at(
            block,
            0,
            Real::new(f64::from(i) * 32.0),
            Real::new(576.0),
        ));
    }
    // A left wall, as room_0 has: the carried kid walks into it instead of the boundary.
    for j in 0..18 {
        def.rooms[there].instances.push(PlacedInstance::at(
            block,
            0,
            Real::new(0.0),
            Real::new(f64::from(j) * 32.0),
        ));
    }
    def
}

/// The lifecycle retry fixture from `crates/sim/tests/lifecycle.rs` (#1149): the world boot
/// instance, an engine Boot room, a play room whose music object plays one track, and the A1
/// Kid. The contract's `save` supplies the checkpoint the run starts from.
fn lifecycle_retry() -> GameDef {
    let mut b = GameDefBuilder::new("lifecycle-retry");
    let mut kid = KindDef::new("kid", Builtin::Kid);
    kid.classes = ClassMask::KID;
    let kid_id = b.kind(kid);
    b.engine_kind(EngineKind::Kid, kid_id);
    let mut world = KindDef::new("world", Builtin::World);
    world.persistent = true;
    let world_id = b.kind(world);
    b.boot(world_id);
    let mut boot = RoomDef::new("init", 800, 608);
    boot.role = RoomRole::Boot;
    b.room(boot);
    let play = b.room(RoomDef::new("play", 800, 608));
    b.start_room(play);
    // The play room's music object: its Create plays the track on every entry, so a retry that
    // keeps the music behavior plays the same event when it re-enters the checkpoint's room.
    let music = b.kind({
        let mut k = KindDef::new("music", Builtin::Music);
        let mut p = Params::default();
        p.0.insert("track".into(), ParamValue::Sound(SoundId(0)));
        k.params = p;
        k
    });
    b.place(play, music, 0.0, 0.0).expect("feel fixture place");
    let physics = presets::defaults(KidFamily::A1);
    b.physics(physics.clone());
    let mut def = b.build().expect("lifecycle feel fixture builds");
    for k in &mut def.kinds {
        k.events = if k.base == Builtin::Kid {
            kid::event_set(&physics)
        } else {
            builtins::event_set(k.base, k)
        };
    }
    def.sounds = vec![SoundDef {
        name: "music".into(),
        kind: SoundKind::Multimedia,
        length_ticks: 1_000,
        volume: Real::ONE,
        pan: Real::ZERO,
    }];
    def
}

/// `lifecycle_retry` with the New Year port's ticket and boss globals (`flag1`/`item1`/`boss1`,
/// #1775) declared as saved package globals, and their names interned so a contract's
/// `global.<name>` metric resolves. A contract supplies the values in its `save.globals`.
fn with_saved_globals(mut def: GameDef) -> GameDef {
    use iwbtg_sim::def::VarId;
    let names = ["boss1", "flag1", "item1"];
    for (i, name) in names.iter().enumerate() {
        let id = VarId(u32::try_from(i).expect("the fixture declares few globals"));
        def.var_names.insert((*name).into(), id);
    }
    def.saved_globals = names.iter().map(|n| (*n).into()).collect();
    def
}

/// The name of the fixture's only room.
pub const ROOM: &str = "room_0";

fn build(id: &str, save: bool, overlap: bool, sound: bool, rng: bool) -> GameDef {
    build_variant(id, KidFamily::A1, false, save, overlap, sound, rng)
}

/// The A3 room with a scripted `freezer`: its Room Start sets the kid's `frozen`, so the first
/// Step is the countdown's one blocked tick and the next one moves (#1796, A3-017).
fn frozen_a3() -> GameDef {
    build_variant("feel-frozen-a3", KidFamily::A3, true, false, false, false, false)
}

fn build_variant(
    id: &str,
    family: KidFamily,
    frozen: bool,
    save: bool,
    overlap: bool,
    sound: bool,
    rng: bool,
) -> GameDef {
    let mut b = GameDefBuilder::new(id);
    let tile = b.sprite_rect((32, 32), (0, 0));
    let small = b.sprite_rect((16, 16), (8, 8));
    let kid_sprite = b.sprite_rect((11, 21), (5, 12));
    let room = b.room(RoomDef::new(ROOM, 800, 608));
    b.start_room(room);

    // Engine kinds. The world is the boot instance (the original's rInit): its Create resets
    // the run globals and its Step counts the play timer and runs R/F2.
    let world = kind(&mut b, "world", Builtin::World, &[], tile);
    let kid_kind = kind(&mut b, "kid", Builtin::Kid, &[], kid_sprite);
    let start = kind(&mut b, "kid_start", Builtin::KidStart, &[], small);
    let block = kind(&mut b, "block", Builtin::Block, &[], tile);
    b.def_mut().kinds[block.0 as usize].solid = true;
    b.engine_kind(EngineKind::World, world);
    b.engine_kind(EngineKind::Kid, kid_kind);
    b.boot(world);

    // Floor and walls. The kid start's default offset (17, 23) plus (79, 544) puts the kid on the
    // floor at (96, 567): the 21-high sprite's feet sit on the block top at y = 576.
    for i in 0..25 {
        place(&mut b, room, block, f64::from(i) * 32.0, 576.0);
    }
    for j in 0..18 {
        place(&mut b, room, block, 0.0, f64::from(j) * 32.0);
        place(&mut b, room, block, 768.0, f64::from(j) * 32.0);
    }
    place(&mut b, room, start, 79.0, 544.0);

    if frozen {
        // Placed after the kid start so its Room Start sees the kid the start created; its
        // script runs at Room Start, where the loader would add the event from the script's
        // `room_start` function.
        let freezer = kind(&mut b, "freezer", Builtin::Scripted, &[], small);
        b.def_mut().kinds[freezer.0 as usize].script = Some(ScriptId(0));
        place(&mut b, room, freezer, 0.0, 0.0);
    }

    if save {
        let save = kind(
            &mut b,
            "save",
            Builtin::Save,
            &[("on_touch", ParamValue::Str("always".into()))],
            small,
        );
        place(&mut b, room, save, 96.0, 567.0);
    }
    if overlap {
        let spike = kind(
            &mut b,
            "spike",
            Builtin::Spike,
            &[("dir", ParamValue::Str("up".into()))],
            tile,
        );
        let killer = kind(&mut b, "killer", Builtin::Killer, &[], tile);
        // One hazard on top of the other: a kid walking right meets both on the same tick.
        place(&mut b, room, spike, 320.0, 544.0);
        place(&mut b, room, killer, 320.0, 544.0);
    }
    if sound {
        // The track plays on the first Step while it is not playing (SHO playMusic001-005).
        let music = kind(
            &mut b,
            "music",
            Builtin::Music,
            &[
                ("track", ParamValue::Sound(SoundId(0))),
                ("mode", ParamValue::Str("every_step_if_not_playing".into())),
            ],
            small,
        );
        place(&mut b, room, music, 0.0, 0.0);
    }
    if rng {
        // One Step of `random_dir`: each drop's Create draws the frame and gravity, then the
        // emitter draws the direction and speed (four draws with `per_step` 1).
        let blood = kind(&mut b, "blood", Builtin::Blood, &[], small);
        let emitter = kind(
            &mut b,
            "blood_emitter",
            Builtin::BloodEmitter,
            &[("per_step", ParamValue::Real(Real::new(1.0)))],
            small,
        );
        b.engine_kind(EngineKind::Blood, blood);
        b.engine_kind(EngineKind::BloodEmitter, emitter);
        place(&mut b, room, emitter, 200.0, 400.0);
    }

    let mut physics = presets::defaults(family);
    physics.sprites.idle = Some(kid_sprite);
    physics.sprites.running = Some(kid_sprite);
    physics.sprites.jump = Some(kid_sprite);
    physics.sprites.fall = Some(kid_sprite);
    physics.sprites.sliding = Some(kid_sprite);
    physics.sprites.back = Some(kid_sprite);
    physics.sprites.ladder_up_down = Some(kid_sprite);
    b.physics(physics.clone());

    let bad: Vec<String> = {
        let def = b.def_mut();
        def.kinds
            .iter()
            .filter_map(|k| {
                builtins::init_state(k.base, &k.params)
                    .err()
                    .map(|e| format!("{}: {e:?}", k.name))
            })
            .collect()
    };
    assert!(bad.is_empty(), "feel fixture params: {bad:#?}");

    // The loader's event wiring: the kid's set comes from its physics profile, every other
    // built-in's from `builtins::event_set`. A scripted kind's events would come from its
    // functions at load, so the freezer's Room Start is set here.
    for k in &mut b.def_mut().kinds {
        k.events = if k.base == Builtin::Kid {
            kid::event_set(&physics)
        } else {
            builtins::event_set(k.base, k)
        };
        if k.base == Builtin::Scripted {
            k.events = EventSet {
                room_start: true,
                ..EventSet::default()
            };
        }
    }
    let mut def = b.build().expect("feel fixture builds");
    if frozen {
        def.scripts = vec![ScriptDef {
            name: "freezer.rhai".into(),
            source: "fn room_start() {\n    for k in instances(\"kid\") { k.frozen = true; }\n}".into(),
        }];
    }
    if sound {
        def.sounds = vec![SoundDef {
            name: "track".into(),
            kind: SoundKind::Multimedia,
            length_ticks: 90,
            volume: Real::ONE,
            pan: Real::ZERO,
        }];
    }
    def
}

/// A kind with the loader's classes: param-derived first, else the built-in's defaults.
fn kind(
    b: &mut GameDefBuilder,
    name: &str,
    base: Builtin,
    params: &[(&str, ParamValue)],
    sprite: SpriteId,
) -> iwbtg_sim::def::KindId {
    let mut k = KindDef::new(name, base);
    for (key, value) in params {
        k.params.0.insert((*key).to_owned(), value.clone());
    }
    k.classes = param_classes(base, &k.params).unwrap_or_else(|| default_classes(base));
    k.sprite = Some(sprite);
    b.kind(k)
}

fn place(b: &mut GameDefBuilder, room: RoomId, kind: iwbtg_sim::def::KindId, x: f64, y: f64) {
    b.place(room, kind, x, y).expect("feel fixture place");
}

/// The fixture a contract's `package = "fixture:<name>"` names, or `None` for a package id.
pub fn from_package(package: &str) -> Option<Result<GameDef, String>> {
    package.strip_prefix("fixture:").map(fixture)
}
