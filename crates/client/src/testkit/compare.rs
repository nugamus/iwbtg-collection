//! Golden comparison for rendered scenes: PNG read/write and a tolerant pixel diff.
//!
//! A pixel differs when any channel moves by more than [`CHANNEL_TOLERANCE`]. A picture fails
//! when more than [`MAX_DIFF_FRACTION`] of its pixels differ (and at least [`MIN_DIFF_PIXELS`]),
//! which absorbs rasterizer rounding without hiding a moved or recoloured element.

use std::path::Path;

use bevy::math::UVec2;

use super::render::Picture;

pub const CHANNEL_TOLERANCE: u8 = 2;
pub const MAX_DIFF_FRACTION: f64 = 0.0002;
pub const MIN_DIFF_PIXELS: usize = 16;

pub fn write_png(path: &Path, picture: &Picture) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), picture.size.x, picture.size.y);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    writer
        .write_image_data(&picture.rgba)
        .map_err(|e| format!("{}: {e}", path.display()))
}

pub fn read_png(path: &Path) -> Result<Picture, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut buf = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err(format!("{}: not 8-bit RGBA", path.display()));
    }
    buf.truncate(info.buffer_size());
    Ok(Picture {
        size: UVec2::new(info.width, info.height),
        rgba: buf,
    })
}

/// The comparison of one picture with its golden.
pub struct Diff {
    pub differing: usize,
    pub total: usize,
    /// The golden in grey with the differing pixels in red.
    pub image: Picture,
}

impl Diff {
    pub fn fails(&self) -> bool {
        self.differing > MIN_DIFF_PIXELS.max((self.total as f64 * MAX_DIFF_FRACTION) as usize)
    }

    pub fn percent(&self) -> f64 {
        100.0 * self.differing as f64 / self.total.max(1) as f64
    }
}

/// Compares two pictures of the same size; `None` when the sizes differ.
pub fn diff(golden: &Picture, got: &Picture) -> Option<Diff> {
    if golden.size != got.size {
        return None;
    }
    let mut image = Vec::with_capacity(golden.rgba.len());
    let mut differing = 0;
    for (g, o) in golden
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(got.rgba.as_chunks::<4>().0)
    {
        let moved = g.iter().zip(o).any(|(a, b)| a.abs_diff(*b) > CHANNEL_TOLERANCE);
        if moved {
            differing += 1;
            image.extend_from_slice(&[255, 0, 0, 255]);
        } else {
            let grey = ((u16::from(g[0]) + u16::from(g[1]) + u16::from(g[2])) / 3 / 2) as u8;
            image.extend_from_slice(&[grey, grey, grey, 255]);
        }
    }
    Some(Diff {
        differing,
        total: golden.rgba.len() / 4,
        image: Picture {
            size: golden.size,
            rgba: image,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(px: &[[u8; 4]]) -> Picture {
        Picture {
            size: UVec2::new(px.len() as u32, 1),
            rgba: px.concat(),
        }
    }

    #[test]
    fn small_channel_moves_are_tolerated_and_large_ones_count() {
        let a = picture(&[[10, 10, 10, 255]; 100]);
        let mut near = [[10, 10, 10, 255]; 100];
        near[0] = [12, 8, 10, 255];
        assert_eq!(diff(&a, &picture(&near)).unwrap().differing, 0);
        let mut far = near;
        far[1] = [13, 10, 10, 255];
        let d = diff(&a, &picture(&far)).unwrap();
        assert_eq!(d.differing, 1);
        assert!(!d.fails(), "one pixel is under the minimum");
        assert_eq!(d.image.rgba[4..8], [255, 0, 0, 255]);
    }

    #[test]
    fn a_size_change_is_not_comparable() {
        assert!(diff(&picture(&[[0; 4]; 2]), &picture(&[[0; 4]; 3])).is_none());
    }

    #[test]
    fn png_round_trips() {
        let dir = std::env::temp_dir().join(format!("iwbtg-compare-{}", std::process::id()));
        let path = dir.join("p.png");
        let p = picture(&[[1, 2, 3, 255], [250, 0, 9, 128]]);
        write_png(&path, &p).unwrap();
        let back = read_png(&path).unwrap();
        assert_eq!((back.size, back.rgba), (p.size, p.rgba));
        std::fs::remove_dir_all(&dir).ok();
    }
}
