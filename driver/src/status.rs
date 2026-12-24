//! What the agents are doing, for bars: `hyprmate status --json`, and the symbol of [`crate::tray`].

use crate::instance::Instance;
use crate::plugin::{CLOSED, Client, Error, Reply};
use crate::proto::tidy;
use serde_json::{Value, json};
use std::io::Write;
use std::sync::mpsc;
use std::time::Duration;

const QUICK: Duration = Duration::from_secs(5);
/// How often `--watch` looks for the plugin while it is not loaded.
const RETRY: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq)]
pub struct Agent {
    pub name: String,
    /// As the user knows it; empty without a workspace.
    pub workspace: String,
    pub monitor: String,
    pub color: [u8; 3],
    /// The human uses its workspace.
    pub waiting: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub agents: Vec<Agent>,
    pub stopped: bool,
}

impl Status {
    pub fn parse(r: &Reply) -> Self {
        let agent = |f: &crate::proto::Fields| {
            let color = u32::from_str_radix(f.str("color"), 16).unwrap_or(0xff_7a59).to_be_bytes();
            let text = |key| tidy(f.str(key), 60);
            let ws = text("ws");
            Agent {
                name: text("name"),
                workspace: ws.strip_prefix("name:").unwrap_or(&ws).to_string(),
                monitor: text("monitor"),
                color: [color[1], color[2], color[3]],
                waiting: f.flag("paused"),
            }
        };
        Status { agents: r.rows.iter().map(agent).collect(), stopped: r.fields.flag("stopped") }
    }

    pub fn ask(client: &Client) -> Result<Self, Error> {
        client.call("status", &[], QUICK).map(|r| Self::parse(&r))
    }

    /// One line for every agent.
    pub fn lines(&self) -> Vec<String> {
        let line = |a: &Agent| match (a.workspace.as_str(), a.waiting) {
            ("", _) => format!("{}: no workspace yet", a.name),
            (ws, false) => format!("{}: workspace {ws}", a.name),
            (ws, true) => format!("{}: workspace {ws}, waits while you use it", a.name),
        };
        self.agents.iter().map(line).collect()
    }

    /// `text`, `alt`, `class` and `tooltip` are what a custom module of Waybar wants to have.
    pub fn json(&self) -> Value {
        let state = match (self.stopped, self.agents.is_empty()) {
            (true, _) => "stopped",
            (false, true) => "idle",
            (false, false) => "active",
        };
        let count = self.agents.len();
        let mut tooltip = self.lines();
        if self.stopped {
            tooltip.insert(0, "All agents are stopped".into());
        }
        let agent = |a: &Agent| {
            let [r, g, b] = a.color;
            json!({"name": a.name, "workspace": a.workspace, "monitor": a.monitor, "color": format!("#{r:02x}{g:02x}{b:02x}"), "waiting": a.waiting})
        };
        json!({
            "text": if count == 0 { String::new() } else { count.to_string() },
            "alt": state,
            "class": state,
            "tooltip": markup(&tooltip),
            "stopped": self.stopped,
            "agents": self.agents.iter().map(agent).collect::<Vec<_>>(),
        })
    }
}

/// Lines for a tooltip: bars read it as markup.
pub fn markup(lines: &[String]) -> String {
    lines.join("\n").replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The plugin cannot be reached.
fn off() -> Value {
    json!({"text": "", "alt": "off", "class": "off", "tooltip": "The Hyprmate plugin is not loaded", "stopped": false, "agents": []})
}

/// Prints a line at every change until nobody reads them any more.
pub fn watch() {
    end_with_the_reader();
    let mut last = Value::Null;
    let mut show = |now: Value| {
        if now != last {
            let mut out = std::io::stdout().lock();
            if writeln!(out, "{now}").and_then(|()| out.flush()).is_err() {
                std::process::exit(0);
            }
            last = now;
        }
    };
    loop {
        let _ = follow(&mut |status| show(status.json()));
        show(off());
        std::thread::sleep(RETRY);
    }
}

/// Reports the status now and at every change, until the connection ends.
fn follow(report: &mut dyn FnMut(&Status)) -> Result<(), String> {
    let (tx, events) = mpsc::channel();
    let client = connect(&Instance::find()?, move |open| _ = tx.send(open)).map_err(|e| e.to_string())?;
    subscribe(&client).map_err(|e| e.to_string())?;
    loop {
        report(&Status::ask(&client).map_err(|e| e.to_string())?);
        // Several changes at once need only one question.
        let mut open = events.recv().unwrap_or(false);
        open &= events.try_iter().all(|o| o);
        if !open {
            return Ok(());
        }
    }
}

/// A connection that reports changes of the status after [`subscribe`]: `true`, and `false` when it ends.
pub fn connect(instance: &Instance, changed: impl Fn(bool) + Send + 'static) -> Result<Client, Error> {
    let on_event = move |event: &str, _: &crate::proto::Fields| match event {
        "agents" | "stopped" | "resumed" => changed(true),
        CLOSED => changed(false),
        _ => {}
    };
    Client::connect(&instance.plugin_socket(), Box::new(on_event))
}

pub fn subscribe(client: &Client) -> Result<(), Error> {
    client.call("subscribe", &[("events", "agents".into())], QUICK).map(|_| ())
}

/// A bar that was closed does not end the programs it started, and without a change we would not
/// notice: writing is the only thing that fails.
fn end_with_the_reader() {
    std::thread::spawn(|| {
        let mut out = libc::pollfd { fd: 1, events: 0, revents: 0 };
        loop {
            let n = unsafe { libc::poll(&mut out, 1, -1) };
            if n > 0 {
                std::process::exit(0);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::Fields;

    #[test]
    fn as_text_and_json() {
        let row = |s: &str| Fields::parse(s);
        let rows = vec![row("name=a%3Cb color=ff7a59 ws=name:web monitor=DP-1 paused=1"), row("name=c%0Ad color=x ws= monitor=")];
        let status = Status::parse(&Reply { rows, fields: row("stopped=0") });
        assert_eq!(status.lines(), ["a<b: workspace web, waits while you use it", "c d: no workspace yet"]);
        let json = status.json();
        assert_eq!((&json["text"], &json["alt"], &json["class"]), (&"2".into(), &"active".into(), &"active".into()));
        assert_eq!(json["tooltip"], "a&lt;b: workspace web, waits while you use it\nc d: no workspace yet");
        assert_eq!(json["agents"][0], json!({"name": "a<b", "workspace": "web", "monitor": "DP-1", "color": "#ff7a59", "waiting": true}));

        assert_eq!(Status::default().json()["alt"], "idle");
        let stopped = Status { stopped: true, ..Status::default() }.json();
        assert_eq!((&stopped["alt"], &stopped["text"], &stopped["tooltip"]), (&"stopped".into(), &"".into(), &"All agents are stopped".into()));
        let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(keys(&off()), keys(&stopped));
    }
}
