//! Drives the real binary as an MCP client would, against the fake plugin and synthetic pictures.

mod common;

use common::fake::Pasted;
use common::{Options, Setup};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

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
        assert_eq!(r["result"]["serverInfo"]["name"], "hyprmate");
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
        // It ends when its input does.
        self.input = None;
        if let Some(mut child) = self.child.take() {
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
    assert_eq!(sent[from..from + 4], ["click x=800.51 y=450.51 button=left count=1", "type text=Grüße 100%\n", "key keys=ctrl+s", "scroll x=0.51 y=0.51 dx=0 dy=3"]);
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
    let (text, size, error) =
        m.call("act", json!({"actions": [{"action": "click", "x": 1, "y": 1}, {"action": "click", "x": 1500, "y": 1}, {"action": "type", "text": "secret"}]}));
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
    assert!(error && text.contains("the user stopped all agents"), "{text}");
    assert!(s.output(&["status"]).contains("STOPPED"));
    s.output(&["resume"]);
    // `resume` may return before the server has heard of it.
    let goes_on = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(10));
        !m.call("act", json!({"actions": [{"action": "key", "keys": "a"}]})).2
    });
    assert!(goes_on);
}

#[test]
fn text_and_files_are_pasted() {
    let s = Setup::new("paste", Options::default());
    let mut m = Mcp::start(&s);
    m.call("attach", json!({"workspace": "2"}));
    let [photo, letter] = ["a photo ä.png", "letter.pdf"].map(|n| s.runtime.join(n).to_str().unwrap().to_string());
    std::fs::write(&photo, b"\x89PNG and more").unwrap();
    std::fs::write(&letter, b"%PDF-1.7").unwrap();
    let (text, _, error) = m.call(
        "act",
        json!({"actions": [
            {"action": "paste", "text": "two\nlines", "keys": "ctrl+shift+v"},
            {"action": "paste", "file": photo},
            {"action": "paste", "file": letter}
        ]}),
    );
    assert!(!error && text.contains("paste, paste, paste ok"), "{text}");
    let pasted =
        |keys: &str, text: &str, file: &str, mime: &str, data: &[u8]| Pasted { keys: keys.into(), text: text.into(), file: file.into(), mime: mime.into(), data: data.into() };
    let want = [pasted("ctrl+shift+v", "two\nlines", "", "", b""), pasted("ctrl+v", "", &photo, "image/png", b"\x89PNG and more"), pasted("ctrl+v", "", &letter, "", b"")];
    assert_eq!(s.fake.pasted(), want);
    // Nothing took it: a Return after it would send something unfinished.
    let (text, _, error) = m.call("act", json!({"actions": [{"action": "paste", "text": "NOWHERE"}, {"action": "key", "keys": "Return"}]}));
    assert!(error && text.contains("nothing took the content") && text.contains("Not done: key"), "{text}");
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
    let (text, _, error) = other.call("attach", json!({"workspace": "empty"}));
    assert!(!error && text.contains("The user sees you as \"claude 2\""), "{text}");
    let (text, _, error) = m.call("attach", json!({"workspace": "3", "agent": "helper"}));
    assert!(!error, "{text}");
    let status = s.output(&["status"]);
    assert!(status.contains("claude 2 ") && status.contains("helper") && status.lines().count() == 3, "{status}");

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
    let answer = m.answer(id);
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}: {}", start.elapsed(), answer["result"]["content"][1]["text"]);

    s.fake.drop_connections();
    std::thread::sleep(Duration::from_millis(50));
    let (text, _, error) = m.call("act", json!({"actions": [{"action": "click", "x": 5, "y": 5}]}));
    assert!(!error, "{text}");
    let claims: Vec<String> = s.fake.log().into_iter().filter(|l| l.contains(" claim ")).collect();
    assert_eq!(claims, ["claude claim ws=empty".to_string(), format!("claude claim ws={ws}")]);

    std::fs::remove_file(&s.socket).unwrap();
    s.fake.drop_connections();
    let (text, _, error) = m.call("look", json!({}));
    assert!(error && text.contains("hyprmate doctor"), "{text}");
    let (text, _, error) = m.call("windows", json!({}));
    assert!(error && text.matches("hyprmate doctor").count() == 1, "{text}");
}

