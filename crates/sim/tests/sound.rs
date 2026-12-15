//! The sound model and the DLL adapters (#20; docs/ARCHITECTURE.md, register S1-S5).

use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{GameDef, RoomDef, SoundDef, SoundId, SoundKind};
use iwbtg_sim::hash::state_hash;
use iwbtg_sim::num::Real;
use iwbtg_sim::output::OutputEvent;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::rules::sound::{LoopPlaying, MultimediaSecond, SoundModel};
use iwbtg_sim::script::ScriptRuntime;
use iwbtg_sim::sound::{self, SoundOutput, SoundTarget, cleanmem, gmfmod, supersound};
use iwbtg_sim::world::{Ctx, World};

const FX: SoundId = SoundId(0);
const FX2: SoundId = SoundId(1);
const BGM: SoundId = SoundId(2);
const BGM2: SoundId = SoundId(3);

fn sd(name: &str, kind: SoundKind, length_ticks: u32) -> SoundDef {
    SoundDef {
        name: name.into(),
        kind,
        length_ticks,
        volume: Real::ONE,
        pan: Real::ZERO,
    }
}

struct Rig {
    def: GameDef,
    rules: RunnerRules,
    w: World,
    mode: Option<SoundModel>,
}

fn rig(mode: Option<SoundModel>) -> Rig {
    let mut b = GameDefBuilder::new("wp10");
    let room = b.room(RoomDef::new("r", 800, 608));
    let mut def = b.build().unwrap();
    def.sounds = vec![
        sd("fx", SoundKind::Normal, 10),
        sd("fx2", SoundKind::Normal, 5),
        sd("bgm", SoundKind::Multimedia, 100),
        sd("bgm2", SoundKind::Multimedia, 50),
    ];
    Rig {
        def,
        rules: RunnerRules::default(),
        w: World::new(room, 1),
        mode,
    }
}

impl Rig {
    fn with<T>(&mut self, f: impl FnOnce(&mut Ctx) -> T) -> T {
        let scripts = ScriptRuntime::default();
        let mut ctx = Ctx {
            def: &self.def,
            rules: &self.rules,
            w: &mut self.w,
            scripts: &scripts,
            sound_model: self.mode,
        };
        f(&mut ctx)
    }

    fn play(&mut self, s: SoundId, looping: bool) {
        self.with(|c| sound::play(c, s, looping, 0).unwrap());
    }

    fn playing(&self, s: SoundId) -> bool {
        sound::is_playing(&self.w, &self.def, s, &self.rules.sound)
    }

    /// One tick: row 16, then the tick counter.
    fn tick(&mut self) {
        self.with(sound::tick);
        self.w.tick += 1;
    }

    fn sound_events(&mut self) -> Vec<SoundOutput> {
        std::mem::take(&mut self.w.output)
            .into_iter()
            .filter_map(|e| match e {
                OutputEvent::Sound(s) => Some(s),
                _ => None,
            })
            .collect()
    }
}

fn r(v: f64) -> Real {
    Real::new(v)
}

// ---- built-in model ------------------------------------------------------------------------

#[test]
fn normal_sound_plays_for_its_length_then_ends() {
    let mut g = rig(None);
    assert!(!g.playing(FX));
    g.play(FX, false);
    assert!(g.playing(FX), "visible in the same tick (S1 default 0)");
    for _ in 0..9 {
        g.tick();
        assert!(g.playing(FX));
    }
    g.tick(); // tick 10: 10 ticks have passed
    assert!(!g.playing(FX));
    assert!(g.w.sound.copies.is_empty(), "row 16 dropped it");
}

#[test]
fn ended_copy_is_not_playing_even_if_row_16_did_not_run() {
    let mut g = rig(None);
    g.play(FX2, false);
    g.w.tick += 5;
    assert!(!g.playing(FX2));
}

#[test]
fn normal_copies_overlap_and_loop_runs_until_stopped() {
    let mut g = rig(None);
    g.play(FX, false);
    g.play(FX, false);
    assert_eq!(g.w.sound.copies.len(), 2);
    g.play(FX2, true);
    for _ in 0..200 {
        g.tick();
    }
    assert!(!g.playing(FX));
    assert!(g.playing(FX2), "a looping copy never ends");
    g.with(|c| sound::stop(c, FX2));
    assert!(!g.playing(FX2), "a stop is visible at once");
}

