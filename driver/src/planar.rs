//! Pictures for video: planar YUV 4:2:0 in the colours of HD video (BT.709, limited range).
//!
//! ffmpeg would convert to this anyway. Done here, in one pass over rows that are still in the cache, it
//! takes less time than handing over pictures more than twice the size.

#[derive(Default)]
pub struct Planar {
    /// Both even.
    pub width: usize,
    pub height: usize,
    /// All of Y, then U, then V.
    pub data: Vec<u8>,
}

impl Planar {
    pub fn resize(&mut self, width: usize, height: usize) {
        assert!(width.is_multiple_of(2) && height.is_multiple_of(2), "{width}x{height}");
        (self.width, self.height) = (width, height);
        self.data.resize(width * height * 3 / 2, 0);
    }

    /// Fills the rows from `top` on with opaque B, G, R, A pixels. `top` and the number of rows are even.
    pub fn put(&mut self, top: usize, px: &[u8]) {
        #[cfg(target_arch = "x86_64")]
        {
            #[target_feature(enable = "avx2")]
            fn avx2(p: &mut Planar, top: usize, px: &[u8]) {
                p.put_inline(top, px);
            }
            if is_x86_feature_detected!("avx2") {
                // SAFETY: just checked.
                return unsafe { avx2(self, top, px) };
            }
        }
        self.put_inline(top, px);
    }

    #[inline(always)]
    fn put_inline(&mut self, top: usize, px: &[u8]) {
        let w = self.width;
        let (luma, chroma) = self.data.split_at_mut(w * self.height);
        let (u, v) = chroma.split_at_mut(w * self.height / 4);
        let two_rows = luma[top * w..].chunks_exact_mut(w * 2);
        let halves = u[top * w / 4..].chunks_exact_mut(w / 2).zip(v[top * w / 4..].chunks_exact_mut(w / 2));
        for ((px, y), (u, v)) in px.chunks_exact(w * 8).zip(two_rows).zip(halves) {
            for (y, p) in y.iter_mut().zip(px.as_chunks().0) {
                *y = luma_of(*p);
            }
            let (upper, lower) = px.split_at(w * 4);
            let blocks = upper.as_chunks().0.iter().zip(lower.as_chunks().0);
            for ((u, v), (a, b)) in u.iter_mut().zip(v).zip(blocks) {
                (*u, *v) = chroma_of(*a, *b);
            }
        }
    }

    /// Where the rows of a part of the picture are in `data`, in all three planes. All edges are even.
    pub fn rows(&self, (x0, y0, x1, y1): (usize, usize, usize, usize)) -> impl Iterator<Item = std::ops::Range<usize>> + use<> {
        let (w, size) = (self.width, self.width * self.height);
        let luma = (y0..y1).map(move |y| y * w + x0..y * w + x1);
        let chroma = move |plane: usize| (y0 / 2..y1 / 2).map(move |y| plane + y * w / 2 + x0 / 2..plane + y * w / 2 + x1 / 2);
        luma.chain(chroma(size)).chain(chroma(size * 5 / 4))
    }

    /// Lets `draw` change opaque B, G, R, A pixels of a part of the picture. It gets the pixels and their
    /// width. Blocks of 2x2 pixels that it leaves alone keep their exact values.
    pub fn edit(&mut self, (x0, y0, x1, y1): (usize, usize, usize, usize), draw: impl FnOnce(&mut [u8])) {
        let (x0, y0) = (x0 & !1, y0 & !1);
        let (w, h) = (((x1.min(self.width) + 1) & !1).saturating_sub(x0), ((y1.min(self.height) + 1) & !1).saturating_sub(y0));
        if w == 0 || h == 0 {
            return;
        }
        let before: Vec<u8> = (0..w * h).flat_map(|i| self.pixel(x0 + i % w, y0 + i / w)).collect();
        let mut after = before.clone();
        draw(&mut after);
        let (size, stride) = (self.width * self.height, self.width);
        for i in (0..w * h).step_by(2).filter(|i| (i / w).is_multiple_of(2)) {
            let (a, b) = (i * 4, (i + w) * 4);
            if before[a..a + 8] == after[a..a + 8] && before[b..b + 8] == after[b..b + 8] {
                continue;
            }
            let (x, y) = (x0 + i % w, y0 + i / w);
            let [upper, lower]: [[u8; 8]; 2] = [a, b].map(|at| after[at..at + 8].try_into().expect("8 bytes"));
            for (row, two) in [upper, lower].iter().enumerate() {
                for (col, p) in two.as_chunks().0.iter().enumerate() {
                    self.data[(y + row) * stride + x + col] = luma_of(*p);
                }
            }
            let at = size + y / 2 * (stride / 2) + x / 2;
            (self.data[at], self.data[at + size / 4]) = chroma_of(upper, lower);
        }
    }

    fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let size = self.width * self.height;
        let at = size + y / 2 * (self.width / 2) + x / 2;
        let (l, u, v) = (self.data[y * self.width + x] as f32 - 16.0, self.data[at] as f32 - 128.0, self.data[at + size / 4] as f32 - 128.0);
        let l = l * 1.1644;
        [l + 2.1124 * u, l - 0.2132 * u - 0.5329 * v, l + 1.7927 * v, 255.0].map(|c| c.round() as u8)
    }
}

#[inline(always)]
fn luma_of(p: [u8; 4]) -> u8 {
    let p = u32::from_le_bytes(p);
    let (b, g, r) = (p & 0xFF, p >> 8 & 0xFF, p >> 16 & 0xFF);
    ((47 * r + 157 * g + 16 * b + (16 << 8) + 128) >> 8) as u8
}

/// U and V of a block of 2x2 pixels, given as two pairs.
#[inline(always)]
fn chroma_of(upper: [u8; 8], lower: [u8; 8]) -> (u8, u8) {
    const EVEN: u64 = 0x00FF_00FF_00FF_00FF;
    let (a, b) = (u64::from_le_bytes(upper), u64::from_le_bytes(lower));
    // four sums in one number, 16 bits each: B and R of the left pixels, B and R of the right ones
    let br = (a & EVEN) + (b & EVEN);
    let g = (a >> 8 & EVEN) + (b >> 8 & EVEN);
    let (br, g) = (br as u32 + (br >> 32) as u32, g as u32 + (g >> 32) as u32);
    let (b, g, r) = ((br & 0xFFFF) as i32, (g & 0xFFFF) as i32, (br >> 16) as i32);
    let half = (128 << 10) + 512;
    (((112 * b - 86 * g - 26 * r + half) >> 10) as u8, ((112 * r - 102 * g - 10 * b + half) >> 10) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pixels of one colour, as Y, U and V.
    fn convert(rgb: [u8; 3]) -> [u8; 3] {
        let mut p = Planar::default();
        p.resize(34, 4);
        p.put(0, &[rgb[2], rgb[1], rgb[0], 255].repeat(34 * 2));
        p.put(2, &[rgb[2], rgb[1], rgb[0], 255].repeat(34 * 2));
        let (y, chroma) = p.data.split_at(34 * 4);
        let (u, v) = chroma.split_at(34);
        for plane in [y, u, v] {
            assert!(plane.iter().all(|c| *c == plane[0]), "{plane:?}");
        }
        [y[0], u[0], v[0]]
    }

    #[test]
    fn colours() {
        assert_eq!(convert([0, 0, 0]), [16, 128, 128]);
        assert_eq!(convert([255, 255, 255]), [235, 128, 128]);
        for i in 0..5000u32 {
            let rgb = i.wrapping_mul(2_654_435_761).to_le_bytes();
            let [r, g, b] = [rgb[1], rgb[2], rgb[3]].map(|c| c as f64 / 255.0);
            let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let exact = [16.0 + 219.0 * y, 128.0 + 224.0 * (b - y) / 1.8556, 128.0 + 224.0 * (r - y) / 1.5748];
            for (got, exact) in convert([rgb[1], rgb[2], rgb[3]]).into_iter().zip(exact) {
                assert!((got as f64 - exact).abs() < 1.6, "{rgb:?}: {got}, not {exact}");
            }
        }
    }

    #[test]
    fn edits_only_what_is_drawn() {
        let mut p = Planar::default();
        p.resize(20, 10);
        let noise: Vec<u8> = (0..20 * 10 * 4u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
        p.put(0, &noise);
        let before = p.data.clone();
        p.edit((3, 3, 21, 11), |_| {});
        p.edit((20, 10, 20, 10), |_| panic!("nothing to draw on"));
        assert_eq!(p.data, before);
        // 5x5 pixels at 3,3 are widened to 6x6 at 2,2; the block at 4,4 becomes white
        p.edit((3, 3, 8, 8), |px| {
            assert_eq!(px.len(), 6 * 6 * 4);
            for i in [2 * 6 + 2, 2 * 6 + 3, 3 * 6 + 2, 3 * 6 + 3] {
                px[i * 4..][..3].fill(255);
            }
        });
        let changed: Vec<usize> = (0..before.len()).filter(|i| p.data[*i] != before[*i]).collect();
        assert!(changed.iter().all(|i| [84, 85, 104, 105, 200 + 22, 250 + 22].contains(i)), "{changed:?}");
        assert_eq!([p.data[84], p.data[105], p.data[222], p.data[272]], [235, 235, 128, 128]);
    }
}
