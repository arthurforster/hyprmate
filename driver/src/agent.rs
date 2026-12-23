//! One agent: its plugin connection, its workspace, its pictures and the coordinates that go with them.

use crate::capture::{self, FrameSource, Mode, Target};
use crate::instance::Instance;
use crate::picture::{self, Crop, EncodeOptions, Encoded, Rect, Scaler};
use crate::plugin::{self, CLOSED, Client, Reply};
use crate::proto::{Fields, coord};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const QUICK: Duration = Duration::from_secs(10);
pub const FRAME_TIMEOUT: Duration = Duration::from_secs(6);
/// After so many changes that nobody looks at (about a second of video), we stop listening for more.
const UNSEEN_CHANGES: u32 = 100;
/// How many pictures an agent can still refer to.
const REMEMBERED_VIEWS: usize = 24;

#[derive(Clone, Debug)]
pub struct Config {
    pub max_edge: u32,
    pub quality: u8,
    pub mode: Mode,
}

impl Default for Config {
    fn default() -> Self {
        Config { max_edge: 1568, quality: 80, mode: Mode::Windows }
    }
}

/// What the plugin told us unasked, plus the request to stop waiting.
#[derive(Clone, Default, Debug)]
pub struct Signal {
    /// Counts changes of the workspace content.
    pub dirty: u64,
    /// The same since the last [`Agent::listen`].
    unseen: u32,
    /// Told the plugin not to report changes.
    deaf: bool,
    /// Counts windows that opened.
    pub opened: u64,
    /// The human is using this workspace right now.
    pub user: bool,
    pub stopped: bool,
    pub cancelled: bool,
    geometry: Option<Fields>,
}

/// The parts of an agent that other threads may touch while a call runs.
#[derive(Default)]
pub struct Shared {
    signal: Mutex<Signal>,
    changed: Condvar,
    client: Mutex<Option<Arc<Client>>>,
}

impl Shared {
    pub fn update(&self, f: impl FnOnce(&mut Signal)) {
        f(&mut self.signal.lock().unwrap());
        self.changed.notify_all();
    }

    pub fn now(&self) -> Signal {
        self.signal.lock().unwrap().clone()
    }

    /// Waits until `until` holds, a cancel arrives, or the time is up.
    pub fn wait(&self, time: Duration, until: impl Fn(&Signal) -> bool) -> Signal {
        let guard = self.signal.lock().unwrap();
        self.changed.wait_timeout_while(guard, time, |s| !until(s) && !s.cancelled).unwrap().0.clone()
    }

    /// Ends the running call: wakes our own waits and cancels the plugin's queue.
    pub fn cancel(&self) {
        self.update(|s| s.cancelled = true);
        let client = self.client.lock().unwrap().clone();
        if let Some(c) = client {
            let _ = c.send("cancel", &[]);
        }
    }

    fn on_event(&self, event: &str, fields: &Fields) {
        self.update(|s| match event {
            "dirty" => {
                s.dirty += 1;
                s.unseen += 1;
                if s.unseen >= UNSEEN_CHANGES && !s.deaf {
                    s.deaf = true;
                    // Under the lock, so that it cannot overtake the opposite from `Agent::listen`.
                    if let Some(c) = &*self.client.lock().unwrap() {
                        let _ = c.send("subscribe", &[("events", "window".to_string())]);
                    }
                }
            }
            "window" => {
                s.dirty += 1;
                s.opened += (fields.str("what") == "open") as u64;
            }
            "user" => s.user = fields.flag("active"),
            "stopped" => s.stopped = true,
            "resumed" => s.stopped = false,
            "geometry" => {
                s.dirty += 1;
                s.geometry = Some(fields.clone());
            }
            CLOSED => (s.user, s.stopped) = (false, false),
            _ => {}
        });
    }
}

/// The claimed workspace. Sizes in logical pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Claim {
    pub ws: String,
    pub label: String,
    pub monitor: String,
    pub w: f64,
    pub h: f64,
    pub scale: f64,
    pub visible: bool,
}

impl Claim {
    fn parse(f: &Fields) -> Result<Self, String> {
        let num = |k: &str| f.num(k).filter(|v| *v > 0.0).ok_or_else(|| format!("the plugin's answer lacks '{k}'"));
        let ws = f.str("ws").to_string();
        Ok(Claim {
            label: f.get("label").map_or_else(|| ws.clone(), str::to_string),
            ws,
            monitor: f.str("monitor").to_string(),
            w: num("w")?,
            h: num("h")?,
            scale: f.num("scale").unwrap_or(1.0),
            visible: f.flag("visible"),
        })
    }

