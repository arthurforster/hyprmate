//! Command line.

use crate::agent::{Config, FRAME_TIMEOUT};
use crate::capture::{self, Mode};
use crate::instance::Instance;
use crate::plugin::{Client, Reply};
use crate::proto::{coord, tidy};
use crate::status::{self, Status};
use crate::{doctor, mcp, picture, record, setup, view};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

const HELP: &str = "\
hyprmate - AI agents with their own mouse and keyboard in your Hyprland session

  hyprmate setup                        load the plugin in Hyprland and connect Claude Code
      --dry-run        only show what would change
      --undo           take it back
      --config FILE    instead of ~/.config/hypr/hyprland.lua
      --plugin FILE    hyprmate.so, if it is not where the package puts it
  hyprmate mcp                          MCP server on stdin/stdout, started by Claude Code
      --max-edge N     longest side of returned pictures (default 1568, 0 = full size)
      --quality N      JPEG quality 1-100 (default 80)
      --no-tray        no symbol in the bar while agents are connected
  hyprmate view [WORKSPACE | --agent NAME] [--fps N]
                                        live window of a workspace, only watching; q or Esc closes
  hyprmate record WORKSPACE -o FILE.mp4 [--fps N] [--seconds N]
  hyprmate shot WORKSPACE [-o FILE.png | -o -]
  hyprmate status [--json [--watch]]    agents and what they are doing; as JSON for bars, once or at
                                        every change
  hyprmate stop | resume                halt all agents at once | let them continue
  hyprmate doctor                       check the installation

  view, record, shot and mcp also take --everything: with wallpaper, bars and notifications.
  WORKSPACE: 2, web, name:web, special:ai
  Environment: HYPRMATE_MAX_EDGE, HYPRMATE_QUALITY, HYPRMATE_FPS
";

/// Splits arguments into flags with a value, switches and the rest.
struct Args {
    values: Vec<(String, String)>,
    switches: Vec<String>,
    rest: Vec<String>,
}

impl Args {
    fn parse(list: &[String], with_value: &[&str], switches: &[&str]) -> Result<Self, String> {
        let mut out = Args { values: Vec::new(), switches: Vec::new(), rest: Vec::new() };
        let mut it = list.iter();
        while let Some(a) = it.next() {
            let (flag, inline) = match a.split_once('=') {
                Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
                _ => (a.as_str(), None),
            };
            if with_value.contains(&flag) {
                let v = inline.or_else(|| it.next().cloned()).ok_or_else(|| format!("{flag} needs a value"))?;
                out.values.push((flag.to_string(), v));
            } else if switches.contains(&flag) {
                out.switches.push(flag.to_string());
            } else if a.starts_with('-') && a.len() > 1 {
                return Err(format!("unknown option {a}, see hyprmate --help"));
            } else {
                out.rest.push(a.clone());
            }
        }
        Ok(out)
    }

    fn on(&self, switch: &str) -> bool {
        self.switches.iter().any(|s| s == switch)
    }

    fn get(&self, flag: &str) -> Option<&str> {
        self.values.iter().rev().find(|(f, _)| f == flag).map(|(_, v)| v.as_str())
    }

    /// Value of a flag, else of an environment variable, else the default.
    fn number<T: std::str::FromStr>(&self, flag: &str, env: &str, default: T) -> Result<T, String> {
        let from_env = std::env::var(env).ok().filter(|s| !s.is_empty());
        match self.get(flag).map(str::to_string).or(from_env) {
            Some(s) => s.parse().map_err(|_| format!("{flag}: '{s}' is not a valid number")),
            None => Ok(default),
        }
    }

    /// Not "nan", "inf" or below zero, which `f64` would take.
    fn positive(&self, flag: &str, env: &str, default: f64) -> Result<f64, String> {
        let n = self.number(flag, env, default)?;
        if n.is_finite() && n >= 0.0 { Ok(n) } else { Err(format!("{flag}: '{n}' is not a valid number")) }
    }

    fn mode(&self) -> Mode {
        if self.on("--everything") { Mode::Everything } else { Mode::Windows }
    }

    fn only(&self) -> Result<&str, String> {
        match &self.rest[..] {
            [one] => Ok(one),
            [] => Err("which workspace? e.g. 2 or name:web".into()),
            _ => Err("only one workspace, please".into()),
        }
    }
}

