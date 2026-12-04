//! The simulation handle the client, server and CLI drive (docs/ARCHITECTURE.md).
//!
use std::sync::Arc;

use crate::def::GameDef;
use crate::error::SimError;
use crate::input::InputFrame;
use crate::rng::RngStreams;
use crate::room::{self, StartPoint};
use crate::rules::RunnerRules;
use crate::rules::sound::SoundModel;
use crate::script::{PreparedScripts, ScriptRuntime};
use crate::stripped::PlayMode;
use crate::tick;
use crate::timing::Split;
use crate::world::{Ctx, SimStatus, World};

/// How a run starts.
#[derive(Clone, PartialEq, Debug)]
pub struct SimOptions {
    /// Where the run starts.
    pub start: StartPoint,
    /// The RNG seed (replay header).
    pub seed: u32,
    /// The sound model override: `None` plays the profile's model, `Some` wins (the recorder's
    /// `--stub-dlls` passes `Some(SoundModel::Stub)`). [`Ctx::sound_model`] folds it with the
    /// profile's value.
    pub sound_model: Option<SoundModel>,
    /// Play original or ranked (stripped): what `GameDef::stripped` changes (#561). In the
    /// replay header.
    pub mode: PlayMode,
    /// The map the run plays, by id (`GameDef::maps`, #505): its timing chain, and in a
    /// stripped run its ranked start. `None` is the package's first map (`main` without
    /// `[[maps]]`). The replay header records the resolved id ([`Sim::map_id`]).
    pub map: Option<String>,
}

/// What one tick did.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StepResult {
    /// The world's tick after the step.
    pub tick: u64,
    /// Running, halted or ended after the step.
    pub status: SimStatus,
    /// Timing splits recorded this tick.
    pub splits: Vec<Split>,
}

/// One running game.
#[derive(Clone, Debug)]
pub struct Sim {
    pub(crate) def: Arc<GameDef>,
    pub(crate) rules: RunnerRules,
    pub(crate) world: World,
    pub(crate) options: SimOptions,
    /// The compiled scripts, lent to each `Ctx` as `ctx.scripts`.
    pub(crate) scripts: ScriptRuntime,
    /// Between `step_rows` and `finish_step`.
    pub(crate) rows_done: bool,
}

/// The rules a run uses: the runner's, with the package's FPU model.
fn run_rules(def: &GameDef) -> Result<RunnerRules, SimError> {
    let mut rules = RunnerRules::for_runner(def.runner, def.engine_rev)?;
    rules.num.float_model = def.float_model;
    Ok(rules)
}

impl Sim {
    /// Sets up the world from `options.start`: rules from the game's runner and engine_rev,
    /// the script host (`ScriptRuntime::new`), boot instances, the first room, Game Start
    /// (`room::start_game`). Every `Ctx` it builds carries `options.sound_model`.
    ///
    /// The world starts in `GameDef::start_room` at tick 0 before `start_game` moves it. A
    /// start that halts is returned as the error, and so is a map the package does not have.
    pub fn new(def: Arc<GameDef>, options: SimOptions) -> Result<Sim, SimError> {
        let sim = Sim::new_or_halted(def, options)?;
        if let SimStatus::Halted(e) = &sim.world.status {
            return Err(e.clone());
        }
        Ok(sim)
    }

    /// Compiles the package's scripts once so a quick retry can reuse them (#1021, #1093).
    ///
    /// The artifact is immutable. Every run from it gets a fresh Rhai engine and its own RNG,
    /// budget, log and parked world; see [`Sim::new_or_halted_prepared`].
    pub fn prepare(def: &GameDef) -> Result<PreparedScripts, SimError> {
        PreparedScripts::new(def, &run_rules(def)?)
    }

    /// [`Sim::new`], except that a start that halts (a script error in a start-room Create, #946)
    /// is returned as the halted sim, `SimStatus::Halted` in its world, as a halt during play
    /// leaves it. Only a sim that cannot be set up is an error: a map the package does not have,
    /// a runner it does not support, scripts that do not compile.
    pub fn new_or_halted(def: Arc<GameDef>, options: SimOptions) -> Result<Sim, SimError> {
        // Keep the error precedence: map, then rules/scripts (the prepare compiles).
        let map = Sim::map_for(&def, &options)?;
        let prepared = Sim::prepare(&def)?;
        Sim::build(def, options, map, &prepared)
    }