    pub fn target(&self) -> Target {
        Target { name: self.label.clone(), number: self.ws.parse().ok() }
    }

    fn area(&self) -> Rect {
        Rect::new(0.0, 0.0, self.w, self.h)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    /// Short name for the agent, stable as long as the window lives.
    pub id: String,
    pub addr: String,
    pub class: String,
    pub title: String,
    pub area: Rect,
    pub floating: bool,
    pub fullscreen: bool,
    pub focused: bool,
}

/// A picture an agent has seen: which part of the workspace it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub image: u32,
    pub width: u32,
    pub height: u32,
    /// Shown area in logical coordinates.
    pub area: Rect,
}

impl View {
    /// Centre of picture pixel (x, y) in logical coordinates.
    pub fn point(&self, x: f64, y: f64) -> Result<(f64, f64), String> {
        let (w, h) = (self.width as f64, self.height as f64);
        if !(0.0..=w).contains(&x) || !(0.0..=h).contains(&y) {
            return Err(format!("{},{} is outside image {} ({}x{})", coord(x), coord(y), self.image, self.width, self.height));
        }
        let at = |v: f64, size: f64, start: f64, len: f64| start + ((v + 0.5).min(size - 0.25) / size) * len;
        Ok((at(x, w, self.area.x, self.area.w), at(y, h, self.area.y, self.area.h)))
    }

    pub fn rect(&self, r: Rect) -> Rect {
        let (fx, fy) = (self.area.w / self.width as f64, self.area.h / self.height as f64);
        Rect::new(self.area.x + r.x * fx, self.area.y + r.y * fy, r.w * fx, r.h * fy)
    }

    /// Logical rectangle in picture pixels, may lie outside of the picture.
    pub fn to_image(&self, r: Rect) -> Rect {
        let (fx, fy) = (self.width as f64 / self.area.w, self.height as f64 / self.area.h);
        Rect::new((r.x - self.area.x) * fx, (r.y - self.area.y) * fy, r.w * fx, r.h * fy)
    }
}

pub struct Shot {
    /// None if nothing at all is drawn.
    pub picture: Option<Encoded>,
    pub view: View,
    /// False if nothing had changed and the last frame was used again.
    pub fresh: bool,
}

pub struct Agent {
    pub name: String,
    pub color: Option<String>,
    pub shared: Arc<Shared>,
    config: Config,
    claim: Option<Claim>,
    source: Option<Box<dyn FrameSource>>,
    /// Value of `Signal::dirty` just before the current frame was taken.
    frame_at: Option<u64>,
    scaler: Scaler,
    views: VecDeque<View>,
    images: u32,
    windows: Vec<Window>,
    window_ids: u32,
    /// Window list as last told to the agent.
    pub told: Vec<Window>,
}

impl Agent {
    pub fn new(name: &str, config: Config) -> Self {
        Agent {
            name: name.to_string(),
            color: None,
            shared: Arc::default(),
            config,
            claim: None,
            source: None,
            frame_at: None,
            scaler: Scaler::new(),
            views: VecDeque::new(),
            images: 0,
            windows: Vec::new(),
            window_ids: 0,
            told: Vec::new(),
        }
    }

    pub fn claim(&self) -> Option<&Claim> {
        self.claim.as_ref()
    }

    /// The open connection; reconnects and takes the workspace back after a plugin reload.
    pub fn client(&mut self) -> Result<Arc<Client>, String> {
        let current = self.shared.client.lock().unwrap().clone();
        if let Some(c) = current.filter(|c| c.is_open()) {
            return Ok(c);
        }
        let instance = Instance::find()?;
        let shared = self.shared.clone();
        let client = Client::connect(&instance.plugin_socket(), Box::new(move |e, f| shared.on_event(e, f))).map_err(|e| e.to_string())?;
        let taken: Vec<String> = client.call("status", &[], QUICK).map_err(|e| e.to_string())?.rows.iter().map(|r| r.str("name").to_string()).collect();
        let free = |n: &String| !taken.contains(n);
        let name = std::iter::once(self.name.clone()).chain((2..).map(|i| format!("{}-{i}", self.name))).find(free).expect("endless");
        let mut args = vec![("name", name), ("proto", "1".to_string())];
        args.extend(self.color.clone().map(|c| ("color", c)));
        client.call("hello", &args, QUICK).map_err(|e| e.to_string())?;
        let client = Arc::new(client);
        *self.shared.client.lock().unwrap() = Some(client.clone());
        if let Some(old) = self.claim.take() {
            self.take_workspace(&client, &old.ws)?;
        }
        Ok(client)
    }

