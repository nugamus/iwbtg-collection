//! LiveSplit auto-splitting (#87): a run's `[timing]` chain drives LiveSplit's internal server on
//! its Real Time (its default, since the server cannot take game time), so a speedrun needs no
//! manual splitting.
//!
//! `--livesplit` (off by default) connects to `--livesplit-addr` (default `127.0.0.1:16834`),
//! LiveSplit's TCP server (right-click -> Control -> Start TCP Server, or Settings -> Server ->
//! Startup Behavior). Give the layout one split per `[timing]` stage plus one for the clear: the
//! commands are the newline-terminated `reset`, `starttimer` and `split` of that server.
//!
//! The sim's timing state is read around each tick ([`seed`] before, [`emit`] after), so a start,
//! several stage splits in one tick (a cutscene skip included), or a stage and the end in the same
//! tick each send their commands once and in chain order. The first tick of a run (or a
//! quick/auto-retry, which re-baselines) sends `reset` first; a run opened from a save whose play
//! timer already ran does not send `starttimer`. Practice runs, the browser build and every screen
//! but `RunScreen::Playing` send nothing.
//!
//! Socket I/O runs on a worker thread fed by a channel: a failed connect or write warns once on
//! stderr (`livesplit: ...`) and never blocks a tick, panics or stops the run. The next run opens
//! a new worker and tries again. This is not the OBS live stats file (#1577).

use std::io::{Error, Write};
use std::net::TcpStream;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use bevy::prelude::*;
use iwbtg_sim::room::StartPoint;
use iwbtg_sim::world::World as SimWorld;

use crate::view::{Game, SimTick};

/// The sim's timing state at one moment: what changed sends commands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Timing {
    started: bool,
    stages_done: u16,
    ended: bool,
}

impl Timing {
    fn of(world: &SimWorld) -> Timing {
        Timing {
            started: world.timing.started,
            stages_done: world.timing.stages_done,
            ended: world.timing.ended,
        }
    }
}

/// One line for LiveSplit's server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cmd {
    Reset,
    StartTimer,
    Split,
}

impl Cmd {
    fn line(self) -> &'static str {
        match self {
            Cmd::Reset => "reset",
            Cmd::StartTimer => "starttimer",
            Cmd::Split => "split",
        }
    }
}

/// The commands the change from `before` to `after` sends, in chain order. Nothing fires before
/// the start or after the end; every stage increment is one split, and the end follows them.
/// `continued` is a run opened from a save whose play timer already ran: its `start` must not
/// start LiveSplit's timer again.
fn commands(before: Timing, after: Timing, continued: bool) -> Vec<Cmd> {
    if before.ended {
        return Vec::new();
    }
    let mut out = Vec::new();
    if !before.started && after.started && !continued {
        out.push(Cmd::StartTimer);
    }
    // Only a started chain records stages (`sim::timing::evaluate`). Counting the change keeps
    // several stages in one tick, a cutscene skip's included, one split each.
    if after.started {
        out.extend((before.stages_done..after.stages_done).map(|_| Cmd::Split));
    }
    if after.ended {
        out.push(Cmd::Split);
    }
    out
}

/// The run's LiveSplit link, inserted when a run opens with `--livesplit` and removed with it.
#[derive(Resource)]
struct Livesplit {
    tx: Sender<Cmd>,
    /// The timing state after the last tick read; `None` means the next seed sends `reset`.
    baseline: Option<Timing>,
}

impl Livesplit {
    fn send(&self, cmd: Cmd) {
        // A worker that gave up (LiveSplit closed) makes this fail; the run goes on.
        let _ = self.tx.send(cmd);
    }
}

/// Starts a worker for `addr` and returns the channel to it and its handle (only the tests join
/// the handle; a run drops it, and the thread ends when the sender goes).
fn spawn(addr: &str) -> (Sender<Cmd>, JoinHandle<()>) {
    let (tx, rx) = mpsc::channel();
    let addr = addr.to_owned();
    let worker = std::thread::spawn(move || serve(&addr, rx));
    (tx, worker)
}

/// Connects and writes each command, one per line. A connect or write error is one warning; the
/// worker stops, so a closed LiveSplit never stalls the run.
fn serve(addr: &str, rx: Receiver<Cmd>) {
    let mut stream = match TcpStream::connect(addr) {
        Ok(stream) => stream,
        Err(e) => return warn(&e),
    };
    for cmd in rx {
        if let Err(e) = writeln!(stream, "{}", cmd.line()).and_then(|()| stream.flush()) {
            return warn(&e);
        }
    }
}

fn warn(e: &Error) {
    eprintln!("livesplit: {e}");
}

/// The LiveSplit flags (main.rs flattens each module's group, #530).
#[derive(clap::Args, Debug, Clone, Default)]
pub struct LivesplitArgs {
    /// Split runs into LiveSplit's TCP server (off by default). Start that server first
    /// (right-click -> Control -> Start TCP Server).
    #[arg(long)]
    pub livesplit: bool,
    /// The server `--livesplit` connects to.
    #[arg(long, value_name = "HOST:PORT", default_value = "127.0.0.1:16834")]
    pub livesplit_addr: String,
}

/// The LiveSplit link's place in the module list (main.rs): its flags and plugin.
pub struct Registration;

impl crate::registration::ClientModule for Registration {
    type Args = LivesplitArgs;

