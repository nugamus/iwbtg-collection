//! The script error screen's **Report to the porter** (#197; docs/ARCHITECTURE.md, Reports).
//!
//! The button opens [`ui`]'s confirmation over the frozen game. Nothing is sent until **Send**:
//! then [`net`] posts the player's note, the tail of `logs/client.log` ([`crate::logging`]) and the
//! newest `.iwbr` ([`crate::replays`], flushed first) to `POST /reports` on the server. The server
//! files a public issue, so the dialog says so.
//!
//! Native only, like the updater: the browser has no report button and compiles none of this.

#[cfg(not(target_arch = "wasm32"))]
mod net;
#[cfg(not(target_arch = "wasm32"))]
mod ui;

use bevy::prelude::*;

/// The newest replay a report carries (docs/ARCHITECTURE.md, Reports).
#[cfg(not(target_arch = "wasm32"))]
const MAX_REPLAY: usize = 1024 * 1024;

/// The screen's command-line flag: the `report.dialog` scene opens the confirmation.
#[derive(clap::Args, Debug, Default, Clone, Copy)]
pub struct ReportArgs {
    /// The `report.dialog` scene: draw the confirmation with a sample error.
    #[arg(skip)]
    pub report_preview: bool,
}

/// What the dialog is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// The player is writing the note.
    #[default]
    Editing,
    /// A worker is posting the report.
    Sending,
    /// The server filed the issue.
    Sent { number: u64, url: String },
    /// The server stored the report but GitHub refused the issue; retrying would store it twice.
    Unfiled { report_id: i64 },
    /// Nothing was stored; the player may send again.
    Failed(String),
}

/// The confirmation's state. Closed, it is inert.
#[derive(Resource, Default)]
pub struct DialogState {
    pub open: bool,
    /// The note the player edits; prefilled from the script error.
    pub note: String,
    pub phase: Phase,
}

/// The note the dialog starts with: heading, place, message and context on one line.
pub fn prefill(report: &crate::script_error::Report) -> String {
    let mut parts = vec![report.heading.to_owned()];
    if let Some(place) = report.place() {
        parts.push(place);
    }
    parts.push(report.message.replace(['\n', '\r'], " "));
    if let Some(context) = &report.context {
        parts.push(context.clone());
    }
    parts.join(" — ")
}

/// The server base URL (`IWBTG_SERVER`, else the development server), and `POST /reports` under
/// it. The same rule #59 gives the online modules; share it when one lands.
pub(crate) fn endpoint() -> String {
    let base = std::env::var("IWBTG_SERVER")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "http://127.0.0.1:8080".to_owned());
    format!("{}/reports", base.trim_end_matches('/'))
}

/// The client's build string the report carries.
pub(crate) fn build_string() -> String {
    match crate::updater::BUILD_COMMIT {
        Some(commit) => format!(
            "iwbtg-client {} ({})",
            env!("CARGO_PKG_VERSION"),
            crate::updater::short(commit)
        ),
        None => format!("iwbtg-client {}", env!("CARGO_PKG_VERSION")),
    }
}

/// Opens the confirmation for the script error on screen. Called by the card's Report button.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn request(world: &mut World) {
    let note = world
        .get_resource::<crate::script_error::Stopped>()
        .and_then(crate::script_error::Stopped::report)
        .map(prefill)
        .unwrap_or_default();
    if let Some(mut dialog) = world.get_resource_mut::<DialogState>() {
        dialog.open = true;
        dialog.note = note;
        dialog.phase = Phase::Editing;
    }
}

/// The browser has no report button; the script error card's arm resolves.
#[cfg(target_arch = "wasm32")]
pub(crate) fn request(_world: &mut World) {}

/// The report's place in the module list (`main.rs`).
pub struct Registration;

#[cfg(not(target_arch = "wasm32"))]
impl crate::registration::ClientModule for Registration {
    type Args = ReportArgs;

    fn add(app: &mut App, args: ReportArgs, _startup: &crate::registration::Startup) {
        app.add_plugins(ReportPlugin {
            preview: args.report_preview,
        });
    }
}

/// The browser resolves the same module line with no flags and no plugin.
#[cfg(target_arch = "wasm32")]
impl crate::registration::ClientModule for Registration {
    type Args = crate::registration::NoArgs;
}

#[cfg(not(target_arch = "wasm32"))]
pub struct ReportPlugin {
    preview: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl Plugin for ReportPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DialogState>().init_resource::<Worker>();
        if self.preview {
            app.insert_resource(DialogState {
                open: true,
                note: prefill(&crate::script_error::Report::sample()),
                phase: Phase::Editing,
            });
        }
        app.add_systems(
            Update,
            (tick, start, ui::draw)
                .chain()
                .run_if(in_state(crate::shell::RunScreen::Error)),
        )
        .add_systems(OnExit(crate::shell::RunScreen::Error), ui::close)
        // After `InputSystems`, so the dialog's Escape is taken before the card's keys (#1935).
        .add_systems(PreUpdate, ui::hold_keys.after(bevy::input::InputSystems))
        .add_observer(ui::on_activate);
    }
}