    fn take_workspace(&mut self, client: &Client, ws: &str) -> Result<(), String> {
        let claim = |ws: &str| client.call("claim", &[("ws", ws.to_string())], QUICK);
        let reply = match free_workspaces().filter(|_| ws == "empty") {
            Some(mut free) => free.find_map(|n| match claim(&n.to_string()) {
                Err(e) if e.code() == "claimed" => None,
                other => Some(other),
            }),
            None => Some(claim(ws)),
        };
        let reply = reply.ok_or("no free workspace")?.map_err(|e| explain(&e))?;
        let claim = Claim::parse(&reply.fields)?;
        subscribe(client).map_err(|e| explain(&e))?;
        self.shared.update(|s| (s.deaf, s.unseen) = (false, 0));
        if self.claim.as_ref() != Some(&claim) {
            self.source = None;
        }
        self.frame_at = None;
        self.claim = Some(claim);
        Ok(())
    }

    pub fn attach(&mut self, ws: &str) -> Result<(), String> {
        let client = self.client()?;
        self.take_workspace(&client, ws)?;
        self.views.clear();
        self.windows.clear();
        self.told.clear();
        Ok(())
    }

    pub fn detach(&mut self) {
        let client = self.shared.client.lock().unwrap().take();
        if let Some(c) = client.filter(|c| c.is_open()) {
            let _ = c.call("release", &[], QUICK);
        }
        self.source = None;
        self.claim = None;
        self.views.clear();
    }

    pub fn attached(&self) -> Result<&Claim, String> {
        self.claim.as_ref().ok_or_else(|| format!("agent '{}' has no workspace yet: call attach first", self.name))
    }

    pub fn call(&mut self, command: &str, args: &[(&str, String)], timeout: Duration) -> Result<Reply, plugin::Error> {
        let client = self.client().map_err(plugin::Error::NotSent)?;
        let result = client.call(command, args, timeout);
        if let Err(plugin::Error::Timeout(_)) = result {
            let _ = client.send("cancel", &[]);
        }
        result
    }

    /// Brings the known window list up to date.
    pub fn refresh_windows(&mut self) -> Result<&[Window], String> {
        let mut reply = self.call("windows", &[], QUICK);
        if matches!(reply, Err(plugin::Error::Closed)) {
            // Only a question: ask again on a new connection.
            reply = self.call("windows", &[], QUICK);
        }
        let rows = reply.map_err(|e| explain(&e))?.rows;
        let mut list = Vec::with_capacity(rows.len());
        for r in &rows {
            let addr = r.str("addr").to_string();
            let id = match self.windows.iter().find(|w| w.addr == addr) {
                Some(w) => w.id.clone(),
                None => {
                    self.window_ids += 1;
                    format!("w{}", self.window_ids)
                }
            };
            let n = |k| r.num(k).unwrap_or(0.0);
            list.push(Window {
                id,
                addr,
                class: tidy(r.str("class"), 40),
                title: tidy(r.str("title"), 90),
                area: Rect::new(n("x"), n("y"), n("w"), n("h")),
                floating: r.flag("floating"),
                fullscreen: r.flag("fullscreen"),
                focused: r.flag("focused"),
            });
        }
        self.windows = list;
        Ok(&self.windows)
    }

    pub fn windows(&self) -> &[Window] {
        &self.windows
    }

    /// Finds a window by our id, its address, or a part of class or title that fits only one.
    pub fn find_window(&mut self, wanted: &str) -> Result<Window, String> {
        let list = self.refresh_windows()?;
        if let Some(w) = list.iter().find(|w| w.id == wanted || w.addr == wanted) {
            return Ok(w.clone());
        }
        let needle = wanted.to_lowercase();
        let hits: Vec<&Window> = list.iter().filter(|w| !needle.is_empty() && (w.class.to_lowercase().contains(&needle) || w.title.to_lowercase().contains(&needle))).collect();
        match hits[..] {
            [one] => Ok(one.clone()),
            [] => Err(format!("no window '{wanted}' on this workspace")),
            _ => Err(format!("'{wanted}' fits several windows: {}", hits.iter().map(|w| w.id.as_str()).collect::<Vec<_>>().join(", "))),
        }
    }

