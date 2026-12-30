//! The symbol in the bar: a StatusNotifierItem with a menu, as almost every bar shows it.
//!
//! No service and nothing to set up: `hyprmate mcp` shows it. Of several, the one that gets the
//! lock first shows it for the agents of all; the next one takes over when that one ends.
//! Without agents there is no symbol and no connection to D-Bus.

use crate::dbus::{self, Bus, Message, Value};
use crate::instance::Instance;
use crate::plugin::{Client, Error};
use crate::sprite;
use crate::status::{self, Status};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const ITEM: &str = "org.kde.StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
const SIZES: [usize; 2] = [24, 48];
const DOUBLE_CLICK: Duration = Duration::from_millis(500);
/// Every bar takes this as "does not have such a property".
const INVALID: &str = "org.freedesktop.DBus.Error.InvalidArgs";

/// Ids in the menu; agents come from `AGENTS` on.
const ROOT: i32 = 0;
const STOP: i32 = 1;
const LINE: i32 = 2;
const RESUME: i32 = 3;
const AGENTS: i32 = 10;

const ITEM_XML: &str = r#"<node><interface name="org.kde.StatusNotifierItem">
<property name="Category" type="s" access="read"/><property name="Id" type="s" access="read"/><property name="Title" type="s" access="read"/>
<property name="Status" type="s" access="read"/><property name="WindowId" type="i" access="read"/><property name="IconName" type="s" access="read"/>
<property name="IconPixmap" type="a(iiay)" access="read"/><property name="ToolTip" type="(sa(iiay)ss)" access="read"/>
<property name="ItemIsMenu" type="b" access="read"/><property name="Menu" type="o" access="read"/>
<method name="Activate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
<method name="SecondaryActivate"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
<method name="ContextMenu"><arg type="i" direction="in"/><arg type="i" direction="in"/></method>
<method name="Scroll"><arg type="i" direction="in"/><arg type="s" direction="in"/></method>
<signal name="NewIcon"/><signal name="NewToolTip"/><signal name="NewStatus"><arg type="s"/></signal></interface></node>"#;

const MENU_XML: &str = r#"<node><interface name="com.canonical.dbusmenu">
<property name="Version" type="u" access="read"/><property name="TextDirection" type="s" access="read"/>
<property name="Status" type="s" access="read"/><property name="IconThemePath" type="as" access="read"/>
<method name="GetLayout"><arg type="i" direction="in"/><arg type="i" direction="in"/><arg type="as" direction="in"/><arg type="u" direction="out"/><arg type="(ia{sv}av)" direction="out"/></method>
<method name="GetGroupProperties"><arg type="ai" direction="in"/><arg type="as" direction="in"/><arg type="a(ia{sv})" direction="out"/></method>
<method name="GetProperty"><arg type="i" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="out"/></method>
<method name="Event"><arg type="i" direction="in"/><arg type="s" direction="in"/><arg type="v" direction="in"/><arg type="u" direction="in"/></method>
<method name="EventGroup"><arg type="a(isvu)" direction="in"/><arg type="ai" direction="out"/></method>
<method name="AboutToShow"><arg type="i" direction="in"/><arg type="b" direction="out"/></method>
<method name="AboutToShowGroup"><arg type="ai" direction="in"/><arg type="ai" direction="out"/><arg type="ai" direction="out"/></method>
<signal name="LayoutUpdated"><arg type="u"/><arg type="i"/></signal></interface></node>"#;

/// Whether the thread runs, and an instance it should look at when it is done with the current one.
static STATE: Mutex<(bool, Option<Instance>)> = Mutex::new((false, None));

/// Makes sure that somebody shows the symbol for this Hyprland. Never waits and never fails: an
/// agent works just as well without a symbol.
pub fn show(instance: Instance) {
    let mut state = STATE.lock().unwrap();
    if state.0 {
        state.1 = Some(instance);
        return;
    }
    state.0 = std::thread::Builder::new().name("tray".into()).spawn(move || run(instance)).is_ok();
}

fn run(mut instance: Instance) {
    loop {
        // Ends with the plugin's connection; whoever connects to it again calls `show` again.
        serve(&instance);
        let mut state = STATE.lock().unwrap();
        match state.1.take() {
            Some(next) => instance = next,
            None => {
                state.0 = false;
                return;
            }
        }
    }
}

