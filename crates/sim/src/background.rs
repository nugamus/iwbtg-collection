//! Room background layers: the per-room scroll state a game's code reads and writes (#570;
//! docs/format/rooms.md, Backgrounds).
//!
//! GM8 keeps up to 8 background slots per room. The format loader writes one layer per visible
//! slot in slot order (`iwbtg_format::art`), so a package's scripts index them by that order.
//! A layer starts at its room-file offset with the room-file speed and visible; `background_x`,
//! `background_y`, `background_hspeed`, `background_vspeed` and `background_visible` in the
//! script API read and write it. The state is hashed, because a script can branch on it.

use serde::{Deserialize, Serialize};

use crate::num::Real;

/// Background slots in a GM 8 room (ROOM-042); the sim pads a room's layers to this many.
pub const SLOTS: usize = 8;

/// One room background layer's run-time state.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Background {
    /// `background_x`: the image's top-left corner in the room.
    pub x: Real,
    /// `background_y`.
    pub y: Real,
    /// `background_hspeed`: pixels the layer moves horizontally per tick.
    pub hspeed: Real,
    /// `background_vspeed`.
    pub vspeed: Real,
    /// `background_visible`.
    pub visible: bool,
}

impl Background {
    /// A visible layer at `(x, y)` moving by `(hspeed, vspeed)`.
    pub fn new(x: Real, y: Real, hspeed: Real, vspeed: Real) -> Background {
        Background {
            x,
            y,
            hspeed,
            vspeed,
            visible: true,
        }
    }
}

/// One step of scrolling (ROOM-095): every layer moves by its speed. ROOM-121 is OPEN on the
/// phase and on whether GM 8 keeps fractions; this runs before the event phases with full
/// precision, so a room's first frame after entry is still at its file offset.
pub(crate) fn scroll(layers: &mut [Background]) {
    for layer in layers {
        layer.x += layer.hspeed;
        layer.y += layer.vspeed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_starts_visible_and_moves_by_its_speed() {
        let mut layers = [Background::new(
            Real::new(10.0),
            Real::new(-4.0),
            Real::new(0.5),
            Real::new(-1.0),
        )];
        assert!(layers[0].visible);
        scroll(&mut layers);
        assert_eq!((layers[0].x.get(), layers[0].y.get()), (10.5, -5.0));
        scroll(&mut layers);
        assert_eq!((layers[0].x.get(), layers[0].y.get()), (11.0, -6.0));
    }
}