    /// [`Sim::new_or_halted`] with an artifact from [`Sim::prepare`]: the same start, without
    /// compiling the scripts again. A quick retry uses this (#1093; the client cache is
    /// #1093B).
    pub fn new_or_halted_prepared(
        def: Arc<GameDef>,
        options: SimOptions,
        prepared: &PreparedScripts,
    ) -> Result<Sim, SimError> {
        let map = Sim::map_for(&def, &options)?;
        Sim::build(def, options, map, prepared)
    }

    /// [`Sim::new`] with a prepared artifact: a start that halts is returned as the error.
    pub fn new_prepared(
        def: Arc<GameDef>,
        options: SimOptions,
        prepared: &PreparedScripts,
    ) -> Result<Sim, SimError> {
        let sim = Sim::new_or_halted_prepared(def, options, prepared)?;
        if let SimStatus::Halted(e) = &sim.world.status {
            return Err(e.clone());
        }
        Ok(sim)
    }

    /// The map error first, as every constructor has always reported it.
    fn map_for(def: &GameDef, options: &SimOptions) -> Result<u16, SimError> {
        def.map_index(options.map.as_deref()).ok_or_else(|| {
            SimError::unsupported(format!(
                "map `{}` is not in package `{}`",
                options.map.as_deref().unwrap_or_default(),
                def.id
            ))
        })
    }

    /// The shared body of the constructors after the map check and script preparation.
    fn build(
        def: Arc<GameDef>,
        options: SimOptions,
        map: u16,
        prepared: &PreparedScripts,
    ) -> Result<Sim, SimError> {
        let rules = run_rules(&def)?;
        let scripts = ScriptRuntime::new_run(Arc::clone(&def), &rules, prepared)?;
        let mut world = World::new(def.start_room, options.seed);
        // The ruleset selects the stream layout; the state it observes is hashed.
        world.streams = RngStreams::seeded(options.seed, rules.rng.layout);
        world.next_id = World::first_runtime_id(&def);
        world.mode = options.mode;
        world.map = map;
        {
            let mut ctx = Ctx {
                def: def.as_ref(),
                rules: &rules,
                w: &mut world,
                scripts: &scripts,
                sound_model: options.sound_model,
            };
            // An error here has halted the world (`room::start_game`): it is in `world.status`.
            let _ = room::start_game(&mut ctx, &options.start);
        }
        Ok(Sim {
            def,
            rules,
            world,
            options,
            scripts,
            rows_done: false,
        })
    }

    /// Runs one tick with this input. A halted or ended sim does nothing. `World::output` holds
    /// the client events of this tick only (cleared first), except that the first step (tick 0)
    /// keeps what `Sim::new` produced: the first room's start (music, sounds, shake) is reported
    /// with tick 0, so a client that reads `output` after every step never misses it and must
    /// not also read it after `Sim::new`. Reaching `GameDef::max_ticks` halts
    /// with `SimError::Overflow`; any error halts (docs/ARCHITECTURE.md).
    pub fn step(&mut self, input: InputFrame) -> StepResult {
        self.step_rows(input);
        self.finish_step()
    }

    /// Rows 0-14 of [`Sim::step`]. Returns whether a room change is pending: the world then is
    /// what the original's recorder samples on the tick of a room change (the old room's
    /// instances with the kid already moved, #450). Call [`Sim::finish_step`] next; `step` does.
    pub fn step_rows(&mut self, input: InputFrame) -> bool {
        self.rows_done = false;
        if self.world.status == SimStatus::Running {
            if self.world.tick > 0 {
                self.world.output.clear();
            }
            let mut ctx = Ctx {
                def: &self.def,
                rules: &self.rules,
                w: &mut self.world,
                scripts: &self.scripts,
                sound_model: self.options.sound_model,
            };
            if ctx.w.tick >= ctx.def.max_ticks {
                ctx.halt(SimError::overflow(format!("max_ticks ({})", ctx.def.max_ticks)));
            } else {
                self.rows_done = tick::run_rows(&mut ctx, input, &tick::Hooks::ENGINE).is_some();
            }
        }
        self.rows_done && !self.world.pending.is_empty()
    }

    /// Rows 15-16 of [`Sim::step`] (the room change, the sound tick, the tick count). Does nothing
    /// after a halted [`Sim::step_rows`].
    pub fn finish_step(&mut self) -> StepResult {
        let mut splits = Vec::new();
        if std::mem::take(&mut self.rows_done) {
            let mut ctx = Ctx {
                def: &self.def,
                rules: &self.rules,
                w: &mut self.world,
                scripts: &self.scripts,
                sound_model: self.options.sound_model,
            };
            match tick::finish_tick(&mut ctx, &tick::Hooks::ENGINE) {
                Ok(s) => splits = s,
                Err(e) => {
                    ctx.halt(e);
                }
            }
        }
        StepResult {
            tick: self.world.tick,
            status: self.world.status.clone(),
            splits,
        }
    }

