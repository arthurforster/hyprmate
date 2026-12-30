//! Live pictures for the human (viewer, recorder): takes a frame when the plugin says that the
//! workspace changed, never faster than wanted. Without the plugin it looks a few times per second.

use crate::capture::{self, FrameSource, Mode};
use crate::instance::Instance;
use crate::picture::FrameRef;
use crate::plugin::{CLOSED, Client};
use crate::proto::Fields;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const POLL_WITHOUT_PLUGIN: Duration = Duration::from_millis(250);
const RETRY: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq)]
pub struct Cursor {
    /// Position as a fraction of the monitor.
    pub x: f64,
    pub y: f64,
    pub pressed: bool,
    pub color: [u8; 3],
    pub name: String,
}

#[derive(Default)]
struct State {
    /// Something is new since the last picture was taken.
    changed: bool,
    poked: bool,
    stop: bool,
    /// Logical position, as the plugin sent it.
    cursor: Option<Cursor>,
    /// Logical monitor size.
    size: (f64, f64),
}

/// Shared between the capturing thread, the plugin's reader thread and the consumer.
#[derive(Default)]
pub struct Board {
    state: Mutex<State>,
    /// Rings when a waiting [`Feed::next_frame`] has something to do.
    bell: Condvar,
}

impl Board {
    fn update(&self, f: impl FnOnce(&mut State)) {
        let mut s = self.state.lock().unwrap();
        let before = (s.changed, s.poked, s.stop);
        f(&mut s);
        if before != (s.changed, s.poked, s.stop) {
            self.bell.notify_all();
        }
    }

    /// Makes a waiting [`Feed::next_frame`] return.
    pub fn poke(&self) {
        self.update(|s| s.poked = true);
    }

    pub fn stop(&self) {
        self.update(|s| s.stop = true);
    }

    pub fn stopped(&self) -> bool {
        self.state.lock().unwrap().stop
    }

    pub fn cursor(&self) -> Option<Cursor> {
        let s = self.state.lock().unwrap();
        let (w, h) = s.size;
        let c = s.cursor.as_ref().filter(|_| w > 0.0 && h > 0.0)?;
        Some(Cursor { x: c.x / w, y: c.y / h, ..c.clone() })
    }

    /// Waits at most `time`, or as long as it takes.
    fn wait(&self, time: Option<Duration>, until: impl Fn(&State) -> bool) {
        let guard = self.state.lock().unwrap();
        let more = |s: &mut State| !until(s) && !s.stop;
        match time {
            Some(t) => drop(self.bell.wait_timeout_while(guard, t, more)),
            None => drop(self.bell.wait_while(guard, more)),
        }
    }

    fn on_event(&self, event: &str, f: &Fields) {
        self.update(|s| match event {
            "dirty" | "window" => s.changed = true,
            "geometry" => {
                s.changed = true;
                if let (Some(w), Some(h)) = (f.num("w"), f.num("h")) {
                    s.size = (w, h);
                }
            }
            "cursor" => {
                let old = s.cursor.take();
                let color = f.get("color").and_then(parse_color).or(old.as_ref().map(|c| c.color)).unwrap_or([0xff, 0x7a, 0x1a]);
                let name = f.get("name").map(str::to_string).or(old.map(|c| c.name)).unwrap_or_default();
                s.cursor = f.num("x").zip(f.num("y")).map(|(x, y)| Cursor { x, y, pressed: f.flag("pressed"), color, name });
            }
            CLOSED => {
                s.cursor = None;
                s.changed = true;
            }
            _ => {}
        });
    }
}

