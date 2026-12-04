//! `play_music(name, #{ from_tick: n })` (#1391): the offset rides the queued `Play` event and
//! the sim's sound state stays the play-from-start state. Part of the conformance module, so it
//! runs on every CI target.

use iwbtg_sim::def::testing::GameDefBuilder;
use iwbtg_sim::def::{
    Builtin, GameDef, KindDef, KindId, RoomDef, RoomId, ScriptDef, ScriptId, SoundDef, SoundId, SoundKind,
};
use iwbtg_sim::events::EventKind;
use iwbtg_sim::num::Real;
use iwbtg_sim::output::OutputEvent;
use iwbtg_sim::rules::RunnerRules;
use iwbtg_sim::rules::sound::SoundModel;
use iwbtg_sim::script::validate::validate;
use iwbtg_sim::script::{ScriptHost, ScriptRuntime};
use iwbtg_sim::sound::{SoundOutput, SoundTarget, is_playing};
use iwbtg_sim::world::{Ctx, InstId, SpawnInit, World};

const SONG: SoundId = SoundId(0);
const PING: SoundId = SoundId(1);
const LEN: u32 = 500;

const SCRIPT: &str = r#"
fn user(n) {
    let n = to_int(n);
    if n == 0 { play_music("song"); }
    else if n == 1 { play_music("song", #{ from_tick: 250 }); }
    else if n == 2 { play_music("song", #{ from_tick: 750 }); }
    else if n == 3 { play_music("song", #{ from_tick: -1 }); }
    else if n == 4 { play_music("song", #{ from_tick: 1.5 }); }
    else if n == 5 { play_music("song", #{ from_tick: "x" }); }
    else if n == 6 { play_music("song", #{ from_tickt: 1 }); }
    else if n == 7 { stop_music(); }
    else if n == 8 { play_sound("ping"); play_music("song"); }
    else if n == 9 { stop_sounds(); }
    else if n == 10 { stop_sound("ping"); }
    else if n == 11 { stop_sound("nope"); }
}
"#;

struct Game {
    def: GameDef,
    rules: RunnerRules,
    scripts: ScriptRuntime,
    w: World,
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
        self.ctx()
            .spawn(KindId(0), Real::ZERO, Real::ZERO, SpawnInit::default())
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

    /// Takes this call's sound events.
    fn sound_events(&mut self) -> Vec<SoundOutput> {
        std::mem::take(&mut self.w.output)
            .into_iter()
            .filter_map(|e| match e {
                OutputEvent::Sound(s) => Some(s),
                _ => None,
            })
            .collect()
    }

    fn playing(&self) -> bool {
        is_playing(&self.w, &self.def, SONG, &self.rules.sound)
    }
}

fn game() -> Game {
    let mut b = GameDefBuilder::new("audio1391");
    let room = b.room(RoomDef::new("room", 320, 240));
    let kind = b.kind(KindDef::new("holder", Builtin::Block));
    b.start_room(room);
    let mut def = b.build().expect("def");
    def.sounds.push(SoundDef {
        name: "song".into(),
        kind: SoundKind::Multimedia,
        length_ticks: LEN,
        volume: Real::ONE,
        pan: Real::ZERO,
    });
    def.sounds.push(SoundDef {
        name: "ping".into(),
        kind: SoundKind::Normal,
        length_ticks: 30,
        volume: Real::ONE,
        pan: Real::ZERO,
    });
    def.scripts.push(ScriptDef {
        name: "scripts/audio.rhai".into(),
        source: SCRIPT.into(),
    });
    def.kinds[kind.0 as usize].script = Some(ScriptId(0));
    let issues = validate(&def);
    assert!(
        issues.is_empty(),
        "the validator accepts the audio script: {issues:?}"
    );
    let rules = RunnerRules::default();
    let scripts = ScriptRuntime::new(&def, &rules).expect("scripts compile");
    Game {
        def,
        rules,
        scripts,
        w: World::new(RoomId(0), 7),
    }
}

fn play(from_ticks: u32) -> SoundOutput {
    SoundOutput::Play {
        target: SoundTarget::Builtin(SONG),
        looping: true,
        length_ticks: LEN,
        from_ticks,
        tick: 0,
    }
}

/// #1391: without options the track starts at the beginning.
#[test]
fn play_music_starts_at_the_beginning_by_default() {
    let mut g = game();
    let me = g.holder();
    g.user(me, 0).expect("play_music");
    assert_eq!(g.sound_events(), vec![play(0)]);
    assert!(g.playing());
}

/// #1391: `from_tick` rides the event; the sim's copy is the same as a play from the start, so
/// `sound_isplaying`, `Copy` and the state hash do not change.
#[test]
fn from_tick_rides_the_event_and_leaves_the_state_alone() {
    let mut from_start = game();
    let a = from_start.holder();
    from_start.user(a, 0).expect("play_music");
    let mut offset = game();
    let b = offset.holder();
    offset.user(b, 1).expect("play_music from_tick");

    assert_eq!(offset.sound_events(), vec![play(250)]);
    assert_eq!(from_start.w.sound.copies, offset.w.sound.copies);
    assert!(from_start.playing() && offset.playing());
}

/// #1391: a value past a known length wraps, so every loop restarts inside the track.
#[test]
fn a_from_tick_past_the_length_wraps() {
    let mut g = game();
    let me = g.holder();
    g.user(me, 2).expect("play_music wrapped");
    assert_eq!(g.sound_events(), vec![play(750 % LEN)]);
}

/// #1391: a bad `from_tick` or an unknown key is a script error and queues no play.
#[test]
fn a_bad_from_tick_is_a_script_error() {
    for (n, what) in [
        (3, "a negative number"),
        (4, "a fraction"),
        (5, "a non-number"),
        (6, "an unknown key"),
    ] {
        let mut g = game();
        let me = g.holder();
        let err = g.user(me, n).expect_err(what);
        assert!(err.contains("play_music"), "{what}: {err}");
        assert!(g.sound_events().is_empty(), "{what} queued a play");
        assert!(!g.playing(), "{what} started the track");
    }
}

/// #1950: `stop_sounds` (GML `sound_stop_all`) ends every built-in copy, a one-shot and music,
/// and queues one `StopAll` for the client.
#[test]
fn stop_sounds_ends_every_builtin_copy() {
    let mut g = game();
    let me = g.holder();
    g.user(me, 8).expect("play_sound and play_music");
    assert!(g.playing(), "music started");
    assert!(is_playing(&g.w, &g.def, PING, &g.rules.sound), "one-shot started");
    g.sound_events();
    g.user(me, 9).expect("stop_sounds");
    assert_eq!(
        g.sound_events(),
        vec![SoundOutput::StopAll {
            adapter: false,
            tick: 0,
        }]
    );
    assert!(!g.playing(), "music stopped");
    assert!(
        !is_playing(&g.w, &g.def, PING, &g.rules.sound),
        "one-shot stopped"
    );
}

/// #1998: `stop_sound` (GML `sound_stop`) ends every copy of one sound and leaves the music
/// and other sounds playing; an unknown name is an error and queues nothing.
#[test]
fn stop_sound_ends_one_copy_and_keeps_the_rest() {
    let mut g = game();
    let me = g.holder();
    g.user(me, 8).expect("play_sound and play_music");
    g.sound_events();
    g.user(me, 10).expect("stop_sound");
    assert_eq!(
        g.sound_events(),
        vec![SoundOutput::Stop {
            target: SoundTarget::Builtin(PING),
            tick: 0,
        }]
    );
    assert!(
        !is_playing(&g.w, &g.def, PING, &g.rules.sound),
        "one-shot stopped"
    );
    assert!(g.playing(), "music kept playing");

    let err = g.user(me, 11).expect_err("unknown sound");
    assert!(err.contains("unknown sound"), "{err}");
    assert!(g.sound_events().is_empty(), "unknown name queued a stop");
}

/// #1391: `stop_music` stops the multimedia copy.
#[test]
fn stop_music_stops_the_track_from_a_from_tick_play() {
    let mut g = game();
    let me = g.holder();
    g.user(me, 1).expect("play_music");
    g.sound_events();
    g.user(me, 7).expect("stop_music");
    assert_eq!(
        g.sound_events(),
        vec![SoundOutput::Stop {
            target: SoundTarget::Builtin(SONG),
            tick: 0,
        }]
    );
    assert!(!g.playing());
}
