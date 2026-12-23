//! Baseline JPEG for pictures of screens.
//!
//! Screens are mostly areas of one colour. Such a block has no detail to transform, so it costs a
//! comparison and a few output bits here. The picture is coded in bands that know nothing of each
//! other (one restart interval each), so that several threads can work on it.

/// Annex K of ITU T.81, the tables nearly every encoder uses. Row by row.
const LUMA: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22, 37, 56, 68, 109, 103, 77, 24, 35, 55,
    64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];
const CHROMA: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

/// A Huffman table as the file has it: number of codes per length, then the symbols.
type Spec = ([u8; 16], &'static [u8]);

const DC_SYMBOLS: &[u8] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
const LUMA_DC: Spec = ([0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0], DC_SYMBOLS);
const CHROMA_DC: Spec = ([0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0], DC_SYMBOLS);
const LUMA_AC: Spec = (
    [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7D],
    b"\x01\x02\x03\x00\x04\x11\x05\x12\x21\x31\x41\x06\x13\x51\x61\x07\x22\x71\x14\x32\x81\x91\xA1\x08\x23\x42\xB1\xC1\x15\x52\xD1\xF0\
      \x24\x33\x62\x72\x82\x09\x0A\x16\x17\x18\x19\x1A\x25\x26\x27\x28\x29\x2A\x34\x35\x36\x37\x38\x39\x3A\x43\x44\x45\x46\x47\x48\x49\
      \x4A\x53\x54\x55\x56\x57\x58\x59\x5A\x63\x64\x65\x66\x67\x68\x69\x6A\x73\x74\x75\x76\x77\x78\x79\x7A\x83\x84\x85\x86\x87\x88\x89\
      \x8A\x92\x93\x94\x95\x96\x97\x98\x99\x9A\xA2\xA3\xA4\xA5\xA6\xA7\xA8\xA9\xAA\xB2\xB3\xB4\xB5\xB6\xB7\xB8\xB9\xBA\xC2\xC3\xC4\xC5\
      \xC6\xC7\xC8\xC9\xCA\xD2\xD3\xD4\xD5\xD6\xD7\xD8\xD9\xDA\xE1\xE2\xE3\xE4\xE5\xE6\xE7\xE8\xE9\xEA\xF1\xF2\xF3\xF4\xF5\xF6\xF7\xF8\
      \xF9\xFA",
);
const CHROMA_AC: Spec = (
    [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77],
    b"\x00\x01\x02\x03\x11\x04\x05\x21\x31\x06\x12\x41\x51\x07\x61\x71\x13\x22\x32\x81\x08\x14\x42\x91\xA1\xB1\xC1\x09\x23\x33\x52\xF0\
      \x15\x62\x72\xD1\x0A\x16\x24\x34\xE1\x25\xF1\x17\x18\x19\x1A\x26\x27\x28\x29\x2A\x35\x36\x37\x38\x39\x3A\x43\x44\x45\x46\x47\x48\
      \x49\x4A\x53\x54\x55\x56\x57\x58\x59\x5A\x63\x64\x65\x66\x67\x68\x69\x6A\x73\x74\x75\x76\x77\x78\x79\x7A\x82\x83\x84\x85\x86\x87\
      \x88\x89\x8A\x92\x93\x94\x95\x96\x97\x98\x99\x9A\xA2\xA3\xA4\xA5\xA6\xA7\xA8\xA9\xAA\xB2\xB3\xB4\xB5\xB6\xB7\xB8\xB9\xBA\xC2\xC3\
      \xC4\xC5\xC6\xC7\xC8\xC9\xCA\xD2\xD3\xD4\xD5\xD6\xD7\xD8\xD9\xDA\xE2\xE3\xE4\xE5\xE6\xE7\xE8\xE9\xEA\xF2\xF3\xF4\xF5\xF6\xF7\xF8\
      \xF9\xFA",
);

/// Symbol to code: `code << 8 | length`.
type Codes = [u32; 256];

static CODES: [[Codes; 2]; 2] = [[codes(LUMA_DC), codes(LUMA_AC)], [codes(CHROMA_DC), codes(CHROMA_AC)]];

const fn codes((lengths, symbols): Spec) -> Codes {
    let mut out = [0; 256];
    let (mut code, mut at, mut len) = (0, 0, 0);
    while len < 16 {
        let mut n = lengths[len];
        while n > 0 {
            out[symbols[at] as usize] = code << 8 | (len as u32 + 1);
            (code, at, n) = (code + 1, at + 1, n - 1);
        }
        (code, len) = (code << 1, len + 1);
    }
    out
}

/// Position in the file to position in a block, row by row.
const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37,
    44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// The same place in a block with rows and columns exchanged.
fn turned(at: u8) -> usize {
    (at >> 3 | (at & 7) << 3) as usize
}

type Block = [[f32; 8]; 8];

pub struct Jpeg {
    /// Edge of the pixel square that is coded at once; 16 means half the colour resolution.
    unit: usize,
    tables: [[u8; 64]; 2],
    /// What a transformed value is multiplied with, column by column as [`transform`] leaves it.
    factors: [Block; 2],
}

impl Jpeg {
    /// `fine` keeps the full colour resolution.
    pub fn new(quality: u8, fine: bool) -> Self {
        let q = quality.clamp(1, 100) as u32;
        let scale = if q < 50 { 5000 / q } else { 200 - 2 * q };
        let tables = [LUMA, CHROMA].map(|t| t.map(|v| ((v as u32 * scale + 50) / 100).clamp(1, 255) as u8));
        // The transform leaves out these factors, which are cheaper to apply here.
        const S: [f32; 8] = [1.0, 1.387_039_8, 1.306_563, 1.175_875_6, 1.0, 0.785_694_96, 0.541_196_1, 0.275_899_38];
        let factors = tables.map(|t| std::array::from_fn(|x| std::array::from_fn(|y| 1.0 / (t[y * 8 + x] as f32 * S[x] * S[y] * 8.0))));
        Jpeg { unit: if fine { 8 } else { 16 }, tables, factors }
    }

    /// Everything before the pixel data, for bands of `band` rows (a multiple of 16).
    pub fn header(&self, w: u16, h: u16, band: u32) -> Vec<u8> {
        let mut out = b"\xFF\xD8\xFF\xE0\0\x10JFIF\0\x01\x02\0\0\x01\0\x01\0\0".to_vec();
        let mut segment = |marker: u8, parts: &[&[u8]]| {
            let len = 2 + parts.iter().map(|p| p.len()).sum::<usize>() as u16;
            out.extend_from_slice(&[0xFF, marker]);
            out.extend_from_slice(&len.to_be_bytes());
            parts.iter().for_each(|p| out.extend_from_slice(p));
        };
        for (i, t) in self.tables.iter().enumerate() {
            segment(0xDB, &[&[i as u8], &ZIGZAG.map(|z| t[z as usize])]);
        }
        let sampling = if self.unit == 16 { 0x22 } else { 0x11 };
        let ([h0, h1], [w0, w1]) = (h.to_be_bytes(), w.to_be_bytes());
        segment(0xC0, &[&[8, h0, h1, w0, w1, 3, 1, sampling, 0, 2, 0x11, 1, 3, 0x11, 1]]);
        for (id, (lengths, symbols)) in [(0x00, LUMA_DC), (0x10, LUMA_AC), (0x01, CHROMA_DC), (0x11, CHROMA_AC)] {
            segment(0xC4, &[&[id], &lengths, symbols]);
        }
        let units = (w as usize).div_ceil(self.unit) * band as usize / self.unit;
        segment(0xDD, &[&(units as u16).to_be_bytes()]);
        segment(0xDA, &[&[3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]]);
        out
    }

    /// Appends the pixel data of one band: opaque B, G, R, A pixels, `w` per row.
    #[inline(always)]
    pub fn band(&self, px: &[u8], w: usize, out: &mut Vec<u8>) {
        if self.unit == 16 { self.units::<16>(px, w, out) } else { self.units::<8>(px, w, out) }
    }

    #[inline(always)]
    fn units<const N: usize>(&self, px: &[u8], w: usize, out: &mut Vec<u8>) {
        let px = px.as_chunks::<4>().0;
        let h = px.len() / w;
        let mut bits = Bits { out, waiting: 0, count: 0 };
        let mut last = [0i32; 3];
        for top in (0..h).step_by(N) {
            for left in (0..w).step_by(N) {
                // Where the picture ends, its last column and row are repeated.
                let unit = std::array::from_fn(|y| {
                    let row = &px[(top + y).min(h - 1) * w + left..][..N.min(w - left)];
                    match row.first_chunk::<N>() {
                        Some(all) => all.map(u32::from_le_bytes),
                        None => std::array::from_fn(|x| u32::from_le_bytes(row[x.min(row.len() - 1)])),
                    }
                });
                self.unit::<N>(&unit, &mut last, &mut bits);
            }
        }
        bits.finish();
    }

    #[inline(always)]
    fn unit<const N: usize>(&self, unit: &[[u32; N]; N], last: &mut [i32; 3], bits: &mut Bits) {
        let rgb = |p: u32| [(p >> 16 & 255) as f32, (p >> 8 & 255) as f32, (p & 255) as f32];
        let luma = |[r, g, b]: [f32; 3]| 0.299 * r + 0.587 * g + 0.114 * b - 128.0;
        let blue = |[r, g, b]: [f32; 3]| 0.5 * b - 0.168_735_9 * r - 0.331_264_1 * g;
        let red = |[r, g, b]: [f32; 3]| 0.5 * r - 0.418_687_6 * g - 0.081_312_4 * b;

        if is_flat(unit.as_flattened()) {
            let c = rgb(unit[0][0]);
            for _ in 0..N / 8 * (N / 8) {
                bits.flat(luma(c), &self.factors[0], &CODES[0], &mut last[0]);
            }
            bits.flat(blue(c), &self.factors[1], &CODES[1], &mut last[1]);
            bits.flat(red(c), &self.factors[1], &CODES[1], &mut last[2]);
            return;
        }
        for y in (0..N).step_by(8) {
            for x in (0..N).step_by(8) {
                let part: [[u32; 8]; 8] = std::array::from_fn(|i| *unit[y + i][x..].first_chunk().expect("8 more"));
                if is_flat(part.as_flattened()) {
                    bits.flat(luma(rgb(part[0][0])), &self.factors[0], &CODES[0], &mut last[0]);
                } else {
                    bits.block(part.map(|r| r.map(|p| luma(rgb(p)))), &self.factors[0], &CODES[0], &mut last[0]);
                }
            }
        }
        let step = N / 8;
        let mut colors = [[[0f32; 8]; 8]; 2];
        for y in 0..8 {
            // Sums of the squares of pixels that share a colour: red and blue in one number.
            let (mut rb, mut g) = ([0u32; 8], [0u32; 8]);
            for row in &unit[y * step..][..step] {
                for (x, p) in row.as_chunks::<8>().0.iter().flatten().enumerate() {
                    rb[x / step] += p & 0xFF_00FF;
                    g[x / step] += p >> 8 & 0xFF;
                }
            }
            for x in 0..8 {
                let share = 1.0 / (step * step) as f32;
                let c = [(rb[x] >> 16) as f32 * share, g[x] as f32 * share, (rb[x] & 0xFFFF) as f32 * share];
                (colors[0][y][x], colors[1][y][x]) = (blue(c), red(c));
            }
        }
        for (block, last) in colors.into_iter().zip(&mut last[1..]) {
            bits.block(block, &self.factors[1], &CODES[1], last);
        }
    }
}

#[inline(always)]
fn is_flat(px: &[u32]) -> bool {
    px.iter().fold(0, |diff, p| diff | (p ^ px[0])) == 0
}

/// Discrete cosine transform after Arai, Agui and Nakajima. Leaves the block turned (columns as
/// rows) and its values without the factors in [`Jpeg::new`].
#[inline(always)]
fn transform(b: &mut Block) {
    columns(b);
    *b = std::array::from_fn(|y| std::array::from_fn(|x| b[x][y]));
    columns(b);
}

#[inline(always)]
fn columns(b: &mut Block) {
    for i in 0..8 {
        let (s0, d0) = (b[0][i] + b[7][i], b[0][i] - b[7][i]);
        let (s1, d1) = (b[1][i] + b[6][i], b[1][i] - b[6][i]);
        let (s2, d2) = (b[2][i] + b[5][i], b[2][i] - b[5][i]);
        let (s3, d3) = (b[3][i] + b[4][i], b[3][i] - b[4][i]);

        let (e0, e1, e2, e3) = (s0 + s3, s1 + s2, s1 - s2, s0 - s3);
        let z = (e2 + e3) * 0.707_106_77;
        (b[0][i], b[4][i], b[2][i], b[6][i]) = (e0 + e1, e0 - e1, e3 + z, e3 - z);

        let (o0, o1, o2) = (d3 + d2, d2 + d1, d1 + d0);
        let z5 = (o0 - o2) * 0.382_683_43;
        let (z2, z4, z3) = (o0 * 0.541_196_1 + z5, o2 * 1.306_563 + z5, o1 * 0.707_106_77);
        let (p, m) = (d0 + z3, d0 - z3);
        (b[5][i], b[3][i], b[1][i], b[7][i]) = (m + z2, m - z2, p + z4, p - z4);
    }
}

/// Rounds without a call or a branch: in this range the last bits of the number are the integer.
#[inline(always)]
fn round(v: f32) -> i16 {
    (v + 12_582_912.0).to_bits() as i16
}

struct Bits<'a> {
    out: &'a mut Vec<u8>,
    /// The last `count` bits (below 32) are not written yet.
    waiting: u64,
    count: u32,
}

