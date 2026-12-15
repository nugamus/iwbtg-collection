//! #330: Kaenbyou engine's `objDeathSound` (kid/kaenbyou.md "Death (killPlayer)", traces kaenbyou
//! famb-death-timing-* and audio-supersound-deathfade-*): the death step creates it, it fades the
//! music each Step and plays the death sound one tick after its Create; the retry releases it.

use iwbtg_sim::builtins;
use iwbtg_sim::builtins::state::BuiltinState;
use iwbtg_sim::def::physics::DeathStep;
use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{
    Builtin, ClassMask, EngineKind, GameDef, KidFamily, KindDef, KindId, ParamValue, Params, RoomDef,
    SoundDef, SoundId, SoundKind,
};
use iwbtg_sim::events::EventKind;
use iwbtg_sim::kid::actions::common::CommonAction;
use iwbtg_sim::kid::api::{self, KillCause};
use iwbtg_sim::kid::{self, KidAction, presets};
use iwbtg_sim::num::Real;
use iwbtg_sim::output::OutputEvent;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::rules::sound::SoundModel;
use iwbtg_sim::script::ScriptRuntime;
use iwbtg_sim::sound::{self, SoundOutput, SoundTarget};
use iwbtg_sim::world::{Ctx, InstId, KindState, SpawnInit, World};

const DEATH: SoundId = SoundId(0);
const MUSIC: SoundId = SoundId(1);
const MUSIC_MM: SoundId = SoundId(2);

fn r(v: f64) -> Real {
    Real::new(v)
}

fn game() -> (GameDef, KindId, KindId) {
    let mut b = GameDefBuilder::new("death-sound");
    let mut k = KindDef::new("kid", Builtin::Kid);
    k.classes = ClassMask::KID;
    let kid = b.kind(k);
    let mut dk = KindDef::new("death_sound", Builtin::DeathSound);
    dk.params.0.insert("sound".into(), ParamValue::Sound(DEATH));
    let ds = b.kind(dk);
    b.engine_kind(EngineKind::Kid, kid);
    b.engine_kind(EngineKind::DeathSound, ds);
    let room = b.room(RoomDef::new("r", 800, 608));
    b.start_room(room);
    let mut p = presets::defaults(KidFamily::B);
    p.death.order = vec![DeathStep::DeathSound, DeathStep::DestroyKid];
    b.physics(p);
    let mut def = b.build().expect("game builds");
    let sd = |name: &str, kind: SoundKind| SoundDef {
        name: name.to_owned(),
        kind,
        length_ticks: 100,
        volume: Real::ONE,
        pan: Real::ZERO,
    };
    def.sounds = vec![
        sd("death", SoundKind::Normal),
        sd("music", SoundKind::Normal),
        sd("bgm", SoundKind::Multimedia),
    ];
    (def, kid, ds)
}

fn run<T>(f: impl FnOnce(&mut Ctx, KindId, KindId) -> T) -> T {
    run_in(None, f)
}

fn run_in<T>(sound_model: Option<SoundModel>, f: impl FnOnce(&mut Ctx, KindId, KindId) -> T) -> T {
    let (def, kid, ds) = game();
    let rules = RunnerRules::for_runner(def.runner, def.engine_rev).expect("rules");
    let mut w = World::new(def.start_room, 1);
    let scripts = ScriptRuntime::default();
    let mut ctx = Ctx {
        def: &def,
        rules: &rules,
        w: &mut w,
        scripts: &scripts,
        sound_model,
    };
    f(&mut ctx, kid, ds)
}

fn spawn_ds(ctx: &mut Ctx, ds: KindId) -> InstId {
    spawn_ds_music(ctx, ds, MUSIC)
}

fn spawn_ds_music(ctx: &mut Ctx, ds: KindId, music: SoundId) -> InstId {
    let mut p = Params::default();
    p.0.insert("sound".into(), ParamValue::Sound(DEATH));
    p.0.insert("music".into(), ParamValue::Sound(music));
    let id = ctx
        .spawn(
            ds,
            r(0.0),
            r(0.0),
            SpawnInit {
                params: p,
                ..SpawnInit::default()
            },
        )
        .expect("spawn");
    builtins::on_event(ctx, id, &EventKind::Create).expect("create");
    id
}

fn step(ctx: &mut Ctx, id: InstId) {
    builtins::on_event(ctx, id, &EventKind::Step).expect("step");
}

