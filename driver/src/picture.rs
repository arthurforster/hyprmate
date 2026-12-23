//! Crop, scale and encode frames. All pixels here are 4 bytes in B, G, R, A order.
//!
//! The work is cut into bands of rows. A thread takes one band after the other and brings it through
//! all stages while it is still in the CPU cache.

use crate::jpeg::Jpeg;
use crate::planar::Planar;
use crate::scale::{self, Axis};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};

/// Shown where a workspace has no window (captures are transparent there).
pub const BACKGROUND: [u8; 3] = [0x24, 0x20, 0x20];

/// Rows per band, a multiple of the 16 rows that JPEG codes at once.
const BAND: usize = 64;
/// Below this many source pixels another thread does not pay off.
const THREAD_PIXELS: usize = 150_000;
const MAX_THREADS: usize = 4;
static CPUS: LazyLock<usize> = LazyLock::new(|| std::thread::available_parallelism().map_or(1, |n| n.get()));

/// A captured frame: tightly packed rows, premultiplied alpha.
#[derive(Clone, Copy)]
pub struct FrameRef<'a> {
    pub data: &'a [u8],
    pub width: u32,
    pub height: u32,
    /// The alpha byte holds no information.
    pub opaque: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Rect { x, y, w, h }
    }

    pub fn clip(self, to: Rect) -> Option<Rect> {
        let (x, y) = (self.x.max(to.x), self.y.max(to.y));
        let (r, b) = ((self.x + self.w).min(to.x + to.w), (self.y + self.h).min(to.y + to.h));
        (r > x && b > y).then(|| Rect::new(x, y, r - x, b - y))
    }
}

/// Pixel rectangle inside a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Crop {
    pub fn full(f: &FrameRef) -> Self {
        Crop { x: 0, y: 0, w: f.width, h: f.height }
    }
}

pub struct Encoded {
    pub data: Vec<u8>,
    pub mime: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct EncodeOptions {
    pub max_edge: u32,
    pub quality: u8,
    /// Full colour resolution, for close-ups with small coloured text.
    pub fine: bool,
}

/// Restart intervals are counted in 16 bits, so JPEG in bands ends here.
const MAX_EDGE: u32 = 30_000;

/// Largest size with the aspect ratio of `w` x `h` whose long edge is at most `max_edge`. Never enlarges.
pub fn fit(w: u32, h: u32, max_edge: u32) -> (u32, u32) {
    let long = w.max(h);
    if long <= max_edge || max_edge == 0 {
        return (w, h);
    }
    let f = max_edge as f64 / long as f64;
    (((w as f64 * f).round() as u32).max(1), ((h as f64 * f).round() as u32).max(1))
}

#[derive(Default)]
pub struct Scaler {
    x: Axis,
    y: Axis,
    workers: Vec<Worker>,
    /// One coded piece of the picture per band.
    parts: Vec<Vec<u8>>,
}

/// Buffers of one thread.
#[derive(Default)]
struct Worker {
    row: Vec<i16>,
    band: Vec<u8>,
}

impl Scaler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Scales `crop` of `frame` to `w` x `h` opaque pixels in `out`.
    pub fn scale(&mut self, frame: &FrameRef, crop: Crop, w: u32, h: u32, out: &mut [u8]) {
        let (cut, workers, _) = self.prepare(frame, crop, w, h);
        let bands = out.chunks_mut(BAND * w as usize * 4).enumerate();
        share(workers, bands, |(i, px), worker| _ = cut.band(i * BAND, &mut worker.row, px, None));
    }

    /// The whole frame as a picture for a video. On one thread: that costs the least, and there is time.
    pub fn planar(&mut self, frame: &FrameRef, w: u32, h: u32, out: &mut Planar) {
        out.resize(w as usize, h as usize);
        let (cut, workers, _) = self.prepare(frame, Crop::full(frame), w, h);
        let Worker { row, band } = &mut workers[0];
        for top in (0..h as usize).step_by(BAND) {
            band.resize(BAND.min(h as usize - top) * w as usize * 4, 0);
            cut.band(top, row, band, None);
            out.put(top, band);
        }
    }

