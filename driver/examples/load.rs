//! Runs an MCP server through a fixed session against the fake plugin and synthetic pictures, for profilers:
//!
//!     cargo build --release --features synthetic --examples --bins
//!     load ACTS IDLE_SECONDS strace -f -c target/release/hyprmate mcp
//!
//! Prints how long the answers took, and what the process looked like while idle.

#[path = "../tests/common/fake.rs"]
mod fake;

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [acts, idle, program, rest @ ..] = &args[..] else { panic!("usage: load ACTS IDLE_SECONDS PROGRAM [ARGS]") };
    let (acts, idle): (u32, f64) = (acts.parse().unwrap(), idle.parse().unwrap());

    let runtime = std::env::temp_dir().join(format!("hyprmate-load-{}", std::process::id()));
    let dir = runtime.join("hypr/sig");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("hyprland.lock"), format!("{}\nwayland-9\n", std::process::id())).unwrap();
    let _fake = fake::Fake::start(&dir.join(".hyprmate.sock"), fake::Options { width: 1600.0, height: 900.0, scale: 1.6, ..Default::default() });

    let start = Instant::now();
    let mut command = Command::new(program);
    command.args(rest).env("XDG_RUNTIME_DIR", &runtime).env_remove("HYPRLAND_INSTANCE_SIGNATURE");
    if std::env::var_os("HYPRMATE_SYNTHETIC").is_none() {
        command.env("HYPRMATE_SYNTHETIC", "2560x1440");
    }
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    let mut ask = |method: &str, params: Value| {
        writeln!(input, "{}", json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})).unwrap();
        // Some profilers greet on stdout.
        while !line.starts_with('{') {
            line.clear();
            assert!(output.read_line(&mut line).unwrap() > 0, "the server ended");
        }
        assert!(line.contains("\"result\"") && !line.contains("\"isError\":true"), "{line}");
        std::mem::take(&mut line).len()
    };
    ask("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "load", "version": "1"}}));
    println!("first answer after {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
    show(child.id(), "after start");
    ask("tools/list", json!({}));
    ask("tools/call", json!({"name": "attach", "arguments": {"workspace": "2"}}));
    let mut times: Vec<f64> = (0..acts)
        .map(|_| {
            let t = Instant::now();
            ask("tools/call", json!({"name": "act", "arguments": {"actions": [{"action": "click", "x": 300, "y": 200}, {"action": "type", "text": "hello"}]}}));
            t.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    times.sort_by(f64::total_cmp);
    if let Some(best) = times.first() {
        println!("{acts} acts: median {:.2} ms, best {best:.2} ms (40 ms of it are the fake plugin's settle)", times[times.len() / 2]);
    }
    show(child.id(), "after the acts");
    std::thread::sleep(Duration::from_secs_f64(idle));
    show(child.id(), "after idling");
    drop(input);
    println!("{}", child.wait().unwrap());
    let _ = std::fs::remove_dir_all(&runtime);
}

/// Memory, threads, CPU time and wakeups (voluntary switches) of all threads so far.
fn show(pid: u32, when: &str) {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    let field = |s: &str, k: &str| s.lines().find_map(|l| l.strip_prefix(k)).unwrap_or("?").trim().to_string();
    let tasks: Vec<_> = std::fs::read_dir(format!("/proc/{pid}/task")).into_iter().flatten().flatten().collect();
    let wakeups: u64 = tasks.iter().filter_map(|t| field(&std::fs::read_to_string(t.path().join("status")).ok()?, "voluntary_ctxt_switches:").parse::<u64>().ok()).sum();
    let [rss, anon, peak] = ["VmRSS:", "RssAnon:", "VmHWM:"].map(|k| field(&status, k));
    println!("{when}: RSS {rss} (anonymous {anon}), peak {peak}, {} threads, {wakeups} waits", tasks.len());
}