fn volumes_of(ctx: &Ctx, sound: SoundId) -> Vec<f64> {
    ctx.w
        .output
        .iter()
        .filter_map(|o| match o {
            OutputEvent::Sound(SoundOutput::Volume {
                target: SoundTarget::Builtin(s),
                value,
                ..
            }) if *s == sound => Some(value.get()),
            _ => None,
        })
        .collect()
}

fn volumes(ctx: &Ctx) -> Vec<f64> {
    volumes_of(ctx, MUSIC)
}

fn playing(ctx: &Ctx, s: SoundId) -> bool {
    sound::is_playing(ctx.w, ctx.def, s, &ctx.rules.sound)
}

#[test]
fn the_fade_sends_full_volume_first_then_drops_by_a_hundredth_of_full_each_tick() {
    run(|ctx, _, ds| {
        let id = spawn_ds(ctx, ds);
        for _ in 0..3 {
            step(ctx, id);
        }
        assert_eq!(volumes(ctx), vec![1.0, 0.99, 0.98]);
    });
}

fn fade(ctx: &Ctx, id: InstId) -> (f64, f64) {
    match &ctx.w.get(id).expect("alive").state {
        KindState::Builtin(BuiltinState::DeathSound(s)) => (s.start.get(), s.now.get()),
        _ => panic!("not a death sound"),
    }
}

#[test]
fn the_model_starts_the_fade_at_the_start_volume() {
    run(|ctx, _, ds| {
        let id = spawn_ds(ctx, ds);
        assert_eq!(fade(ctx, id), (10000.0, 10000.0));
        step(ctx, id);
        assert_eq!(fade(ctx, id), (10000.0, 9900.0));
    });
}

#[test]
fn stubbed_dlls_start_the_fade_at_zero_and_it_never_moves() {
    // kaenbyou audio-supersound-deathfade-a (--stub-dlls): start_vol = now_vol = 0 throughout.
    run_in(Some(SoundModel::Stub), |ctx, _, ds| {
        let id = spawn_ds(ctx, ds);
        assert_eq!(fade(ctx, id), (0.0, 0.0));
        for _ in 0..120 {
            step(ctx, id);
        }
        assert_eq!(fade(ctx, id), (0.0, 0.0));
        assert!(volumes(ctx).iter().all(|v| *v == 0.0));
    });
}

#[test]
fn the_probe_reads_start_vol_and_now_vol() {
    let s = builtins::death_sound::DeathSoundState {
        sound: None,
        music: None,
        start: r(10000.0),
        now: r(9900.0),
    };
    let f = |n| builtins::death_sound::probe_field(&s, n).map(Real::get);
    assert_eq!(
        (f("start_vol"), f("now_vol"), f("other")),
        (Some(10000.0), Some(9900.0), None)
    );
}

#[test]
fn the_fade_stops_dropping_at_the_floor() {
    run(|ctx, _, ds| {
        let id = spawn_ds(ctx, ds);
        for _ in 0..130 {
            step(ctx, id);
        }
        let v = volumes(ctx);
        // 10000 down to 1900 takes 81 drops; from then on the volume stays at 0.19.
        assert!((v[80] - 0.2).abs() < 1e-9, "{}", v[80]);
        assert!((v[81] - 0.19).abs() < 1e-9 && (v[129] - 0.19).abs() < 1e-9);
    });
}

#[test]
fn muted_music_is_not_faded() {
    run(|ctx, _, ds| {
        ctx.w.engine.mech.music_muted = true;
        let id = spawn_ds(ctx, ds);
        step(ctx, id);
        assert!(volumes(ctx).is_empty());
    });
}

#[test]
fn muted_sound_is_not_played() {
    // objDeathSound Alarm 0: `if !global.audio_sound_muted`.
    run(|ctx, _, ds| {
        ctx.w.engine.mech.sound_muted = true;
        let id = spawn_ds(ctx, ds);
        builtins::on_event(ctx, id, &EventKind::Alarm(0)).expect("alarm");
        assert!(!playing(ctx, DEATH));
        // The music fade is gated by music mute, not sound mute.
        step(ctx, id);
        assert_eq!(volumes(ctx), vec![1.0]);
        // Unmuted, the alarm plays it.
        ctx.w.engine.mech.sound_muted = false;
        builtins::on_event(ctx, id, &EventKind::Alarm(0)).expect("alarm");
        assert!(playing(ctx, DEATH));
    });
}

