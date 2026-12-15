//! Background layers in the script API (#570): the `background_*` reads and `set_background_*`
//! writes over `World::backgrounds`, and the once-per-tick scroll. Part of the conformance
//! module, so it runs on every CI target.

use iwbtg_sim::background::Background;
use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{Builtin, GameDef, KindDef, KindId, RoomDef, RoomId, ScriptDef, ScriptId, VarId};
use iwbtg_sim::events::EventKind;
use iwbtg_sim::hash::state_hash;
use iwbtg_sim::input::InputFrame;
use iwbtg_sim::num::Real;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::rules::sound::SoundModel;
use iwbtg_sim::script::validate::validate;
use iwbtg_sim::script::{ScriptHost, ScriptRuntime};
use iwbtg_sim::test_support::tick;
use iwbtg_sim::world::{Ctx, InstId, SpawnInit, Value, World};

const SCRIPT: &str = r#"
fn user(n) {
    let n = to_int(n);
    if n == 0 {
        set_background_x(0, 12.0);
        set_background_y(0, 34.0);
        set_background_hspeed(0, 2.0);
        set_background_vspeed(0, 3.0);
        set_background_visible(0, false);
        this.res = 1.0;
    }
    else if n == 1 { this.res = background_x(0) + background_y(0) + background_hspeed(0) + background_vspeed(0); }
    else if n == 2 { this.res = if background_visible(0) { 1.0 } else { 0.0 }; }
    else if n == 3 { set_background_x(1, 1.0); }
    else if n == 4 { set_background_x(-1.0, 1.0); }
    else if n == 5 { set_background_visible(1, true); }
}
"#;

const RES: VarId = VarId(0);

struct Game {
    def: GameDef,
    rules: RunnerRules,
    scripts: ScriptRuntime,
    w: World,
    kind: KindId,
}

impl Game {
    fn ctx(&mut self) -> Ctx<'_> {
        Ctx {
            def: &self.def,
            rules: &self.rules,
            w: &mut self.w,
            scripts: &self.scripts,
            sound_model: Some(SoundModel::Stub),
        }
    }

    fn holder(&mut self) -> InstId {
        let kind = self.kind;
        self.ctx()
            .spawn(kind, Real::new(100.0), Real::new(100.0), SpawnInit::default())
            .expect("spawn")
    }

    fn user(&mut self, me: InstId, n: u8) -> Result<(), String> {
        let mut ctx = self.ctx();
        let scripts = ctx.scripts;
        scripts
            .on_event(&mut ctx, me, &EventKind::User(n))
            .map(|_| ())
            .map_err(|e| e.message)
    }

    fn tick(&mut self) {
        let mut c = self.ctx();
        tick::run_tick(&mut c, InputFrame::default()).expect("tick");
    }

    fn res(&self, me: InstId) -> f64 {
        match self.w.get(me).expect("holder").vars.get(&RES) {
            Some(Value::Real(r)) => r.get(),
            other => panic!("no res: {other:?}"),
        }
    }

    fn layer(&self) -> &Background {
        &self.w.backgrounds[0]
    }
}

fn game() -> Game {
    let mut b = GameDefBuilder::new("backgrounds570");
    let room = b.room(RoomDef::new("room", 320, 240));
    let kind = b.kind(KindDef::new("holder", Builtin::Block));
    b.start_room(room);
    let mut def = b.build().expect("def");
    def.scripts.push(ScriptDef {
        name: "scripts/backgrounds.rhai".into(),
        source: SCRIPT.into(),
    });
    def.kinds[kind.0 as usize].script = Some(ScriptId(0));
    def.var_names.insert("res".into(), RES);
    let issues = validate(&def);
    assert!(issues.is_empty(), "the validator accepts backgrounds: {issues:?}");
    let rules = RunnerRules::default();
    let scripts = ScriptRuntime::new(&def, &rules).expect("scripts compile");
    let mut w = World::new(RoomId(0), 7);
    w.backgrounds.push(Background::new(
        Real::new(10.0),
        Real::new(20.0),
        Real::new(0.5),
        Real::new(0.0),
    ));
    Game {
        def,
        rules,
        scripts,
        w,
        kind,
    }
}

fn approx(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

/// #570: every write lands in the hashed layer state and reads back after a tick.
#[test]
fn writes_are_read_back_on_the_next_tick() {
    let mut g = game();
    let me = g.holder();
    let before = state_hash(&g.w);
    g.user(me, 0).expect("write");
    g.tick();
    // The tick scrolls the layer before the events: (12, 34) + (2, 3).
    let layer = g.layer().clone();
    approx(layer.x.get(), 14.0);
    approx(layer.y.get(), 37.0);
    approx(layer.hspeed.get(), 2.0);
    approx(layer.vspeed.get(), 3.0);
    assert!(!layer.visible);
    assert_ne!(state_hash(&g.w), before, "the layer is hashed state");
    g.user(me, 1).expect("read");
    approx(g.res(me), 14.0 + 37.0 + 2.0 + 3.0);
    g.user(me, 2).expect("visible");
    approx(g.res(me), 0.0);
}

/// #570: the layer scrolls once per tick by the speed the room file or a script set.
#[test]
fn a_layer_scrolls_once_per_tick() {
    let mut g = game();
    g.tick();
    approx(g.layer().x.get(), 10.5);
    g.tick();
    approx(g.layer().x.get(), 11.0);
    // Visibility does not stop the scroll in the sim; the client skips drawing the layer.
    let me = g.holder();
    g.user(me, 0).expect("write and hide");
    g.tick();
    approx(g.layer().x.get(), 14.0);
    approx(g.layer().y.get(), 37.0);
    assert!(!g.layer().visible);
}

/// #570: an index outside the room's layers is a script error.
#[test]
fn an_out_of_range_background_index_is_an_error() {
    let mut g = game();
    let me = g.holder();
    let e = g.user(me, 3).expect_err("layer 1");
    assert!(e.contains("does not exist (0 to 0)"), "{e}");
    let e = g.user(me, 4).expect_err("negative");
    assert!(e.contains("not a whole number"), "{e}");
    let e = g.user(me, 5).expect_err("visible layer 1");
    assert!(e.contains("does not exist (0 to 0)"), "{e}");
}

/// #570: a room always has GM 8's eight slots (ROOM-042), so code may write slot 0 of a room
/// whose file has no layer (animus's player zeroes `background_hspeed` on every block).
#[test]
fn room_entry_pads_the_layers_to_eight_invisible_slots() {
    use iwbtg_sim::room::StartPoint;
    use iwbtg_sim::stripped::PlayMode;
    use iwbtg_sim::{Sim, SimOptions};
    let mut b = GameDefBuilder::new("backgrounds570pad");
    let room = b.room(RoomDef::new("room", 320, 240));
    b.start_room(room);
    let mut def = b.build().expect("def");
    def.rooms[0].backgrounds.push(Background::new(
        Real::new(1.0),
        Real::new(2.0),
        Real::new(0.0),
        Real::new(0.0),
    ));
    let options = SimOptions {
        start: StartPoint::Room { room, difficulty: 0 },
        seed: 1,
        sound_model: Some(SoundModel::Stub),
        mode: PlayMode::Original,
        map: None,
    };
    let sim = Sim::new(std::sync::Arc::new(def), options).expect("sim starts");
    let layers = &sim.world().backgrounds;
    assert_eq!(layers.len(), iwbtg_sim::background::SLOTS);
    assert!(layers[0].visible);
    assert!(
        layers[1..]
            .iter()
            .all(|l| !l.visible && *l == Background::default())
    );
}