    /// JPEG, or PNG when the picture is so flat that PNG is smaller.
    pub fn encode(&mut self, frame: &FrameRef, crop: Crop, o: &EncodeOptions) -> Result<Encoded, String> {
        let (w, h) = fit(crop.w, crop.h, o.max_edge);
        let (jpeg, changes) = self.jpeg(frame, crop, o)?;
        // Flat pictures with sharp edges: lossless is smaller. The estimate is good to about 20 %.
        if changes * 3 + w as usize * h as usize / 100 < jpeg.len() {
            let mut px = vec![0; w as usize * 4 * h as usize];
            self.scale(frame, crop, w, h, &mut px);
            let data = png(&px, w, h, png::Compression::Fast)?;
            if data.len() < jpeg.len() {
                return Ok(Encoded { data, mime: "image/png" });
            }
        }
        Ok(Encoded { data: jpeg, mime: "image/jpeg" })
    }

    /// The file, and how many pixels differ from their left neighbour.
    fn jpeg(&mut self, frame: &FrameRef, crop: Crop, o: &EncodeOptions) -> Result<(Vec<u8>, usize), String> {
        let (w, h) = fit(crop.w, crop.h, o.max_edge);
        if w == 0 || h == 0 || w > MAX_EDGE || h > MAX_EDGE {
            return Err(format!("cannot encode a picture of {w}x{h}"));
        }
        let jpeg = Jpeg::new(o.quality, o.fine);
        let (cut, workers, parts) = self.prepare(frame, crop, w, h);
        let row = w as usize * 4;
        let changes = AtomicUsize::new(0);
        share(workers, parts.iter_mut().enumerate(), |(i, part), Worker { row: scratch, band }| {
            band.resize(BAND.min(h as usize - i * BAND) * row, 0);
            part.clear();
            changes.fetch_add(cut.band(i * BAND, scratch, band, Some((&jpeg, part))), Ordering::Relaxed);
        });

        let mut data = jpeg.header(w as u16, h as u16, BAND as u32);
        data.reserve_exact(parts.iter().map(|p| p.len() + 2).sum());
        for (i, part) in parts.iter().enumerate() {
            data.extend_from_slice(part);
            // The bands are divided by restart markers, numbered 0 to 7; the last one ends the file.
            data.extend_from_slice(&[0xFF, if i + 1 == parts.len() { 0xD9 } else { 0xD0 + (i % 8) as u8 }]);
        }
        Ok((data, changes.into_inner()))
    }

    fn prepare<'a>(&'a mut self, frame: &FrameRef<'a>, crop: Crop, w: u32, h: u32) -> (Cut<'a>, &'a mut [Worker], &'a mut [Vec<u8>]) {
        self.x.fit(crop.w, w);
        self.y.fit(crop.h, h);
        let threads = (crop.w as usize * crop.h as usize / THREAD_PIXELS).clamp(1, MAX_THREADS.min(*CPUS));
        self.workers.resize_with(self.workers.len().max(threads), Worker::default);
        self.parts.resize_with((h as usize).div_ceil(BAND), Vec::new);
        (Cut { frame: *frame, crop, x: &self.x, y: &self.y }, &mut self.workers[..threads], &mut self.parts)
    }
}

/// Runs `work` for all jobs on as many threads as there are workers, the calling one included.
fn share<T>(workers: &mut [Worker], jobs: impl Iterator<Item = T> + Send, work: impl Fn(T, &mut Worker) + Sync) {
    let jobs = Mutex::new(jobs);
    let run = |worker: &mut Worker| {
        let next = || jobs.lock().unwrap().next();
        while let Some(job) = next() {
            work(job, worker);
        }
    };
    let (mine, others) = workers.split_first_mut().expect("at least one");
    std::thread::scope(|scope| {
        for w in others {
            scope.spawn(|| run(w));
        }
        run(mine);
    });
}

/// A part of a frame on its way to another size.
struct Cut<'a> {
    frame: FrameRef<'a>,
    crop: Crop,
    x: &'a Axis,
    y: &'a Axis,
}