/// Returns when it cannot go on, usually because the plugin was unloaded.
fn serve(instance: &Instance) -> Option<()> {
    let lock = File::options().create(true).append(true).open(instance.dir.join(".hyprmate.tray")).ok()?;
    // Waits until the process that shows the symbol ends.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return None;
    }

    let (mut bell, ringer) = UnixStream::pair().ok()?;
    bell.set_nonblocking(true).ok()?;
    ringer.set_nonblocking(true).ok()?;
    let open = std::sync::Arc::new(AtomicBool::new(true));
    let still_open = open.clone();
    let changed = move |connected| {
        still_open.fetch_and(connected, Ordering::Relaxed);
        let _ = (&ringer).write(&[1]); // full means that it rings already
    };
    // A Hyprland that hangs for a while is no reason to give up: nobody else would show the symbol.
    let patient = |result| match result {
        Err(Error::Timeout(_)) => Some(None),
        other => other.ok().map(Some),
    };
    let client = status::connect(instance, changed).ok()?;
    while patient(status::subscribe(&client).map(|()| Status::default()))?.is_none() {}
    let mut item: Option<Item> = None;
    let mut last_click = None;
    loop {
        let Some(status) = patient(Status::ask(&client))? else { continue };
        if status.agents.is_empty() {
            item = None;
        } else if let Some(shown) = &mut item {
            if shown.update(status).is_err() {
                item = None;
                continue;
            }
        } else {
            // Without a bus here, another process may still have one.
            item = Some(Item::new(status).ok()?);
        }
        // Until something changes, answer the bar.
        while !wait(&bell, item.as_ref().map(|i| &i.bus)) {
            if let Some(shown) = &mut item {
                match shown.answer() {
                    Ok(Action::Click) => {
                        // A double click is one click.
                        if last_click.replace(Instant::now()).is_none_or(|t: Instant| t.elapsed() > DOUBLE_CLICK) {
                            act(shown.face.toggle(), &client, instance);
                        }
                    }
                    Ok(action) => act(action, &client, instance),
                    Err(_) => item = None,
                }
            }
        }
        while matches!(bell.read(&mut [0; 64]), Ok(n) if n > 0) {}
        if !open.load(Ordering::Relaxed) {
            return None;
        }
    }
}

/// Whether the bell rang; otherwise there is a message from the bus.
fn wait(bell: &UnixStream, bus: Option<&Bus>) -> bool {
    let on = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    // A negative descriptor is skipped.
    let mut fds = [on(bell.as_raw_fd()), on(bus.map_or(-1, AsRawFd::as_raw_fd))];
    while unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 1 {}
    fds[0].revents != 0
}

#[derive(Debug, PartialEq)]
enum Action {
    Nothing,
    /// On the symbol itself: stop or resume.
    Click,
    Stop,
    Resume,
    Watch(String),
}

fn act(action: Action, client: &Client, instance: &Instance) {
    let command = match action {
        Action::Nothing | Action::Click => return,
        Action::Stop => "stop",
        Action::Resume => "resume",
        Action::Watch(agent) => {
            // This very program, also if an update has replaced the file in the meantime.
            // Standard output belongs to the MCP client.
            let mut view = Command::new("/proc/self/exe");
            view.arg0("hyprmate").args(["view", "--agent", &agent]).env("HYPRLAND_INSTANCE_SIGNATURE", &instance.signature);
            // Ours may be from an older session.
            view.env_remove("WAYLAND_DISPLAY").env_remove("WAYLAND_SOCKET");
            view.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
            if let Ok(mut child) = view.spawn() {
                std::thread::spawn(move || child.wait());
            }
            return;
        }
    };
    let _ = client.call(command, &[], Duration::from_secs(5));
}

/// The symbol on the bus.
struct Item {
    bus: Bus,
    name: String,
    face: Face,
}

impl Item {
    fn new(status: Status) -> io::Result<Self> {
        let mut bus = Bus::session()?;
        let name = format!("{ITEM}-{}-1", std::process::id());
        bus.ask_bus("RequestName", vec![name.as_str().into(), Value::Uint(4)])?; // 4: do not wait for it
        // Bars that start later, or again.
        let rule = format!("type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='{WATCHER}'");
        bus.ask_bus("AddMatch", vec![rule.as_str().into()])?;
        let mut item = Item { bus, name, face: Face::new(status) };
        item.register()?;
        Ok(item)
    }