/// What a request of the protocol without `initialize` carries.
fn meta(version: &str) -> Value {
    json!({"io.modelcontextprotocol/protocolVersion": version, "io.modelcontextprotocol/clientCapabilities": {}})
}

#[test]
fn both_generations_of_the_protocol() {
    let s = Setup::new("versions", Options::default());
    let mut m = Mcp::start(&s);
    let mut ask = |method: &str, params: Value| {
        let id = m.request(method, params);
        m.answer(id)
    };
    // With a handshake: an unknown version gets the newest one that has it.
    for (asked, given) in [("2024-11-05", "2024-11-05"), ("1999-01-01", "2025-11-25"), ("2026-07-28", "2025-11-25")] {
        assert_eq!(ask("initialize", json!({"protocolVersion": asked}))["result"]["protocolVersion"], given);
    }
    let old = ask("tools/list", json!({}))["result"].clone();
    assert!(old.as_object().unwrap().keys().eq(["tools"]), "{old}");

    // Without.
    let r = ask("server/discover", json!({"_meta": meta("2026-07-28")}))["result"].clone();
    assert!(r["supportedVersions"][0] == "2026-07-28" && r["capabilities"]["tools"].is_object() && r["instructions"].is_string(), "{r}");
    let list = ask("tools/list", json!({"_meta": meta("2026-07-28")}))["result"].clone();
    assert_eq!(list["tools"], old["tools"]);
    for r in [&r, &list] {
        assert!(r["resultType"] == "complete" && r["ttlMs"].is_u64() && r["cacheScope"] == "public", "{r}");
        assert_eq!(r["_meta"]["io.modelcontextprotocol/serverInfo"]["name"], "hyprmate");
    }
    let r = ask("tools/call", json!({"name": "attach", "arguments": {"workspace": "2"}, "_meta": meta("2026-07-28")}))["result"].clone();
    assert!(r["resultType"] == "complete" && r["isError"] == false && r["content"][0]["type"] == "image" && r["_meta"].is_object());

    let r = ask("tools/list", json!({"_meta": meta("1900-01-01")}))["error"].clone();
    assert!(r["code"] == -32022 && r["data"]["requested"] == "1900-01-01" && r["data"]["supported"][0] == "2026-07-28", "{r}");
    let r = ask("tools/list", json!({"_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28"}}));
    assert_eq!(r["error"]["code"], -32602);
    assert_eq!(ask("ping", json!({"_meta": meta("2026-07-28")}))["error"]["code"], -32601);
}