/// #1173: a sound without `length_ticks` (0, "unknown") plays until it is stopped, like the DLL
/// adapters: `sound_isplaying` stays true, row 16 keeps the copy, and the client is told 0.
#[test]
fn an_unknown_length_one_shot_plays_until_stopped() {
    let mut g = rig(None);
    g.def.sounds.push(sd("nolen", SoundKind::Normal, 0));
    g.def.sounds.push(sd("nolen_bgm", SoundKind::Multimedia, 0));
    let (fx, bgm) = (SoundId(4), SoundId(5));
    g.w.tick = 3;
    g.play(fx, false);
    g.play(bgm, false);
    assert_eq!(
        g.sound_events(),
        vec![
            SoundOutput::Play {
                target: SoundTarget::Builtin(fx),
                looping: false,
                length_ticks: 0,
                from_ticks: 0,
                tick: 3,
            },
            SoundOutput::Play {
                target: SoundTarget::Builtin(bgm),
                looping: false,
                length_ticks: 0,
                from_ticks: 0,
                tick: 3,
            },
        ]
    );
    assert!(g.playing(fx), "playing in the tick it started");
    for _ in 0..10_000 {
        g.tick();
    }
    assert!(g.playing(fx) && g.playing(bgm), "still playing; row 16 kept both");
    assert_eq!(g.w.sound.copies.len(), 2);
    assert_eq!(sound::current_music(&g.w), Some(bgm));
    g.with(|c| sound::stop(c, fx));
    assert!(!g.playing(fx) && g.playing(bgm), "sound_stop ends it");
    g.with(sound::stop_all);
    assert!(!g.playing(bgm), "sound_stop_all ends it");
}

#[test]
fn stop_ends_every_copy_and_stop_all_ends_all() {
    let mut g = rig(None);
    g.play(FX, false);
    g.play(FX, false);
    g.play(BGM, true);
    g.sound_events();
    g.with(|c| sound::stop(c, FX));
    assert!(!g.playing(FX) && g.playing(BGM));
    assert_eq!(
        g.sound_events(),
        vec![SoundOutput::Stop {
            target: SoundTarget::Builtin(FX),
            tick: 0,
        }]
    );
    g.with(sound::stop_all);
    assert!(!g.playing(BGM));
    assert_eq!(
        g.sound_events(),
        vec![SoundOutput::StopAll {
            adapter: false,
            tick: 0,
        }]
    );
    // A stop of a sound that is not playing emits nothing.
    g.with(|c| sound::stop(c, FX));
    assert!(g.sound_events().is_empty());
}

#[test]
fn second_multimedia_stops_the_first_by_default() {
    let mut g = rig(None);
    g.play(BGM, true);
    g.play(BGM2, false);
    assert!(!g.playing(BGM) && g.playing(BGM2));
    assert_eq!(g.w.sound.copies.iter().filter(|c| c.multimedia).count(), 1);
}

#[test]
fn second_multimedia_ignored_when_s2_says_so() {
    let mut g = rig(None);
    g.rules.sound.multimedia_second = MultimediaSecond::Ignore;
    g.play(BGM, true);
    g.play(BGM2, false);
    assert!(g.playing(BGM) && !g.playing(BGM2));
}

#[test]
fn same_multimedia_again_is_ignored_or_restarts_per_s3() {
    let mut g = rig(None);
    g.play(BGM, false);
    g.w.tick = 30;
    g.play(BGM, false);
    assert_eq!(g.w.sound.copies[0].start_tick, 0, "ignored (S3 default)");
    g.rules.sound.loop_playing = LoopPlaying::Restart;
    g.play(BGM, false);
    assert_eq!(g.w.sound.copies.len(), 1);
    assert_eq!(g.w.sound.copies[0].start_tick, 30, "restarted");
}

#[test]
fn normal_sound_does_not_disturb_a_multimedia_copy() {
    let mut g = rig(None);
    g.play(BGM, true);
    g.play(FX, false);
    assert!(g.playing(BGM) && g.playing(FX));
}

#[test]
fn isplaying_latency_s1_delays_the_start_only() {
    let mut g = rig(None);
    g.rules.sound.isplaying_latency = 2;
    g.play(FX, true);
    assert!(!g.playing(FX));
    g.tick();
    assert!(!g.playing(FX));
    g.tick();
    assert!(g.playing(FX));
    g.with(|c| sound::stop(c, FX));
    assert!(!g.playing(FX));
}