    fn register(&mut self) -> io::Result<()> {
        let call = Message::call(WATCHER, "/StatusNotifierWatcher", WATCHER, "RegisterStatusNotifierItem", vec![self.name.as_str().into()]);
        self.bus.tell(call).map(|_| ())
    }

    fn update(&mut self, status: Status) -> io::Result<()> {
        self.face.update(status).into_iter().try_for_each(|signal| self.bus.send(signal).map(|_| ()))
    }

    fn answer(&mut self) -> io::Result<Action> {
        let m = self.bus.receive()?;
        if m.kind == dbus::SIGNAL && m.member == "NameOwnerChanged" && m.arg(0).text() == WATCHER && !m.arg(2).text().is_empty() {
            self.register()?;
        }
        if m.kind != dbus::CALL {
            return Ok(Action::Nothing);
        }
        let (body, action) = self.face.call(&m);
        if m.wants_answer() {
            self.bus.send(match body {
                Ok(body) => m.answer(body),
                Err(error) => m.refuse(error, "Hyprmate does not have this"),
            })?;
        }
        Ok(action)
    }
}

/// What the symbol says, without the bus.
struct Face {
    status: Status,
    /// Counts the versions of the menu.
    revision: u32,
    /// Agents in the order they came. An entry keeps its number, so a click on a menu that is out of
    /// date does not hit another agent.
    names: Vec<String>,
}

impl Face {
    fn new(status: Status) -> Self {
        let mut face = Face { status, revision: 1, names: Vec::new() };
        face.number_agents();
        face
    }

    fn number_agents(&mut self) {
        for a in &self.status.agents {
            if !self.names.contains(&a.name) {
                self.names.push(a.name.clone());
            }
        }
    }

    /// Returns the signals that tell the bar.
    fn update(&mut self, status: Status) -> Vec<Message> {
        if status == self.status {
            return Vec::new();
        }
        let before = std::mem::replace(&mut self.status, status);
        self.number_agents();
        self.revision += 1;
        let mut signals =
            vec![Message::signal(ITEM_PATH, ITEM, "NewToolTip", vec![]), Message::signal(MENU_PATH, MENU, "LayoutUpdated", vec![Value::Uint(self.revision), Value::Int(ROOT)])];
        if Self::color(&before) != Self::color(&self.status) {
            signals.push(Message::signal(ITEM_PATH, ITEM, "NewIcon", vec![]));
        }
        signals
    }

    /// `None`: stopped.
    fn color(status: &Status) -> Option<[u8; 3]> {
        status.agents.first().filter(|_| !status.stopped).map(|a| a.color)
    }

    fn toggle(&self) -> Action {
        if self.status.stopped { Action::Resume } else { Action::Stop }
    }

