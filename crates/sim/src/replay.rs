//! Replay file (`.iwbr`) encode and decode. See docs/ARCHITECTURE.md, "Replay file (.iwbr)".
//!
//! A replay is a postcard-encoded struct: header, run-length encoded input frames, trailer. The
//! file form is canonical: `decode` accepts only bytes that `encode` would write for the same
//! replay, so identical runs always give identical files. Both sides run the same consistency
//! checks, so `encode` never writes a file that `decode` rejects.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::input::{InputFrame, KEY_WORDS};
use crate::mods::ModSet;
use crate::stripped::PlayMode;

/// File magic, the first four bytes of every replay.
pub const MAGIC: [u8; 4] = *b"IWBR";

/// The replay layout version this module reads and writes. Bump it on any layout change.
/// 2: the header's `mods` (#35). 3: the header's `play_mode` (#561). 4: the trailer's
/// `ranked_ticks` (#34). 5: the header's `map` (#505). 6: the trailer's `pauses` (#623).
/// 7: `StartMode::FromSave` carries a `save::Checkpoint` (checkpoint v1, or v2 with progress
/// flags, #1150/#1384); earlier
/// formats carry a raw `SaveSlot`. 8: the raw keys, `last_key` and mouse in `InputFrame` (#1954).
pub const REPLAY_FORMAT: u16 = 8;

/// The last layout whose input frame is the three action bitfields (formats 6 and 7). `decode`
/// reads it into an [`InputFrame`] with no raw keys or mouse, so an older replay still verifies.
pub const ACTION_FRAME_FORMAT: u16 = 7;

/// The older layout `decode` still reads: format 5, the trailer without `pauses`. Such a replay
/// decodes with no pauses and keeps `replay_format` 5 in its header; `encode` writes only
/// [`REPLAY_FORMAT`].
pub const LEGACY_FORMAT: u16 = 5;

/// The last layout whose `StartMode::FromSave` bytes are a raw `SaveSlot` (format 6, the
/// `pauses` layout). [`REPLAY_FORMAT`] and later carry a `save::Checkpoint`. A consumer uses
/// this to pick the decoder for the otherwise opaque `FromSave` bytes.
pub const SAVE_SLOT_FORMAT: u16 = 6;

/// Hard ceiling on the ticks in one replay: 48 hours at 50 ticks per second. Bounds memory when
/// runs are expanded (6 bytes per tick) before the game's own `max_ticks` is known.
pub const MAX_REPLAY_TICKS: u64 = 8_640_000;

/// Ticks between state-hash checkpoints. Every checkpoint tick is a multiple of this.
pub const CHECKPOINT_INTERVAL: u64 = 500;

/// How a run starts. Only `NewGame` is ranked.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum StartMode {
    /// A fresh game with an empty save slot.
    NewGame,
    /// From a serialized `save::Checkpoint` in replay format 7 and later, or a raw `SaveSlot`
    /// in earlier formats (practice and route testing).
    FromSave(Vec<u8>),
}

/// Everything needed to set up the sim before the first tick.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Header {
    /// Always [`MAGIC`]; `decode` rejects anything else.
    pub magic: [u8; 4],
    /// Always [`REPLAY_FORMAT`] when written by this build.
    pub replay_format: u16,
    /// `SIM_VERSION` of the build that recorded the replay.
    pub sim_version: u32,
    /// Package id from `game.toml`.
    pub package_id: String,
    /// Gameplay hash of the package the replay was recorded on.
    pub gameplay_hash: [u8; 32],
    /// Built-in behavior revision the run used.
    pub engine_rev: u16,
    /// Seed of the sim's random generator, its only randomness.
    pub rng_seed: u64,
    /// New game or a saved state.
    pub start_mode: StartMode,
    /// Ranked (stripped) or Play original (`crate::stripped`, #561). Only `Stripped` is ranked.
    pub play_mode: PlayMode,
    /// The map the run played, by id (`SimOptions::map`, `Sim::map_id`; `main` for a package
    /// without `[[maps]]`, #505): its timing chain and ranked start. Leaderboards key on it.
    pub map: String,
    /// The mods the run was played with (`crate::mods`). Every bit must name a known mod.
    pub mods: ModSet,
    /// Client build that recorded the replay, for bug reports only.
    pub client_build_id: String,
}

/// What the recording client claims about the run. The server re-simulates and trusts none of it.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Trailer {
    /// Ticks simulated; equals the number of input frames.
    pub total_ticks: u64,
    /// `(stage index, tick)` for each split, in tick order, none past `total_ticks`. Two splits
    /// may share a tick when several timing triggers fire in the same tick.
    pub splits: Vec<(u16, u64)>,
    /// Ranked time in ticks: the timer's ticks outside every cutscene and dialogue region
    /// (`TimingState::ranked_ticks`, #34). At most `total_ticks`.
    pub ranked_ticks: u64,
    /// The client's pause menu while the run's timer ran (#479, #623): `(sim tick the pause began
    /// at, fixed-clock ticks it lasted)`. The sim never sees a pause; the timer keeps running, so
    /// the run's time is [`Trailer::ranked_time`]. Ticks strictly increasing, none past
    /// `total_ticks`, every length at least 1. Empty in a format 5 replay.
    pub pauses: Vec<(u64, u64)>,
    /// `(tick, state hash truncated to 16 bytes)` every [`CHECKPOINT_INTERVAL`] ticks, to locate
    /// desyncs. Ticks are strictly increasing multiples of the interval, none past `total_ticks`.
    pub checkpoints: Vec<(u64, [u8; 16])>,
    /// State hash after the last tick.
    pub final_hash: [u8; 32],
}

impl Trailer {
    /// Ticks spent in the pause menu while the timer ran: the sum of `pauses` (saturating).
    pub fn paused_ticks(&self) -> u64 {
        self.pauses.iter().fold(0u64, |sum, p| sum.saturating_add(p.1))
    }

    /// The run's time in ticks, as the HUD showed it: `ranked_ticks` plus [`Self::paused_ticks`].
    /// What a ranked time is compared by (docs/decisions/0006-product.md, Pause).
    pub fn ranked_time(&self) -> u64 {
        self.ranked_ticks.saturating_add(self.paused_ticks())
    }
}