    /// The picture with this id, or the latest one.
    pub fn view(&self, image: Option<u32>) -> Result<View, String> {
        match image {
            None => self.views.back().copied().ok_or_else(|| "there is no picture yet: call look first".to_string()),
            Some(id) => self.views.iter().find(|v| v.image == id).copied().ok_or_else(|| format!("image {id} is unknown or too old: call look and use the new image")),
        }
    }

    /// Makes sure that changes from now on are noticed.
    pub fn listen(&mut self) -> Result<(), String> {
        let client = self.client()?;
        let mut deaf = false;
        self.shared.update(|s| (deaf, s.deaf, s.unseen) = (s.deaf, false, 0));
        if deaf { subscribe(&client).map_err(|e| explain(&e)) } else { Ok(()) }
    }

    /// Whether the workspace changed since the current frame was taken.
    pub fn is_stale(&self) -> bool {
        self.frame_at != Some(self.shared.now().dirty)
    }

    /// Picture of `area` (logical) or of everything. Asks the compositor only if something changed.
    pub fn shoot(&mut self, area: Option<Rect>, force: bool) -> Result<Shot, String> {
        self.listen()?;
        let signal = self.shared.now();
        if let Some(g) = &signal.geometry {
            if let Ok(claim) = Claim::parse(g) {
                self.claim = Some(claim);
            }
            self.shared.update(|s| s.geometry = None);
        }
        let claim = self.attached()?.clone();
        let fresh = force || self.source.is_none() || self.frame_at != Some(signal.dirty);
        if fresh {
            let source = match &mut self.source {
                Some(s) => s,
                none => none.insert(capture::open(&Instance::find()?, claim.target(), self.config.mode).map_err(|e| e.to_string())?),
            };
            self.frame_at = None;
            source.grab(FRAME_TIMEOUT).map_err(|e| e.to_string())?;
            self.frame_at = Some(signal.dirty);
        }
        let frame = self.source.as_ref().and_then(|s| s.frame()).ok_or("the capture gave no picture")?;
        let (sx, sy) = (frame.width as f64 / claim.w, frame.height as f64 / claim.h);
        let crop = match area {
            None => Crop::full(&frame),
            Some(a) => {
                let a = a.clip(claim.area()).ok_or("this region lies outside of the monitor")?;
                let (x, w) = whole_pixels(a.x * sx, a.w * sx, frame.width);
                let (y, h) = whole_pixels(a.y * sy, a.h * sy, frame.height);
                Crop { x, y, w, h }
            }
        };
        let options = EncodeOptions { max_edge: self.config.max_edge, quality: self.config.quality, fine: area.is_some(), try_png: true };
        let picture = if picture::is_blank(&frame) { None } else { Some(self.scaler.encode(&frame, crop, &options)?) };
        let (width, height) = picture::fit(crop.w, crop.h, options.max_edge);
        self.images += 1;
        let area = Rect::new(crop.x as f64 / sx, crop.y as f64 / sy, crop.w as f64 / sx, crop.h as f64 / sy);
        let view = View { image: self.images, width, height, area };
        self.views.push_back(view);
        if self.views.len() > REMEMBERED_VIEWS {
            self.views.pop_front();
        }
        Ok(Shot { picture, view, fresh })
    }

    /// Lets the applications finish drawing.
    pub fn settle(&mut self, quiet: u32, min: u32, timeout: u32) -> Result<(), plugin::Error> {
        let args = [("quiet", quiet.to_string()), ("min", min.to_string()), ("timeout", timeout.to_string())];
        self.call("settle", &args, QUICK + Duration::from_millis(timeout as u64)).map(|_| ())
    }

    /// Starts a program and waits until one of its windows is there. True if a window came.
    pub fn launch(&mut self, command: &str, wait: Duration) -> Result<bool, plugin::Error> {
        self.client().map_err(plugin::Error::NotSent)?;
        let before = self.shared.now().opened;
        let start = Instant::now();
        self.call("spawn", &[("cmd", command.to_string())], QUICK)?;
        let opened = self.shared.wait(wait.saturating_sub(start.elapsed()), |s| s.opened != before).opened != before;
        Ok(opened)
    }
}

/// All pixels that a part of `size` pixels touches, at least one: start and length.
fn whole_pixels(start: f64, len: f64, size: u32) -> (u32, u32) {
    let end = ((start + len).ceil() as u32).clamp(1, size);
    let start = (start as u32).min(end - 1);
    (start, end - start)
}