pub fn run(args: Vec<String>) -> ExitCode {
    let (command, rest) = args.split_first().map_or(("help", &[][..]), |(c, r)| (c.as_str(), r));
    match dispatch(command, rest) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("hyprmate: {e}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(command: &str, rest: &[String]) -> Result<bool, String> {
    const EVERYTHING: &[&str] = &["--everything"];
    match command {
        "mcp" => {
            let a = Args::parse(rest, &["--max-edge", "--quality"], &["--everything", "--no-tray"])?;
            let max_edge = a.number("--max-edge", "HYPRMATE_MAX_EDGE", 1568)?;
            let quality = a.number("--quality", "HYPRMATE_QUALITY", 80u8)?.clamp(1, 100);
            mcp::serve(Config { max_edge, quality, mode: a.mode(), tray: !a.on("--no-tray") });
        }
        "view" => {
            let a = Args::parse(rest, &["--agent", "--fps"], EVERYTHING)?;
            let instance = Instance::find()?;
            let fps = a.positive("--fps", "HYPRMATE_FPS", 30.0)?;
            let (workspace, agent) = match a.get("--agent") {
                Some(name) => (agent_workspace(&instance, name)?, Some(name.to_string())),
                None if a.rest.is_empty() => some_workspace(&instance)?,
                None => (a.only()?.to_string(), None),
            };
            view::run(instance, view::Options { workspace, agent, fps, mode: a.mode() })?;
        }
        "record" => {
            let a = Args::parse(rest, &["-o", "--output", "--fps", "--seconds"], EVERYTHING)?;
            let output = a.get("-o").or(a.get("--output")).ok_or("where to? -o file.mp4")?;
            let options = record::Options {
                workspace: a.only()?.to_string(),
                output: PathBuf::from(output),
                fps: a.number("--fps", "HYPRMATE_FPS", 30u32)?.clamp(1, 240),
                seconds: a.get("--seconds").map(|_| a.positive("--seconds", "", 0.0)).transpose()?,
                mode: a.mode(),
            };
            record::run(Instance::find()?, options)?;
        }
        "shot" => {
            let a = Args::parse(rest, &["-o", "--output"], EVERYTHING)?;
            let ws = Instance::find()?.workspace(a.only()?)?;
            let default = format!("hyprmate-{}.png", ws.name.replace(['/', ':'], "-"));
            shot(ws, a.get("-o").or(a.get("--output")).unwrap_or(&default), a.mode())?;
        }
        "status" => {
            let a = Args::parse(rest, &[], &["--json", "--watch"])?;
            match (a.on("--json"), a.on("--watch")) {
                (true, true) => status::watch(),
                (true, false) => println!("{}", Status::parse(&ask_plugin("status")?).json()),
                (false, true) => return Err("--watch needs --json".into()),
                (false, false) => print!("{}", format_status(&ask_plugin("status")?)),
            }
        }
        "stop" => {
            ask_plugin("stop")?;
            println!("All agents are stopped. `hyprmate resume` lets them continue.");
        }
        "resume" => {
            ask_plugin("resume")?;
            println!("Agents may work again.");
        }
        "setup" => {
            let a = Args::parse(rest, &["--config", "--plugin"], &["--dry-run", "--undo"])?;
            if let Some(extra) = a.rest.first() {
                return Err(format!("setup does not know '{extra}', see hyprmate --help"));
            }
            let file = |flag: &str| a.get(flag).map(PathBuf::from);
            return setup::run(&setup::Options { undo: a.on("--undo"), dry_run: a.on("--dry-run"), config: file("--config"), plugin: file("--plugin") });
        }
        "doctor" => return Ok(doctor::run()),
        "version" | "--version" | "-V" => println!("hyprmate {}", env!("CARGO_PKG_VERSION")),
        "help" | "--help" | "-h" => print!("{HELP}"),
        other => return Err(format!("unknown command '{other}', see hyprmate --help")),
    }
    Ok(true)
}

fn plugin(instance: &Instance) -> Result<Client, String> {
    Client::connect(&instance.plugin_socket(), Box::new(|_, _| {})).map_err(|e| e.to_string())
}

fn ask_plugin(command: &str) -> Result<Reply, String> {
    plugin(&Instance::find()?)?.call(command, &[], Duration::from_secs(5)).map_err(|e| e.to_string())
}

pub fn format_status(r: &Reply) -> String {
    let mut out = String::new();
    if r.fields.flag("stopped") {
        out.push_str("STOPPED by the user (hyprmate resume lets agents continue)\n");
    }
    if r.rows.is_empty() {
        out.push_str("no agents\n");
    }
    for a in &r.rows {
        let state = if a.flag("paused") {
            "paused"
        } else if a.flag("busy") {
            "working"
        } else {
            "idle"
        };
        let text = |k| tidy(a.str(k), 40);
        let ws = Some(text("ws")).filter(|w| !w.is_empty()).unwrap_or("-".into());
        let at = |k| a.num(k).map(coord).unwrap_or_default();
        out.push_str(&format!("{:<20} workspace {:<12} {:<12} pointer {},{}  {state}\n", text("name"), ws, text("monitor"), at("x"), at("y")));
    }
    out
}

fn agent_workspace(instance: &Instance, name: &str) -> Result<String, String> {
    let status = plugin(instance)?.call("status", &[], Duration::from_secs(5)).map_err(|e| e.to_string())?;
    let row = status.rows.iter().find(|r| r.str("name") == name).ok_or_else(|| {
        let names: Vec<String> = status.rows.iter().map(|r| tidy(r.str("name"), 40)).collect();
        format!("there is no agent '{name}' (connected: {})", if names.is_empty() { "none".into() } else { names.join(", ") })
    })?;
    row.get("ws").filter(|w| !w.is_empty()).map(str::to_string).ok_or_else(|| format!("agent '{name}' has no workspace"))
}

/// `view` without arguments: the workspace of the only agent.
fn some_workspace(instance: &Instance) -> Result<(String, Option<String>), String> {
    let status = plugin(instance)?.call("status", &[], Duration::from_secs(5)).map_err(|e| e.to_string())?;
    let working: Vec<_> = status.rows.iter().filter(|r| !r.str("ws").is_empty()).collect();
    match working[..] {
        [one] => Ok((one.str("ws").to_string(), Some(one.str("name").to_string()))),
        [] => Err("no agent has a workspace; name one: hyprmate view 2".into()),
        _ => Err(format!("which one? --agent {}", working.iter().map(|r| tidy(r.str("name"), 40)).collect::<Vec<_>>().join(" | --agent "))),
    }
}

fn shot(ws: crate::instance::Workspace, output: &str, mode: Mode) -> Result<(), String> {
    let instance = Instance::find()?;
    let mut source = capture::open(&instance, ws.target(), mode).map_err(|e| e.to_string())?;
    source.grab(FRAME_TIMEOUT).map_err(|e| e.to_string())?;
    let frame = source.frame().ok_or("no picture")?;
    let png = picture::frame_png(&frame)?;
    if output == "-" {
        return std::io::stdout().write_all(&png).map_err(|e| e.to_string());
    }
    std::fs::write(output, &png).map_err(|e| format!("{output}: {e}"))?;
    println!("{output} ({}x{}{})", frame.width, frame.height, if picture::is_blank(&frame) { ", nothing on it: no windows, or the screen is locked" } else { "" });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::Fields;

    #[test]
    fn status_is_safe_for_terminals() {
        let row = Fields::parse("name=a%1B%5D0;x%07 ws=name:%1B%5B2J monitor=M%0A1 x=1 y=2 busy=1");
        let text = format_status(&Reply { rows: vec![row], fields: Fields::default() });
        assert!(text.contains("a ]0;x") && text.contains("name: [2J") && text.contains("M 1") && text.ends_with("working\n"), "{text:?}");
        assert!(!text.trim_end().contains(char::is_control), "{text:?}");
    }

    #[test]
    fn arguments() {
        let list = |s: &str| s.split(' ').map(str::to_string).collect::<Vec<_>>();
        let a = Args::parse(&list("2 -o out.png --fps=12 --everything"), &["-o", "--fps"], &["--everything"]).unwrap();
        assert_eq!((a.only().unwrap(), a.get("-o"), a.mode()), ("2", Some("out.png"), Mode::Everything));
        assert_eq!(a.number("--fps", "HP_NOT_SET", 30.0).unwrap(), 12.0);
        assert_eq!(a.number("--nix", "HP_NOT_SET", 30).unwrap(), 30);
        for (given, good) in [("0.5", true), ("nan", false), ("inf", false), ("-1", false), ("x", false)] {
            let a = Args::parse(&list(&format!("--fps={given}")), &["--fps"], &[]).unwrap();
            assert_eq!(a.positive("--fps", "HP_NOT_SET", 30.0).is_ok(), good, "{given}");
        }
        assert!(Args::parse(&list("--what"), &[], &[]).is_err());
        assert!(Args::parse(&list("-o"), &["-o"], &[]).is_err());
    }
}