    /// The answer or the name of an error, and what to do.
    fn call(&self, m: &Message) -> (Result<Vec<Value>, &'static str>, Action) {
        let on_menu = m.path == MENU_PATH;
        let mut action = Action::Nothing;
        let body = match (m.interface.as_str(), m.member.as_str()) {
            ("org.freedesktop.DBus.Introspectable", "Introspect") => {
                let children = r#"<node><node name="StatusNotifierItem"/><node name="MenuBar"/></node>"#;
                vec![[ITEM_XML, MENU_XML, children][if m.path == ITEM_PATH { 0 } else { 1 + usize::from(!on_menu) }].into()]
            }
            ("org.freedesktop.DBus.Peer", "Ping") => vec![],
            ("org.freedesktop.DBus.Properties", "GetAll") => {
                vec![Value::dictionary(if on_menu { menu_properties() } else { self.properties() })]
            }
            ("org.freedesktop.DBus.Properties", "Get") => {
                let all = if on_menu { menu_properties() } else { self.properties() };
                match all.into_iter().find(|(name, _)| *name == m.arg(1).text()) {
                    Some((_, value)) => vec![value.variant()],
                    None => return (Err(INVALID), action),
                }
            }
            (ITEM | "", "Activate") => {
                action = Action::Click;
                vec![]
            }
            (ITEM | "", "SecondaryActivate" | "ContextMenu" | "Scroll") => vec![],
            (MENU | "", "GetLayout") => match self.layout(m.arg(0).int().unwrap_or(ROOT)) {
                Some(layout) => vec![Value::Uint(self.revision), layout],
                None => return (Err(INVALID), action),
            },
            (MENU | "", "GetGroupProperties") => {
                let wanted: Vec<i32> = m.arg(0).items().iter().filter_map(Value::int).collect();
                let entries = self.all_entries().filter(|(id, _)| wanted.is_empty() || wanted.contains(id));
                vec![Value::Array("(ia{sv})".into(), entries.map(|(id, properties)| Value::Struct(vec![Value::Int(id), Value::dictionary(properties)])).collect())]
            }
            (MENU | "", "GetProperty") => {
                let entry = self.all_entries().find(|(id, _)| m.arg(0).int() == Some(*id));
                match entry.and_then(|(_, p)| p.into_iter().find(|(name, _)| *name == m.arg(1).text())) {
                    Some((_, value)) => vec![value.variant()],
                    None => return (Err(INVALID), action),
                }
            }
            (MENU | "", "Event") => {
                action = self.event(m.arg(0), m.arg(1));
                vec![]
            }
            (MENU | "", "EventGroup") => {
                // A person clicks once.
                let events = m.arg(0).items().iter().filter_map(|e| Some(self.event(e.items().first()?, e.items().get(1)?)));
                action = events.into_iter().find(|a| *a != Action::Nothing).unwrap_or(Action::Nothing);
                vec![Value::Array("i".into(), vec![])]
            }
            (MENU | "", "AboutToShow") => vec![Value::Bool(false)],
            (MENU | "", "AboutToShowGroup") => vec![Value::Array("i".into(), vec![]), Value::Array("i".into(), vec![])],
            _ => return (Err("org.freedesktop.DBus.Error.UnknownMethod"), action),
        };
        (Ok(body), action)
    }

    fn properties(&self) -> Vec<(&'static str, Value)> {
        let color = Self::color(&self.status);
        let picture = |size: usize| Value::Struct(vec![Value::Int(size as i32), Value::Int(size as i32), Value::Bytes(sprite::symbol(size, color))]);
        let pictures = Value::Array("(iiay)".into(), SIZES.map(picture).into());
        let title = if self.status.stopped { "Hyprmate: all agents are stopped" } else { "Hyprmate" };
        let tooltip = vec!["".into(), Value::Array("(iiay)".into(), vec![]), title.into(), status::markup(&self.status.lines()).as_str().into()];
        vec![
            ("Category", "ApplicationStatus".into()),
            ("Id", "hyprmate".into()),
            ("Title", "Hyprmate".into()),
            ("Status", "Active".into()),
            ("WindowId", Value::Int(0)),
            ("IconName", "".into()),
            ("IconPixmap", pictures),
            ("ToolTip", Value::Struct(tooltip)),
            ("ItemIsMenu", Value::Bool(false)),
            ("Menu", Value::Path(MENU_PATH.into())),
        ]
    }

