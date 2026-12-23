//! Crop, scale and encode frames. All pixels here are 4 bytes in B, G, R, A order.
//!
//! The work is cut into horizontal strips, one thread each, and every strip runs through all
//! stages while it is still in the CPU cache. JPEG strips are joined with restart markers.

use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer, images::Image, images::ImageRef};
use jpeg_encoder::{ColorType, Encoder as Jpeg, SamplingFactor};

/// Shown where a workspace has no window (captures are transparent there).
pub const BACKGROUND: [u8; 3] = [0x24, 0x20, 0x20];

/// Below this many source pixels per strip another thread does not pay off.
const STRIP_PIXELS: usize = 150_000;
const MAX_THREADS: usize = 4;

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
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct EncodeOptions {
    pub max_edge: u32,
    pub quality: u8,
    /// Full colour resolution, for close-ups with small coloured text.
    pub fine: bool,
    /// Try PNG when the picture is so flat that PNG is probably smaller.
    pub try_png: bool,
}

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
    workers: Vec<Resizer>,
    pixels: Vec<u8>,
}

impl Scaler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Scales `crop` of `frame` to `w` x `h` opaque pixels in `out`.
    pub fn scale(&mut self, frame: &FrameRef, crop: Crop, w: u32, h: u32, out: &mut [u8]) {
        let strips = split(crop.w as usize * crop.h as usize, h, 1);
        self.workers.resize_with(self.workers.len().max(strips.len()), Resizer::new);
        run_strips(&strips, w, out, &mut self.workers, |&(y0, y1), px, worker| scale_strip(worker, frame, crop, (w, h), (y0, y1), px));
    }

    pub fn encode(&mut self, frame: &FrameRef, crop: Crop, o: &EncodeOptions) -> Result<Encoded, String> {
        let (w, h) = fit(crop.w, crop.h, o.max_edge);
        if w == 0 || h == 0 || w > 65_535 || h > 65_535 {
            return Err(format!("cannot encode a picture of {w}x{h}"));
        }
        let strips = split(crop.w as usize * crop.h as usize, h, 16);
        self.workers.resize_with(self.workers.len().max(strips.len()), Resizer::new);
        let mut pixels = std::mem::take(&mut self.pixels);
        pixels.resize(w as usize * h as usize * 4, 0);
        let strip_h = strips[0].1;
        let parts = run_strips(&strips, w, &mut pixels, &mut self.workers, |&(y0, y1), px, worker| {
            scale_strip(worker, frame, crop, (w, h), (y0, y1), px);
            let flat = if o.try_png { flat_pixels(px, w as usize) } else { 0 };
            (jpeg_strip(px, w, y1 - y0, strip_h, strips.len() > 1, o), flat)
        });
        let flat: usize = parts.iter().map(|p| p.1).sum();
        let mut result = join_jpeg(parts.into_iter().map(|p| p.0).collect::<Result<_, _>>()?, h).map(|data| (data, "image/jpeg"));
        // Text on a flat background: PNG is lossless there, and small.
        if o.try_png && flat * 100 >= w as usize * h as usize * 96 {
            let png = png(&pixels, w, h, png::Compression::Fast)?;
            if result.as_ref().map_or(true, |(j, _)| png.len() < j.len()) {
                result = Ok((png, "image/png"));
            }
        }
        self.pixels = pixels;
        result.map(|(data, mime)| Encoded { data, mime, width: w, height: h })
    }
}

/// Cuts `h` output rows into strips whose heights are multiples of `step` (except the last).
fn split(source_pixels: usize, h: u32, step: u32) -> Vec<(u32, u32)> {
    let cpus = std::thread::available_parallelism().map_or(1, |n| n.get()).min(MAX_THREADS);
    let n = (source_pixels / STRIP_PIXELS).clamp(1, cpus) as u32;
    let each = h.div_ceil(n).div_ceil(step).max(1) * step;
    (0..h.max(1)).step_by(each as usize).map(|y| (y, (y + each).min(h.max(1)))).collect()
}

