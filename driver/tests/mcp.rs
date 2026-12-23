//! Drives the real binary as an MCP client would, against the fake plugin and synthetic pictures.

#[path = "common/fake.rs"]
mod fake;

use fake::{Fake, Options};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

struct Setup {
    runtime: PathBuf,
    socket: PathBuf,
    fake: Arc<Fake>,
}

impl Setup {
    fn new(name: &str, options: Options) -> Self {
        let runtime = std::env::temp_dir().join(format!("hp-{name}-{}", std::process::id()));
        let dir = runtime.join("hypr/sig");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("hyprland.lock"), format!("{}\nwayland-9\n", std::process::id())).unwrap();
        let socket = dir.join(".hyprpointer.sock");
        let fake = Fake::start(&socket, options);
        Setup { runtime, socket, fake }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hyprpointer"));
        c.args(args).env("XDG_RUNTIME_DIR", &self.runtime).env_remove("HYPRLAND_INSTANCE_SIGNATURE").env("HYPRPOINTER_SYNTHETIC", "2560x1440");
        c
    }

    fn output(&self, args: &[&str]) -> String {
        let o = self.command(args).output().unwrap();
        String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).into_owned()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.runtime);
    }
}

struct Mcp {
    child: Option<Child>,
    input: Option<ChildStdin>,
    lines: mpsc::Receiver<Value>,
    early: HashMap<u64, Value>,
    next: u64,
}

impl Mcp {
    fn start(setup: &Setup) -> Self {
        let mut child = setup.command(&["mcp"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || out.lines().map_while(Result::ok).for_each(|l| drop(tx.send(serde_json::from_str(&l).expect("JSON line")))));
        let mut m = Mcp { input: child.stdin.take(), child: Some(child), lines, early: HashMap::new(), next: 0 };
        let id = m.request("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}));
        let r = m.answer(id);
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(r["result"]["serverInfo"]["name"], "hyprpointer");
        m.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        m
    }

    fn send(&mut self, v: Value) {
        writeln!(self.input.as_ref().unwrap(), "{v}").unwrap();
    }

    /// Closes the server's input.
    fn close(mut self) -> Child {
        self.input = None;
        self.child.take().unwrap()
    }

    fn request(&mut self, method: &str, params: Value) -> u64 {
        self.next += 1;
        self.send(json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params}));
        self.next
    }

    fn tool(&mut self, name: &str, args: Value) -> u64 {
        self.request("tools/call", json!({"name": name, "arguments": args}))
    }

    fn answer(&mut self, id: u64) -> Value {
        loop {
            if let Some(v) = self.early.remove(&id) {
                return v;
            }
            let v = self.lines.recv_timeout(Duration::from_secs(20)).expect("answer in time");
            self.early.insert(v["id"].as_u64().unwrap(), v);
        }
    }