#[test]
fn the_fade_reaches_a_multimedia_music_track() {
    // kaenbyou's tracks live in `music/` (MULTIMEDIA); the original fades them through the DLL,
    // so the Volume event must reach the client even though GML `sound_volume` skips music.
    run(|ctx, _, ds| {
        let id = spawn_ds_music(ctx, ds, MUSIC_MM);
        for _ in 0..2 {
            step(ctx, id);
        }
        assert_eq!(volumes_of(ctx, MUSIC_MM), vec![1.0, 0.99]);
        builtins::death_sound::release(ctx).expect("release");
        assert_eq!(volumes_of(ctx, MUSIC_MM).last(), Some(&1.0), "restored to full");
    });
}

#[test]
fn the_death_sound_plays_one_tick_after_create_and_only_once_at_a_time() {
    run(|ctx, _, ds| {
        let id = spawn_ds(ctx, ds);
        assert!(!playing(ctx, DEATH), "not on the Create tick");
        builtins::on_event(ctx, id, &EventKind::Alarm(0)).expect("alarm");
        assert!(playing(ctx, DEATH));
        let copies = ctx.w.sound.copies.len();
        builtins::on_event(ctx, id, &EventKind::Alarm(0)).expect("alarm");
        assert_eq!(ctx.w.sound.copies.len(), copies, "already playing");
    });
}

#[test]
fn the_death_step_creates_the_object_and_the_retry_releases_it() {
    run(|ctx, kid, _| {
        let k = ctx.spawn(kid, r(1.0), r(2.0), SpawnInit::default()).unwrap();
        kid::run_action(ctx, k, &KidAction::Common(CommonAction::CreateDefaults)).unwrap();
        api::kill(ctx, k, KillCause::Boundary).expect("kill");
        let alive = |ctx: &Ctx| {
            ctx.w
                .iter_alive()
                .filter(|i| {
                    ctx.def
                        .kind(i.kind)
                        .is_some_and(|d| d.base == Builtin::DeathSound)
                })
                .count()
        };
        assert_eq!(alive(ctx), 1, "the death step made one");
        let id = ctx
            .w
            .iter_alive()
            .find(|i| {
                ctx.def
                    .kind(i.kind)
                    .is_some_and(|d| d.base == Builtin::DeathSound)
            })
            .unwrap()
            .id;
        let ds = ctx.w.get(id).unwrap();
        assert_eq!(
            (ds.m.x(), ds.m.y()),
            (Real::ZERO, Real::ZERO),
            "made at (0, 0), not at the kid (1, 2)"
        );
        builtins::on_event(ctx, id, &EventKind::Alarm(0)).unwrap();
        assert!(playing(ctx, DEATH));
        builtins::death_sound::release(ctx).expect("release");
        assert!(!playing(ctx, DEATH), "the death sound stops");
        assert_eq!(alive(ctx), 0, "and the object is gone");
    });
}

#[test]
fn without_a_music_param_it_fades_the_music_playing_at_create() {
    run(|ctx, _, ds| {
        // The looping music plays first; a one-shot effect after it is not music.
        sound::play(ctx, MUSIC, true, 0).expect("music");
        sound::play(ctx, DEATH, false, 0).expect("effect");
        let mut p = Params::default();
        p.0.insert("sound".into(), ParamValue::Sound(DEATH));
        let id = ctx
            .spawn(
                ds,
                r(0.0),
                r(0.0),
                SpawnInit {
                    params: p,
                    ..SpawnInit::default()
                },
            )
            .expect("spawn");
        builtins::on_event(ctx, id, &EventKind::Create).expect("create");
        for _ in 0..2 {
            step(ctx, id);
        }
        assert_eq!(volumes(ctx), vec![1.0, 0.99]);
    });
}

#[test]
fn without_a_music_param_and_no_music_playing_only_the_sound_plays() {
    run(|ctx, _, ds| {
        let mut p = Params::default();
        p.0.insert("sound".into(), ParamValue::Sound(DEATH));
        let id = ctx
            .spawn(
                ds,
                r(0.0),
                r(0.0),
                SpawnInit {
                    params: p,
                    ..SpawnInit::default()
                },
            )
            .expect("spawn");
        builtins::on_event(ctx, id, &EventKind::Create).expect("create");
        step(ctx, id);
        assert!(volumes(ctx).is_empty());
    });
}