fn run_strips<R: Send>(strips: &[(u32, u32)], w: u32, mut out: &mut [u8], workers: &mut [Resizer], f: impl Fn(&(u32, u32), &mut [u8], &mut Resizer) -> R + Sync) -> Vec<R> {
    let f = &f;
    std::thread::scope(|scope| {
        let mut jobs = Vec::new();
        let mut last = None;
        for (i, (strip, worker)) in strips.iter().zip(workers).enumerate() {
            let (mine, rest) = std::mem::take(&mut out).split_at_mut((strip.1 - strip.0) as usize * w as usize * 4);
            out = rest;
            // The calling thread takes the last strip itself.
            if i + 1 == strips.len() {
                last = Some(f(strip, mine, worker));
            } else {
                jobs.push(scope.spawn(move || f(strip, mine, worker)));
            }
        }
        jobs.into_iter().map(|j| j.join().expect("picture worker")).chain(last).collect()
    })
}

fn scale_strip(worker: &mut Resizer, frame: &FrameRef, crop: Crop, (w, h): (u32, u32), (y0, y1): (u32, u32), px: &mut [u8]) {
    let stride = frame.width as usize * 4;
    if (crop.w, crop.h) == (w, h) {
        for (i, row) in px.chunks_exact_mut(w as usize * 4).enumerate() {
            let at = (crop.y + y0) as usize * stride + i * stride + crop.x as usize * 4;
            row.copy_from_slice(&frame.data[at..at + w as usize * 4]);
        }
    } else {
        let per_row = crop.h as f64 / h as f64;
        let alg = ResizeAlg::Convolution(if crop.w > w { FilterType::Hamming } else { FilterType::CatmullRom });
        let options = ResizeOptions::new()
            .resize_alg(alg)
            .use_alpha(false) // premultiplied already
            .crop(crop.x as f64, crop.y as f64 + y0 as f64 * per_row, crop.w as f64, (y1 - y0) as f64 * per_row);
        let src = ImageRef::new(frame.width, frame.height, frame.data, PixelType::U8x4).expect("frame size");
        let mut dst = Image::from_slice_u8(w, y1 - y0, px, PixelType::U8x4).expect("strip size");
        worker.resize(&src, &mut dst, &options).expect("resize");
    }
    flatten(px, frame.opaque);
}

/// Puts premultiplied pixels on [`BACKGROUND`].
fn flatten(px: &mut [u8], opaque: bool) {
    if opaque {
        px.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
        return;
    }
    let bg = [BACKGROUND[0] as u32, BACKGROUND[1] as u32, BACKGROUND[2] as u32, 255];
    for p in px.as_chunks_mut::<4>().0 {
        let rest = 255 - p[3] as u32;
        for c in 0..4 {
            p[c] = (p[c] as u32 + (bg[c] * rest * 257 + 32768) / 65536).min(255) as u8;
        }
    }
}

/// How many pixels equal their left neighbour.
fn flat_pixels(px: &[u8], w: usize) -> usize {
    let px = px.as_chunks::<4>().0;
    px.chunks_exact(w)
        .map(|row| row.iter().zip(&row[1..]).map(|(a, b)| (u32::from_ne_bytes(*a) == u32::from_ne_bytes(*b)) as u32).sum::<u32>() as usize)
        .sum()
}

fn jpeg_strip(px: &[u8], w: u32, h: u32, strip_h: u32, joined: bool, o: &EncodeOptions) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(px.len() / 24 + 1024);
    let mut jpeg = Jpeg::new(&mut out, o.quality.clamp(1, 100));
    let (factor, mcu) = if o.fine { (SamplingFactor::F_1_1, 8) } else { (SamplingFactor::F_2_2, 16) };
    jpeg.set_sampling_factor(factor);
    if joined {
        let mcus = w.div_ceil(mcu) * strip_h.div_ceil(mcu);
        jpeg.set_restart_interval(u16::try_from(mcus).map_err(|_| "picture too large")?);
    }
    jpeg.encode(px, w as u16, h as u16, ColorType::Bgra).map_err(|e| format!("JPEG: {e}"))?;
    Ok(out)
}

/// Joins separately encoded strips into one image: every strip is one restart interval.
fn join_jpeg(parts: Vec<Vec<u8>>, h: u32) -> Result<Vec<u8>, String> {
    let broken = || "JPEG strips do not fit together".to_string();
    let mut parts = parts.into_iter();
    let mut out = parts.next().ok_or_else(broken)?;
    if parts.len() == 0 {
        return Ok(out);
    }
    let (sof, _) = jpeg_segments(&out).ok_or_else(broken)?;
    out[sof + 5..sof + 7].copy_from_slice(&(h as u16).to_be_bytes());
    for (i, part) in parts.enumerate() {
        let (_, scan) = jpeg_segments(&part).ok_or_else(broken)?;
        let end = out.len() - 2; // over the end-of-image marker
        out[end..].copy_from_slice(&[0xFF, 0xD0 + (i % 8) as u8]);
        out.extend_from_slice(&part[scan..]);
    }
    Ok(out)
}