#[test]
fn unknown_sound_is_an_error_and_not_playing() {
    let mut g = rig(None);
    let bad = SoundId(99);
    assert!(g.with(|c| sound::play(c, bad, false, 0)).is_err());
    assert!(!g.playing(bad));
}

#[test]
fn sound_volume_is_output_only_and_skips_multimedia() {
    let mut g = rig(None);
    let before = state_hash(&g.w);
    g.with(|c| sound::volume(c, FX, r(0.5)).unwrap());
    g.with(|c| sound::volume(c, BGM, r(0.5)).unwrap());
    assert_eq!(state_hash(&g.w), before);
    assert_eq!(
        g.sound_events(),
        vec![SoundOutput::Volume {
            target: SoundTarget::Builtin(FX),
            value: r(0.5),
            tick: 0,
        }]
    );
    assert!(g.with(|c| sound::volume(c, FX, r(f64::NAN))).is_err());
}

#[test]
fn music_volume_reaches_a_multimedia_sound() {
    let mut g = rig(None);
    let before = state_hash(&g.w);
    g.with(|c| sound::music_volume(c, BGM, r(0.5)).unwrap());
    assert_eq!(state_hash(&g.w), before);
    assert_eq!(
        g.sound_events(),
        vec![SoundOutput::Volume {
            target: SoundTarget::Builtin(BGM),
            value: r(0.5),
            tick: 0,
        }]
    );
    assert!(g.with(|c| sound::music_volume(c, BGM, r(f64::NAN))).is_err());
    assert!(g.with(|c| sound::music_volume(c, SoundId(99), r(0.5))).is_err());
}

#[test]
fn what_plays_is_hashed() {
    let mut g = rig(None);
    let idle = state_hash(&g.w);
    g.play(FX, false);
    let playing = state_hash(&g.w);
    assert_ne!(idle, playing);
    g.with(sound::stop_all);
    assert_eq!(state_hash(&g.w), idle);
}

#[test]
fn builtin_model_runs_in_stub_mode_too() {
    let mut g = rig(Some(SoundModel::Stub));
    g.play(FX, false);
    assert!(g.playing(FX));
}

#[test]
fn play_events_carry_the_call_tick_and_the_sound_length() {
    let mut g = rig(None);
    g.w.tick = 7;
    g.play(FX, false);
    assert_eq!(
        g.sound_events(),
        vec![SoundOutput::Play {
            target: SoundTarget::Builtin(FX),
            looping: false,
            length_ticks: 10,
            from_ticks: 0,
            tick: 7,
        }]
    );
    // A looping MULTIMEDIA start reports its package length too (0 = unknown).
    g.w.tick = 12;
    g.play(BGM, true);
    assert_eq!(
        g.sound_events(),
        vec![SoundOutput::Play {
            target: SoundTarget::Builtin(BGM),
            looping: true,
            length_ticks: 100,
            from_ticks: 0,
            tick: 12,
        }]
    );
}

#[test]
fn the_named_sound_models_select_the_adapters() {
    let mut g = rig(None);
    g.rules.sound.model = SoundModel::SuperSound;
    assert_eq!(g.with(supersound::init), "Yes");
    assert_eq!(
        g.with(|c| gmfmod::init(c, r(100.0), r(0.0))),
        Real::ZERO,
        "the GMFMOD adapter is absent"
    );
    g.rules.sound.model = SoundModel::Gmfmod;
    assert_eq!(g.with(supersound::init), "", "the SuperSound adapter is absent");
    assert_eq!(g.with(|c| gmfmod::init(c, r(100.0), r(0.0))), Real::ONE);
    g.rules.sound.model = SoundModel::Event;
    assert_eq!(g.with(supersound::init), "");
    assert_eq!(g.with(|c| gmfmod::init(c, r(100.0), r(0.0))), Real::ZERO);
    // The format-0 default models both adapters, as before the named profiles.
    g.rules.sound.model = SoundModel::Gm8;
    assert_eq!(g.with(supersound::init), "Yes");
    assert_eq!(g.with(|c| gmfmod::init(c, r(100.0), r(0.0))), Real::ONE);
    // A recorder --stub-dlls run overrides the profile with `stub`.
    g.rules.sound.model = SoundModel::SuperSound;
    g.mode = Some(SoundModel::Stub);
    assert_eq!(g.with(supersound::init), "");
    assert_eq!(g.with(|c| gmfmod::init(c, r(100.0), r(0.0))), Real::ZERO);
}

