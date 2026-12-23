//! Resizing of 4-byte pixels, one output row at a time: first the source rows that belong to it are
//! mixed into one, then its columns. That needs memory for a single row, and rows are independent.
//!
//! The inner loops have fixed lengths and 16-bit numbers, so that compilers make vector code of them.

/// Pixels that [`columns`] makes at the same time.
const GROUP: usize = 16;
/// Weights that [`columns`] applies at the same time. Kernels are filled up with zeros.
const TAPS: usize = 4;

/// 1.0, nearly: 15 bits after the point must fit into an `i16`.
const ONE: i32 = 32767;

/// Which source samples make up each output sample along one axis, and how much of each.
#[derive(Default)]
pub struct Axis {
    /// (source, output) length this was made for.
    made_for: (u32, u32),
    /// Weights per output sample, a multiple of [`TAPS`].
    taps: usize,
    first: Vec<u32>,
    /// `taps` for each output sample; together they are [`ONE`].
    weights: Vec<i16>,
    /// The same in the order in which [`columns`] wants them.
    groups: Vec<Weights>,
}

/// For [`GROUP`] pixels of 4 bytes: the first weight of each, the second of each and so on.
type Weights = [[i16; GROUP * 4]; TAPS];

/// For shrinking. As wide as an output pixel on both sides, sharper than a triangle.
fn hamming(x: f64) -> f64 {
    let a = x * std::f64::consts::PI;
    if x == 0.0 { 1.0 } else { a.sin() / a * (0.54 + 0.46 * a.cos()) }
}

/// For enlarging.
fn catmull_rom(x: f64) -> f64 {
    if x < 1.0 { (1.5 * x - 2.5) * x * x + 1.0 } else { ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0 }
}

impl Axis {
    /// Prepares for scaling `from` samples to `to`. Does nothing if it already is.
    pub fn fit(&mut self, from: u32, to: u32) {
        if self.made_for == (from, to) {
            return;
        }
        let step = from as f64 / to as f64;
        // (kernel, its reach in source samples, source samples per unit of the kernel)
        let (kernel, reach, unit): (fn(f64) -> f64, _, _) = if step > 1.0 { (hamming, step, step) } else { (catmull_rom, 2.0, 1.0) };
        let range = |i: u32| {
            let centre = (i as f64 + 0.5) * step;
            (centre, (centre - reach + 0.5).max(0.0) as u32, ((centre + reach + 0.5) as u32).min(from))
        };
        self.taps = (0..to).map(|i| range(i).2 - range(i).1).max().unwrap_or(1).next_multiple_of(TAPS as u32) as usize;
        self.first.clear();
        self.weights.clear();
        let mut exact = Vec::with_capacity(self.taps);
        for i in 0..to {
            let (centre, first, end) = range(i);
            exact.clear();
            exact.extend((first..end).map(|s| kernel(((s as f64 + 0.5 - centre) / unit).abs())));
            let sum: f64 = exact.iter().sum();
            let at = self.weights.len();
            let rounded = exact.iter().map(|w| (w / sum * ONE as f64).round() as i32);
            let (heaviest, max) = rounded.clone().enumerate().max_by_key(|(_, w)| *w).expect("at least one");
            // What is missing through rounding goes to the heaviest one. Near the edge of an enlarged
            // picture that one can be above 1.0, with negative neighbours: then it counts alone.
            let error = ONE - rounded.clone().sum::<i32>();
            self.weights.extend(rounded.enumerate().map(|(i, w)| match i == heaviest {
                true => (w + error).min(ONE) as i16,
                false => {
                    if max + error > ONE {
                        0
                    } else {
                        w as i16
                    }
                }
            }));
            self.weights.resize(at + self.taps, 0);
            self.first.push(first);
        }
        let last = self.first.last().copied().unwrap_or(0);
        self.first.resize(self.first.len().next_multiple_of(GROUP), last);
        self.weights.resize(self.first.len() * self.taps, 0);
        self.groups.clear();
        for group in self.weights.chunks_exact(GROUP * self.taps) {
            let weight = |pass: usize, t: usize, i: usize| group[i / 4 * self.taps + pass + t];
            self.groups.extend((0..self.taps).step_by(TAPS).map(|pass| std::array::from_fn(|t| std::array::from_fn(|i| weight(pass, t, i)))));
        }
        self.made_for = (from, to);
    }