impl Bits<'_> {
    /// A Huffman code followed by the `size` low bits of `value`.
    #[inline(always)]
    fn put(&mut self, code: u32, value: u32, size: u32) {
        self.waiting = (self.waiting << (code & 0xFF) | (code >> 8) as u64) << size | value as u64;
        self.count += (code & 0xFF) + size;
        if self.count >= 32 {
            self.count -= 32;
            let word = (self.waiting >> self.count) as u32;
            // A byte FF would be a marker, it needs a zero after it. Rare, so look for one in all four at once.
            if word & 0x8080_8080 & !word.wrapping_add(0x0101_0101) == 0 {
                self.out.extend_from_slice(&word.to_be_bytes());
            } else {
                word.to_be_bytes().into_iter().for_each(|b| self.byte(b));
            }
        }
    }

    fn byte(&mut self, b: u8) {
        self.out.push(b);
        if b == 0xFF {
            self.out.push(0);
        }
    }

    /// Codes a number other than zero after `run` zeros.
    #[inline(always)]
    fn number(&mut self, codes: &Codes, run: u32, v: i32) {
        let size = 32 - v.unsigned_abs().leading_zeros();
        let low = (v + (v >> 31)) as u32 & ((1 << size) - 1);
        self.put(codes[(run << 4 | size) as usize & 0xFF], low, size);
    }

    /// A block of one colour: only its mean.
    #[inline(always)]
    fn flat(&mut self, value: f32, factors: &Block, [dc, ac]: &[Codes; 2], last: &mut i32) {
        let mean = round(value * 64.0 * factors[0][0]) as i32;
        self.number(dc, 0, mean - *last);
        *last = mean;
        self.put(ac[0], 0, 0);
    }

    #[inline(always)]
    fn block(&mut self, mut b: Block, factors: &Block, [dc, ac]: &[Codes; 2], last: &mut i32) {
        transform(&mut b);
        let mut q = [0i16; 64];
        for ((q, v), f) in q.iter_mut().zip(b.as_flattened()).zip(factors.as_flattened()) {
            *q = round(v * f);
        }
        let mean = q[0] as i32;
        self.number(dc, 0, mean - *last);
        *last = mean;
        // One bit per number other than zero, in the order of the file.
        let mut left = 0u64;
        for (i, z) in ZIGZAG.iter().enumerate().skip(1) {
            left |= ((q[turned(*z)] != 0) as u64) << i;
        }
        let mut at = 1;
        while left != 0 {
            let next = left.trailing_zeros();
            let mut run = next - at;
            while run > 15 {
                self.put(ac[0xF0], 0, 0);
                run -= 16;
            }
            self.number(ac, run, q[turned(ZIGZAG[next as usize])] as i32);
            at = next + 1;
            left &= left - 1;
        }
        if at < 64 {
            self.put(ac[0], 0, 0);
        }
    }

    fn finish(mut self) {
        // Fill the last byte with ones.
        let fill = self.count.next_multiple_of(8) - self.count;
        self.waiting = self.waiting << fill | ((1 << fill) - 1);
        self.count += fill;
        while self.count > 0 {
            self.count -= 8;
            self.byte((self.waiting >> self.count) as u8);
        }
    }
}