#[test]
fn the_event_model_keeps_the_builtin_events() {
    let mut g = rig(None);
    g.rules.sound.model = SoundModel::Event;
    g.play(FX, false);
    assert!(g.playing(FX), "the built-in copy model runs in every profile");
    assert!(matches!(
        g.sound_events().as_slice(),
        [SoundOutput::Play { length_ticks: 10, .. }]
    ));
}

// ---- SuperSound ----------------------------------------------------------------------------

#[test]
fn supersound_getters_return_exactly_the_last_value_set() {
    let mut g = rig(None);
    assert_eq!(
        g.with(|c| supersound::load(c, "a.ogg", true, 0)),
        "0",
        "before init"
    );
    assert_eq!(g.with(supersound::init), "Yes");
    let h = g.with(|c| supersound::load(c, "a.ogg", true, 0));
    assert_eq!(h, "1");
    assert_eq!(
        g.with(|c| supersound::get_volume(c, &h)),
        "0",
        "new handle: full volume"
    );
    for v in [-2000.0, -1234.0, -10000.0, 0.0] {
        assert_eq!(g.with(|c| supersound::set_volume(c, &h, r(v))), "1");
        assert_eq!(g.with(|c| supersound::get_volume(c, &h)), format!("{v}"));
    }
    // Invalid handle.
    assert_eq!(g.with(|c| supersound::is_playing(c, "7")), "-1");
    assert_eq!(g.with(|c| supersound::is_playing(c, "x")), "-1");
    assert_eq!(g.with(|c| supersound::set_volume(c, "7", r(1.0))), "0");
}

#[test]
fn supersound_play_loop_pause_resume_stop_and_length() {
    let mut g = rig(None);
    g.with(supersound::init);
    let h = g.with(|c| supersound::load(c, "a.ogg", true, 20));
    assert_eq!(g.with(|c| supersound::is_playing(c, &h)), "0");
    g.with(|c| supersound::play(c, &h));
    assert_eq!(g.with(|c| supersound::is_playing(c, &h)), "1");
    for _ in 0..5 {
        g.tick();
    }
    assert_eq!(g.with(|c| supersound::pause(c, &h)), "1");
    assert_eq!(g.with(|c| supersound::is_paused(c, &h)), "1");
    assert_eq!(g.with(|c| supersound::is_playing(c, &h)), "0");
    for _ in 0..100 {
        g.tick();
    }
    assert_eq!(g.with(|c| supersound::resume(c, &h)), "1");
    assert_eq!(
        g.with(|c| supersound::is_playing(c, &h)),
        "1",
        "the pause did not count"
    );
    for _ in 0..14 {
        g.tick();
    }
    assert_eq!(g.with(|c| supersound::is_playing(c, &h)), "1");
    g.tick();
    g.tick();
    assert_eq!(g.with(|c| supersound::is_playing(c, &h)), "0", "ran its 20 ticks");
    // Loop, then stop; a freed handle is invalid.
    g.with(|c| supersound::loop_sound(c, &h));
    for _ in 0..500 {
        g.tick();
    }
    assert_eq!(g.with(|c| supersound::is_playing(c, &h)), "1");
    assert_eq!(g.with(|c| supersound::is_looping(c, &h)), "1");
    g.with(|c| supersound::stop(c, &h));
    assert_eq!(g.with(|c| supersound::is_playing(c, &h)), "0");
    g.with(|c| supersound::free(c, &h));
    assert_eq!(g.with(|c| supersound::is_playing(c, &h)), "-1");
}

#[test]
fn supersound_unknown_length_plays_until_stopped_and_stop_all_leaves_it() {
    let mut g = rig(None);
    g.with(supersound::init);
    let h = g.with(|c| supersound::load(c, "a.ogg", true, 0));
    g.with(|c| supersound::play(c, &h));
    for _ in 0..300 {
        g.tick();
    }
    g.with(sound::stop_all);
    assert_eq!(g.with(|c| supersound::is_playing(c, &h)), "1");
}