    /// Output length.
    pub fn len(&self) -> usize {
        self.made_for.1 as usize
    }

    pub fn is_same(&self) -> bool {
        self.made_for.0 == self.made_for.1
    }
}

/// Upper half of the product. Every CPU with vectors has an instruction for this.
#[inline(always)]
fn high(a: i16, b: i16) -> i16 {
    ((a as i32 * b as i32) >> 16) as i16
}

/// Makes output row `y` in `out` from the source rows that `source` returns. `mixed` is scratch space.
#[inline(always)]
pub fn row<'a>(x_axis: &Axis, y_axis: &Axis, y: usize, source: impl Fn(usize) -> &'a [u8], mixed: &mut Vec<i16>, out: &mut [u8]) {
    let first = y_axis.first[y] as usize;
    let len = source(first).len();
    // Columns may ask for pixels beyond the end, with a weight of zero.
    mixed.resize(len + x_axis.taps * 4, 0);
    let weights = &y_axis.weights[y * y_axis.taps..][..y_axis.taps];
    // Bits after the point: 7 here, 7 + 15 - 16 = 6 in the mixed row. Every product is rounded down,
    // by half a unit on average.
    let missing = y_axis.taps as i16 / 2;
    for (sum, s) in mixed.iter_mut().zip(source(first)) {
        *sum = missing + high((*s as i16) << 7, weights[0]);
    }
    for (i, w) in weights.iter().enumerate().skip(1).filter(|(_, w)| **w != 0) {
        for (sum, s) in mixed.iter_mut().zip(source(first + i)) {
            *sum += high((*s as i16) << 7, *w);
        }
    }
    columns(x_axis, mixed.as_chunks().0, out);
}

#[inline(always)]
fn columns(axis: &Axis, row: &[[i16; 4]], out: &mut [u8]) {
    // 6 + 15 - 16 = 5 bits after the point, and what the products miss as above.
    let round = 16 + axis.taps as i16 / 2;
    let groups = axis.first.as_chunks::<GROUP>().0.iter().zip(axis.groups.chunks_exact(axis.taps / TAPS));
    // Turned around like the weights: all first pixels, all second pixels and so on.
    let mut px = [[[0; 4]; GROUP]; TAPS];
    for (out, (first, weights)) in out.chunks_mut(GROUP * 4).zip(groups) {
        // Often all of it has one colour.
        let source = &row[first[0] as usize..first[GROUP - 1] as usize + axis.taps];
        if source.iter().fold(0, |diff, p| diff | (as_number(p) ^ as_number(&source[0]))) == 0 {
            out.as_chunks_mut().0.fill(source[0].map(|v| ((v + 32) >> 6).clamp(0, 255) as u8));
            continue;
        }
        let mut sums = [round; GROUP * 4];
        for (pass, w) in weights.iter().enumerate() {
            for (x, first) in first.iter().enumerate() {
                let from: &[_; TAPS] = row[*first as usize + pass * TAPS..].first_chunk().expect("padded");
                (px[0][x], px[1][x], px[2][x], px[3][x]) = (from[0], from[1], from[2], from[3]);
            }
            for i in 0..GROUP * 4 {
                let part = |t: usize| high(px[t].as_flattened()[i], w[t][i]);
                sums[i] += part(0) + part(1) + part(2) + part(3);
            }
        }
        let done = sums.map(|s| (s >> 5).clamp(0, 255) as u8);
        match out.as_chunks_mut().0 {
            [all] => *all = done,
            _ => out.copy_from_slice(&done[..out.len()]),
        }
    }
}

fn as_number([a, b, c, d]: &[i16; 4]) -> u64 {
    *a as u16 as u64 | (*b as u16 as u64) << 16 | (*c as u16 as u64) << 32 | (*d as u16 as u64) << 48
}
