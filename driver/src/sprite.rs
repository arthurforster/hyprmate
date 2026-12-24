//! Draws an agent's pointer into a picture (B, G, R, A).

use crate::pump::Cursor;

/// Arrow outline, tip at the origin, about 20 units high.
const ARROW: [(f32, f32); 7] = [(0.0, 0.0), (0.0, 16.5), (4.2, 12.8), (6.9, 19.0), (9.6, 17.8), (7.0, 11.8), (12.2, 11.6)];

/// Radius of the ring around a pressed pointer.
const RING: f32 = 14.0;

/// Signed distance to a closed polygon, negative inside.
fn distance(poly: &[(f32, f32)], (px, py): (f32, f32)) -> f32 {
    let (mut best, mut inside) = (f32::MAX, false);
    let mut prev = poly[poly.len() - 1];
    for &cur in poly {
        let (ex, ey) = (prev.0 - cur.0, prev.1 - cur.1);
        let (wx, wy) = (px - cur.0, py - cur.1);
        let t = ((wx * ex + wy * ey) / (ex * ex + ey * ey)).clamp(0.0, 1.0);
        best = best.min((wx - ex * t).powi(2) + (wy - ey * t).powi(2));
        if (cur.1 > py) != (prev.1 > py) && px < (prev.0 - cur.0) * (py - cur.1) / (prev.1 - cur.1) + cur.0 {
            inside = !inside;
        }
        prev = cur;
    }
    if inside { -best.sqrt() } else { best.sqrt() }
}

fn blend(px: &mut [u8], color: [u8; 3], alpha: f32) {
    for (c, v) in [color[2], color[1], color[0]].into_iter().enumerate() {
        px[c] = (px[c] as f32 + (v as f32 - px[c] as f32) * alpha).round() as u8;
    }
}

/// Pixels that [`draw`] may touch: left, top, right, bottom.
pub fn bounds(width: usize, height: usize, x: f64, y: f64, size: f32, pressed: bool) -> (usize, usize, usize, usize) {
    let (x, y) = (x as f32, y as f32);
    let ring = if pressed { RING * size } else { 0.0 };
    let at = |v: f32, max: usize| (v.max(0.0) as usize).min(max);
    let (left, top) = (3.0 * size + ring, 3.0 * size + ring);
    (at(x - left, width), at(y - top, height), at(x + 15.0 * size + ring, width), at(y + 23.0 * size + ring, height))
}

/// Draws the pointer with its tip at (x, y) pixels. `size` 1.0 is a normal pointer.
pub fn draw(buf: &mut [u8], width: usize, height: usize, x: f64, y: f64, size: f32, cursor: &Cursor) {
    let (x0, y0, x1, y1) = bounds(width, height, x, y, size, cursor.pressed);
    let (x, y) = (x as f32, y as f32);
    let ring = if cursor.pressed { RING * size } else { 0.0 };
    for row in y0..y1 {
        for col in x0..x1 {
            let (dx, dy) = (col as f32 + 0.5 - x, row as f32 + 0.5 - y);
            let px = &mut buf[(row * width + col) * 4..][..4];
            if ring > 0.0 {
                let d = ((dx * dx + dy * dy).sqrt() - (ring - 2.0 * size)).abs() - 1.3 * size;
                blend(px, cursor.color, (0.5 - d).clamp(0.0, 1.0));
            }
            let d = distance(&ARROW, (dx / size, dy / size)) * size;
            blend(px, [255, 255, 255], (0.5 - (d - 1.6 * size)).clamp(0.0, 1.0));
            blend(px, cursor.color, (0.5 - d).clamp(0.0, 1.0));
        }
    }
}

/// Mixes white and a colour, for a pixel of a symbol: A, R, G, B.
fn argb(color: [u8; 3], share: f32, alpha: f32) -> [u8; 4] {
    let mix = |c: u8| (255.0 + (f32::from(c) - 255.0) * share).round() as u8;
    [(alpha * 255.0).round() as u8, mix(color[0]), mix(color[1]), mix(color[2])]
}

/// The symbol in the bar, square: the pointer in this colour, or without one a red stop sign.
pub fn symbol(size: usize, pointer: Option<[u8; 3]>) -> Vec<u8> {
    let scale = size as f32 / 24.0;
    let cover = |d: f32| (0.5 - d * scale).clamp(0.0, 1.0);
    let pixel = |i: usize| {
        let at = |n: usize| (n as f32 + 0.5) / scale;
        let (x, y) = (at(i % size), at(i / size));
        if let Some(color) = pointer {
            let d = distance(&ARROW, (x - 5.5, y - 2.5));
            return argb(color, cover(d), cover(d - 1.6));
        }
        let (dx, dy) = (x - 12.0, y - 12.0);
        let circle = (dx * dx + dy * dy).sqrt() - 11.0;
        argb([0xe0, 0x1b, 0x24], 1.0 - cover(dx.abs().max(dy.abs()) - 4.0), cover(circle))
    };
    (0..size * size).flat_map(pixel).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_is_drawn_and_clipped() {
        let cursor = Cursor { x: 0.0, y: 0.0, pressed: true, color: [255, 0, 0], name: String::new() };
        let mut buf = vec![0u8; 60 * 60 * 4];
        draw(&mut buf, 60, 60, 20.0, 20.0, 1.0, &cursor);
        let at = |x: usize, y: usize| <[u8; 4]>::try_from(&buf[(y * 60 + x) * 4..][..4]).unwrap();
        assert_eq!(at(22, 28), [0, 0, 255, 0]); // body, red
        assert_eq!(at(19, 28)[..3], [255, 255, 255]); // outline
        assert_eq!(at(55, 55), [0; 4]);
        for (x, y) in [(-5.0, -5.0), (59.0, 59.0), (500.0, 500.0), (-500.0, 10.0)] {
            draw(&mut buf, 60, 60, x, y, 2.0, &cursor);
        }
    }

    #[test]
    fn symbols() {
        for size in [16, 24, 48] {
            let (pointer, stop) = (symbol(size, Some([1, 2, 3])), symbol(size, None));
            let at = |s: &[u8], x: usize, y: usize| <[u8; 4]>::try_from(&s[(y * size / 24 * size + x * size / 24) * 4..][..4]).unwrap();
            assert_eq!((at(&pointer, 8, 12), at(&pointer, 22, 2)[0]), ([255, 1, 2, 3], 0), "{size}");
            assert_eq!((at(&stop, 12, 12), at(&stop, 4, 12), at(&stop, 0, 0)[0]), ([255; 4], [255, 0xe0, 0x1b, 0x24], 0), "{size}");
        }
    }
}