    /// Ranked time so far, in ticks: the ticks the map's timer ran outside every cutscene
    /// and dialogue region (`TimingState::ranked_ticks`, #34). In Play original nothing is
    /// frozen, so it is the timer's ticks.
    pub fn ranked_ticks(&self) -> u64 {
        self.world.timing.ranked_ticks
    }

    /// Whether a cutscene or dialogue region holds now, so the next tick is frozen
    /// (`stripped::region_holds`). Always false in Play original.
    pub fn in_region(&self) -> bool {
        crate::stripped::region_holds(&self.world, &self.def)
    }

    /// Ticks the timer ran while a region held (`TimingState::frozen_ticks`, #34).
    pub fn frozen_ticks(&self) -> u64 {
        self.world.timing.frozen_ticks
    }

    /// The world, read only.
    pub fn world(&self) -> &World {
        &self.world
    }

    /// The world, writable: test stand-ins adjust state the client sets through frames (#1954).
    #[cfg(any(test, feature = "test_support"))]
    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// The game.
    pub fn def(&self) -> &GameDef {
        &self.def
    }

    /// The whole world as bytes: a practice save state (docs/decisions/0006-product.md, Practice;
    /// docs/ARCHITECTURE.md). A run that saves or loads one is practice, so it is
    /// never ranked and its replay is not recorded (the state jump breaks an input-only replay).
    pub fn snapshot(&self) -> Vec<u8> {
        #[allow(clippy::expect_used, reason = "encoding plain data into a Vec cannot fail")]
        postcard::to_allocvec(&self.world).expect("the world is plain data")
    }

    /// Replaces the world with a [`snapshot`](Self::snapshot), between two steps. The run's own
    /// rules, scripts and options stay as they are.
    pub fn restore(&mut self, bytes: &[u8]) -> Result<(), SimError> {
        if self.rows_done {
            return Err(SimError::invariant("a save state is restored between steps"));
        }
        self.world = postcard::from_bytes(bytes)
            .map_err(|e| SimError::invariant(format!("the save state does not decode ({e})")))?;
        Ok(())
    }

    /// Turns the `keyboard_check_direct` latch off or on for this run. The trace runner turns it
    /// off, as the recorder has no latch (CLONE_SPEC input, Confirmed (recorder)).
    pub fn set_direct_latch(&mut self, latch: crate::rules::tick::DirectLatch) {
        self.rules.tick.direct_latch = latch;
    }

    /// Makes GML `fps` read 0 for the first `ticks` ticks of this run (`TickRules::fps_zero_ticks`,
    /// R28). The trace runner sets it to match the recorder, whose `fps` reads 0 up to frame 50.
    pub fn set_fps_zero_ticks(&mut self, ticks: u64) {
        self.rules.tick.fps_zero_ticks = ticks;
    }

    /// The rules of this run.
    pub fn rules(&self) -> &RunnerRules {
        &self.rules
    }

    /// The id of the map the run plays (`SimOptions::map` resolved; `GameDef::map_id`).
    pub fn map_id(&self) -> &str {
        self.def.map_id(self.world.map)
    }

    /// The ids of the map's required content the run has not reached
    /// ([`TimingDef::missing`](crate::timing::TimingDef::missing)): stage ids when the map sets
    /// `require_stages`, and each `required` entry's id. Empty in Play original, which ignores
    /// both.
    pub fn missing_required(&self) -> Vec<String> {
        if self.world.mode != PlayMode::Stripped {
            return Vec::new();
        }
        self.def
            .map_timing(self.world.map)
            .missing(&self.def, &self.world.timing)
    }

    /// Whether the run is a clear: `end` fired with no required content missing. A ranked run
    /// that reached `end` through a shortcut is not one ([`Sim::missing_required`] says what it
    /// skipped); Play original is a clear whenever `end` fires.
    pub fn cleared(&self) -> bool {
        self.world.timing.ended && self.missing_required().is_empty()
    }

    /// The options the run started with.
    pub fn options(&self) -> &SimOptions {
        &self.options
    }

    /// The script host of this run.
    pub fn scripts(&self) -> &ScriptRuntime {
        &self.scripts
    }

    /// The state hash of the world (`hash::state_hash`).
    pub fn state_hash(&self) -> [u8; 32] {
        crate::hash::state_hash(&self.world)
    }
}