// ---- GMFMODSimple --------------------------------------------------------------------------

#[test]
fn gmfmod_ids_groups_and_exact_getters() {
    let mut g = rig(None);
    assert_eq!(
        g.with(|c| gmfmod::sound_add(c, "a.ogg", false, false, 0)),
        Real::ZERO,
        "before init"
    );
    g.with(|c| gmfmod::init(c, r(100.0), r(0.0)));
    let s1 = g.with(|c| gmfmod::sound_add(c, "a.ogg", false, false, 0));
    let s2 = g.with(|c| gmfmod::sound_add(c, "b.wav", false, false, 10));
    assert_eq!((s1.get(), s2.get()), (1.0, 2.0));
    assert_eq!(
        g.with(|c| gmfmod::sound_play(c, Real::ZERO, false)),
        Real::ZERO,
        "sound 0 errors"
    );
    assert_eq!(g.with(|c| gmfmod::sound_play(c, r(9.0), false)), Real::ZERO);
    g.with(|c| gmfmod::sound_set_group(c, s1, r(1.0)));
    assert!(
        g.sound_events().contains(&SoundOutput::Group {
            sound: 1,
            group: 1,
            tick: 0
        }),
        "the client is told which group the sound joined"
    );
    let music = g.with(|c| gmfmod::sound_loop(c, s1, false));
    let fx = g.with(|c| gmfmod::sound_play(c, s2, false));
    assert_eq!((music.get(), fx.get()), (1.0, 2.0));
    // Volume and pitch: defaults 1, then exactly what was set.
    assert_eq!(g.with(|c| gmfmod::group_get_volume(c, r(1.0))), Real::ONE);
    let v = 0.123_456_789_012_345_67;
    g.with(|c| gmfmod::group_set_volume(c, r(1.0), r(v)));
    assert_eq!(
        g.with(|c| gmfmod::group_get_volume(c, r(1.0))).get().to_bits(),
        v.to_bits()
    );
    let p = 1.0 / 76.0;
    g.with(|c| gmfmod::group_set_pitch(c, r(1.0), r(p)));
    assert_eq!(
        g.with(|c| gmfmod::group_get_pitch(c, r(1.0))).get().to_bits(),
        p.to_bits()
    );
    assert_eq!(
        g.with(|c| gmfmod::group_get_pitch(c, r(9.0))),
        Real::ZERO,
        "bad group"
    );
    // The client hears the group changes as events.
    let events = g.sound_events();
    assert!(
        events.contains(&SoundOutput::Volume {
            target: SoundTarget::FmodGroup(1),
            value: r(v),
            tick: 0,
        }),
        "{events:?}"
    );
    assert!(
        events.contains(&SoundOutput::Pitch {
            target: SoundTarget::FmodGroup(1),
            value: r(p),
            tick: 0,
        }),
        "{events:?}"
    );
    // A group stop ends the group's instances only.
    g.with(|c| gmfmod::group_stop(c, r(1.0)));
    assert_eq!(
        g.sound_events(),
        vec![SoundOutput::Stop {
            target: SoundTarget::FmodGroup(1),
            tick: 0,
        }]
    );
    assert_eq!(g.with(|c| gmfmod::instance_is_playing(c, music)), Real::ZERO);
    assert_eq!(g.with(|c| gmfmod::instance_is_playing(c, fx)), Real::ONE);
    // One-shot ends after its length; update is a no-op.
    for _ in 0..10 {
        g.with(gmfmod::update);
        g.tick();
    }
    assert_eq!(
        g.with(|c| gmfmod::instance_is_playing(c, fx)),
        Real::ZERO,
        "invalid when over"
    );
    // Instance volume and stop.
    let again = g.with(|c| gmfmod::sound_loop(c, s1, true));
    assert_eq!(g.with(|c| gmfmod::instance_get_volume(c, again)), Real::ONE);
    g.with(|c| gmfmod::instance_set_volume(c, again, r(0.25)));
    assert_eq!(g.with(|c| gmfmod::instance_get_volume(c, again)), r(0.25));
    assert_eq!(g.with(|c| gmfmod::instance_stop(c, again)), Real::ONE);
    assert_eq!(g.with(|c| gmfmod::instance_stop(c, again)), Real::ZERO);
    g.with(gmfmod::all_stop);
    assert!(g.w.sound.gmfmod.instances.is_empty());
}