fn subscribe(client: &Client) -> Result<(), plugin::Error> {
    client.call("subscribe", &[("events", "dirty,window".to_string())], QUICK).map(|_| ())
}

/// Workspace numbers nobody uses. Hyprland's own "empty" may be the one the user is looking at, and
/// 1 to 10 are on the user's keys, so agents start after that.
fn free_workspaces() -> Option<impl Iterator<Item = i64>> {
    let used: Vec<i64> = Instance::find().ok()?.workspaces().ok()?.iter().filter_map(|w| w.id).collect();
    Some((11..100).filter(move |n| !used.contains(n)))
}

/// Error text for the agent, with what to do about it.
pub fn explain(e: &plugin::Error) -> String {
    let hint = match e.code() {
        "stopped" => "The human pressed stop. Do not try again; ask in the chat.",
        "claimed" => "Another agent works there: attach to a different workspace, e.g. \"empty\".",
        "busy" => "The human is dragging something or typing in an X11 window, which only one of you can do at a time: wait a moment, then look again.",
        "locked" => "The screen is locked; only the human can unlock it.",
        "nowindow" => "Look at the current picture again.",
        "noclaim" => "Call attach first.",
        _ => "",
    };
    let sep = if hint.is_empty() { "" } else { ". " };
    format!("{e}{sep}{hint}")
}

/// Window texts come from applications: no line breaks or control characters, limited length.
fn tidy(s: &str, max: usize) -> String {
    let mut out: String = s.chars().map(|c| if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') { ' ' } else { c }).take(max).collect();
    if s.chars().count() > max {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picture_coordinates() {
        // A 2560x1440 monitor with scale 1.6 (1600x900 logical), shown at 1568x882.
        let full = View { image: 1, width: 1568, height: 882, area: Rect::new(0.0, 0.0, 1600.0, 900.0) };
        let (x, y) = full.point(784.0, 441.0).unwrap();
        assert!((x - 800.5).abs() < 0.1 && (y - 450.5).abs() < 0.1, "{x} {y}");
        let (x, y) = full.point(1568.0, 882.0).unwrap();
        assert!(x < 1600.0 && y < 900.0);
        assert!(full.point(1569.0, 5.0).is_err() && full.point(-1.0, 5.0).is_err() && full.point(f64::NAN, 5.0).is_err());
        // A close-up: 200x100 logical at 100,50 with 320x160 pixels.
        let zoom = View { image: 2, width: 320, height: 160, area: Rect::new(100.0, 50.0, 200.0, 100.0) };
        assert_eq!(zoom.point(159.5, 79.5).unwrap(), (200.0, 100.0));
        let r = Rect::new(16.0, 32.0, 32.0, 16.0);
        assert_eq!(zoom.rect(r), Rect::new(110.0, 70.0, 20.0, 10.0));
        assert_eq!(zoom.to_image(zoom.rect(r)), r);
    }

    #[test]
    fn window_texts_are_tidied() {
        assert_eq!(tidy("a\nb\u{1b}[0m", 90), "a b [0m");
        assert_eq!(tidy("äöüß", 2), "äö…");
    }

    #[test]
    fn any_place_maps_there_and_back() {
        let mut random = crate::random(2);
        for _ in 0..20_000 {
            let mut size = |below| random(below) as f64 / 7.0 + 0.2;
            let area = Rect::new(size(5000), size(5000), size(20_000), size(20_000));
            let v = View { image: 1, width: size(20_000).ceil() as u32, height: size(20_000).ceil() as u32, area };
            let (x, y) = (random(v.width as u64 + 1) as f64, random(v.height as u64 + 1) as f64);
            let (px, py) = v.point(x, y).unwrap();
            assert!(px > area.x && px < area.x + area.w && py > area.y && py < area.y + area.h, "{v:?} {x},{y}: {px},{py}");
            let back = v.to_image(Rect::new(px, py, 1.0, 1.0));
            assert!((back.x - x).abs() <= 1.0 && (back.y - y).abs() <= 1.0, "{v:?} {x},{y}: {back:?}");

            let all = 1 + random(4000) as u32;
            let (start, len) = (random(all as u64 * 8) as f64 / 8.0, random(9000) as f64 / 9.0 + 0.01);
            let (at, n) = whole_pixels(start, len, all);
            assert!(n >= 1 && at + n <= all && at as f64 <= start, "{start} {len} {all}: {at} {n}");
        }
    }
}
