//! `hyprmate record`: raw frames to ffmpeg at a constant rate, with the agent's pointer.

use crate::capture::{Error, Mode};
use crate::instance::Instance;
use crate::picture::{Crop, Scaler};
use crate::pump::{Cursor, Feed};
use crate::sprite;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub struct Options {
    pub workspace: String,
    pub output: PathBuf,
    pub fps: u32,
    pub seconds: Option<f64>,
    pub mode: Mode,
}

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    INTERRUPTED.store(true, Ordering::Relaxed);
}

#[derive(Default)]
struct Latest {
    pixels: Vec<u8>,
    size: (u32, u32),
    count: u64,
    error: Option<Error>,
}

pub fn run(instance: Instance, o: Options) -> Result<(), String> {
    let found = Command::new("ffmpeg").arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status();
    if !found.is_ok_and(|s| s.success()) {
        return Err("ffmpeg is not installed: sudo pacman -S ffmpeg".into());
    }
    // SAFETY: the handler only stores to an atomic.
    unsafe {
        libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
    }
    let latest = Arc::new((Mutex::new(Latest::default()), Condvar::new()));
    let mut feed = Feed::new(instance, &o.workspace, o.mode, o.fps as f64, Arc::new(|| {}));
    let board = feed.board.clone();
    let slot = latest.clone();
    let grabber = std::thread::spawn(move || {
        let mut scaler = Scaler::new();
        let mut pixels = Vec::new();
        while !feed.board.stopped() {
            let result = feed.next_frame();
            if let (Ok(true), Some(f)) = (&result, feed.frame()) {
                // Keep the size of the first frame, the video cannot change it.
                let size = Some(slot.0.lock().unwrap().size).filter(|s| s.0 > 0).unwrap_or((f.width & !1, f.height & !1));
                pixels.resize(size.0 as usize * size.1 as usize * 4, 0);
                scaler.scale(&f, Crop::full(&f), size.0, size.1, &mut pixels);
                let mut s = slot.0.lock().unwrap();
                (s.size, s.error) = (size, None);
                s.count += 1;
                std::mem::swap(&mut s.pixels, &mut pixels);
                slot.1.notify_all();
            } else if let Err(e) = result {
                slot.0.lock().unwrap().error = Some(e);
                slot.1.notify_all();
            }
        }
    });

    let (width, height) = {
        let s = latest.1.wait_while(latest.0.lock().unwrap(), |s| s.count == 0 && s.error.is_none()).unwrap();
        match &s.error {
            Some(e) => return Err(e.to_string()),
            None => s.size,
        }
    };
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-hide_banner", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "bgr0"]);
    ffmpeg.args(["-s", &format!("{width}x{height}"), "-framerate", &o.fps.to_string(), "-i", "pipe:0"]);
    ffmpeg.args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-pix_fmt", "yuv420p", "-movflags", "+faststart"]);
    // A name such as "-x.mp4" must not become an option.
    ffmpeg.arg(if o.output.is_absolute() { o.output.clone() } else { PathBuf::from(".").join(&o.output) });
    // Its own process group: Ctrl+C is for us, ffmpeg ends when its input ends.
    let mut child = ffmpeg.stdin(Stdio::piped()).process_group(0).spawn().map_err(|e| format!("cannot start ffmpeg: {e}"))?;
    let mut pipe = child.stdin.take().expect("piped");
    eprintln!("recording workspace {} ({width}x{height}, {} fps) to {} - Ctrl+C ends it", o.workspace, o.fps, o.output.display());

    let start = Instant::now();
    let (mut written, mut drawn): (u64, (u64, Option<Cursor>)) = (0, (0, None));
    let mut picture = Vec::new();
    let mut broken = false;
    let (mut reported, mut gone) = (None, None);
    while !INTERRUPTED.load(Ordering::Relaxed) && o.seconds.is_none_or(|s| (written as f64) < s * o.fps as f64) {
        let due = start + Duration::from_secs_f64(written as f64 / o.fps as f64);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        let cursor = board.cursor();
        {
            let s = latest.0.lock().unwrap();
            match &s.error {
                Some(e @ Error::Gone(_)) => {
                    gone = Some(format!("the recording ended early: {e}"));
                    break;
                }
                Some(e) if reported.as_ref() != Some(e) => {
                    eprintln!("hyprmate: no new picture: {e}");
                    reported = Some(e.clone());
                }
                _ => {}
            }
            if drawn != (s.count, cursor.clone()) {
                picture.clone_from(&s.pixels);
                drawn = (s.count, cursor);
                drop(s);
                if let Some(c) = &drawn.1 {
                    let (w, h) = (width as f64, height as f64);
                    sprite::draw(&mut picture, width as usize, height as usize, c.x * w, c.y * h, (height as f32 / 1080.0).max(1.0), c);
                }
            }
        }
        if pipe.write_all(&picture).is_err() {
            broken = true;
            break;
        }
        written += 1;
    }
    drop(pipe);
    board.stop();
    let status = child.wait().map_err(|e| format!("ffmpeg: {e}"))?;
    let _ = grabber.join();
    if broken || !status.success() {
        return Err(format!("ffmpeg failed ({status})"));
    }
    eprintln!("{}: {:.1} s, {written} frames, {} of them new pictures", o.output.display(), written as f64 / o.fps as f64, latest.0.lock().unwrap().count);
    gone.map_or(Ok(()), Err)
}