impl Cut<'_> {
    /// Fills `px` with finished rows from `top` on and appends their JPEG code if wanted. Returns how
    /// many pixels differ from their left neighbour, if there is code.
    fn band(&self, top: usize, scratch: &mut Vec<i16>, px: &mut [u8], code: Option<(&Jpeg, &mut Vec<u8>)>) -> usize {
        #[cfg(target_arch = "x86_64")]
        {
            #[target_feature(enable = "avx2")]
            fn avx2(cut: &Cut, top: usize, scratch: &mut Vec<i16>, px: &mut [u8], code: Option<(&Jpeg, &mut Vec<u8>)>) -> usize {
                cut.band_inline(top, scratch, px, code)
            }
            if is_x86_feature_detected!("avx2") {
                // SAFETY: just checked.
                return unsafe { avx2(self, top, scratch, px, code) };
            }
        }
        self.band_inline(top, scratch, px, code)
    }

    /// Compiled twice on x86-64. Everything it calls is inlined too, so that this has an effect.
    #[inline(always)]
    fn band_inline(&self, top: usize, scratch: &mut Vec<i16>, px: &mut [u8], code: Option<(&Jpeg, &mut Vec<u8>)>) -> usize {
        let (stride, left, len) = (self.frame.width as usize * 4, self.crop.x as usize * 4, self.crop.w as usize * 4);
        let source = |y: usize| &self.frame.data[(self.crop.y as usize + y) * stride + left..][..len];
        let mut changes = 0;
        for (i, out) in px.chunks_exact_mut(self.x.len() * 4).enumerate() {
            if self.x.is_same() && self.y.is_same() {
                out.copy_from_slice(source(top + i));
            } else {
                scale::row(self.x, self.y, top + i, source, scratch, out);
            }
            flatten(out, self.frame.opaque);
            if code.is_some() {
                changes += count_changes(out.as_chunks().0);
            }
        }
        if let Some((jpeg, out)) = code {
            jpeg.band(px, self.x.len(), out);
        }
        changes
    }
}

/// Puts premultiplied pixels on [`BACKGROUND`].
#[inline(always)]
fn flatten(px: &mut [u8], opaque: bool) {
    if opaque {
        px.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
        return;
    }
    // In small steps: most rows have gaps between windows somewhere, few pixels are in them.
    for px in px.chunks_mut(64) {
        let px = px.as_chunks_mut::<4>().0;
        if px.iter().fold(255, |a, p| a & p[3]) == 255 {
            continue;
        }
        for p in px {
            let rest = 255 - p[3] as u16;
            for (c, bg) in p.iter_mut().zip([BACKGROUND[0], BACKGROUND[1], BACKGROUND[2], 255]) {
                // the rounded quotient by 255
                let part = bg as u16 * rest + 128;
                *c = c.saturating_add(((part + (part >> 8)) >> 8) as u8);
            }
        }
    }
}

#[inline(always)]
fn count_changes(row: &[[u8; 4]]) -> usize {
    row.iter().zip(&row[1..]).map(|(a, b)| (u32::from_ne_bytes(*a) != u32::from_ne_bytes(*b)) as u32).sum::<u32>() as usize
}

/// Lossless RGB PNG of opaque B, G, R, A pixels.
pub fn png(px: &[u8], w: u32, h: u32, compression: png::Compression) -> Result<Vec<u8>, String> {
    let mut rgb = vec![0u8; w as usize * h as usize * 3];
    for (o, p) in rgb.as_chunks_mut::<3>().0.iter_mut().zip(px.as_chunks::<4>().0) {
        *o = [p[2], p[1], p[0]];
    }
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(compression);
    let done = e.write_header().and_then(|mut w| w.write_image_data(&rgb));
    done.map_err(|e| format!("PNG: {e}"))?;
    Ok(out)
}

/// The whole frame as PNG.
pub fn frame_png(frame: &FrameRef) -> Result<Vec<u8>, String> {
    let mut px = vec![0; frame.width as usize * frame.height as usize * 4];
    Scaler::new().scale(frame, Crop::full(frame), frame.width, frame.height, &mut px);
    png(&px, frame.width, frame.height, png::Compression::Balanced)
}

/// True if nothing at all is drawn: empty workspace, or the session is locked.
pub fn is_blank(frame: &FrameRef) -> bool {
    !frame.opaque && frame.data.as_chunks::<4>().0.chunks(4096).all(|c| c.iter().fold(0, |a, p| a | p[3]) == 0)
}