#[test]
fn gmfmod_streamed_sound_restarts_instead_of_overlapping() {
    let mut g = rig(None);
    g.with(|c| gmfmod::init(c, r(100.0), r(0.0)));
    let streamed = g.with(|c| gmfmod::sound_add(c, "s.mp3", false, true, 0));
    let plain = g.with(|c| gmfmod::sound_add(c, "p.wav", false, false, 0));
    let a = g.with(|c| gmfmod::sound_play(c, streamed, false));
    let b = g.with(|c| gmfmod::sound_play(c, streamed, false));
    assert_ne!(a, b);
    assert_eq!(g.w.sound.gmfmod.instances.len(), 1, "the first was halted");
    g.with(|c| gmfmod::sound_play(c, plain, false));
    g.with(|c| gmfmod::sound_play(c, plain, false));
    assert_eq!(g.w.sound.gmfmod.instances.len(), 3, "a plain sound overlaps");
}

#[test]
fn gmfmod_instance_limit_and_pause() {
    let mut g = rig(None);
    g.with(|c| gmfmod::init(c, r(2.0), r(0.0)));
    let s = g.with(|c| gmfmod::sound_add(c, "p.wav", false, false, 10));
    let a = g.with(|c| gmfmod::sound_play(c, s, true));
    assert_ne!(a, Real::ZERO);
    assert_eq!(
        g.with(|c| gmfmod::instance_is_playing(c, a)),
        Real::ZERO,
        "started paused"
    );
    g.with(|c| gmfmod::instance_set_paused(c, a, false));
    assert_eq!(g.with(|c| gmfmod::instance_is_playing(c, a)), Real::ONE);
    g.with(|c| gmfmod::sound_play(c, s, false));
    assert_eq!(
        g.with(|c| gmfmod::sound_play(c, s, false)),
        Real::ZERO,
        "limit of 2 reached"
    );
}

// ---- Stub mode and CleanMem ----------------------------------------------------------------

#[test]
fn stub_mode_returns_zero_or_empty_and_changes_nothing() {
    let mut g = rig(Some(SoundModel::Stub));
    let before = state_hash(&g.w);
    assert_eq!(g.with(supersound::init), "");
    assert_eq!(g.with(|c| supersound::load(c, "a.ogg", true, 0)), "");
    assert_eq!(g.with(|c| supersound::get_volume(c, "1")), "");
    assert_eq!(g.with(|c| supersound::set_volume(c, "1", r(-5.0))), "");
    assert_eq!(g.with(|c| supersound::is_playing(c, "1")), "");
    assert_eq!(g.with(|c| gmfmod::init(c, r(100.0), r(0.0))), Real::ZERO);
    assert_eq!(
        g.with(|c| gmfmod::sound_add(c, "a.ogg", false, false, 0)),
        Real::ZERO
    );
    assert_eq!(g.with(|c| gmfmod::sound_play(c, r(1.0), false)), Real::ZERO);
    assert_eq!(g.with(|c| gmfmod::group_get_volume(c, r(1.0))), Real::ZERO);
    assert_eq!(g.with(|c| gmfmod::group_set_pitch(c, r(1.0), r(0.5))), Real::ZERO);
    assert_eq!(g.with(|c| cleanmem::clean(c)), Real::ZERO);
    assert_eq!(g.with(|c| cleanmem::get_mem(c)), Real::ZERO);
    assert_eq!(state_hash(&g.w), before);
    assert!(g.sound_events().is_empty());
}

#[test]
fn cleanmem_is_a_no_op_that_reports_success() {
    let mut g = rig(None);
    let before = state_hash(&g.w);
    assert_eq!(g.with(|c| cleanmem::clean(c)), Real::ONE);
    assert!(g.with(|c| cleanmem::get_mem(c)).get() > 0.0);
    assert_eq!(state_hash(&g.w), before);
}

#[test]
fn a_stub_profile_stubs_cleanmem_too() {
    let mut g = rig(None);
    g.rules.sound.model = SoundModel::Stub;
    assert_eq!(g.with(|c| cleanmem::clean(c)), Real::ZERO);
    assert_eq!(g.with(|c| cleanmem::get_mem(c)), Real::ZERO);
}
