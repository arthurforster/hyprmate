//! A stand-in for the Hyprland plugin that speaks docs/protocol.md, for tests without a compositor
//! (and, as `examples/fake_plugin.rs`, for trying the driver against a Hyprland without the plugin).
//!
//! Special inputs: clicks right of x=1000 hit no window; typing "SLOW" runs until cancelled;
//! typing "USER" reports that the human was there; spawning "nothing" opens no window.

use hyprmate::proto::{Fields, encode};
use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Gets the workspace and the command.
type Spawn = dyn Fn(&str, &str) + Send + Sync;

#[derive(Clone)]
pub struct Options {
    pub monitor: String,
    pub width: f64,
    pub height: f64,
    pub scale: f64,
    /// Really start programs with this function.
    pub spawn: Option<Arc<Spawn>>,
}

impl Default for Options {
    fn default() -> Self {
        Options { monitor: "FAKE-1".into(), width: 1280.0, height: 720.0, scale: 1.0, spawn: None }
    }
}

struct Peer {
    out: Mutex<UnixStream>,
    name: Mutex<String>,
    ws: Mutex<Option<String>>,
    watching: Mutex<Option<String>>,
    events: Mutex<String>,
    queue: Mutex<VecDeque<(String, String, Fields)>>,
    ready: Condvar,
    /// How often, and the error code of the last time.
    cancelled: Mutex<(u64, &'static str)>,
}

#[derive(Default)]
struct World {
    peers: Vec<Arc<Peer>>,
    windows: BTreeMap<String, Vec<(u64, String)>>,
    next_window: u64,
    stopped: bool,
    locked: bool,
    log: Vec<String>,
    pasted: Vec<Pasted>,
}

/// What came with a `paste`.
#[derive(Clone, Debug, PartialEq)]
pub struct Pasted {
    pub keys: String,
    pub text: String,
    pub file: String,
    pub mime: String,
    pub data: Vec<u8>,
}

pub struct Fake {
    options: Options,
    world: Mutex<World>,
}

impl Fake {
    pub fn start(socket: &Path, options: Options) -> Arc<Self> {
        let _ = std::fs::remove_file(socket);
        let listener = UnixListener::bind(socket).expect("bind fake plugin socket");
        let fake = Arc::new(Fake { options, world: Mutex::default() });
        let shared = fake.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let fake = shared.clone();
                std::thread::spawn(move || fake.serve(stream));
            }
        });
        fake
    }

    /// Every command received, as `agent command key=value ...` with decoded values.
    #[allow(dead_code)]
    pub fn log(&self) -> Vec<String> {
        self.world.lock().unwrap().log.clone()
    }

    #[allow(dead_code)] // the examples do not need it
    pub fn pasted(&self) -> Vec<Pasted> {
        self.world.lock().unwrap().pasted.clone()
    }

    /// Sends an event to everybody interested in workspace `ws`.
    #[allow(dead_code)]
    pub fn event(&self, ws: &str, line: &str) {
        let peers = self.world.lock().unwrap().peers.clone();
        let name = line.split(' ').next().unwrap();
        for p in peers.iter().filter(|p| ["user", "geometry"].contains(&name) || p.events.lock().unwrap().split(',').any(|e| e == name)) {
            let mine = |s: &Mutex<Option<String>>| s.lock().unwrap().as_deref() == Some(ws);
            if mine(&p.ws) || mine(&p.watching) {
                p.write(&format!("* {line}\n"));
            }
        }
    }

    #[allow(dead_code)]
    pub fn lock_screen(&self, on: bool) {
        self.world.lock().unwrap().locked = on;
    }

    fn agents_changed(&self) {
        let peers = self.world.lock().unwrap().peers.clone();
        for p in peers.iter().filter(|p| p.events.lock().unwrap().split(',').any(|e| e == "agents")) {
            p.write("* agents\n");
        }
    }

    /// Closes all connections, like a plugin reload.
    #[allow(dead_code)]
    pub fn drop_connections(&self) {
        for p in std::mem::take(&mut self.world.lock().unwrap().peers) {
            let _ = p.out.lock().unwrap().shutdown(std::net::Shutdown::Both);
        }
    }

    fn serve(self: Arc<Self>, stream: UnixStream) {
        let peer = Arc::new(Peer {
            out: Mutex::new(stream.try_clone().unwrap()),
            name: Mutex::default(),
            ws: Mutex::default(),
            watching: Mutex::default(),
            events: Mutex::default(),
            queue: Mutex::default(),
            ready: Condvar::new(),
            cancelled: Mutex::default(),
        });
        self.world.lock().unwrap().peers.push(peer.clone());
        let (fake, runner) = (self.clone(), peer.clone());
        std::thread::spawn(move || fake.run_queue(&runner));
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            let mut words = line.splitn(3, ' ');
            let (id, command) = (words.next().unwrap_or("").to_string(), words.next().unwrap_or("").to_string());
            let fields = Fields::parse(words.next().unwrap_or(""));
            let text: Vec<String> = fields.0.iter().map(|(k, v)| format!("{k}={v}")).collect();
            self.world.lock().unwrap().log.push(format!("{} {command} {}", peer.name.lock().unwrap(), text.join(" ")).trim_end_matches(' ').to_string());
            match command.as_str() {
                "stop" | "resume" => {
                    let stop = command == "stop";
                    let peers = {
                        let mut w = self.world.lock().unwrap();
                        w.stopped = stop;
                        w.peers.clone()
                    };
                    for p in &peers {
                        if stop {
                            p.cancel("stopped");
                        }
                        p.write(if stop { "* stopped\n" } else { "* resumed\n" });
                    }
                    peer.write(&format!("{id} ok\n"));
                }
                "subscribe" => {
                    *peer.events.lock().unwrap() = fields.str("events").to_string();
                    peer.write(&format!("{id} ok\n"));
                }
                "cancel" => {
                    peer.cancel("cancelled");
                    peer.write(&format!("{id} ok\n"));
                }
                _ => {
                    peer.queue.lock().unwrap().push_back((id, command, fields));
                    peer.ready.notify_all();
                }
            }
        }
        self.world.lock().unwrap().peers.retain(|p| !Arc::ptr_eq(p, &peer));
        self.agents_changed();
        peer.queue.lock().unwrap().push_back((String::new(), "quit".into(), Fields::default()));
        peer.ready.notify_all();
    }

    fn run_queue(&self, peer: &Peer) {
        loop {
            let (id, command, f) = peer.ready.wait_while(peer.queue.lock().unwrap(), |q| q.is_empty()).unwrap().pop_front().unwrap();
            if command == "quit" {
                return;
            }
            let answer = self.execute(peer, &id, &command, &f);
            peer.write(&match answer {
                Ok(s) if s.is_empty() => format!("{id} ok\n"),
                Ok(s) => format!("{id} ok {s}\n"),
                Err((code, msg)) => format!("{id} err code={code} msg={}\n", encode(msg)),
            });
            if ["hello", "claim", "release"].contains(&command.as_str()) {
                self.agents_changed();
            }
        }
    }

    fn geometry(&self, ws: &str) -> String {
        let o = &self.options;
        let label = encode(ws.strip_prefix("name:").unwrap_or(ws));
        let (pw, ph) = ((o.width * o.scale).round(), (o.height * o.scale).round());
        format!("ws={} label={label} monitor={} w={} h={} px_w={pw} px_h={ph} scale={} transform=0 visible=0", encode(ws), o.monitor, o.width, o.height, o.scale)
    }

    fn execute(&self, peer: &Peer, id: &str, command: &str, f: &Fields) -> Result<String, (&'static str, &'static str)> {
        match command {
            "status" => {
                let w = self.world.lock().unwrap();
                let mut rows = String::new();
                for p in &w.peers {
                    let name = p.name.lock().unwrap();
                    if !name.is_empty() {
                        let ws = p.ws.lock().unwrap().clone().unwrap_or_default();
                        rows += &format!("{id} + name={} color=ff7a1a ws={} monitor={} x=10 y=20 paused=0 busy=0\n", encode(&name), encode(&ws), self.options.monitor);
                    }
                }
                let stopped = w.stopped as u8;
                drop(w);
                peer.write(&rows);
                return Ok(format!("stopped={stopped} stop_key=SUPER%20+%20F1 stop_key_state=active"));
            }
            "watch" => {
                // Hyprland takes numbers, "name:..." and "special:..."
                if !f.str("ws").contains(':') && f.num("ws").is_none() {
                    return Err(("noworkspace", "no such workspace"));
                }
                *peer.watching.lock().unwrap() = Some(f.str("ws").to_string());
                *peer.events.lock().unwrap() = "dirty,cursor,window".into();
                return Ok(String::new());
            }
            "hello" => {
                let w = self.world.lock().unwrap();
                let taken: Vec<String> = w.peers.iter().map(|p| p.name.lock().unwrap().clone()).collect();
                let wanted = f.str("name").to_string();
                let name = std::iter::once(wanted.clone()).chain((2..).map(|i| format!("{wanted} {i}"))).find(|n| !taken.contains(n)).unwrap();
                *peer.name.lock().unwrap() = name.clone();
                return Ok(format!("proto=1 version=fake name={} color=ff7a1a stopped={}", encode(&name), w.stopped as u8));
            }
            _ => {}
        }
        if peer.name.lock().unwrap().is_empty() {
            return Err(("proto", "say hello first"));
        }
        if command == "claim" {
            let w = self.world.lock().unwrap();
            let ws = if f.str("ws") == "empty" { format!("{}", 10 + w.peers.len()) } else { f.str("ws").to_string() };
            if w.peers.iter().any(|p| !std::ptr::eq(&**p, peer) && p.ws.lock().unwrap().as_deref() == Some(&ws)) {
                return Err(("claimed", "belongs to another agent"));
            }
            *peer.ws.lock().unwrap() = Some(ws.clone());
            return Ok(self.geometry(&ws));
        }
        let Some(ws) = peer.ws.lock().unwrap().clone() else { return Err(("noclaim", "")) };
        let (stopped, locked) = {
            let w = self.world.lock().unwrap();
            (w.stopped, w.locked)
        };
        if stopped && !matches!(command, "windows" | "info" | "release" | "settle") {
            return Err(("stopped", "the user stopped all agents"));
        }
        if locked && !matches!(command, "info" | "release" | "settle") {
            return Err(("locked", "the session is locked"));
        }
        match command {
            "info" => Ok(self.geometry(&ws) + " x=10 y=20 user_here=0"),
            "release" => {
                *peer.ws.lock().unwrap() = None;
                Ok(String::new())
            }
            "windows" => {
                let list = self.world.lock().unwrap().windows.get(&ws).cloned().unwrap_or_default();
                let mut rows = String::new();
                for (i, (addr, title)) in list.iter().rev().enumerate() {
                    rows += &format!(
                        "{id} + addr=0x{addr:x} class=fake title={} x=100 y=50 w=400 h=300 floating=0 fullscreen=0 xwayland=0 pid=1 focused={}\n",
                        encode(title),
                        (i == 0) as u8
                    );
                }
                peer.write(&rows);
                Ok(String::new())
            }
            "spawn" => {
                let cmd = f.str("cmd");
                if let Some(spawn) = &self.options.spawn {
                    spawn(&ws, cmd);
                }
                if cmd != "nothing" {
                    let mut w = self.world.lock().unwrap();
                    w.next_window += 1;
                    let addr = 0xabc0 + w.next_window;
                    w.windows.entry(ws.clone()).or_default().push((addr, cmd.to_string()));
                    drop(w);
                    self.event(&ws, &format!("window what=open addr=0x{addr:x} class=fake title={}", encode(cmd)));
                }
                Ok("pid=4711".into())
            }
            "click" | "move" | "scroll" | "down" | "up" => {
                let (x, y) = (f.num("x").ok_or(("proto", "x"))?, f.num("y").ok_or(("proto", "y"))?);
                if x > self.options.width || y > self.options.height {
                    return Err(("outside", "outside the monitor"));
                }
                if x > 1000.0 {
                    return Err(("nowindow", "nothing at that position"));
                }
                self.event(&ws, &format!("cursor x={x} y={y} pressed=0 name={} color=ff7a1a", encode(&peer.name.lock().unwrap())));
                self.event(&ws, "dirty");
                Ok(String::new())
            }
            "type" if f.str("text") == "SLOW" => {
                let (before, start) = (peer.cancelled.lock().unwrap().0, Instant::now());
                while start.elapsed() < Duration::from_secs(20) {
                    let (now, why) = *peer.cancelled.lock().unwrap();
                    if now != before {
                        return Err((why, ""));
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(String::new())
            }
            "type" => {
                self.event(&ws, "dirty");
                Ok(if f.str("text") == "USER" { "user=1".into() } else { String::new() })
            }
            "settle" => {
                let min = f.num("min").unwrap_or(40.0) as u64;
                std::thread::sleep(Duration::from_millis(min));
                Ok(format!("settled=1 waited={min}"))
            }
            "paste" => {
                // Like the plugin: takes the data out of the memory of the program.
                let data = f.get("data").map(|path| std::fs::read(path).unwrap()).unwrap_or_default();
                let [keys, text, file, mime] = ["keys", "text", "file", "mime"].map(|k| f.str(k).to_string());
                self.world.lock().unwrap().pasted.push(Pasted { keys, text, file, mime, data });
                Ok(format!("taken={}", (f.str("text") != "NOWHERE") as u8))
            }
            "key" | "drag" | "focus" | "close" | "mark" => Ok(String::new()),
            _ => Err(("proto", "unknown command")),
        }
    }
}

impl Peer {
    fn write(&self, s: &str) {
        let _ = self.out.lock().unwrap().write_all(s.as_bytes());
    }

    fn cancel(&self, why: &'static str) {
        let mut cancelled = self.cancelled.lock().unwrap();
        *cancelled = (cancelled.0 + 1, why);
        drop(cancelled);
        for (id, ..) in self.queue.lock().unwrap().drain(..) {
            self.write(&format!("{id} err code={why} msg=\n"));
        }
    }
}