/// Appends the base64 form of `data`.
pub fn base64(data: &[u8], out: &mut Vec<u8>) {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    out.reserve(data.len().div_ceil(3) * 4);
    let (chunks, rest) = data.as_chunks::<3>();
    for c in chunks {
        let n = (c[0] as usize) << 16 | (c[1] as usize) << 8 | c[2] as usize;
        out.extend_from_slice(&[T[n >> 18], T[n >> 12 & 63], T[n >> 6 & 63], T[n & 63]]);
    }
    match *rest {
        [a] => out.extend_from_slice(&[T[a as usize >> 2], T[(a as usize & 3) << 4], b'=', b'=']),
        [a, b] => {
            let n = (a as usize) << 8 | b as usize;
            out.extend_from_slice(&[T[n >> 10], T[n >> 4 & 63], T[(n & 15) << 2], b'=']);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const O: EncodeOptions = EncodeOptions { max_edge: 1568, quality: 90, fine: false };

    fn gradient(w: u32, h: u32) -> Vec<u8> {
        (0..w * h).flat_map(|i| [(i % w * 255 / w) as u8, (i / w * 255 / h) as u8, 90, 255]).collect()
    }

    /// Largest and mean difference to the B, G, R, A pixels `want`.
    fn compare(jpeg: &[u8], size: (u32, u32), want: &[u8]) -> (u8, f64) {
        let mut decoder = jpeg_decoder::Decoder::new(jpeg);
        let got = decoder.decode().unwrap();
        let info = decoder.info().unwrap();
        assert_eq!((info.width as u32, info.height as u32, got.len()), (size.0, size.1, want.len() / 4 * 3));
        let differences = got.as_chunks::<3>().0.iter().zip(want.as_chunks::<4>().0).flat_map(|(g, w)| [g[0].abs_diff(w[2]), g[1].abs_diff(w[1]), g[2].abs_diff(w[0])]);
        let (max, sum) = differences.fold((0, 0), |(m, s), d| (d.max(m), s + d as u64));
        (max, sum as f64 / got.len() as f64)
    }

    #[test]
    fn sizes() {
        assert_eq!(fit(1280, 720, 1568), (1280, 720));
        assert_eq!(fit(2560, 1440, 1568), (1568, 882));
        assert_eq!(fit(1440, 2560, 1568), (882, 1568));
        assert_eq!(fit(10_000, 1, 100), (100, 1));
        assert_eq!(fit(5000, 5000, 0), (5000, 5000));
        let r = Rect::new(-5.0, 5.0, 20.0, 20.0).clip(Rect::new(0.0, 0.0, 10.0, 10.0));
        assert_eq!(r, Some(Rect::new(0.0, 5.0, 10.0, 5.0)));
        assert_eq!(Rect::new(20.0, 0.0, 5.0, 5.0).clip(Rect::new(0.0, 0.0, 10.0, 10.0)), None);
    }

    #[test]
    fn a_decoder_gets_the_picture_back() {
        // Below and above the limits for several bands and threads, with incomplete last blocks.
        for (w, h) in [(1u32, 1u32), (7, 3), (16, 16), (17, 65), (300, 1100), (1277, 713)] {
            let data = gradient(w, h);
            let f = FrameRef { data: &data, width: w, height: h, opaque: false };
            for fine in [false, true] {
                let (jpeg, _) = Scaler::new().jpeg(&f, Crop::full(&f), &EncodeOptions { quality: 95, fine, ..O }).unwrap();
                let (max, mean) = compare(&jpeg, (w, h), &data);
                // Tiny pictures have a step from pixel to pixel, which half the colour resolution loses.
                let limit = if fine || w.min(h) > 100 { 6 } else { 255 };
                assert!(max <= limit && (mean < 1.5 || limit == 255), "{w}x{h} fine {fine}: {max} {mean}");
            }
        }
    }

    #[test]
    fn scaling_keeps_colours_and_places() {
        let (w, h) = (1000, 700);
        let data = gradient(w, h);
        let f = FrameRef { data: &data, width: w, height: h, opaque: true };
        let crop = Crop { x: 100, y: 50, w: 801, h: 603 };
        for (ow, oh) in [(400u32, 301u32), (801, 603), (1600, 1200), (37, 11), (1, 1)] {
            let mut out = vec![0; (ow * oh * 4) as usize];
            Scaler::new().scale(&f, crop, ow, oh, &mut out);
            // Hundreds of tiny shares per pixel add up their rounding.
            let limit = if ow * 20 < crop.w { 4.0 } else { 2.0 };
            for (i, p) in out.as_chunks::<4>().0.iter().enumerate() {
                let at = |i: u32, n: u32, start: u32, len: u32, all: u32| (start as f64 + (i as f64 + 0.5) / n as f64 * len as f64) * 255.0 / all as f64;
                let want = [at(i as u32 % ow, ow, crop.x, crop.w, w), at(i as u32 / ow, oh, crop.y, crop.h, h), 90.0, 255.0];
                assert!(p.iter().zip(want).all(|(a, b)| (*a as f64 - b).abs() < limit), "{ow}x{oh} pixel {i}: {p:?} {want:?}");
            }
        }
    }

    #[test]
    fn transparency_and_blank() {
        let mut px = vec![0, 0, 0, 0, 10, 20, 30, 255, 100, 0, 0, 128];
        assert!(!is_blank(&FrameRef { data: &px, width: 3, height: 1, opaque: false }));
        assert!(is_blank(&FrameRef { data: &px[..4], width: 1, height: 1, opaque: false }));
        flatten(&mut px, false);
        assert_eq!(px, [0x24, 0x20, 0x20, 255, 10, 20, 30, 255, 118, 16, 16, 255]);
    }

    #[test]
    fn flat_pictures_become_png() {
        let data: Vec<u8> = (0..600 * 400).flat_map(|i| if i % 600 < 300 { [255, 255, 255, 255] } else { [40, 0, 0, 255] }).collect();
        let f = FrameRef { data: &data, width: 600, height: 400, opaque: false };
        let e = Scaler::new().encode(&f, Crop::full(&f), &O).unwrap();
        let info = png::Decoder::new(std::io::Cursor::new(&e.data)).read_info().unwrap().info().size();
        assert_eq!((e.mime, info), ("image/png", (600, 400)));
        let data = gradient(600, 400);
        let f = FrameRef { data: &data, ..f };
        assert_eq!(Scaler::new().encode(&f, Crop::full(&f), &O).unwrap().mime, "image/jpeg");
    }

    #[test]
    fn impossible_sizes_are_errors() {
        let data = vec![0; 40_000 * 4];
        let f = FrameRef { data: &data, width: 40_000, height: 1, opaque: false };
        assert!(Scaler::new().encode(&f, Crop::full(&f), &EncodeOptions { max_edge: 0, ..O }).is_err());
        assert!(Scaler::new().encode(&f, Crop { x: 0, y: 0, w: 0, h: 1 }, &O).is_err());
        assert!(Scaler::new().encode(&f, Crop::full(&f), &O).is_ok());
    }

    #[test]
    fn base64_padding() {
        for (i, o) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg==")] {
            let mut out = b"x".to_vec();
            base64(i.as_bytes(), &mut out);
            assert_eq!(out[1..], *o.as_bytes());
        }
    }

    /// Hard edges at random places are the worst for overflows, which tests notice.
    #[test]
    fn any_size_works() {
        let mut random = crate::random(4);
        let mut scaler = Scaler::new();
        for round in 0..400 {
            let (w, h) = (1 + random(90) as u32, 1 + random(90) as u32);
            let data: Vec<u8> = (0..w * h).flat_map(|_| if random(2) == 0 { [0, 0, 0, 0] } else { [255; 4] }).collect();
            let f = FrameRef { data: &data, width: w, height: h, opaque: round % 2 == 0 };
            let (x, y) = (random(w as u64) as u32, random(h as u64) as u32);
            let crop = Crop { x, y, w: 1 + random((w - x) as u64) as u32, h: 1 + random((h - y) as u64) as u32 };
            let options = EncodeOptions { max_edge: random(100) as u32, quality: random(101) as u8, fine: round % 3 == 0 };
            let size = fit(crop.w, crop.h, options.max_edge);
            compare(&scaler.jpeg(&f, crop, &options).unwrap().0, size, &vec![0; (size.0 * size.1 * 4) as usize]);
            scaler.encode(&f, crop, &options).unwrap();
            let (ow, oh) = (1 + random(200) as u32, 1 + random(200) as u32);
            let mut out = vec![0; (ow * oh * 4) as usize];
            scaler.scale(&f, crop, ow, oh, &mut out);
            assert!(out.as_chunks::<4>().0.iter().all(|p| p[3] >= 254), "{w}x{h} {crop:?} {ow}x{oh}");
        }
    }
}
