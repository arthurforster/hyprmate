//! CPU cost of the picture path: `bench picture.png...` (each also blown up to 2560x1440).
//! Run under `taskset -c 0` for the single-core figures.

use hyprpointer::picture::{Crop, EncodeOptions, FrameRef, Scaler, base64, is_blank};
use std::time::Instant;

fn time<R>(what: &str, mut f: impl FnMut() -> R) -> R {
    let mut times: Vec<f64> = (0..25).map(|_| {
        let t = Instant::now();
        std::hint::black_box(f());
        t.elapsed().as_secs_f64() * 1000.0
    }).collect();
    times.sort_by(f64::total_cmp);
    println!("  {what:<44} median {:6.2} ms  best {:6.2} ms", times[12], times[0]);
    f()
}

fn main() {
    for path in std::env::args().skip(1) {
        let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).unwrap())).read_info().unwrap();
        let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut rgb).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgb);
        let small: Vec<u8> = rgb.as_chunks::<3>().0.iter().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
        let (w, h) = (info.width, info.height);
        let mut s = Scaler::new();
        // Four copies side by side: same amount of detail per pixel as a real large desktop.
        let big: Vec<u8> = (0..h * 2).flat_map(|y| { let r = &small[((y % h) * w * 4) as usize..][..(w * 4) as usize]; [r, r].concat() }).collect();
        for (data, w, h) in [(&small, w, h), (&big, w * 2, h * 2)] {
            println!("{path} {w}x{h}, {} threads", std::thread::available_parallelism().unwrap());
            let f = FrameRef { data, width: w, height: h, opaque: false };
            let o = EncodeOptions { max_edge: 1568, quality: 80, fine: false, try_png: false };
            let e = time("full picture -> JPEG", || s.encode(&f, Crop::full(&f), &o).unwrap());
            println!("    {} {}x{} {} kB", e.mime, e.width, e.height, e.data.len() / 1024);
            let e = time("full picture -> JPEG or PNG", || s.encode(&f, Crop::full(&f), &EncodeOptions { try_png: true, ..o }).unwrap());
            println!("    {} {} kB", e.mime, e.data.len() / 1024);
            time("  base64 of it", || base64(&e.data));
            let c = Crop { x: 100, y: 100, w: 640, h: 480 };
            time("close-up 640x480", || s.encode(&f, c, &EncodeOptions { try_png: true, fine: true, ..o }).unwrap());
            let mut out = vec![0; 960 * 540 * 4];
            time("viewer: scale to 960x540", || s.scale(&f, Crop::full(&f), 960, 540, &mut out));
            time("blank check, worst case", || is_blank(&FrameRef { data: &vec![0; data.len()], ..f }));
        }
    }
}
