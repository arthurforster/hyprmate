//! The symbol in the bar and `status --watch --json`, on a real session bus with `busctl` as the bar.

mod common;

use common::{Options, Setup};
use hyprmate::dbus::{Bus, CALL, Message, RETURN, Value};
use serde_json::{Value as Json, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

fn until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = f() {
            return found;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "timeout: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Ends the program with the test.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A session bus of our own.
struct Session {
    address: String,
    _daemon: Running,
}

impl Session {
    fn start(s: &Setup) -> Self {
        let socket = s.runtime.join("bus");
        let address = format!("unix:path={}", socket.display());
        let daemon = Command::new("dbus-daemon").args(["--session", "--nofork", "--nopidfile", "--address", &address]).stderr(Stdio::null()).spawn();
        let daemon = Running(daemon.expect("this test needs dbus-daemon"));
        until("the session bus", || socket.exists().then_some(()));
        Session { address, _daemon: daemon }
    }

    fn busctl(&self, args: &[&str]) -> Option<Json> {
        let o = Command::new("busctl").args(["--address", &self.address, "--json=short"]).args(args).output().expect("this test needs busctl");
        eprint!("{}", String::from_utf8_lossy(&o.stderr));
        if o.stdout.is_empty() { o.status.success().then_some(Json::Null) } else { serde_json::from_slice(&o.stdout).ok() }
    }

    /// Names of the symbols on the bus.
    fn items(&self) -> Vec<String> {
        let names = self.busctl(&["list", "--acquired"]).unwrap();
        names.as_array().unwrap().iter().filter_map(|n| n["name"].as_str()).filter(|n| n.starts_with("org.kde.StatusNotifierItem-")).map(str::to_string).collect()
    }

    fn property(&self, item: &str, name: &str) -> Json {
        self.busctl(&["get-property", item, "/StatusNotifierItem", "org.kde.StatusNotifierItem", name]).unwrap()["data"].take()
    }

    fn menu(&self, item: &str) -> Vec<(i64, String)> {
        let layout = self.busctl(&["call", item, "/MenuBar", "com.canonical.dbusmenu", "GetLayout", "iias", "0", "9", "0"]).unwrap();
        let children = layout["data"][1][2].as_array().unwrap();
        children.iter().map(|c| (c["data"][0].as_i64().unwrap(), c["data"][1]["label"]["data"].as_str().unwrap_or("").to_string())).collect()
    }

    fn click(&self, item: &str, id: i64) {
        self.busctl(&["call", item, "/MenuBar", "com.canonical.dbusmenu", "Event", "isvu", &id.to_string(), "clicked", "i", "0", "0"]).unwrap();
    }
}

/// `hyprmate mcp`, only as far as it is needed here.
struct Mcp {
    child: Running,
    out: BufReader<ChildStdout>,
}

impl Mcp {
    fn start(s: &Setup, args: &[&str]) -> Self {
        let mut child = s.command(&[&["mcp"], args].concat()).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        Mcp { child: Running(child), out }
    }

    fn attach(&mut self, agent: &str, workspace: &str) {
        let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "attach", "arguments": {"agent": agent, "workspace": workspace}}});
        writeln!(self.child.0.stdin.as_mut().unwrap(), "{call}").unwrap();
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        let answer: Json = serde_json::from_str(&line).unwrap();
        assert!(answer["result"].is_object() && answer["result"]["isError"] != true, "{line}");
    }
}

