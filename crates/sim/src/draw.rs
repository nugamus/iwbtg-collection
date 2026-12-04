//! Draw calls scripts make (`draw(d)`, #1385): a pure projection of the tick, for the client.
//!
//! A script's draws never touch the world: they are queued in the tick's output queue
//! ([`crate::output::OutputEvent::Draw`]), cleared with the rest of the output at the next tick's
//! start, and never hashed. A replay re-simulates the same ticks and so re-emits the same draws;
//! a paused game keeps the last tick's. The client renders them in the room's own coordinates
//! ([crate::draw]'s counterpart in `iwbtg-client`).

use serde::{Deserialize, Serialize};

use crate::def::SpriteId;
use crate::num::Real;

/// One draw call for the client.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Draw {
    /// `draw({ text = "...", x, y, size, colour, alpha })`: text in room pixels.
    Text(TextDraw),
    /// `draw({ sprite = "id", frame, x, y, xscale, yscale, angle, colour, alpha })`: a package
    /// sprite, drawn as `draw_sprite_ext` does.
    Sprite(SpriteDraw),
}

/// A `draw_text` in the client's room: `x`/`y` are the alignment point, in room pixels.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct TextDraw {
    /// The line to draw; newlines split it.
    pub text: String,
    /// Room x of the alignment point.
    pub x: Real,
    /// Room y of the top of the text.
    pub y: Real,
    /// Pixel height.
    pub size: Real,
    /// `0xRRGGBB`.
    pub colour: u32,
    /// 0 (invisible) to 1.
    pub alpha: Real,
    /// Horizontal alignment about `x`, as `draw_set_halign` (MENU-018).
    pub align: TextAlign,
}

/// `draw_set_halign`: where `x` sits on the drawn line.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum TextAlign {
    /// `fa_left`: `x` is the line's left edge.
    #[default]
    Left,
    /// `fa_center`: `x` is the line's centre.
    Centre,
    /// `fa_right`: `x` is the line's right edge.
    Right,
}

/// A `draw_sprite_ext` in the client's room: `x`/`y` position the sprite's origin, in room
/// pixels, like the instance's own `x`/`y`.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct SpriteDraw {
    /// The package sprite (`GameDef::sprite_names`).
    pub sprite: SpriteId,
    /// The subimage, already wrapped into the sprite's frames by the sim's draw rule.
    pub frame: u16,
    /// Room x of the sprite's origin.
    pub x: Real,
    /// Room y of the sprite's origin.
    pub y: Real,
    /// `image_xscale` (negative flips).
    pub xscale: Real,
    /// `image_yscale` (negative flips).
    pub yscale: Real,
    /// `image_angle` in degrees, counter-clockwise.
    pub angle: Real,
    /// `image_blend`'s `0xRRGGBB`.
    pub colour: u32,
    /// `image_alpha`, 0 (invisible) to 1.
    pub alpha: Real,
}