/// The running report worker. The receiver sits behind a `Mutex` because a resource must be
/// `Sync` and an `mpsc::Receiver` is not; only the main thread locks it.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Resource, Default)]
struct Worker {
    rx: std::sync::Mutex<Option<std::sync::mpsc::Receiver<net::Outcome>>>,
    busy: bool,
}

/// Applies a finished worker's answer.
#[cfg(not(target_arch = "wasm32"))]
fn tick(mut worker: ResMut<Worker>, mut dialog: ResMut<DialogState>) {
    let pending = worker
        .rx
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take();
    let Some(rx) = pending else {
        return;
    };
    let mut finished = false;
    loop {
        match rx.try_recv() {
            Ok(outcome) => {
                dialog.phase = match outcome {
                    net::Outcome::Sent { number, url } => Phase::Sent { number, url },
                    net::Outcome::Unfiled { report_id } => Phase::Unfiled { report_id },
                    net::Outcome::Failed(message) => Phase::Failed(message),
                };
                finished = true;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => break,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                finished = true;
                break;
            }
        }
    }
    if finished {
        worker.busy = false;
    } else {
        *worker.rx.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(rx);
    }
}

/// On **Send**: gather the three parts (the replay is flushed first) and start the worker.
#[cfg(not(target_arch = "wasm32"))]
fn start(world: &mut World) {
    if world.resource::<DialogState>().phase != Phase::Sending {
        return;
    }
    {
        let mut worker = world.resource_mut::<Worker>();
        if worker.busy {
            return;
        }
        worker.busy = true;
    }
    // The running replay is written only on a clear, retry or exit; the halt is none of those yet.
    crate::replays::flush(world);
    let note = world.resource::<DialogState>().note.clone();
    let log = crate::logging::recent(crate::logging::REPORT_TAIL);
    let replay = newest_replay();
    let body = serde_json::json!({
        "description": note,
        "client": build_string(),
        "log_hex": hex(&log),
        "replay_hex": replay.as_deref().map(hex).unwrap_or_default(),
    })
    .to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    *world
        .resource_mut::<Worker>()
        .rx
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(rx);
    let url = endpoint();
    std::thread::spawn(move || net::run(url, body, tx));
}

/// The newest replay in `replays/index.txt` (oldest first, so the last line), or `None` when
/// there is none or it is over [`MAX_REPLAY`].
#[cfg(not(target_arch = "wasm32"))]
fn newest_replay() -> Option<Vec<u8>> {
    let store = crate::storage::Store::data()?;
    let index = store.read_text(crate::replays::INDEX).ok()??;
    let name = index.lines().rev().find(|line| !line.trim().is_empty())?;
    let bytes = store.read(name).ok()??;
    (bytes.len() <= MAX_REPLAY).then_some(bytes)
}

/// Lowercase hex.
#[cfg(not(target_arch = "wasm32"))]
fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn the_note_names_the_error_and_its_place() {
        let note = prefill(&crate::script_error::Report::sample());
        for want in [
            "Script error",
            "scripts/boss.rhai · line 9, column 43",
            "Array index 3 out of bounds",
            "kind @boss",
        ] {
            assert!(note.contains(want), "{want}: {note}");
        }
        assert!(!note.contains('\n'), "the note is one line: {note}");
    }

    #[test]
    fn the_endpoint_follows_iwbtg_server_and_has_one_slash() {
        assert!(endpoint().ends_with("/reports"));
        assert!(!endpoint().contains("//reports"));
    }

    #[test]
    fn the_build_string_names_a_local_build_without_a_commit() {
        let build = build_string();
        assert!(build.starts_with("iwbtg-client "), "{build}");
        if crate::updater::BUILD_COMMIT.is_none() {
            assert!(!build.contains('('), "{build}");
        }
    }

    #[test]
    fn hex_is_lowercase() {
        assert_eq!(hex(&[0, 0xab, 0xff]), "00abff");
    }

    #[test]
    fn the_worker_updates_the_phase() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = App::new();
        app.init_resource::<DialogState>().init_resource::<Worker>();
        *app.world_mut()
            .resource_mut::<Worker>()
            .rx
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(rx);
        app.add_systems(Update, tick);

        tx.send(net::Outcome::Sent {
            number: 42,
            url: "https://example/42".into(),
        })
        .unwrap();
        app.update();
        assert_eq!(
            app.world().resource::<DialogState>().phase,
            Phase::Sent {
                number: 42,
                url: "https://example/42".into()
            }
        );
    }
}
