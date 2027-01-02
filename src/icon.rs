//! A program's picture as Windows gives it, made into the two sizes the window shows.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{ImageFrame, RenderImage};

use crate::shared::{ICONS, Icons};

/// From `side` × `side` pixels, each blue, green, red and alpha. `None` if there is nothing to see in it.
pub fn icons(side: u32, pixels: &[u8]) -> Option<Icons> {
    if side == 0 || pixels.len() != (side * side * 4) as usize || pixels.iter().skip(3).step_by(4).all(|a| *a == 0) {
        return None;
    }
    let image = |to: u32| {
        let frame = ImageFrame::from_bgra(to, to, resize(side, pixels, to), Duration::ZERO).ok()?;
        Some(Arc::new(RenderImage::from_frames([frame])))
    };
    Some([image(ICONS[0])?, image(ICONS[1])?])
}

/// Each new pixel is the mean of what lies under it. (The graphics card alone would leave some out, and small icons would look rough.)
fn resize(from: u32, pixels: &[u8], to: u32) -> Vec<u8> {
    let step = from as f32 / to as f32;
    // the old pixels under the new one at `i`, and how much of each
    let under = |i: u32| {
        let (a, b) = (i as f32 * step, (i + 1) as f32 * step);
        (a as u32..(b.ceil() as u32).min(from)).map(move |j| (j, (b.min((j + 1) as f32) - a.max(j as f32)).max(0.)))
    };
    let mut out = Vec::with_capacity((to * to * 4) as usize);
    for y in 0..to {
        for x in 0..to {
            let (mut sum, mut all) = ([0f32; 4], 0f32);
            for (j, tall) in under(y) {
                for (i, wide) in under(x) {
                    let at = ((j * from + i) * 4) as usize;
                    let (part, alpha) = (tall * wide, pixels[at + 3] as f32);
                    // (a clear pixel has a colour too, which must not show)
                    (0..3).for_each(|c| sum[c] += pixels[at + c] as f32 * alpha * part);
                    sum[3] += alpha * part;
                    all += part;
                }
            }
            (0..3).for_each(|c| out.push(if sum[3] > 0. { (sum[c] / sum[3]).round() as u8 } else { 0 }));
            out.push((sum[3] / all).round() as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_colours_at_every_size() {
        // the left half red, the right half clear but white
        let half: Vec<u8> = (0..64 * 64).flat_map(|i| if i % 64 < 32 { [0, 0, 255, 255] } else { [255, 255, 255, 0] }).collect();
        for to in [56, 34, 64, 100] {
            let small = resize(64, &half, to);
            assert_eq!(small.len(), (to * to * 4) as usize);
            for (i, p) in small.chunks(4).enumerate() {
                let x = i as u32 % to;
                assert!(p[3] == 0 || p[..3] == [0, 0, 255], "{p:?}");
                if x != (to - 1) / 2 && x != to / 2 {
                    assert_eq!(p[3], if x < to / 2 { 255 } else { 0 }, "{x} of {to}");
                }
            }
        }
        assert!(icons(64, &half).is_some());
        assert!(icons(64, &[0; 64 * 64 * 4]).is_none() && icons(0, &[]).is_none() && icons(64, &half[4..]).is_none());
    }
}