/// A decoded replay with one input frame per tick.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Replay {
    /// Setup for the sim.
    pub header: Header,
    /// One frame per tick, already expanded from the run-length body.
    pub inputs: Vec<InputFrame>,
    /// Claimed results.
    pub trailer: Trailer,
}

/// Why a replay could not be encoded, or why a replay file was rejected.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum ReplayError {
    /// The file does not start with `IWBR`.
    #[error("not a replay file (wrong magic)")]
    BadMagic,
    /// A layout version this build does not know.
    #[error("unknown replay format {0}")]
    UnknownFormat(u16),
    /// Postcard could not decode the bytes.
    #[error("malformed replay: {0}")]
    Malformed(#[from] postcard::Error),
    /// Bytes left over after the trailer.
    #[error("{0} trailing bytes after the replay")]
    TrailingBytes(u64),
    /// A run of zero ticks, which `encode` never writes.
    #[error("run {0} has length zero")]
    ZeroLengthRun(u64),
    /// A run with the same frame as the run before it, which `encode` would have merged.
    #[error("run {0} repeats the frame of the run before it")]
    RepeatedFrame(u64),
    /// More ticks than [`MAX_REPLAY_TICKS`].
    #[error("replay has more than {MAX_REPLAY_TICKS} ticks")]
    TooManyTicks,
    /// The runs add up to a different tick count than the trailer claims.
    #[error("runs hold {runs} ticks but the trailer says {total_ticks}")]
    TickCountMismatch {
        /// Sum of all run lengths.
        runs: u64,
        /// `trailer.total_ticks`.
        total_ticks: u64,
    },
    /// A split past `total_ticks` or earlier than the split before it.
    #[error("split {0} is past the last tick or out of order")]
    BadSplit(u64),
    /// `ranked_ticks` larger than `total_ticks`.
    #[error("ranked time {ranked_ticks} is more than the {total_ticks} ticks run")]
    BadRankedTicks {
        /// `trailer.ranked_ticks`.
        ranked_ticks: u64,
        /// `trailer.total_ticks`.
        total_ticks: u64,
    },
    /// A checkpoint past `total_ticks`, not on a multiple of [`CHECKPOINT_INTERVAL`], or not later
    /// than the checkpoint before it.
    #[error("checkpoint {0} is past the last tick, off the interval grid or out of order")]
    BadCheckpoint(u64),
    /// A mods bit that names no mod in `crate::mods::MODS`.
    #[error("unknown mods bits {0:#x}")]
    UnknownMods(u32),
    /// A pause past `total_ticks`, not later than the pause before it, or of length zero.
    #[error("pause {0} is past the last tick, out of order or empty")]
    BadPause(u64),
    /// The bytes decode but are not what `encode` writes (for example an overlong varint).
    #[error("replay is not in canonical form")]
    NotCanonical,
}

/// An input frame as formats 5 to 7 wrote it: the three action bitfields, before raw keys and the
/// mouse were added (#1954). Field order and types must match those layouts.
#[derive(Clone, Copy, Serialize, Deserialize)]
struct InputFrameV7 {
    held: u32,
    pressed: u32,
    released: u32,
}

impl From<InputFrameV7> for InputFrame {
    fn from(f: InputFrameV7) -> InputFrame {
        InputFrame {
            held: f.held,
            pressed: f.pressed,
            released: f.released,
            ..InputFrame::EMPTY
        }
    }
}

impl From<InputFrame> for InputFrameV7 {
    fn from(f: InputFrame) -> InputFrameV7 {
        InputFrameV7 {
            held: f.held,
            pressed: f.pressed,
            released: f.released,
        }
    }
}

/// The raw inputs of a format 8 frame (#1954). It is written only when the frame carries one, so
/// a replay of action-only frames keeps the size it had before raw input existed.
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct RawInput {
    keys_down: [u64; KEY_WORDS],
    keys_pressed: [u64; KEY_WORDS],
    keys_released: [u64; KEY_WORDS],
    last_key: u8,
    mouse_x: i32,
    mouse_y: i32,
    mouse_down: u8,
    mouse_pressed: u8,
    mouse_released: u8,
}

impl RawInput {
    /// True when the frame has no raw input at all (a `.inputs` file or a bot run).
    fn is_empty(self) -> bool {
        self.keys_down == [0; KEY_WORDS]
            && self.keys_pressed == [0; KEY_WORDS]
            && self.keys_released == [0; KEY_WORDS]
            && self.last_key == 0
            && (self.mouse_x, self.mouse_y) == (0, 0)
            && (self.mouse_down | self.mouse_pressed | self.mouse_released) == 0
    }
}

/// A format 8 frame as written: its action bits, then its raw input when it has any.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct FrameV8 {
    held: u32,
    pressed: u32,
    released: u32,
    raw: Option<RawInput>,
}

impl FrameV8 {
    /// The frame with its raw input (none when the wire carried none).
    fn to_input(self) -> InputFrame {
        let mut f = InputFrame {
            held: self.held,
            pressed: self.pressed,
            released: self.released,
            ..InputFrame::EMPTY
        };
        if let Some(r) = self.raw {
            f.keys_down = r.keys_down;
            f.keys_pressed = r.keys_pressed;
            f.keys_released = r.keys_released;
            f.last_key = r.last_key;
            f.mouse_x = r.mouse_x;
            f.mouse_y = r.mouse_y;
            f.mouse_down = r.mouse_down;
            f.mouse_pressed = r.mouse_pressed;
            f.mouse_released = r.mouse_released;
        }
        f
    }
}

impl From<InputFrame> for FrameV8 {
    fn from(f: InputFrame) -> FrameV8 {
        let raw = RawInput {
            keys_down: f.keys_down,
            keys_pressed: f.keys_pressed,
            keys_released: f.keys_released,
            last_key: f.last_key,
            mouse_x: f.mouse_x,
            mouse_y: f.mouse_y,
            mouse_down: f.mouse_down,
            mouse_pressed: f.mouse_pressed,
            mouse_released: f.mouse_released,
        };
        FrameV8 {
            held: f.held,
            pressed: f.pressed,
            released: f.released,
            raw: (!raw.is_empty()).then_some(raw),
        }
    }
}

