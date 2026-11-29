//! Draw calls scripts make (`draw(d)`, #1385): a pure projection of the tick, for the client.
//!
//! A script's draws never touch the world: they are queued in the tick's output queue
//! ([`crate::output::OutputEvent::Draw`]), cleared with the rest of the output at the next tick's
//! start, and never hashed. A replay re-simulates the same ticks and so re-emits the same draws;
//! a paused game keeps the last tick's. The client renders them in the room's own coordinates
//! ([crate::draw]'s counterpart in `iwbtg-client`).

use serde::{Deserialize, Serialize};

use crate::num::Real;

/// One draw call for the client.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Draw {
    /// `draw({ text = "...", x, y, size, colour, alpha })`: text in room pixels.
    Text(TextDraw),
}

/// A `draw_text` in the client's room: `x`/`y` are the top-left corner, in room pixels.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct TextDraw {
    /// The line to draw; newlines split it.
    pub text: String,
    /// Room x of the text's top-left corner.
    pub x: Real,
    /// Room y of the text's top-left corner.
    pub y: Real,
    /// Pixel height.
    pub size: Real,
    /// `0xRRGGBB`.
    pub colour: u32,
    /// 0 (invisible) to 1.
    pub alpha: Real,
}
