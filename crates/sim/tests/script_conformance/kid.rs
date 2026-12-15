//! The gravity knob (#1390): `set_kid_gravity(dir)` reaches a side through each game's flip
//! model, with the same state as the model's own path. Part of the conformance module, so it
//! runs on every CI target.

use iwbtg_sim::builtins::gravity_flip;
use iwbtg_sim::def::physics::FlipKind;
use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{
    Builtin, ClassMask, EngineKind, GameDef, KidFamily, KindDef, KindId, ParamValue, Params, RoomDef,
    ScriptDef, ScriptId,
};
use iwbtg_sim::events::EventKind;
use iwbtg_sim::hash::state_hash;
use iwbtg_sim::kid::actions::b::BAction;
use iwbtg_sim::kid::actions::common::CommonAction;
use iwbtg_sim::kid::actions::flip::FlipAction;
use iwbtg_sim::kid::{self, KidAction, KidState, presets};
use iwbtg_sim::num::Real;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::rules::sound::SoundModel;
use iwbtg_sim::script::validate::validate;
use iwbtg_sim::script::{ScriptHost, ScriptRuntime};
use iwbtg_sim::world::{Ctx, InstId, KindState, SpawnInit, World};

const SCRIPT: &str = r#"
fn user(n) {
    if n == 0 { set_kid_gravity("up"); }
    else if n == 1 { set_kid_gravity("down"); }
    else if n == 2 { set_kid_gravity("sideways"); }
    else { set_kid_gravity("UP"); }
}
"#;

struct Game {
    def: GameDef,
    rules: RunnerRules,
    kid: KindId,
    holder: KindId,
    flip: KindId,
}

fn game(family: KidFamily, model: FlipKind) -> Game {
    let mut b = GameDefBuilder::new("gravity-knob");
    let mask = b.sprite_rect((11, 21), (5, 12));
    let mut k = KindDef::new("kid", Builtin::Kid);
    k.sprite = Some(mask);
    k.classes = ClassMask::KID;
    let kid = b.kind(k);
    b.engine_kind(EngineKind::Kid, kid);
    if model == FlipKind::SwapObject {
        let mut kf = KindDef::new("kid2", Builtin::Kid);
        kf.sprite = Some(mask);
        kf.classes = ClassMask::KID_FLIPPED;
        let id = b.kind(kf);
        b.engine_kind(EngineKind::KidFlipped, id);
    }
    let tile = b.sprite_rect((32, 32), (0, 0));
    let mut h = KindDef::new("holder", Builtin::Block);
    h.sprite = Some(tile);
    let holder = b.kind(h);
    let mut gf = KindDef::new("grav_up", Builtin::GravityFlip);
    gf.params = Params(
        [("direction".to_owned(), ParamValue::Str("up".to_owned()))]
            .into_iter()
            .collect(),
    );
    let flip = b.kind(gf);
    let room = b.room(RoomDef::new("room", 800, 608));
    b.start_room(room);
    let mut p = presets::defaults(family);
    p.flip.model = model;
    b.physics(p);
    let mut def = b.build().expect("def");
    def.scripts.push(ScriptDef {
        name: "scripts/kid.rhai".into(),
        source: SCRIPT.into(),
    });
    def.kinds[holder.0 as usize].script = Some(ScriptId(0));
    let issues = validate(&def);
    assert!(issues.is_empty(), "the validator accepts the knob: {issues:?}");
    let rules = RunnerRules::for_runner(def.runner, def.engine_rev).expect("rules");
    Game {
        def,
        rules,
        kid,
        holder,
        flip,
    }
}