pub fn parse_color(s: &str) -> Option<[u8; 3]> {
    let v = u32::from_str_radix(s.trim_start_matches('#'), 16).ok().filter(|_| s.trim_start_matches('#').len() == 6)?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// Called when the cursor moved.
pub type OnCursor = Arc<dyn Fn() + Send + Sync>;

pub struct Feed {
    instance: Instance,
    selector: String,
    mode: Mode,
    interval: Duration,
    pub board: Arc<Board>,
    on_cursor: OnCursor,
    source: Option<Box<dyn FrameSource>>,
    watch: Option<Client>,
    retry_watch: Instant,
    not_before: Instant,
    frame_size: (u32, u32),
}

impl Feed {
    pub fn new(instance: Instance, selector: &str, mode: Mode, fps: f64, on_cursor: OnCursor) -> Self {
        let now = Instant::now();
        let board = Arc::new(Board::default());
        board.update(|s| s.changed = true);
        Feed {
            instance,
            selector: selector.to_string(),
            mode,
            interval: Duration::from_secs_f64(1.0 / fps.clamp(0.1, 240.0)),
            board,
            on_cursor,
            source: None,
            watch: None,
            retry_watch: now,
            not_before: now,
            frame_size: (0, 0),
        }
    }

    pub fn has_plugin(&self) -> bool {
        self.watch.as_ref().is_some_and(Client::is_open)
    }

    pub fn frame(&self) -> Option<FrameRef<'_>> {
        self.source.as_ref()?.frame()
    }

    /// Waits for the next picture. `Ok(false)` if there is none yet: poked, stopped, or nothing changed.
    pub fn next_frame(&mut self) -> Result<bool, capture::Error> {
        self.connect_watch();
        // A plugin that goes away counts as a change, so this cannot sleep for ever.
        let watching = self.has_plugin();
        self.board.wait((!watching).then_some(POLL_WITHOUT_PLUGIN), |s| s.poked || s.changed);
        {
            let mut s = self.board.state.lock().unwrap();
            if std::mem::take(&mut s.poked) || s.stop || (watching && !s.changed) {
                return Ok(false);
            }
        }
        // Changes during this pause end up in the same picture.
        let pause = self.not_before.saturating_duration_since(Instant::now());
        self.board.wait(Some(pause), |_| false);
        if self.board.stopped() {
            return Ok(false);
        }
        self.board.update(|s| s.changed = false);
        self.not_before = Instant::now() + self.interval;
        let result = self.grab();
        if let Err(e) = &result {
            // A slow or switched-off monitor needs no new session.
            if *e != capture::Error::Timeout {
                self.source = None;
            }
            self.board.update(|s| s.changed = true);
            self.not_before = Instant::now() + Duration::from_millis(500);
        }
        result.map(|_| true)
    }

    fn connect_watch(&mut self) {
        if self.has_plugin() || Instant::now() < self.retry_watch {
            return;
        }
        self.retry_watch = Instant::now() + RETRY;
        let (board, on_cursor) = (self.board.clone(), self.on_cursor.clone());
        let handler = Box::new(move |event: &str, f: &Fields| {
            board.on_event(event, f);
            if event == "cursor" || event == CLOSED {
                on_cursor();
            }
        });
        // The plugin takes fewer spellings than we do, "ai" for "special:ai" for example.
        let Ok(ws) = self.instance.workspace(&self.selector) else { return };
        let client = Client::connect(&self.instance.plugin_socket(), handler).ok();
        self.watch = client.filter(|c| c.call("watch", &[("ws", ws.address)], RETRY).is_ok());
        // Changes, also of the scale, that nobody told us about.
        self.frame_size = (0, 0);
        self.board.update(|s| s.changed = true);
    }

    fn grab(&mut self) -> Result<(), capture::Error> {
        let source = match &mut self.source {
            Some(s) => s,
            none => {
                let ws = self.instance.workspace(&self.selector).map_err(capture::Error::Gone)?;
                none.insert(capture::open(&self.instance, ws.target(), self.mode)?)
            }
        };
        source.grab(crate::agent::FRAME_TIMEOUT)?;
        let size = source.frame().map_or((0, 0), |f| (f.width, f.height));
        if size != self.frame_size {
            self.frame_size = size;
            let logical = self.logical_size(size);
            self.board.update(|s| s.size = logical);
        }
        Ok(())
    }

    /// Size of the monitor in the coordinates the plugin uses.
    fn logical_size(&self, (w, h): (u32, u32)) -> (f64, f64) {
        let scale = || -> Option<f64> {
            let monitor = self.instance.workspace(&self.selector).ok()?.monitor;
            let all = self.instance.ask_json("monitors").ok()?;
            all.as_array()?.iter().find(|m| m["name"] == monitor)?["scale"].as_f64().filter(|s| *s > 0.0)
        };
        let scale = scale().unwrap_or(1.0);
        (w as f64 / scale, h as f64 / scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_events() {
        let b = Board::default();
        b.update(|s| s.size = (200.0, 100.0));
        b.on_event("cursor", &Fields::parse("x=50 y=50 pressed=1 name=a color=ff8000"));
        assert_eq!(b.cursor(), Some(Cursor { x: 0.25, y: 0.5, pressed: true, color: [255, 128, 0], name: "a".into() }));
        b.on_event("cursor", &Fields::parse("x=100 y=0"));
        let c = b.cursor().unwrap();
        assert_eq!((c.x, c.pressed, c.color, c.name.as_str()), (0.5, false, [255, 128, 0], "a"));
        // Another scale: fewer logical pixels, the place in the picture changes.
        b.on_event("geometry", &Fields::parse("ws=2 w=160 h=80 px_w=200 px_h=100 scale=1.25"));
        assert!(b.cursor().unwrap().x == 0.625 && b.state.lock().unwrap().changed);
        b.on_event(CLOSED, &Fields::default());
        assert_eq!(b.cursor(), None);
        assert_eq!((parse_color("#00ff7f"), parse_color("12")), (Some([0, 255, 127]), None));
    }
}
