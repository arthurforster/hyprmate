//! `hyprmate record`: raw frames to ffmpeg at a constant rate, with the agent's pointer.

use crate::capture::{Error, Mode};
use crate::instance::Instance;
use crate::picture::Scaler;
use crate::planar::Planar;
use crate::pump::{Cursor, Feed};
use crate::sprite;
use std::io::Write;
use std::os::fd::AsRawFd;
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
    /// Taken by the writer, who leaves an old one for the grabber to fill.
    picture: Planar,
    size: (u32, u32),
    count: u64,
    error: Option<Error>,
}

/// The pointer in a picture, and what was there before.
#[derive(Default)]
struct Drawn {
    cursor: Option<Cursor>,
    covered: Vec<(usize, Vec<u8>)>,
}

impl Drawn {
    fn update(&mut self, picture: &mut Planar, cursor: Option<Cursor>) {
        if self.cursor == cursor {
            return;
        }
        for (at, bytes) in self.covered.drain(..) {
            picture.data[at..][..bytes.len()].copy_from_slice(&bytes);
        }
        self.cursor = cursor;
        let Some(c) = &self.cursor else { return };
        let (w, h) = (picture.width, picture.height);
        let (x, y, size) = (c.x * w as f64, c.y * h as f64, (h as f32 / 1080.0).max(1.0));
        let (x0, y0, x1, y1) = sprite::bounds(w, h, x, y, size, c.pressed);
        let area = (x0 & !1, y0 & !1, x1.next_multiple_of(2), y1.next_multiple_of(2));
        self.covered = picture.rows(area).map(|r| (r.start, picture.data[r].to_vec())).collect();
        picture.edit(area, |px| sprite::draw(px, area.2 - area.0, area.3 - area.1, x - area.0 as f64, y - area.1 as f64, size, c));
    }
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
        let mut picture = Planar::default();
        while !feed.board.stopped() {
            let result = feed.next_frame();
            if let (Ok(true), Some(f)) = (&result, feed.frame()) {
                // Keep the size of the first frame, the video cannot change it.
                let size = Some(slot.0.lock().unwrap().size).filter(|s| s.0 > 0).unwrap_or((f.width & !1, f.height & !1));
                scaler.planar(&f, size.0, size.1, &mut picture);
                let mut s = slot.0.lock().unwrap();
                (s.size, s.error) = (size, None);
                s.count += 1;
                std::mem::swap(&mut s.picture, &mut picture);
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
    ffmpeg.args(["-hide_banner", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "yuv420p"]);
    ffmpeg.args(["-color_range", "tv", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"]);
    ffmpeg.args(["-s", &format!("{width}x{height}"), "-framerate", &o.fps.to_string(), "-i", "pipe:0"]);
    ffmpeg.args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-movflags", "+faststart"]);
    // A name such as "-x.mp4" must not become an option.
    ffmpeg.arg(if o.output.is_absolute() { o.output.clone() } else { PathBuf::from(".").join(&o.output) });
    // Its own process group: Ctrl+C is for us, ffmpeg ends when its input ends.
    let mut child = ffmpeg.stdin(Stdio::piped()).process_group(0).spawn().map_err(|e| format!("cannot start ffmpeg: {e}"))?;
    let mut pipe = child.stdin.take().expect("piped");
    // As much as is allowed without privileges: fewer turns between us and ffmpeg. It works without, too.
    // SAFETY: the descriptor is open.
    unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_SETPIPE_SZ, 1 << 20) };
    eprintln!("recording workspace {} ({width}x{height}, {} fps) to {} - Ctrl+C ends it", o.workspace, o.fps, o.output.display());

    let start = Instant::now();
    let (mut written, mut taken) = (0u64, 0u64);
    let (mut picture, mut drawn) = (Planar::default(), Drawn::default());
    let mut broken = false;
    let (mut reported, mut gone) = (None, None);
    while !INTERRUPTED.load(Ordering::Relaxed) && o.seconds.is_none_or(|s| (written as f64) < s * o.fps as f64) {
        let due = start + Duration::from_secs_f64(written as f64 / o.fps as f64);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        let cursor = board.cursor();
        {
            let mut s = latest.0.lock().unwrap();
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
            if taken != s.count {
                taken = s.count;
                std::mem::swap(&mut s.picture, &mut picture);
                drawn = Drawn::default();
            }
        }
        drawn.update(&mut picture, cursor);
        if pipe.write_all(&picture.data).is_err() {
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