#[test]
fn symbol_in_the_bar() {
    let s = Setup::new("tray", Options::default()).with_hyprland();
    let bus = Session::start(&s);
    let mut first = Mcp::start(&s, &[]);
    assert_eq!(bus.items(), [""; 0]);

    first.attach("claude", "2");
    let item = until("the symbol", || bus.items().pop());
    assert_eq!(bus.property(&item, "Id"), "hyprmate");
    assert_eq!(bus.property(&item, "ToolTip")[3], "claude: workspace 2");
    let picture = || bus.property(&item, "IconPixmap");
    let working = picture();
    let sizes: Vec<_> = working.as_array().unwrap().iter().map(|p| (p[0].as_u64().unwrap(), p[1].as_u64().unwrap(), p[2].as_array().unwrap().len())).collect();
    assert_eq!(sizes, [(24, 24, 24 * 24 * 4), (48, 48, 48 * 48 * 4)]);
    assert_eq!(bus.menu(&item), [(10, "Watch claude on workspace 2".into()), (2, "".into()), (1, "Stop all agents".into())]);
    let xml = bus.busctl(&["call", &item, "/StatusNotifierItem", "org.freedesktop.DBus.Introspectable", "Introspect"]).unwrap();
    assert!(xml["data"][0].as_str().unwrap().contains("NewToolTip"));
    assert_eq!(bus.busctl(&["call", &item, "/StatusNotifierItem", "org.kde.StatusNotifierItem", "Nonsense"]), None);
    let all = bus.busctl(&["call", &item, "/MenuBar", "org.freedesktop.DBus.Properties", "GetAll", "s", "com.canonical.dbusmenu"]).unwrap();
    assert_eq!(all["data"][0]["Version"]["data"], 3);

    // A click stops everybody, the next one lets them continue.
    let activate = || bus.busctl(&["call", &item, "/StatusNotifierItem", "org.kde.StatusNotifierItem", "Activate", "ii", "0", "0"]).unwrap();
    activate();
    activate(); // a double click counts once
    until("a different picture", || (picture() != working).then_some(()));
    assert!(s.output(&["status"]).starts_with("STOPPED"));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(bus.menu(&item)[2], (3, "Let all agents continue".into()));
    bus.click(&item, 3);
    until("the picture from before", || (picture() == working).then_some(()));

    // A second server does not add a symbol, but its agent is on the menu; it takes over in the end.
    let mut second = Mcp::start(&s, &[]);
    second.attach("other", "name:web");
    until("both agents", || (bus.menu(&item).len() == 4).then_some(()));
    assert_eq!(bus.items(), [item.as_str()]);
    drop(first);
    let next = until("the other symbol", || bus.items().into_iter().find(|i| *i != item));
    until("one agent", || (bus.menu(&next).len() == 3).then_some(()));
    assert_eq!(bus.menu(&next)[0].1, "Watch other on workspace web");

    // The plugin is loaded again: no symbol until an agent is back.
    s.fake.drop_connections();
    until("no symbol", || bus.items().is_empty().then_some(()));
    second.attach("other", "2");
    until("a symbol again", || bus.items().pop());

    let mut quiet = Mcp::start(&s, &["--no-tray"]);
    drop(second);
    quiet.attach("quiet", "2");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(bus.items(), [""; 0]);
}

/// The bar comes later than the symbol, and may be started again.
#[test]
fn bars_come_and_go() {
    let s = Setup::new("bars", Options::default()).with_hyprland();
    let session = Session::start(&s);
    let mut mcp = Mcp::start(&s, &[]);
    mcp.attach("claude", "2");
    let item = until("the symbol", || session.items().pop());
    for _ in 0..2 {
        // Only this test looks at the variable in this process.
        unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", &session.address) };
        let mut bar = Bus::session().unwrap();
        bar.ask_bus("RequestName", vec!["org.kde.StatusNotifierWatcher".into(), Value::Uint(4)]).unwrap();
        let call = std::iter::repeat_with(|| bar.receive().unwrap()).find(|m| m.kind == CALL).unwrap();
        assert_eq!((call.member.as_str(), call.arg(0).text()), ("RegisterStatusNotifierItem", item.as_str()));
        let ask = bar.send(Message::call(&item, "/StatusNotifierItem", "org.freedesktop.DBus.Peer", "Ping", vec![])).unwrap();
        let pong = std::iter::repeat_with(|| bar.receive().unwrap()).find(|m| m.reply_to == ask).unwrap();
        assert_eq!(pong.kind, RETURN);
    }
}

#[test]
fn status_for_bars() {
    let s = Setup::new("status-json", Options::default()).with_hyprland();
    let once: Json = serde_json::from_str(&s.output(&["status", "--json"])).unwrap();
    assert_eq!((&once["alt"], &once["text"]), (&json!("idle"), &json!("")));
    assert!(s.output(&["status", "--watch"]).contains("needs --json"));

    let mut watch = Running(s.command(&["status", "--watch", "--json"]).stdout(Stdio::piped()).spawn().unwrap());
    let mut out = BufReader::new(watch.0.stdout.take().unwrap());
    let mut next = || {
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        serde_json::from_str::<Json>(&line).unwrap()
    };
    assert_eq!(next()["alt"], "idle");
    let mut mcp = Mcp::start(&s, &["--no-tray"]);
    mcp.attach("claude", "2");
    let working = std::iter::repeat_with(&mut next).find(|j| j["agents"][0]["workspace"] == "2").unwrap();
    assert_eq!((&working["class"], &working["text"], &working["tooltip"]), (&json!("active"), &json!("1"), &json!("claude: workspace 2")));
    s.output(&["stop"]);
    assert_eq!(next()["alt"], "stopped");
    drop(mcp);
    assert_eq!(next()["agents"], json!([]));
    s.fake.drop_connections();
    assert_eq!(next()["alt"], "off");

    // It ends with the bar, also when nothing changes.
    drop(out);
    until("the end", || watch.0.try_wait().unwrap());
}