/// The file layout of formats 6 and 7: the action-bit frame and the current trailer.
#[derive(Serialize, Deserialize)]
struct FileV7 {
    header: Header,
    runs: Vec<(u32, InputFrameV7)>,
    trailer: Trailer,
}

impl FileV7 {
    /// The format 6/7 form of a decoded file, to check that the bytes are canonical for it.
    fn of(file: &FileOwned) -> FileV7 {
        FileV7 {
            header: file.header.clone(),
            runs: file
                .runs
                .iter()
                .map(|&(len, frame)| (len, InputFrameV7::from(frame.to_input())))
                .collect(),
            trailer: file.trailer.clone(),
        }
    }
}

impl From<FileV7> for FileOwned {
    fn from(f: FileV7) -> FileOwned {
        FileOwned {
            header: f.header,
            runs: f
                .runs
                .into_iter()
                .map(|(len, frame)| (len, FrameV8::from(InputFrame::from(frame))))
                .collect(),
            trailer: f.trailer,
        }
    }
}

/// The trailer of format 5 ([`LEGACY_FORMAT`]): no `pauses`.
#[derive(Serialize, Deserialize)]
struct TrailerV5 {
    total_ticks: u64,
    splits: Vec<(u16, u64)>,
    ranked_ticks: u64,
    checkpoints: Vec<(u64, [u8; 16])>,
    final_hash: [u8; 32],
}

/// The file layout of format 5. Field order and types must match what format 5 wrote.
#[derive(Serialize, Deserialize)]
struct FileV5 {
    header: Header,
    runs: Vec<(u32, InputFrameV7)>,
    trailer: TrailerV5,
}

impl FileV5 {
    /// The format 5 form of a decoded file (its pauses are empty), to re-encode it.
    fn of(file: &FileOwned) -> FileV5 {
        let t = &file.trailer;
        FileV5 {
            header: file.header.clone(),
            runs: file
                .runs
                .iter()
                .map(|&(len, frame)| (len, InputFrameV7::from(frame.to_input())))
                .collect(),
            trailer: TrailerV5 {
                total_ticks: t.total_ticks,
                splits: t.splits.clone(),
                ranked_ticks: t.ranked_ticks,
                checkpoints: t.checkpoints.clone(),
                final_hash: t.final_hash,
            },
        }
    }
}

impl From<FileV5> for FileOwned {
    fn from(f: FileV5) -> FileOwned {
        let t = f.trailer;
        FileOwned {
            header: f.header,
            runs: f
                .runs
                .into_iter()
                .map(|(len, frame)| (len, FrameV8::from(InputFrame::from(frame))))
                .collect(),
            trailer: Trailer {
                total_ticks: t.total_ticks,
                splits: t.splits,
                ranked_ticks: t.ranked_ticks,
                pauses: Vec::new(),
                checkpoints: t.checkpoints,
                final_hash: t.final_hash,
            },
        }
    }
}

/// The bytes of `r` in the action-frame layout (formats 6 and 7), for a test that reads an older
/// file. The header keeps the format it names.
#[cfg(any(test, feature = "test_support"))]
pub fn encode_action_frame(r: &Replay) -> Vec<u8> {
    let file = FileV7 {
        header: r.header.clone(),
        runs: runs(&r.inputs)
            .into_iter()
            .map(|(len, frame)| (len, InputFrameV7::from(frame)))
            .collect(),
        trailer: r.trailer.clone(),
    };
    #[allow(clippy::expect_used, reason = "encoding plain data into a Vec cannot fail")]
    postcard::to_allocvec(&file).expect("postcard encoding into a Vec is infallible")
}

/// The file layout, borrowed for encoding.
#[derive(Serialize)]
struct FileRef<'a> {
    header: &'a Header,
    runs: Vec<(u32, FrameV8)>,
    trailer: &'a Trailer,
}

/// The file layout, owned for decoding. Field order and types must match [`FileRef`].
#[derive(Serialize, Deserialize)]
struct FileOwned {
    header: Header,
    runs: Vec<(u32, FrameV8)>,
    trailer: Trailer,
}

impl Replay {
    /// The canonical file bytes: adjacent equal frames merged into one run.
    ///
    /// Fails, writing nothing, when the replay breaks a rule `decode` checks: wrong magic or
    /// format, more than [`MAX_REPLAY_TICKS`] inputs, `total_ticks` not equal to the number of
    /// inputs, or splits and checkpoints out of order or past the last tick.
    pub fn encode(&self) -> Result<Vec<u8>, ReplayError> {
        let ticks = self.inputs.len() as u64;
        if ticks > MAX_REPLAY_TICKS {
            return Err(ReplayError::TooManyTicks);
        }
        // Only the current layout is written; a decoded format 5 replay must be moved to it first.
        if self.header.replay_format != REPLAY_FORMAT {
            return Err(ReplayError::UnknownFormat(self.header.replay_format));
        }
        check(&self.header, ticks, &self.trailer)?;

        let file = FileRef {
            header: &self.header,
            runs: runs(&self.inputs)
                .into_iter()
                .map(|(len, frame)| (len, FrameV8::from(frame)))
                .collect(),
            trailer: &self.trailer,
        };
        // Serializing plain structs, vectors and strings into a growable Vec cannot fail.
        #[allow(clippy::expect_used, reason = "encoding plain data into a Vec cannot fail")]
        Ok(postcard::to_allocvec(&file).expect("postcard encoding into a Vec is infallible"))
    }