/// Sends lines, then closes the input. Returns all answers, after checking that the server ended well.
fn feed(setup: &Setup, lines: &[Vec<u8>]) -> Vec<Value> {
    let mut child = setup.command(&["mcp"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let (mut input, out) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
    let reader = std::thread::spawn(move || out.lines().map(|l| serde_json::from_str(&l.unwrap()).expect("only JSON on stdout")).collect::<Vec<Value>>());
    for l in lines {
        input.write_all(l).and_then(|_| input.write_all(b"\n")).expect("server still reads");
    }
    drop(input);
    let answers = reader.join().unwrap();
    let end = child.wait_with_output().unwrap();
    let errors = String::from_utf8_lossy(&end.stderr);
    assert!(end.status.success() && errors.is_empty(), "{} {errors}", end.status);
    assert!(answers.iter().all(|a| a["jsonrpc"] == "2.0" && a.get("id").is_some() && (a.get("result").is_some() != a.get("error").is_some())));
    answers
}

#[test]
fn garbage_gets_the_right_error() {
    let s = Setup::new("garbage", Options::default());
    let call = |params: &str| format!(r#"{{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{params}}}"#);
    let deep = |n: usize| [vec![b'['; n], vec![b']'; n]].concat();
    let huge = format!(r#"{{"jsonrpc":"2.0","id":7,"method":"{}"}}"#, "x".repeat(20_000_000));
    // (line, error code, whether the id comes back)
    let cases: Vec<(Vec<u8>, i64, bool)> = vec![
        (b"hello".into(), -32700, false),
        (b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"\xff\xfe\"}".into(), -32700, false),
        (b"{\"jsonrpc\":".into(), -32700, false),
        (deep(100_000), -32700, false),
        (deep(1), -32600, false),
        (deep(50), -32600, false),
        (b"17".into(), -32600, false),
        (b"{}".into(), -32600, false),
        (br#"{"id":7,"method":5}"#.into(), -32600, false),
        (br#"{"id":null,"method":"ping"}"#.into(), -32600, false),
        (br#"{"id":{},"method":"ping"}"#.into(), -32600, false),
        (huge.into(), -32601, true),
        (call("null").into(), -32602, true),
        (call("[1]").into(), -32602, true),
        (call("{}").into(), -32602, true),
        (call(r#"{"name":["act"]}"#).into(), -32602, true),
        (call(r#"{"name":"act","arguments":[1]}"#).into(), -32602, true),
        (br#"{"id":7,"method":"ping","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":5}}}"#.into(), -32022, true),
    ];
    let lines: Vec<_> = cases.iter().map(|c| c.0.clone()).collect();
    let answers = feed(&s, &lines);
    assert_eq!(answers.len(), cases.len());
    for ((line, code, id), a) in cases.iter().zip(&answers) {
        let start = String::from_utf8_lossy(&line[..line.len().min(80)]);
        assert!(a["error"]["code"] == *code && a["id"] == if *id { json!(7) } else { Value::Null }, "{start}: {}", a["error"]);
    }
    // Nothing of this is a question.
    let quiet = [
        &br#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"status"}}"#[..],
        br#"{"id":3,"result":{}}"#,
        br#"{"id":3,"error":{}}"#,
        b" \t",
        b"",
        br#"{"method":"notifications/cancelled"}"#,
    ];
    assert_eq!(feed(&s, &quiet.map(<[u8]>::to_vec)), Vec::<Value>::new());
}

#[test]
fn damaged_messages_never_stop_the_server() {
    let s = Setup::new("damaged", Options::default());
    let mut seed = 5u64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let calls = [
        json!({"name": "attach", "arguments": {"workspace": "2", "color": "00ff00"}}),
        json!({"name": "act", "arguments": {"actions": [{"action": "click", "x": 5, "y": 6}, {"action": "drag", "path": [[1, 2], [3, 4]]}], "region": [0, 0, 9, 9], "return_image": true}}),
        json!({"name": "look", "arguments": {"window": "w1", "image": 1, "wait_ms": 1}}),
        json!({"name": "annotate", "arguments": {"x": 1, "y": 2, "text": "hi", "ms": 5}}),
        json!({"name": "windows", "arguments": {"agent": "b"}}),
        json!({"name": "status", "_meta": meta("2026-07-28")}),
    ];
    let mut lines: Vec<Vec<u8>> = Vec::new();
    for i in 0..3000 {
        let mut line = json!({"jsonrpc": "2.0", "id": i, "method": "tools/call", "params": calls[random(calls.len())]}).to_string().into_bytes();
        for _ in 0..random(4) {
            let at = random(line.len());
            match random(4) {
                0 => line[at] = random(256) as u8,
                1 => drop(line.remove(at)),
                2 => line.insert(at, b"0,:[]{}\"-"[random(9)]),
                // Another value in place of a number, string or bracket.
                _ => drop(line.splice(at..at + 1, [&b"null"[..], b"1e999", b"-1", b"\"\"", b"[]", b"{}"][random(6)].iter().copied())),
            }
        }
        line.retain(|b| *b != b'\n');
        lines.push(line);
    }
    let answers = feed(&s, &lines);
    let count = |code: i64| answers.iter().filter(|a| a["error"]["code"] == code).count();
    assert!(count(-32700) > 500 && answers.iter().any(|a| a["result"].is_object()), "{} answers, {} not JSON", answers.len(), count(-32700));
}

#[test]
fn changes_nobody_looks_at_are_turned_off() {
    let s = Setup::new("deaf", Options::default());
    let mut m = Mcp::start(&s);
    m.call("attach", json!({"workspace": "2"}));
    let subscriptions = || s.fake.log().into_iter().filter_map(|l| l.strip_prefix("claude subscribe events=").map(str::to_string)).collect::<Vec<_>>();
    (0..90).for_each(|_| s.fake.event("2", "dirty"));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(subscriptions(), ["dirty,window"]);
    (0..90).for_each(|_| s.fake.event("2", "dirty"));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(subscriptions(), ["dirty,window", "window"]);
    // The next look notices what was missed, and listens again.
    assert!(!m.call("look", json!({})).0.contains("unchanged"));
    assert_eq!(subscriptions(), ["dirty,window", "window", "dirty,window"]);
    assert!(m.call("look", json!({})).0.contains("unchanged"));
    s.fake.event("2", "dirty");
    std::thread::sleep(Duration::from_millis(50));
    assert!(!m.call("look", json!({})).0.contains("unchanged"));
}

const FAKE: &str = "monitor=FAKE-1 px_w=1280 px_h=720 transform=0";

#[test]
fn reports_about_the_monitor() {
    let s = Setup::new("monitor", Options::default());
    let mut m = Mcp::start(&s);
    m.call("attach", json!({"workspace": "2"}));
    let note = json!({"x": 1, "y": 1, "text": "?"});
    assert!(m.call("annotate", note.clone()).0.contains("only sees it while"));
    // The user comes to look. That counts at once, not only with the next picture.
    s.fake.event("2", &format!("geometry ws=2 label=2 {FAKE} w=640 h=360 scale=2 visible=1"));
    s.fake.event("2", "user active=1");
    std::thread::sleep(Duration::from_millis(50));
    assert!(!m.call("annotate", note).0.contains("only sees it while"));

    // What is still unread about the old workspace says nothing about the new one.
    s.fake.event("2", &format!("geometry ws=2 label=2 {FAKE} w=320 h=180 scale=4 visible=1"));
    std::thread::sleep(Duration::from_millis(50));
    let (text, ..) = m.call("attach", json!({"workspace": "5"}));
    assert!(text.contains("Workspace 5 on FAKE-1") && text.contains("not visible") && !text.contains("user=1"), "{text}");
    let click = json!({"actions": [{"action": "click", "x": 1000, "y": 500}], "return_image": false});
    let clicked = |s: &Setup| s.fake.log().into_iter().rfind(|l| l.contains(" click ")).unwrap();
    m.call("look", json!({}));
    m.call("act", click.clone());
    assert!(clicked(&s).contains("x=816.73 y=408.57"), "{}", clicked(&s));
    // Half as many logical pixels.
    s.fake.event("5", &format!("geometry ws=5 label=5 {FAKE} w=640 h=360 scale=2 visible=1"));
    std::thread::sleep(Duration::from_millis(50));
    let (text, ..) = m.call("look", json!({}));
    assert!(!text.contains("unchanged") && !text.contains("close-up"), "{text}");
    m.call("act", click);
    assert!(clicked(&s).contains("x=408.37 y=204.29"), "{}", clicked(&s));
}

#[test]
fn window_names() {
    let s = Setup::new("names", Options::default());
    let mut m = Mcp::start(&s);
    // The list works without a picture, too.
    s.break_capture("no luck");
    let (text, size, error) = m.call("attach", json!({"workspace": "2"}));
    assert!(error && size.is_none() && text.contains("Workspace 2 on FAKE-1 is yours") && text.contains("No picture: no luck"), "{text}");
    m.call("launch", json!({"command": "w3schools 0xab"}));
    let (text, _, error) = m.call("windows", json!({}));
    assert!(!error && text.contains("w1 fake \"w3schools 0xab\" 100,50 400x300") && text.contains("logical pixels"), "{text}");
    s.repair_capture();
    let mut close = |window: &str| m.call("act", json!({"actions": [{"action": "close", "window": window}], "return_image": false})).0;
    for gone in ["w3", "0xab", "W3", "0xabc2"] {
        assert!(close(gone).contains(&format!("no window '{gone}'")), "{gone}");
    }
    assert!(!s.fake.log().iter().any(|l| l.contains(" close ")));
    for good in ["w1", "W1", "0xabc1", "w3s", "Schools"] {
        assert!(close(good).starts_with("close ok"), "{good}");
    }
}

#[test]
fn stopped_agents_see_nothing() {
    let s = Setup::new("stopped", Options::default());
    let mut m = Mcp::start(&s);
    m.call("attach", json!({"workspace": "2"}));
    // During a wait, and in the middle of a command.
    for action in [json!({"action": "wait", "ms": 20_000}), json!({"action": "type", "text": "SLOW"})] {
        let id = m.tool("act", json!({"actions": [action, {"action": "key", "keys": "x"}]}));
        std::thread::sleep(Duration::from_millis(300));
        let start = Instant::now();
        s.output(&["stop"]);
        let r = m.answer(id)["result"].clone();
        let text = r["content"][0]["text"].as_str().unwrap();
        assert!(start.elapsed() < Duration::from_secs(5) && r["isError"] == true && r["content"].as_array().unwrap().len() == 1, "{text}");
        assert!(text.contains("failed: stopped") && text.contains("Not done: key") && text.matches("user stopped all agents").count() == 1, "{text}");
        for (tool, args) in [("look", json!({})), ("windows", json!({})), ("launch", json!({"command": "foot"})), ("attach", json!({"workspace": "3"}))] {
            let (text, size, error) = m.call(tool, args);
            assert!(error && size.is_none() && text.contains("the user stopped all agents"), "{tool}: {text}");
        }
        // One that comes only now.
        let (text, size, error) = Mcp::start(&s).call("attach", json!({"workspace": "4"}));
        assert!(error && size.is_none() && text.contains("the user stopped all agents"), "{text}");
        s.output(&["resume"]);
        std::thread::sleep(Duration::from_millis(50));
        assert!(!m.call("look", json!({})).2);
    }
    let log = s.fake.log();
    assert!(!log.iter().any(|l| l.contains(" key ") || l.contains("spawn") || l.contains("ws=3") || l.contains("ws=4")), "{log:?}");
    // It also ends a wait for changes.
    let id = m.tool("look", json!({"wait_ms": 20_000}));
    std::thread::sleep(Duration::from_millis(300));
    let start = Instant::now();
    s.output(&["stop"]);
    assert!(m.answer(id)["result"]["isError"] == true && start.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_locked_screen_shows_nothing() {
    let s = Setup::new("locked", Options::default());
    let mut m = Mcp::start(&s);
    m.call("attach", json!({"workspace": "2"}));
    assert!(m.call("launch", json!({"command": "private"})).0.contains("w1 fake \"private\""));
    s.fake.lock_screen(true);
    s.fake.event("2", "window what=open addr=0xabc9 class= title=");
    let calls = [
        ("look", json!({})),
        ("look", json!({"window": "w1"})),
        ("windows", json!({})),
        ("annotate", json!({"x": 1, "y": 1})),
        ("act", json!({"actions": [{"action": "click", "x": 1, "y": 1}]})),
        ("attach", json!({"workspace": "2"})),
    ];
    for (tool, args) in calls {
        let (text, size, error) = m.call(tool, args);
        assert!(error && size.is_none() && !text.contains("private") && !text.contains("w1"), "{tool}: {text}");
        assert!(text.matches("the session is locked").count() == 1, "{tool}: {text}");
    }
    s.fake.lock_screen(false);
    let (text, size, error) = m.call("look", json!({}));
    assert!(!error && size.is_some() && text.contains("\"private\""), "{text}");
}