fn world(g: &Game, with_kid: bool) -> (ScriptRuntime, World, Option<InstId>, InstId, InstId) {
    let scripts = ScriptRuntime::new(&g.def, &g.rules).expect("scripts compile");
    let mut w = World::new(g.def.start_room, 1);
    let kid = if with_kid {
        let mut ctx = ctx(g, &scripts, &mut w);
        let id = ctx
            .spawn(g.kid, Real::new(100.0), Real::new(200.0), SpawnInit::default())
            .expect("kid");
        kid::run_action(&mut ctx, id, &KidAction::Common(CommonAction::CreateDefaults)).expect("create");
        Some(id)
    } else {
        None
    };
    let mut ctx = ctx(g, &scripts, &mut w);
    let holder = ctx
        .spawn(g.holder, Real::new(0.0), Real::new(0.0), SpawnInit::default())
        .expect("holder");
    let flip = ctx
        .spawn(g.flip, Real::new(400.0), Real::new(400.0), SpawnInit::default())
        .expect("gravity flip");
    (scripts, w, kid, holder, flip)
}

fn ctx<'a>(g: &'a Game, scripts: &'a ScriptRuntime, w: &'a mut World) -> Ctx<'a> {
    Ctx {
        def: &g.def,
        rules: &g.rules,
        w,
        scripts,
        sound_model: Some(SoundModel::Stub),
    }
}

fn set(g: &Game, scripts: &ScriptRuntime, w: &mut World, holder: InstId, n: u8) -> Result<(), String> {
    scripts
        .on_event(&mut ctx(g, scripts, w), holder, &EventKind::User(n))
        .map(|_| ())
        .map_err(|e| e.message)
}

fn run(g: &Game, scripts: &ScriptRuntime, w: &mut World, id: InstId, action: &KidAction) {
    kid::run_action(&mut ctx(g, scripts, w), id, action).expect("action");
}

/// The state the four agreement fields read, plus the world hash.
#[derive(PartialEq, Debug)]
struct Side {
    grav: bool,
    yflag: i8,
    flipped: bool,
    gravity: f64,
    yscale: f64,
    y: f64,
    hash: [u8; 32],
}

fn side(g: &Game, w: &World) -> Side {
    let kid = w.kid(&g.rules.tick).expect("a kid");
    let s: KidState = match &w.get(kid).expect("kid").state {
        KindState::Kid(s) => (**s).clone(),
        other => panic!("not a kid: {other:?}"),
    };
    let i = w.get(kid).expect("kid");
    Side {
        grav: w.engine.kid.grav,
        yflag: s.yflag,
        flipped: s.flipped,
        gravity: i.m.gravity().get(),
        yscale: i.img.yscale().get(),
        y: i.m.y().get(),
        hash: state_hash(w),
    }
}

/// #1390: `swap_object` writes the gravity global the built-in writes; the kid's Step swaps the
/// object, and both worlds agree.
#[test]
fn swap_object_reaches_up_like_the_gravity_flip_touch() {
    let g = game(KidFamily::A1, FlipKind::SwapObject);
    let (sa, mut wa, kid_a, holder_a, _flip_a) = world(&g, true);
    let kid_a = kid_a.expect("kid");
    set(&g, &sa, &mut wa, holder_a, 0).expect("set up");
    assert!(wa.engine.kid.grav, "the setter writes the global");
    assert!(
        !side(&g, &wa).flipped,
        "the setter does not switch the object itself"
    );
    run(&g, &sa, &mut wa, kid_a, &KidAction::Flip(FlipAction::FlipSwap));

    let (sb, mut wb, kid_b, _holder_b, flip_b) = world(&g, true);
    let kid_b = kid_b.expect("kid");
    gravity_flip::on_event(
        &mut ctx(&g, &sb, &mut wb),
        flip_b,
        &EventKind::Collision {
            with: ClassMask::KID,
            other: kid_b,
        },
    )
    .expect("touch");
    run(&g, &sb, &mut wb, kid_b, &KidAction::Flip(FlipAction::FlipSwap));

    assert_eq!(side(&g, &wa), side(&g, &wb));
    let s = side(&g, &wa);
    assert!(s.grav && s.flipped && s.yscale < 0.0, "{s:?}");

    // Already flipped: the same request changes nothing.
    let before = state_hash(&wa);
    set(&g, &sa, &mut wa, holder_a, 0).expect("already up");
    assert_eq!(state_hash(&wa), before);
}