    /// Reads a replay file, accepting only the canonical bytes `encode` would write. A format 5
    /// file ([`LEGACY_FORMAT`]) reads too, with no pauses, when it is the canonical bytes
    /// format 5 wrote.
    pub fn decode(bytes: &[u8]) -> Result<Replay, ReplayError> {
        if bytes.get(..MAGIC.len()) != Some(&MAGIC[..]) {
            return Err(ReplayError::BadMagic);
        }
        // Check the version before decoding the rest: other versions use another layout.
        let ((_, replay_format), _) = postcard::take_from_bytes::<([u8; 4], u16)>(bytes)?;
        let (file, rest) = match replay_format {
            REPLAY_FORMAT => postcard::take_from_bytes::<FileOwned>(bytes)?,
            ACTION_FRAME_FORMAT | SAVE_SLOT_FORMAT => {
                let (old, rest) = postcard::take_from_bytes::<FileV7>(bytes)?;
                (FileOwned::from(old), rest)
            }
            LEGACY_FORMAT => {
                let (old, rest) = postcard::take_from_bytes::<FileV5>(bytes)?;
                (FileOwned::from(old), rest)
            }
            other => return Err(ReplayError::UnknownFormat(other)),
        };
        if !rest.is_empty() {
            return Err(ReplayError::TrailingBytes(rest.len() as u64));
        }

        let mut total: u64 = 0;
        let mut previous: Option<FrameV8> = None;
        for (index, &(len, frame)) in (0u64..).zip(&file.runs) {
            if len == 0 {
                return Err(ReplayError::ZeroLengthRun(index));
            }
            // `encode` writes no raw block for an action-only frame; a present but empty one is
            // not canonical.
            if frame.raw.is_some_and(RawInput::is_empty) {
                return Err(ReplayError::NotCanonical);
            }
            if previous == Some(frame) {
                return Err(ReplayError::RepeatedFrame(index));
            }
            previous = Some(frame);
            total += u64::from(len);
            if total > MAX_REPLAY_TICKS {
                return Err(ReplayError::TooManyTicks);
            }
        }
        check(&file.header, total, &file.trailer)?;

        let again = if replay_format == LEGACY_FORMAT {
            postcard::to_allocvec(&FileV5::of(&file))?
        } else if replay_format == ACTION_FRAME_FORMAT || replay_format == SAVE_SLOT_FORMAT {
            postcard::to_allocvec(&FileV7::of(&file))?
        } else {
            postcard::to_allocvec(&file)?
        };
        if again != bytes {
            return Err(ReplayError::NotCanonical);
        }

        let capacity = usize::try_from(total).map_err(|_| ReplayError::TooManyTicks)?;
        let mut inputs = Vec::with_capacity(capacity);
        for &(len, frame) in &file.runs {
            let len = usize::try_from(len).map_err(|_| ReplayError::TooManyTicks)?;
            inputs.extend(std::iter::repeat_n(frame.to_input(), len));
        }

        Ok(Replay {
            header: file.header,
            inputs,
            trailer: file.trailer,
        })
    }

    /// Text form for `iwbtg replay dump`: header fields, one run per line, then the trailer.
    pub fn dump(&self) -> String {
        let h = &self.header;
        let t = &self.trailer;
        let mut out = String::new();
        // Writing to a String cannot fail, so the fmt results are ignored.
        let _ = writeln!(out, "magic {:?}", String::from_utf8_lossy(&h.magic));
        let _ = writeln!(out, "replay_format {}", h.replay_format);
        let _ = writeln!(out, "sim_version {}", h.sim_version);
        let _ = writeln!(out, "package_id {:?}", h.package_id);
        let _ = writeln!(out, "gameplay_hash {}", hex(&h.gameplay_hash));
        let _ = writeln!(out, "engine_rev {}", h.engine_rev);
        let _ = writeln!(out, "rng_seed {}", h.rng_seed);
        match &h.start_mode {
            StartMode::NewGame => {
                let _ = writeln!(out, "start_mode new_game");
            }
            StartMode::FromSave(save) => {
                let _ = writeln!(out, "start_mode from_save {}", hex(save));
            }
        }
        let _ = writeln!(out, "play_mode {}", h.play_mode.name());
        let _ = writeln!(out, "map {:?}", h.map);
        let _ = writeln!(out, "mods {}", h.mods.codes());
        let _ = writeln!(out, "client_build_id {:?}", h.client_build_id);

        let runs = runs(&self.inputs);
        let _ = writeln!(out, "runs {}", runs.len());
        let mut tick: u64 = 0;
        for (len, f) in runs {
            let last = tick + u64::from(len) - 1;
            let _ = writeln!(
                out,
                "ticks {tick}-{last} ({len}): held {:#06x} pressed {:#06x} released {:#06x}",
                f.held, f.pressed, f.released
            );
            tick = last + 1;
        }

        let _ = writeln!(out, "total_ticks {}", t.total_ticks);
        for (stage, tick) in &t.splits {
            let _ = writeln!(out, "split stage {stage} tick {tick}");
        }
        let _ = writeln!(out, "ranked_ticks {}", t.ranked_ticks);
        for (tick, len) in &t.pauses {
            let _ = writeln!(out, "pause tick {tick} for {len}");
        }
        for (tick, hash) in &t.checkpoints {
            let _ = writeln!(out, "checkpoint tick {tick} {}", hex(hash));
        }
        let _ = writeln!(out, "final_hash {}", hex(&t.final_hash));
        out
    }
}

/// The rules shared by `encode` and `decode`, given the real tick count (inputs or run lengths).
/// [`LEGACY_FORMAT`] passes here (`decode` reads it, with no pauses); `encode` rejects it first.
fn check(header: &Header, ticks: u64, trailer: &Trailer) -> Result<(), ReplayError> {
    if header.magic != MAGIC {
        return Err(ReplayError::BadMagic);
    }
    if !matches!(
        header.replay_format,
        REPLAY_FORMAT | ACTION_FRAME_FORMAT | SAVE_SLOT_FORMAT | LEGACY_FORMAT
    ) {
        return Err(ReplayError::UnknownFormat(header.replay_format));
    }
    if !header.mods.is_known() {
        return Err(ReplayError::UnknownMods(header.mods.bits()));
    }
    if ticks != trailer.total_ticks {
        return Err(ReplayError::TickCountMismatch {
            runs: ticks,
            total_ticks: trailer.total_ticks,
        });
    }

    if trailer.ranked_ticks > ticks {
        return Err(ReplayError::BadRankedTicks {
            ranked_ticks: trailer.ranked_ticks,
            total_ticks: ticks,
        });
    }

    let mut previous: Option<u64> = None;
    for (index, &(_, tick)) in (0u64..).zip(&trailer.splits) {
        if tick > ticks || previous.is_some_and(|p| tick < p) {
            return Err(ReplayError::BadSplit(index));
        }
        previous = Some(tick);
    }

    let mut previous: Option<u64> = None;
    for (index, &(tick, len)) in (0u64..).zip(&trailer.pauses) {
        if tick > ticks || len == 0 || previous.is_some_and(|p| tick <= p) {
            return Err(ReplayError::BadPause(index));
        }
        previous = Some(tick);
    }

    let mut previous: Option<u64> = None;
    for (index, &(tick, _)) in (0u64..).zip(&trailer.checkpoints) {
        if tick > ticks || tick % CHECKPOINT_INTERVAL != 0 || previous.is_some_and(|p| tick <= p) {
            return Err(ReplayError::BadCheckpoint(index));
        }
        previous = Some(tick);
    }
    Ok(())
}