    fn add(app: &mut bevy::prelude::App, args: LivesplitArgs, _startup: &crate::registration::Startup) {
        #[cfg(not(target_arch = "wasm32"))]
        if args.livesplit {
            app.add_plugins(LivesplitPlugin {
                addr: args.livesplit_addr,
            });
        }
        // The browser build fetches a package and has no command line; it never links.
        #[cfg(target_arch = "wasm32")]
        let _ = (app, args);
    }
}

struct LivesplitPlugin {
    addr: String,
}

impl Plugin for LivesplitPlugin {
    fn build(&self, app: &mut App) {
        let addr = self.addr.clone();
        crate::shell::run_resource(app, move |_| {
            let (tx, _worker) = spawn(&addr);
            Livesplit { tx, baseline: None }
        });
        // Only a tick in `Playing` moves the chain; pause, results and the replay viewer send
        // nothing, and a practice run never splits.
        app.add_systems(
            FixedUpdate,
            seed.before(SimTick)
                .run_if(in_state(crate::shell::RunScreen::Playing))
                .run_if(|practice: Option<Res<crate::practice::Practice>>| !practice.is_some_and(|p| p.0)),
        )
        .add_systems(
            FixedUpdate,
            emit.after(SimTick)
                .run_if(in_state(crate::shell::RunScreen::Playing))
                .run_if(|practice: Option<Res<crate::practice::Practice>>| !practice.is_some_and(|p| p.0)),
        );
    }
}

/// Before the run's first tick: a new attempt sends `reset` and takes this pre-tick state as the
/// baseline, so a run from a save whose timer already started does not send `starttimer`.
fn seed(game: NonSend<Game>, mut link: ResMut<Livesplit>) {
    let now = Timing::of(game.sim.world());
    if link.baseline.is_none() {
        link.send(Cmd::Reset);
    }
    link.baseline = Some(now);
}

/// After each tick: the chain's changes become LiveSplit's commands, once each and in order.
fn emit(game: NonSend<Game>, mut link: ResMut<Livesplit>) {
    let now = Timing::of(game.sim.world());
    // A run opened from a save whose timer already ran does not start LiveSplit's timer.
    let continued = match &game.sim.options().start {
        StartPoint::FromSave(checkpoint) => checkpoint.time > 0,
        _ => false,
    };
    for cmd in commands(link.baseline.unwrap_or_default(), now, continued) {
        link.send(cmd);
    }
    link.baseline = Some(now);
}

/// A new attempt (quick-retry or auto-retry): send `reset` and re-baseline from the fresh sim
/// before its first tick. Nothing happens without `--livesplit`.
pub(crate) fn reset(world: &mut World) {
    // A practice run never splits, so a retry in one sends nothing either.
    if world
        .get_resource::<crate::practice::Practice>()
        .is_some_and(|p| p.0)
    {
        return;
    }
    let fresh = world.get_non_send::<Game>().map(|g| Timing::of(g.sim.world()));
    if let Some(mut link) = world.get_resource_mut::<Livesplit>() {
        link.send(Cmd::Reset);
        link.baseline = fresh;
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    use super::*;

    fn timing(started: bool, stages_done: u16, ended: bool) -> Timing {
        Timing {
            started,
            stages_done,
            ended,
        }
    }

    /// The pre-tick to post-tick table: a start, several splits in one tick, a split with the end,
    /// and silence before the start and after the end.
    #[test]
    fn the_commands_follow_the_timing_chain() {
        use Cmd::{Split, StartTimer};

        // The first tick: the start only.
        assert_eq!(
            commands(timing(false, 0, false), timing(true, 0, false), false),
            [StartTimer]
        );
        // The start and a stage in one tick.
        assert_eq!(
            commands(timing(false, 0, false), timing(true, 1, false), false),
            [StartTimer, Split]
        );
        // A run opened from a save whose timer already ran: the start does not start it again.
        assert_eq!(
            commands(timing(false, 0, false), timing(true, 0, false), true),
            []
        );
        // Already started: no starttimer.
        assert_eq!(
            commands(timing(true, 0, false), timing(true, 0, false), false),
            []
        );
        // Several stages in one tick (a cutscene skip's included).
        assert_eq!(
            commands(timing(true, 0, false), timing(true, 3, false), false),
            [Split; 3]
        );
        // A stage and the end in one tick: the stage split first, then the final one.
        assert_eq!(
            commands(timing(true, 1, false), timing(true, 2, true), false),
            [Split, Split]
        );
        // Nothing before the start.
        assert_eq!(
            commands(timing(false, 0, false), timing(false, 2, false), false),
            []
        );
        // Nothing after the end.
        assert_eq!(commands(timing(true, 2, true), timing(true, 4, true), false), []);
    }

    /// The worker writes each command on its own line, in order; a closed peer is one warning and
    /// never a panic.
    #[test]
    fn the_worker_writes_the_commands_in_order() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let (tx, worker) = spawn(&addr);
        for cmd in [Cmd::Reset, Cmd::StartTimer, Cmd::Split, Cmd::Split] {
            tx.send(cmd).unwrap();
        }
        let (stream, _) = listener.accept().unwrap();
        let mut lines = BufReader::new(stream).lines();
        for want in ["reset", "starttimer", "split", "split"] {
            assert_eq!(lines.next().unwrap().unwrap(), want);
        }
        // The peer is gone: the next write may fail, which the worker only warns about. Closing
        // the channel then ends it.
        drop(lines);
        drop(listener);
        let _ = tx.send(Cmd::Split);
        drop(tx);
        worker.join().expect("the worker never panics");
    }
}