    /// Calls a tool: text, picture size if any, error flag.
    fn call(&mut self, name: &str, args: Value) -> (String, Option<(u32, u32)>, bool) {
        let id = self.tool(name, args);
        let r = self.answer(id)["result"].clone();
        let content = r["content"].as_array().unwrap_or_else(|| panic!("no content: {r}")).clone();
        let text = content.iter().find(|c| c["type"] == "text").unwrap()["text"].as_str().unwrap().to_string();
        let size = content.iter().find(|c| c["type"] == "image").map(picture_size);
        (text, size, r["isError"].as_bool().unwrap())
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn picture_size(c: &Value) -> (u32, u32) {
    let b64 = c["data"].as_str().unwrap();
    let mut bits = (0u32, 0);
    let mut data = Vec::new();
    for b in b64.bytes().take_while(|b| *b != b'=') {
        let v = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".iter().position(|t| *t == b).unwrap();
        bits = (bits.0 << 6 | v as u32, bits.1 + 6);
        if bits.1 >= 8 {
            bits.1 -= 8;
            data.push((bits.0 >> bits.1) as u8);
        }
    }
    if c["mimeType"] == "image/png" {
        let n = |at: usize| u32::from_be_bytes(data[at..at + 4].try_into().unwrap());
        return (n(16), n(20));
    }
    assert_eq!(c["mimeType"], "image/jpeg");
    let at = data.windows(2).position(|p| p == [0xFF, 0xC0]).unwrap();
    let n = |at: usize| u16::from_be_bytes([data[at], data[at + 1]]) as u32;
    (n(at + 7), n(at + 5))
}

/// The monitor of the fake: 2560x1440 at scale 1.6.
fn hidpi() -> Options {
    Options { width: 1600.0, height: 900.0, scale: 1.6, ..Options::default() }
}

#[test]
fn a_whole_session() {
    let s = Setup::new("session", hidpi());
    let mut m = Mcp::start(&s);
    let id = m.request("tools/list", json!({}));
    assert_eq!(m.answer(id)["result"]["tools"].as_array().unwrap().len(), 8);
    let id = m.request("ping", json!({}));
    assert_eq!(m.answer(id)["result"], json!({}));
    let id = m.request("resources/list", json!({}));
    assert_eq!(m.answer(id)["error"]["code"], -32601);

    let (text, _, error) = m.call("look", json!({}));
    assert!(error && text.contains("call attach first"), "{text}");
    let (text, size, error) = m.call("attach", json!({"workspace": "name:web", "color": "#00ff00"}));
    assert!(!error && text.contains("Workspace web on FAKE-1") && text.contains("image 1 1568x882") && !text.contains("windows ("), "{text}");
    assert_eq!(size, Some((1568, 882)));

    let (text, _, error) = m.call("launch", json!({"command": "foot -T 'a b'"}));
    assert!(!error && text.contains("w1 fake \"foot -T 'a b'\" 98,49 392x294 focused"), "{text}");

    // Coordinates of the scaled picture arrive as logical ones: 784/1568 * 1600 = 800 (pixel centre 800.51).
    let actions = json!([
        {"action": "click", "x": 784, "y": 441}, {"action": "type", "text": "Grüße 100%\n"}, {"action": "key", "keys": "ctrl+s"},
        {"action": "scroll", "x": 0, "y": 0, "dy": 3}, {"action": "drag", "path": [[0, 0], [98, 98]]}, {"action": "focus", "window": "w1"}
    ]);
    let (text, size, error) = m.call("act", json!({"actions": actions}));
    println!("six actions and a picture of 2560x1440:\n{text}");
    assert!(!error && text.starts_with("click, type, key, scroll, drag, focus ok") && size == Some((1568, 882)), "{text}");
    assert!(!text.contains("windows ("), "unchanged window list is not repeated: {text}");
    let log = s.fake.log();
    let sent: Vec<&str> = log.iter().map(|l| l.strip_prefix("claude ").unwrap_or(l)).collect();
    let from = sent.iter().position(|l| l.starts_with("click")).unwrap();
    assert_eq!(
        sent[from..from + 4],
        ["click x=800.51 y=450.51 button=left count=1", "type text=Grüße 100%\n", "key keys=ctrl+s", "scroll x=0.51 y=0.51 dx=0 dy=3"]
    );
    assert!(sent.contains(&"drag path=0.51,0.51:100.51,100.51 button=left") && sent.contains(&"focus win=0xabc1"), "{sent:?}");

    // Close-up of the window: 400x300 logical = 640x480 real pixels, and its own coordinates.
    let (text, size, _) = m.call("look", json!({"window": "w1"}));
    assert!(size == Some((640, 480)) && text.contains("close-up"), "{text} {size:?}");
    m.call("act", json!({"actions": [{"action": "click", "x": 320, "y": 240}], "return_image": false}));
    assert!(s.fake.log().iter().any(|l| l.contains("click x=300.31 y=200.31")), "{:?}", s.fake.log());
    // The first picture can still be used by its id, and a region of it.
    m.call("act", json!({"image": 1, "actions": [{"action": "move", "x": 98, "y": 98}], "return_image": false}));
    assert!(s.fake.log().iter().any(|l| l.contains("move x=100.51 y=100.51")));
    let (_, size, _) = m.call("look", json!({"image": 1, "region": [0, 0, 98, 49]}));
    assert_eq!(size, Some((160, 80)));

    let (text, size, error) = m.call("annotate", json!({"x": 0, "y": 0, "w": 160, "h": 80, "text": "here", "shape": "circle"}));
    assert!(!error && size.is_none(), "{text}");
    assert!(s.fake.log().iter().any(|l| l.contains("mark x=0 y=0 w=100 h=50 text=here shape=circle ms=4000")), "{:?}", s.fake.log());
    let (text, ..) = m.call("status", json!({}));
    assert!(text.contains("claude") && text.contains("name:web"), "{text}");
    let (text, ..) = m.call("detach", json!({}));
    assert!(text.contains("released"));
    assert!(s.fake.log().iter().any(|l| l == "claude release"));
}

#[test]
fn failures_stop_the_batch() {
    let s = Setup::new("failures", Options::default());
    let mut m = Mcp::start(&s);
    m.call("attach", json!({"workspace": "2"}));
    // Wrong arguments: nothing at all is done.
    let (text, _, error) = m.call("act", json!({"actions": [{"action": "click", "x": 1, "y": 1}, {"action": "click", "x": 9999, "y": 1}]}));
    assert!(error && text.contains("Nothing was done") && text.contains("outside image 1"), "{text}");
    assert!(!s.fake.log().iter().any(|l| l.contains("click")));
    // The plugin refuses the second of three: the third is not sent, a picture comes back.
    let (text, size, error) = m.call("act", json!({"actions": [{"action": "click", "x": 1, "y": 1}, {"action": "click", "x": 1500, "y": 1}, {"action": "type", "text": "secret"}]}));
    assert!(error && size.is_some() && text.contains("Action 2 (click) failed: nowindow") && text.contains("Done before it: click. Not done: type."), "{text}");
    assert!(!s.fake.log().iter().any(|l| l.contains("secret")) && !text.contains("secret"));
    let (text, ..) = m.call("act", json!({"actions": [{"action": "type", "text": "USER"}]}));
    assert!(text.contains("user=1"), "{text}");
    let (text, _, error) = m.call("launch", json!({"command": "nothing", "wait_ms": 50}));
    assert!(!error && text.contains("No window opened"), "{text}");
    let id = m.tool("nonsense", json!({}));
    assert_eq!(m.answer(id)["error"]["code"], -32602);
    // The human stops everything, and lets it go on.
    assert!(s.output(&["stop"]).contains("stopped"));
    let (text, _, error) = m.call("act", json!({"actions": [{"action": "key", "keys": "a"}]}));
    assert!(error && text.contains("human pressed stop"), "{text}");
    assert!(s.output(&["status"]).contains("STOPPED"));
    s.output(&["resume"]);
    assert!(!m.call("act", json!({"actions": [{"action": "key", "keys": "a"}]})).2);
}

#[test]
fn agents_run_side_by_side_and_can_be_cancelled() {
    let s = Setup::new("parallel", Options::default());
    let mut m = Mcp::start(&s);
    let mut other = Mcp::start(&s);
    m.call("attach", json!({"workspace": "2"}));
    // A second process with the same default name becomes a different agent.
    let (text, _, error) = other.call("attach", json!({"workspace": "2"}));
    assert!(error && text.contains("claimed"), "{text}");
    assert!(!other.call("attach", json!({"workspace": "empty"})).2);
    let (text, _, error) = m.call("attach", json!({"workspace": "3", "agent": "helper"}));
    assert!(!error, "{text}");
    let status = s.output(&["status"]);
    assert!(status.contains("claude-2") && status.contains("helper") && status.lines().count() == 3, "{status}");

    let slow = m.tool("act", json!({"actions": [{"action": "type", "text": "SLOW"}, {"action": "key", "keys": "x"}]}));
    let queued = m.tool("look", json!({}));
    let start = Instant::now();
    assert!(!m.call("act", json!({"agent": "helper", "actions": [{"action": "click", "x": 5, "y": 5}]})).2);
    m.call("status", json!({}));
    assert!(start.elapsed() < Duration::from_secs(5) && !m.early.contains_key(&slow));
    m.send(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": queued}}));
    m.send(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": slow}}));
    // The agent is usable again, and cancelled calls stay unanswered.
    assert!(!m.call("act", json!({"actions": [{"action": "key", "keys": "b"}]})).2);
    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(!m.early.contains_key(&slow) && !m.early.contains_key(&queued));
    let log = s.fake.log();
    assert!(log.iter().any(|l| l == "claude cancel") && !log.iter().any(|l| l.contains("keys=x")), "{log:?}");

    // The client goes away in the middle of an action: the server ends at once.
    m.tool("act", json!({"actions": [{"action": "type", "text": "SLOW"}]}));
    std::thread::sleep(Duration::from_millis(200));
    let mut child = m.close();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        assert!(start.elapsed() < Duration::from_secs(3), "server still runs");
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(100));
    let status = s.output(&["status"]);
    assert!(!status.contains("helper") && status.lines().count() == 1, "{status}");
}

#[test]
fn reload_and_unchanged_pictures() {
    let s = Setup::new("reload", Options::default());
    let mut m = Mcp::start(&s);
    m.call("attach", json!({"workspace": "empty"}));
    let (text, ..) = m.call("look", json!({}));
    assert!(text.contains("unchanged"), "{text}");
    let ws = s.output(&["status"]).split_whitespace().nth(2).unwrap().to_string();
    s.fake.event(&ws, "dirty");
    std::thread::sleep(Duration::from_millis(50));
    assert!(!m.call("look", json!({})).0.contains("unchanged"));
    // wait_ms returns when something changes.
    let id = m.tool("look", json!({"wait_ms": 10_000}));
    std::thread::sleep(Duration::from_millis(300));
    assert!(m.lines.try_recv().is_err());
    let start = Instant::now();
    s.fake.event(&ws, "dirty");
    m.answer(id);
    assert!(start.elapsed() < Duration::from_secs(2));

    s.fake.drop_connections();
    std::thread::sleep(Duration::from_millis(50));
    let (text, _, error) = m.call("act", json!({"actions": [{"action": "click", "x": 5, "y": 5}]}));
    assert!(!error, "{text}");
    let claims: Vec<String> = s.fake.log().into_iter().filter(|l| l.contains(" claim ")).collect();
    assert_eq!(claims, ["claude claim ws=empty".to_string(), format!("claude claim ws={ws}")]);

    std::fs::remove_file(&s.socket).unwrap();
    s.fake.drop_connections();
    let (text, _, error) = m.call("look", json!({}));
    assert!(error && text.contains("hyprpointer doctor"), "{text}");
    let (text, _, error) = m.call("windows", json!({}));
    assert!(error && text.matches("hyprpointer doctor").count() == 1, "{text}");
}