/// Run-length encodes frames: maximal runs of equal frames, split only past `u32::MAX` ticks
/// (far beyond [`MAX_REPLAY_TICKS`], so never in a valid replay).
fn runs(inputs: &[InputFrame]) -> Vec<(u32, InputFrame)> {
    let mut out: Vec<(u32, InputFrame)> = Vec::new();
    for &frame in inputs {
        match out.last_mut() {
            Some((len, last)) if *last == frame && *len < u32::MAX => *len += 1,
            _ => out.push((1, frame)),
        }
    }
    out
}

/// Lowercase hex without separators.
fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fixed 64-bit LCG (Knuth MMIX constants) for reproducible test data.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 32) as u32
        }

        /// The low byte of the next value.
        fn byte(&mut self) -> u8 {
            self.next().to_le_bytes()[0]
        }

        /// Uniform-ish index in `0..=hi`.
        fn index(&mut self, hi: usize) -> usize {
            let hi = u32::try_from(hi).expect("test buffers are small");
            usize::try_from(self.range(0, hi)).expect("u32 fits in usize")
        }

        /// Uniform-ish value in `lo..=hi`.
        fn range(&mut self, lo: u32, hi: u32) -> u32 {
            lo + self.next() % (hi - lo + 1)
        }
    }

    const LEFT: u32 = 1 << 0;
    const RIGHT: u32 = 1 << 1;
    const JUMP: u32 = 1 << 4;
    const SHOOT: u32 = 1 << 5;

    fn frame(held: u32, pressed: u32, released: u32) -> InputFrame {
        InputFrame {
            held,
            pressed,
            released,
            ..InputFrame::EMPTY
        }
    }

    fn header() -> Header {
        Header {
            magic: MAGIC,
            replay_format: REPLAY_FORMAT,
            sim_version: 1,
            package_id: "rely_the_needle".to_string(),
            gameplay_hash: [0xab; 32],
            engine_rev: 1,
            rng_seed: 0x1234_5678_9abc_def0,
            start_mode: StartMode::NewGame,
            play_mode: PlayMode::Stripped,
            map: "hard".to_string(),
            mods: ModSet::NONE,
            client_build_id: "test-build".to_string(),
        }
    }

    /// A consistent replay: splits at ticks 3 and 7 (those that fit) and a checkpoint on every
    /// interval tick from 0.
    fn replay(inputs: Vec<InputFrame>) -> Replay {
        let ticks = inputs.len() as u64;
        Replay {
            header: header(),
            trailer: Trailer {
                total_ticks: ticks,
                splits: [(0, 3), (1, 7)]
                    .into_iter()
                    .filter(|&(_, tick)| tick <= ticks)
                    .collect(),
                ranked_ticks: ticks.saturating_sub(2),
                pauses: Vec::new(),
                checkpoints: (0..=ticks)
                    .step_by(usize::try_from(CHECKPOINT_INTERVAL).expect("small"))
                    .map(|tick| (tick, [(tick / CHECKPOINT_INTERVAL).to_le_bytes()[0]; 16]))
                    .collect(),
                final_hash: [3; 32],
            },
            inputs,
        }
    }

    fn small() -> Replay {
        let mut inputs = vec![InputFrame::default(); 3];
        inputs.push(frame(JUMP, JUMP, 0));
        inputs.extend([frame(JUMP, 0, 0); 4]);
        inputs.push(frame(0, 0, JUMP));
        inputs.push(frame(0, JUMP, JUMP)); // sub-tick tap
        replay(inputs)
    }

    /// Encodes a replay without the checks in `encode`, as a buggy or hostile writer could.
    fn encode_unchecked(r: &Replay) -> Vec<u8> {
        let file = FileRef {
            header: &r.header,
            runs: runs(&r.inputs)
                .into_iter()
                .map(|(len, frame)| (len, FrameV8::from(frame)))
                .collect(),
            trailer: &r.trailer,
        };
        postcard::to_allocvec(&file).unwrap()
    }

    /// Encodes a hand-made run list, bypassing the merging in `encode`.
    fn encode_runs(runs: Vec<(u32, InputFrame)>, total_ticks: u64) -> Vec<u8> {
        let r = small();
        let file = FileOwned {
            header: r.header,
            runs: runs
                .into_iter()
                .map(|(len, frame)| (len, FrameV8::from(frame)))
                .collect(),
            trailer: Trailer {
                total_ticks,
                ..r.trailer
            },
        };
        postcard::to_allocvec(&file).unwrap()
    }

    /// Simulated play: change the held set, one edge tick, then hold for a while.
    fn realistic_inputs(ticks: usize, seed: u64) -> Vec<InputFrame> {
        let mut rng = Lcg(seed);
        let mut inputs = Vec::with_capacity(ticks);
        let mut held = 0u32;
        while inputs.len() < ticks {
            let mut next = 0u32;
            match rng.range(0, 3) {
                0 => next |= LEFT,
                1 => next |= RIGHT,
                _ => {}
            }
            if rng.range(0, 2) == 0 {
                next |= JUMP;
            }
            if rng.range(0, 3) == 0 {
                next |= SHOOT;
            }
            if next != held {
                inputs.push(frame(next, next & !held, held & !next));
                held = next;
            }
            for _ in 0..rng.range(4, 80) {
                inputs.push(frame(held, 0, 0));
            }
        }
        inputs.truncate(ticks);
        inputs
    }

    #[test]
    fn round_trip() {
        for r in [small(), replay(Vec::new()), replay(realistic_inputs(5_000, 7))] {
            let bytes = r.encode().unwrap();
            assert_eq!(&bytes[..4], b"IWBR");
            assert_eq!(Replay::decode(&bytes), Ok(r));
        }
    }

    /// `encode` omits a frame's raw block when it is empty; a present but empty one is not
    /// canonical (#1954).
    #[test]
    fn an_empty_raw_block_is_not_canonical() {
        let r = small();
        let file = FileOwned {
            header: r.header.clone(),
            runs: runs(&r.inputs)
                .into_iter()
                .map(|(len, f)| {
                    let raw = Some(RawInput::default());
                    (
                        len,
                        FrameV8 {
                            held: f.held,
                            pressed: f.pressed,
                            released: f.released,
                            raw,
                        },
                    )
                })
                .collect(),
            trailer: r.trailer.clone(),
        };
        let bytes = postcard::to_allocvec(&file).unwrap();
        assert_eq!(Replay::decode(&bytes), Err(ReplayError::NotCanonical));
    }

    #[test]
    fn round_trip_keeps_pause_mute_and_reset() {
        use crate::input::Action;
        let (p, m, r) = (Action::Pause.bit(), Action::Mute.bit(), Action::Reset.bit());
        let all = Action::MASK;
        let replay = replay(vec![
            frame(p, p, 0),
            frame(p | m, m, 0),
            frame(p | m | r, r, 0),
            frame(0, 0, p | m | r),
            frame(all, all, all),
        ]);
        let decoded = Replay::decode(&replay.encode().unwrap()).unwrap();
        assert_eq!(decoded, replay);
        // Every action, including Extra1..Extra4 (bits 15..18), survives; the mask is the 19
        // action bits, not the old 15-bit u16 mask.
        assert_eq!(decoded.inputs[4].held, 0x7_ffff);
        assert_eq!(decoded.inputs[4].held, Action::MASK);
    }

    #[test]
    fn round_trip_keeps_extra_actions() {
        use crate::input::Action;
        let extras = [Action::Extra1, Action::Extra2, Action::Extra3, Action::Extra4];
        let inputs: Vec<InputFrame> = extras
            .iter()
            .map(|a| frame(a.bit(), a.bit(), 0))
            .chain([frame(0, 0, Action::Extra4.bit())])
            .collect();
        let replay = replay(inputs);
        let decoded = Replay::decode(&replay.encode().unwrap()).unwrap();
        assert_eq!(decoded, replay);
        assert_eq!(decoded.inputs[3].held, 1 << 18);
    }

    #[test]
    fn round_trip_from_save() {
        let mut r = small();
        r.header.start_mode = StartMode::FromSave(vec![9, 8, 7]);
        assert_eq!(Replay::decode(&r.encode().unwrap()), Ok(r));
    }

    #[test]
    fn round_trip_keeps_mods() {
        let mut r = small();
        r.header.mods = ModSet::parse("SD,NB").unwrap();
        let decoded = Replay::decode(&r.encode().unwrap()).unwrap();
        assert_eq!(decoded.header.mods.codes(), "SD+NB");
        assert!(decoded.dump().contains(
            "mods SD+NB
"
        ));
    }

    #[test]
    fn rejects_unknown_mods_bits() {
        let mut r = small();
        let bits: u32 = 1 << 30;
        // Only a decoded file can carry unknown bits; build one through serde.
        r.header.mods = postcard::from_bytes::<ModSet>(&postcard::to_allocvec(&bits).unwrap()).unwrap();
        let err = ReplayError::UnknownMods(bits);
        assert_eq!(r.encode(), Err(err.clone()));
        assert_eq!(Replay::decode(&encode_unchecked(&r)), Err(err));
    }

    #[test]
    fn identical_inputs_give_identical_bytes() {
        let a = replay(realistic_inputs(2_000, 11));
        let b = replay(realistic_inputs(2_000, 11));
        assert_eq!(a.encode().unwrap(), b.encode().unwrap());
    }

    #[test]
    fn rejects_wrong_magic() {
        let mut bytes = small().encode().unwrap();
        bytes[0] = b'X';
        assert_eq!(Replay::decode(&bytes), Err(ReplayError::BadMagic));
        assert_eq!(Replay::decode(b""), Err(ReplayError::BadMagic));
        assert_eq!(Replay::decode(b"IWB"), Err(ReplayError::BadMagic));
    }

    #[test]
    fn rejects_unknown_format() {
        let mut r = small();
        r.header.replay_format = REPLAY_FORMAT + 1;
        let err = ReplayError::UnknownFormat(REPLAY_FORMAT + 1);
        assert_eq!(r.encode(), Err(err.clone()));
        assert_eq!(Replay::decode(&encode_unchecked(&r)), Err(err));
    }

    #[test]
    fn encode_rejects_wrong_magic() {
        let mut r = small();
        r.header.magic = [0; 4];
        assert_eq!(r.encode(), Err(ReplayError::BadMagic));
    }

    #[test]
    fn encode_rejects_default_trailer() {
        // A recorder that forgets total_ticks gets an error now, not a file decode rejects later.
        let mut r = small();
        r.trailer = Trailer {
            final_hash: [3; 32],
            ..Default::default()
        };
        let err = ReplayError::TickCountMismatch {
            runs: 10,
            total_ticks: 0,
        };
        assert_eq!(r.encode(), Err(err.clone()));
        assert_eq!(Replay::decode(&encode_unchecked(&r)), Err(err));
    }

    #[test]
    fn encode_rejects_too_many_ticks() {
        let ticks = MAX_REPLAY_TICKS + 1;
        let mut r = small();
        r.inputs = vec![InputFrame::default(); usize::try_from(ticks).expect("fits")];
        r.trailer.total_ticks = ticks;
        assert_eq!(r.encode(), Err(ReplayError::TooManyTicks));
    }

    #[test]
    fn rejects_split_past_last_tick() {
        let mut r = small();
        r.trailer.splits = vec![(0, 3), (1, 11)];
        let err = ReplayError::BadSplit(1);
        assert_eq!(r.encode(), Err(err.clone()));
        assert_eq!(Replay::decode(&encode_unchecked(&r)), Err(err));
    }

    #[test]
    fn rejects_more_ranked_ticks_than_ticks_run() {
        let mut r = small();
        r.trailer.ranked_ticks = 11;
        let err = ReplayError::BadRankedTicks {
            ranked_ticks: 11,
            total_ticks: 10,
        };
        assert_eq!(r.encode(), Err(err.clone()));
        assert_eq!(Replay::decode(&encode_unchecked(&r)), Err(err));
        r.trailer.ranked_ticks = 10;
        assert!(r.encode().is_ok(), "all ticks ranked is fine");
    }

    #[test]
    fn rejects_splits_out_of_order() {
        let mut r = small();
        r.trailer.splits = vec![(0, 7), (1, 3)];
        let err = ReplayError::BadSplit(1);
        assert_eq!(r.encode(), Err(err.clone()));
        assert_eq!(Replay::decode(&encode_unchecked(&r)), Err(err));
    }

    #[test]
    fn accepts_splits_on_one_tick_and_on_the_last_tick() {
        let mut r = small();
        r.trailer.splits = vec![(0, 4), (1, 4), (2, 10)];
        assert_eq!(Replay::decode(&r.encode().unwrap()), Ok(r));
    }

    #[test]
    fn rejects_checkpoint_past_last_tick() {
        let mut r = replay(realistic_inputs(1_200, 5));
        r.trailer.checkpoints.push((1_500, [0; 16]));
        let err = ReplayError::BadCheckpoint(3);
        assert_eq!(r.encode(), Err(err.clone()));
        assert_eq!(Replay::decode(&encode_unchecked(&r)), Err(err));
    }

    #[test]
    fn rejects_checkpoint_off_the_grid() {
        let mut r = replay(realistic_inputs(1_200, 5));
        r.trailer.checkpoints[1].0 = 499;
        let err = ReplayError::BadCheckpoint(1);
        assert_eq!(r.encode(), Err(err.clone()));
        assert_eq!(Replay::decode(&encode_unchecked(&r)), Err(err));
    }

    #[test]
    fn rejects_repeated_checkpoint() {
        let mut r = replay(realistic_inputs(1_200, 5));
        r.trailer.checkpoints[2].0 = 500;
        let err = ReplayError::BadCheckpoint(2);
        assert_eq!(r.encode(), Err(err.clone()));
        assert_eq!(Replay::decode(&encode_unchecked(&r)), Err(err));
    }

    #[test]
    fn rejects_checkpoints_out_of_order() {
        let mut r = replay(realistic_inputs(1_200, 5));
        r.trailer.checkpoints.swap(1, 2);
        let err = ReplayError::BadCheckpoint(2);
        assert_eq!(r.encode(), Err(err.clone()));
        assert_eq!(Replay::decode(&encode_unchecked(&r)), Err(err));
    }

    #[test]
    fn rejects_trailing_bytes() {
        let mut bytes = small().encode().unwrap();
        bytes.extend([0, 0]);
        assert_eq!(Replay::decode(&bytes), Err(ReplayError::TrailingBytes(2)));
    }

    #[test]
    fn rejects_truncation() {
        let bytes = small().encode().unwrap();
        for len in 4..bytes.len() {
            assert!(Replay::decode(&bytes[..len]).is_err(), "length {len}");
        }
    }

    #[test]
    fn rejects_zero_length_run() {
        let a = frame(0, 0, 0);
        let b = frame(JUMP, JUMP, 0);
        let bytes = encode_runs(vec![(2, a), (0, b), (3, a)], 5);
        assert_eq!(Replay::decode(&bytes), Err(ReplayError::ZeroLengthRun(1)));
    }

    #[test]
    fn rejects_repeated_frame() {
        let a = frame(LEFT, 0, 0);
        let bytes = encode_runs(vec![(2, a), (3, a)], 5);
        assert_eq!(Replay::decode(&bytes), Err(ReplayError::RepeatedFrame(1)));
    }

    #[test]
    fn rejects_tick_count_mismatch() {
        let bytes = encode_runs(vec![(2, frame(0, 0, 0))], 3);
        assert_eq!(
            Replay::decode(&bytes),
            Err(ReplayError::TickCountMismatch {
                runs: 2,
                total_ticks: 3
            })
        );
    }

    #[test]
    fn rejects_too_many_ticks() {
        let a = frame(0, 0, 0);
        let b = frame(RIGHT, 0, 0);
        let bytes = encode_runs(vec![(u32::MAX, a), (u32::MAX, b)], 0);
        assert_eq!(Replay::decode(&bytes), Err(ReplayError::TooManyTicks));
    }

    #[test]
    fn rejects_overlong_varint() {
        // replay_format 8 is the single byte 0x08 right after the magic; 0x88 0x00 also reads
        // as 8 but is not what encode writes.
        let bytes = small().encode().unwrap();
        assert_eq!(bytes[4], 0x08);
        let mut long = bytes[..4].to_vec();
        long.extend([0x88, 0x00]);
        long.extend(&bytes[5..]);
        assert_eq!(Replay::decode(&long), Err(ReplayError::NotCanonical));
    }

    /// Formats 6 and 7 have the same raw layout as each other; only the opaque `FromSave` payload
    /// differs. They still decode with the format kept, and the frames gain no raw keys.
    #[test]
    fn a_format_6_or_7_replay_still_reads() {
        let mut r = small();
        for format in [SAVE_SLOT_FORMAT, ACTION_FRAME_FORMAT] {
            r.header.replay_format = format;
            let bytes = encode_action_frame(&r);
            let old = Replay::decode(&bytes).unwrap();
            assert_eq!(old.header.replay_format, format);
            assert_eq!(old, r);
            assert!(old.inputs.iter().all(|f| f.keys_down == [0; 4]));
            assert_eq!(old.encode(), Err(ReplayError::UnknownFormat(format)));
        }
    }

    #[test]
    fn hour_long_replay_stays_small() {
        let r = replay(realistic_inputs(180_000, 42));
        let bytes = r.encode().unwrap();
        assert!(bytes.len() < 64 * 1024, "{} bytes", bytes.len());
        assert_eq!(Replay::decode(&bytes), Ok(r));
    }

    #[test]
    fn random_bytes_never_panic() {
        let mut rng = Lcg(0x5eed);
        let valid = replay(realistic_inputs(3_000, 3)).encode().unwrap();
        for i in 0..20_000 {
            let bytes: Vec<u8> = match i % 3 {
                // Pure noise.
                0 => (0..rng.range(0, 256)).map(|_| rng.byte()).collect(),
                // Valid prefix, noise after it.
                1 => {
                    let mut b = vec![b'I', b'W', b'B', b'R', 0x04];
                    b.extend((0..rng.range(0, 256)).map(|_| rng.byte()));
                    b
                }
                // A valid file with a few bytes flipped and maybe truncated.
                _ => {
                    let mut b = valid.clone();
                    for _ in 0..rng.range(1, 4) {
                        let at = rng.index(b.len() - 1);
                        b[at] = rng.byte();
                    }
                    if rng.range(0, 1) == 0 {
                        b.truncate(rng.index(b.len()));
                    }
                    b
                }
            };
            if let Ok(r) = Replay::decode(&bytes) {
                assert_eq!(r.encode(), Ok(bytes), "accepted bytes must be canonical");
            }
        }
    }

    #[test]
    fn dump_prints_one_run_per_line() {
        let text = small().dump();
        let runs: Vec<&str> = text.lines().filter(|l| l.starts_with("ticks ")).collect();
        assert_eq!(
            runs,
            [
                "ticks 0-2 (3): held 0x0000 pressed 0x0000 released 0x0000",
                "ticks 3-3 (1): held 0x0010 pressed 0x0010 released 0x0000",
                "ticks 4-7 (4): held 0x0010 pressed 0x0000 released 0x0000",
                "ticks 8-8 (1): held 0x0000 pressed 0x0000 released 0x0010",
                "ticks 9-9 (1): held 0x0000 pressed 0x0010 released 0x0010",
            ]
        );
        assert!(text.contains("magic \"IWBR\"\n"));
        assert!(text.contains("package_id \"rely_the_needle\"\n"));
        assert!(text.contains("start_mode new_game\n"));
        assert!(text.contains("play_mode stripped\n"));
        assert!(text.contains("map \"hard\"\n"));
        assert!(text.contains("total_ticks 10\n"));
        assert!(text.contains("split stage 1 tick 7\n"));
        assert!(text.contains("ranked_ticks 8\n"));
        assert!(text.contains(&format!("final_hash {}\n", "03".repeat(32))));
    }

    /// `small()` with two pauses: 40 ticks after tick 3, 7 after tick 9.
    fn paused() -> Replay {
        let mut r = small();
        r.trailer.pauses = vec![(3, 40), (9, 7)];
        r
    }

    #[test]
    fn round_trip_keeps_pauses_and_ranked_time_adds_them() {
        let r = paused();
        let decoded = Replay::decode(&r.encode().unwrap()).unwrap();
        assert_eq!(decoded, r);
        assert_eq!(decoded.trailer.paused_ticks(), 47);
        assert_eq!(decoded.trailer.ranked_time(), 8 + 47);
        assert_eq!(
            small().trailer.ranked_time(),
            8,
            "no pauses: the sim's ranked time"
        );
        let text = decoded.dump();
        assert!(
            text.contains("ranked_ticks 8\npause tick 3 for 40\npause tick 9 for 7\n"),
            "{text}"
        );
    }

    #[test]
    fn a_pause_on_the_last_tick_is_fine() {
        let mut r = small();
        r.trailer.pauses = vec![(10, 1)];
        assert_eq!(Replay::decode(&r.encode().unwrap()), Ok(r));
    }

    #[test]
    fn rejects_bad_pauses() {
        for (pauses, index) in [
            (vec![(3, 40), (11, 1)], 1),
            (vec![(3, 0)], 0),
            (vec![(3, 40), (3, 1)], 1),
            (vec![(5, 1), (2, 1)], 1),
        ] {
            let mut r = small();
            r.trailer.pauses = pauses;
            let err = ReplayError::BadPause(index);
            assert_eq!(r.encode(), Err(err.clone()));
            assert_eq!(Replay::decode(&encode_unchecked(&r)), Err(err));
        }
    }

    /// `small()` as format 5 wrote it: the layout before `pauses` (#623).
    fn format5_bytes() -> Vec<u8> {
        let mut r = small();
        r.header.replay_format = LEGACY_FORMAT;
        let file = FileOwned {
            header: r.header,
            runs: runs(&r.inputs)
                .into_iter()
                .map(|(len, frame)| (len, FrameV8::from(frame)))
                .collect(),
            trailer: r.trailer,
        };
        postcard::to_allocvec(&FileV5::of(&file)).unwrap()
    }

    /// The bytes of [`format5_bytes`], pinned: `iwbtg replay dump` of the format 5 build (main
    /// before #623) reads this file. A change here means format 5 files no longer read.
    const FORMAT5_HEX: &str = concat!(
        "4957425205010f72656c795f7468655f6e6565646c65abababababababababababababababab",
        "abababababababababababababababab01f0bdf3d589cf959a1200010468617264000a746573",
        "742d6275696c640503000000011010000410000001000010010010100a020003010708010000",
        "0000000000000000000000000000000303030303030303030303030303030303030303030303",
        "030303030303030303",
    );

    #[test]
    fn a_format_5_replay_still_reads_with_no_pauses() {
        let bytes = format5_bytes();
        assert_eq!(hex(&bytes), FORMAT5_HEX);
        let old = Replay::decode(&bytes).unwrap();
        assert_eq!(old.header.replay_format, 5);
        assert!(old.trailer.pauses.is_empty());
        assert_eq!(old.trailer.ranked_time(), old.trailer.ranked_ticks);
        let mut now = small();
        now.header.replay_format = 5;
        assert_eq!(old, now, "everything else as recorded");
        // Only the current layout is written.
        assert_eq!(old.encode(), Err(ReplayError::UnknownFormat(5)));
        // Format 5 bytes are held to format 5's canonical form, and its checks.
        let mut long = bytes[..4].to_vec();
        long.extend([0x85, 0x00]);
        long.extend(&bytes[5..]);
        assert_eq!(Replay::decode(&long), Err(ReplayError::NotCanonical));
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert_eq!(Replay::decode(&trailing), Err(ReplayError::TrailingBytes(1)));
        // Formats before 5 stay unknown.
        let mut four = bytes;
        four[4] = 4;
        assert_eq!(Replay::decode(&four), Err(ReplayError::UnknownFormat(4)));
    }
}