/// #1390: `yflag` reverses the kid and the next Step syncs `flipped` and `image_yscale`.
#[test]
fn yflag_reaches_up_like_player_reverse() {
    let g = game(KidFamily::B, FlipKind::Yflag);
    let (sa, mut wa, kid_a, holder_a, _fa) = world(&g, true);
    let kid_a = kid_a.expect("kid");
    set(&g, &sa, &mut wa, holder_a, 0).expect("set up");
    assert!(wa.engine.kid.b.reverse);
    run(&g, &sa, &mut wa, kid_a, &KidAction::B(BAction::SyncYflag));

    let (sb, mut wb, kid_b, _hb, _fb) = world(&g, true);
    let kid_b = kid_b.expect("kid");
    kid::api::player_reverse(&mut ctx(&g, &sb, &mut wb), kid_b).expect("playerReverse");
    run(&g, &sb, &mut wb, kid_b, &KidAction::B(BAction::SyncYflag));

    assert_eq!(side(&g, &wa), side(&g, &wb));
    let s = side(&g, &wa);
    assert!(s.yflag < 0 && s.flipped && s.yscale < 0.0, "{s:?}");
}

/// #1390: `grav_sign` flips gravity and every field in one go, like `scrFlipGrav`.
#[test]
fn grav_sign_reaches_up_like_flip_grav() {
    let g = game(KidFamily::C, FlipKind::GravSign);
    let (sa, mut wa, _kid_a, holder_a, _fa) = world(&g, true);
    set(&g, &sa, &mut wa, holder_a, 0).expect("set up");

    let (sb, mut wb, kid_b, _hb, _fb) = world(&g, true);
    let kid_b = kid_b.expect("kid");
    kid::api::flip_grav(&mut ctx(&g, &sb, &mut wb), kid_b).expect("scrFlipGrav");

    assert_eq!(side(&g, &wa), side(&g, &wb));
    let s = side(&g, &wa);
    assert!(s.grav && s.yflag < 0 && s.flipped, "{s:?}");
    assert!(s.gravity < 0.0 && s.yscale < 0.0, "{s:?}");
}

/// #1390: asking for the side the kid is on changes nothing, in every model.
#[test]
fn already_on_that_side_changes_nothing() {
    for (family, model) in [
        (KidFamily::A1, FlipKind::SwapObject),
        (KidFamily::B, FlipKind::Yflag),
        (KidFamily::C, FlipKind::GravSign),
    ] {
        let g = game(family, model);
        let (scripts, mut w, _kid, holder, _flip) = world(&g, true);
        let before = state_hash(&w);
        set(&g, &scripts, &mut w, holder, 1).expect("already down");
        assert_eq!(state_hash(&w), before, "{model:?} changed when already down");
    }
}

/// #1390: no kid is a no-op, the direction is checked ignoring ASCII case, and a game with no
/// gravity flip or an unknown direction is a clear script error.
#[test]
fn no_kid_unknown_direction_and_no_flip() {
    let g = game(KidFamily::C, FlipKind::GravSign);
    let (scripts, mut w, _kid, holder, _flip) = world(&g, false);
    let before = state_hash(&w);
    set(&g, &scripts, &mut w, holder, 0).expect("no kid is a no-op");
    assert_eq!(state_hash(&w), before);

    let (scripts, mut w, _kid, holder, _flip) = world(&g, true);
    let e = set(&g, &scripts, &mut w, holder, 2).expect_err("unknown direction");
    assert!(e.contains("expected \"up\" or \"down\""), "{e}");
    // ASCII case is ignored.
    set(&g, &scripts, &mut w, holder, 3).expect("UP");

    let g = game(KidFamily::A1, FlipKind::None);
    let (scripts, mut w, _kid, holder, _flip) = world(&g, true);
    let e = set(&g, &scripts, &mut w, holder, 0).expect_err("no gravity flip");
    assert!(e.contains("no gravity flip"), "{e}");
}
