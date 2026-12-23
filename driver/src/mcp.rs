//! MCP server on stdin/stdout. JSON-RPC, one message per line.
//!
//! Every agent name gets its own thread and its own plugin connection: calls of one agent run in
//! order, calls of different agents at the same time.

use crate::agent::{Agent, Config, Shared};
use crate::instance::Instance;
use crate::picture::base64;
use crate::plugin::Client;
use crate::tools::{self, Output};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, mpsc};

const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

struct Job {
    id: Value,
    tool: String,
    args: Value,
}

struct Worker {
    jobs: mpsc::Sender<Job>,
    state: Arc<State>,
}

/// What the reading thread needs to cancel calls of a worker.
struct State {
    shared: Arc<Shared>,
    calls: Mutex<Calls>,
}

#[derive(Default)]
struct Calls {
    running: Option<Value>,
    /// Cancelled ones that have not been answered; they never will be.
    cancelled: Vec<Value>,
    waiting: Vec<Value>,
}

pub fn serve(config: Config) {
    let mut server = Server { config, workers: HashMap::new() };
    let mut input = std::io::stdin().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        match input.read_until(b'\n', &mut line) {
            Ok(n) if n > 0 => {}
            _ => break,
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        match serde_json::from_slice(&line) {
            Ok(Value::Array(batch)) => batch.into_iter().for_each(|m| server.handle(m)),
            Ok(message) => server.handle(message),
            Err(e) => fail(&Value::Null, -32700, &format!("not JSON: {e}")),
        }
    }
    // The client is gone: stop what is running. Closing the connections releases everything.
    server.workers.values().for_each(|w| w.state.shared.cancel());
}

struct Server {
    config: Config,
    workers: HashMap<String, Worker>,
}

impl Server {
    fn handle(&mut self, message: Value) {
        let Some(method) = message["method"].as_str() else { return }; // an answer, we never ask
        let params = &message["params"];
        let Some(id) = message.get("id").filter(|i| !i.is_null()).cloned() else {
            if method == "notifications/cancelled" {
                self.cancel(&params["requestId"]);
            }
            return;
        };
        match method {
            "initialize" => {
                let asked = params["protocolVersion"].as_str().unwrap_or("");
                let version = VERSIONS.iter().find(|v| **v == asked).unwrap_or(&VERSIONS[0]);
                answer(&id, json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "hyprpointer", "title": "hyprpointer", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": tools::INSTRUCTIONS
                }));
            }
            "ping" => answer(&id, json!({})),
            "tools/list" => answer(&id, json!({"tools": tools::list()})),
            "tools/call" => self.call(id, params),
            other => fail(&id, -32601, &format!("unknown method '{other}'")),
        }
    }

    fn call(&mut self, id: Value, params: &Value) {
        let tool = params["name"].as_str().unwrap_or("").to_string();
        if !tools::list().as_array().is_some_and(|l| l.iter().any(|t| t["name"] == tool)) {
            return fail(&id, -32602, &format!("unknown tool '{tool}'"));
        }
        let args = params.get("arguments").cloned().unwrap_or(json!({}));
        let name = match &args["agent"] {
            Value::Null => "claude".to_string(),
            Value::String(s) if !s.trim().is_empty() && s.chars().count() <= 40 => s.trim().to_string(),
            _ => return finish(&id, Output::error("'agent' must be a name of at most 40 characters")),
        };
        if tool == "status" {
            // Not tied to an agent, and must answer while others are busy.
            std::thread::spawn(move || finish(&id, status().map_or_else(Output::error, Output::from)));
            return;
        }
        let worker = self.workers.entry(name.clone()).or_insert_with(|| start_worker(&name, self.config.clone()));
        worker.state.calls.lock().unwrap().waiting.push(id.clone());
        let _ = worker.jobs.send(Job { id, tool, args });
    }

    fn cancel(&self, id: &Value) {
        for w in self.workers.values() {
            let mut calls = w.state.calls.lock().unwrap();
            let running = calls.running.as_ref() == Some(id);
            if running || calls.waiting.contains(id) {
                calls.cancelled.push(id.clone());
            }
            // Still under the lock, so that it cannot hit the agent's next call.
            if running {
                w.state.shared.cancel();
            }
        }
    }
}

fn start_worker(name: &str, config: Config) -> Worker {
    let (jobs, queue) = mpsc::channel::<Job>();
    let mut agent = Agent::new(name, config);
    let state = Arc::new(State { shared: agent.shared.clone(), calls: Mutex::default() });
    let mine = state.clone();
    std::thread::spawn(move || {
        for job in queue {
            {
                let mut calls = mine.calls.lock().unwrap();
                calls.waiting.retain(|i| *i != job.id);
                if let Some(i) = calls.cancelled.iter().position(|i| *i == job.id) {
                    calls.cancelled.remove(i);
                    continue;
                }
                calls.running = Some(job.id.clone());
                mine.shared.update(|s| s.cancelled = false);
            }
            // A bug in one call must not leave the agent without an answer.
            let output = std::panic::catch_unwind(AssertUnwindSafe(|| tools::run(&mut agent, &job.tool, &job.args)))
                .unwrap_or_else(|_| Output::error("internal error in hyprpointer, details are on stderr"));
            let mut calls = mine.calls.lock().unwrap();
            calls.running = None;
            let cancelled = calls.cancelled.iter().position(|i| *i == job.id).map(|i| calls.cancelled.remove(i)).is_some();
            drop(calls);
            if !cancelled {
                finish(&job.id, output);
            }
        }
    });
    Worker { jobs, state }
}

fn status() -> Result<String, String> {
    let instance = Instance::find()?;
    let client = Client::connect(&instance.plugin_socket(), Box::new(|_, _| {})).map_err(|e| e.to_string())?;
    let reply = client.call("status", &[], crate::agent::QUICK).map_err(|e| e.to_string())?;
    Ok(crate::cli::format_status(&reply))
}

fn send(message: &Value) {
    let mut line = serde_json::to_vec(message).expect("serialisable");
    line.push(b'\n');
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(&line).and_then(|_| out.flush());
}

fn answer(id: &Value, result: Value) {
    send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
}

fn fail(id: &Value, code: i32, message: &str) {
    send(&json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}));
}

fn finish(id: &Value, output: Output) {
    let mut content = Vec::new();
    if let Some(p) = output.image {
        content.push(json!({"type": "image", "data": base64(&p.data), "mimeType": p.mime}));
    }
    content.push(json!({"type": "text", "text": output.text}));
    answer(id, json!({"content": content, "isError": output.error}));
}