/// Offsets of the frame header marker and of the first byte of scan data.
fn jpeg_segments(data: &[u8]) -> Option<(usize, usize)> {
    let (mut at, mut sof) = (2, None);
    loop {
        let len = u16::from_be_bytes([*data.get(at + 2)?, *data.get(at + 3)?]) as usize;
        match data[at + 1] {
            0xC0 => sof = Some(at),
            0xDA => return Some((sof?, at + 2 + len)),
            _ => {}
        }
        at += 2 + len;
    }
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

pub fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(data.len().div_ceil(3) * 4);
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
    String::from_utf8(out).expect("ascii")
}

#[cfg(test)]
mod tests {
    use super::*;

    const O: EncodeOptions = EncodeOptions { max_edge: 1568, quality: 90, fine: false, try_png: false };

    fn gradient(w: u32, h: u32) -> Vec<u8> {
        (0..w * h).flat_map(|i| [(i % w * 255 / w) as u8, (i / w * 255 / h) as u8, 90, 255]).collect()
    }

    #[test]
    fn sizes() {
        assert_eq!(fit(1280, 720, 1568), (1280, 720));
        assert_eq!(fit(2560, 1440, 1568), (1568, 882));
        assert_eq!(fit(1440, 2560, 1568), (882, 1568));
        assert_eq!(fit(10_000, 1, 100), (100, 1));
        let s = split(10_000_000, 882, 16);
        assert!(s.iter().all(|(a, b)| a % 16 == 0 && b > a) && s.last().unwrap().1 == 882);
        assert_eq!(split(100, 1, 16), [(0, 1)]);
        let r = Rect::new(-5.0, 5.0, 20.0, 20.0).clip(Rect::new(0.0, 0.0, 10.0, 10.0));
        assert_eq!(r, Some(Rect::new(0.0, 5.0, 10.0, 5.0)));
        assert_eq!(Rect::new(20.0, 0.0, 5.0, 5.0).clip(Rect::new(0.0, 0.0, 10.0, 10.0)), None);
    }

    #[test]
    fn strips_give_the_same_picture_as_one_piece() {
        let (w, h) = (1000, 700);
        let data = gradient(w, h);
        let f = FrameRef { data: &data, width: w, height: h, opaque: false };
        let crop = Crop { x: 100, y: 50, w: 801, h: 603 };
        let mut whole = vec![0; 400 * 301 * 4];
        scale_strip(&mut Resizer::new(), &f, crop, (400, 301), (0, 301), &mut whole);
        let mut strips = vec![0; whole.len()];
        Scaler::new().scale(&f, crop, 400, 301, &mut strips);
        let worst = whole.iter().zip(&strips).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(worst <= 2, "{worst}");
    }

    #[test]
    fn joined_jpeg_is_well_formed() {
        for (w, h) in [(1280u32, 720u32), (1277, 713), (300, 2100)] {
            let data = gradient(w, h);
            let px = &data[..];
            let strip = 256;
            let parts: Vec<_> = (0..h)
                .step_by(strip as usize)
                .map(|y| {
                    let end = (y + strip).min(h);
                    jpeg_strip(&px[(y * w * 4) as usize..(end * w * 4) as usize], w, end - y, strip, true, &O).unwrap()
                })
                .collect();
            let n = parts.len();
            let jpg = join_jpeg(parts, h).unwrap();
            let (sof, scan) = jpeg_segments(&jpg).unwrap();
            assert_eq!(jpg[sof + 5..sof + 9], [(h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8]);
            let restarts = jpg[scan..].windows(2).filter(|p| p[0] == 0xFF && (0xD0..0xD8).contains(&p[1])).count();
            assert_eq!(restarts, n - 1);
            assert!(jpg.ends_with(&[0xFF, 0xD9]));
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
        let mut s = Scaler::new();
        let e = s.encode(&f, Crop::full(&f), &EncodeOptions { try_png: true, ..O }).unwrap();
        assert_eq!((e.mime, e.width, e.height), ("image/png", 600, 400));
        assert_eq!(s.encode(&f, Crop::full(&f), &O).unwrap().mime, "image/jpeg");
    }

    #[test]
    fn base64_padding() {
        for (i, o) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg==")] {
            assert_eq!(base64(i.as_bytes()), o);
        }
    }
}