    fn entries(&self) -> Vec<(i32, Vec<(&'static str, Value)>)> {
        let mut entries = Vec::new();
        for (id, name) in (AGENTS..).zip(&self.names) {
            let Some(a) = self.status.agents.iter().find(|a| a.name == *name) else { continue };
            let label = match (a.workspace.as_str(), a.waiting) {
                ("", _) => format!("{name}: no workspace yet"),
                (ws, false) => format!("Watch {name} on workspace {ws}"),
                (ws, true) => format!("Watch {name} on workspace {ws} (waits while you use it)"),
            };
            // An underscore marks the next letter as a shortcut.
            entries.push((id, vec![("label", label.replace('_', "__").as_str().into()), ("enabled", Value::Bool(!a.workspace.is_empty()))]));
        }
        entries.push((LINE, vec![("type", "separator".into())]));
        let (id, label) = if self.status.stopped { (RESUME, "Let all agents continue") } else { (STOP, "Stop all agents") };
        entries.push((id, vec![("label", label.into())]));
        entries
    }

    /// With the menu itself, which bars ask for as well.
    fn all_entries(&self) -> impl Iterator<Item = (i32, Vec<(&'static str, Value)>)> {
        std::iter::once((ROOT, root_properties())).chain(self.entries())
    }

    /// Entry `id` with everything below it.
    fn layout(&self, id: i32) -> Option<Value> {
        let node = |id, properties, children| Value::Struct(vec![Value::Int(id), Value::dictionary(properties), Value::Array("v".into(), children)]);
        let mut entries = self.entries().into_iter();
        if id == ROOT {
            let children = entries.map(|(id, properties)| node(id, properties, vec![]).variant()).collect();
            return Some(node(ROOT, root_properties(), children));
        }
        entries.find(|(i, _)| *i == id).map(|(id, properties)| node(id, properties, vec![]))
    }

    fn event(&self, id: &Value, event: &Value) -> Action {
        match id.int() {
            _ if event.text() != "clicked" => Action::Nothing,
            // Not "the other one": the menu may be out of date.
            Some(STOP) => Action::Stop,
            Some(RESUME) => Action::Resume,
            Some(id @ AGENTS..) => self.names.get((id - AGENTS) as usize).map_or(Action::Nothing, |name| Action::Watch(name.clone())),
            _ => Action::Nothing,
        }
    }
}

fn root_properties() -> Vec<(&'static str, Value)> {
    vec![("children-display", "submenu".into())]
}

fn menu_properties() -> Vec<(&'static str, Value)> {
    vec![("Version", Value::Uint(3)), ("TextDirection", "ltr".into()), ("Status", "normal".into()), ("IconThemePath", Value::Array("s".into(), vec![]))]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::Agent;

    fn agent(name: &str, workspace: &str) -> Agent {
        Agent { name: name.into(), workspace: workspace.into(), monitor: "DP-1".into(), color: [1, 2, 3], waiting: false }
    }

    fn status(agents: &[Agent]) -> Status {
        Status { agents: agents.to_vec(), stopped: false }
    }

    fn click(id: i32) -> Message {
        Message::call("", MENU_PATH, MENU, "Event", vec![Value::Int(id), "clicked".into(), Value::Int(0).variant(), Value::Uint(0)])
    }

    #[test]
    fn a_click_never_hits_another_agent() {
        let mut face = Face::new(status(&[agent("a", "1"), agent("b_c", "2")]));
        assert_eq!(face.call(&click(AGENTS + 1)).1, Action::Watch("b_c".into()));
        face.update(status(&[agent("b_c", "2"), agent("d", "")]));
        assert_eq!(face.call(&click(AGENTS + 1)).1, Action::Watch("b_c".into()));
        assert_eq!(face.call(&click(AGENTS + 7)).1, Action::Nothing);
        let entries = face.entries();
        assert_eq!(entries.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [AGENTS + 1, AGENTS + 2, LINE, STOP]);
        assert_eq!(entries[0].1[0].1, "Watch b__c on workspace 2".into());
        assert_eq!(entries[1].1[1].1, Value::Bool(false));
        let all = Message::call("", MENU_PATH, MENU, "GetGroupProperties", vec![Value::Array("i".into(), vec![Value::Int(ROOT), Value::Int(STOP)])]);
        assert_eq!(face.call(&all).0.unwrap()[0].items().len(), 2);
    }

    #[test]
    fn stop_and_continue() {
        let mut face = Face::new(status(&[agent("a", "1")]));
        let activate = Message::call("", ITEM_PATH, ITEM, "Activate", vec![Value::Int(0), Value::Int(0)]);
        assert_eq!((face.call(&activate).1, face.toggle(), face.call(&click(STOP)).1), (Action::Click, Action::Stop, Action::Stop));
        assert_eq!(face.update(status(&[agent("a", "1")])), []);
        let members = |signals: Vec<Message>| signals.into_iter().map(|s| s.member).collect::<Vec<_>>();
        assert_eq!(members(face.update(Status { stopped: true, ..face.status.clone() })), ["NewToolTip", "LayoutUpdated", "NewIcon"]);
        assert_eq!((face.toggle(), face.call(&click(RESUME)).1), (Action::Resume, Action::Resume));
        assert_eq!(face.call(&click(STOP)).1, Action::Stop); // from a menu that was opened before
        assert_eq!(members(face.update(status(&[agent("a", "3")]))).len(), 3);
        assert_eq!(members(face.update(status(&[agent("a", "4")]))).len(), 2); // same colour
    }
}
