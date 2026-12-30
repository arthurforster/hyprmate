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

/// Since this version there is no `initialize`; every request says which version it speaks.
const MODERN: &str = "2026-07-28";
/// Versions that start with `initialize`, newest first.
const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// Each agent has two threads and a frame buffer.
const MAX_AGENTS: usize = 32;

// JSON-RPC error codes, the last one from MCP.
const NOT_JSON: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const UNKNOWN_METHOD: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const UNSUPPORTED_VERSION: i32 = -32022;

/// Where an answer goes.
#[derive(Clone)]
struct Request {
    id: Value,
    modern: bool,
}

struct Job {
    request: Request,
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

/// Ids of calls that will be answered. Cancelling removes them.
#[derive(Default)]
struct Calls {
    running: Option<Value>,
    waiting: Vec<Value>,
}

pub fn serve(config: Config) {
    let mut server = Server { config, workers: HashMap::new() };
    let mut input = std::io::stdin().lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        line.shrink_to(64 * 1024);
        match input.read_until(b'\n', &mut line) {
            Ok(n) if n > 0 => {}
            _ => break,
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        match serde_json::from_slice(&line) {
            // Batches were part of 2025-03-26 only.
            Ok(Value::Array(batch)) if !batch.is_empty() => batch.into_iter().for_each(|m| server.handle(m)),
            Ok(message) => server.handle(message),
            Err(e) => fail(&Value::Null, NOT_JSON, &format!("not JSON: {e}")),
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
    fn handle(&mut self, mut message: Value) {
        let params = message.get_mut("params").map_or(Value::Null, Value::take);
        let id = message.get("id").cloned();
        let Some(method) = message["method"].as_str() else {
            // We never ask, so an answer is not for us.
            if message.get("result").or(message.get("error")).is_none() {
                fail(&Value::Null, INVALID_REQUEST, "this is not a request");
            }
            return;
        };
        let id = match id {
            Some(id @ (Value::String(_) | Value::Number(_))) => id,
            Some(_) => return fail(&Value::Null, INVALID_REQUEST, "'id' must be a string or a number"),
            None => {
                if method == "notifications/cancelled" {
                    self.cancel(&params["requestId"]);
                }
                return;
            }
        };
        let request = match era(&id, &params) {
            Ok(modern) => Request { id, modern },
            Err(()) => return,
        };
        match method {
            "initialize" => {
                let asked = params["protocolVersion"].as_str().unwrap_or("");
                let version = LEGACY.iter().find(|v| **v == asked).unwrap_or(&LEGACY[0]);
                let mut result = about();
                result["protocolVersion"] = (*version).into();
                result["serverInfo"] = server_info();
                answer(&request, result);
            }
            "server/discover" if request.modern => {
                let mut result = about();
                result["supportedVersions"] = std::iter::once(MODERN).chain(LEGACY).collect();
                answer(&request, cacheable(result));
            }
            "ping" if !request.modern => answer(&request, json!({})),
            "tools/list" => {
                let list = json!({"tools": tools::list()});
                answer(&request, if request.modern { cacheable(list) } else { list });
            }
            "tools/call" => self.call(request, params),
            other => fail(&request.id, UNKNOWN_METHOD, &format!("unknown method '{other}'")),
        }
    }

    fn call(&mut self, request: Request, mut params: Value) {
        let tool = params["name"].as_str().unwrap_or("").to_string();
        if !tools::NAMES.contains(&tool.as_str()) {
            return fail(&request.id, INVALID_PARAMS, &format!("unknown tool '{tool}'"));
        }
        let args = match params["arguments"].take() {
            Value::Null => json!({}),
            args @ Value::Object(_) => args,
            _ => return fail(&request.id, INVALID_PARAMS, "'arguments' must be an object"),
        };
        let name = match &args["agent"] {
            Value::Null => "claude".to_string(),
            Value::String(s) if !s.trim().is_empty() && s.chars().count() <= 40 => s.trim().to_string(),
            _ => return finish(&request, Output::error("'agent' must be a name of at most 40 characters")),
        };
        if tool == "status" {
            // Not tied to an agent, and must answer while others are busy.
            std::thread::spawn(move || finish(&request, status().map_or_else(Output::error, Output::from)));
            return;
        }
        if self.workers.len() >= MAX_AGENTS && !self.workers.contains_key(&name) {
            return finish(&request, Output::error(format!("there are already {MAX_AGENTS} agents, use one of their names")));
        }
        let worker = self.workers.entry(name.clone()).or_insert_with(|| start_worker(&name, self.config.clone()));
        worker.state.calls.lock().unwrap().waiting.push(request.id.clone());
        let _ = worker.jobs.send(Job { request, tool, args });
    }

    fn cancel(&self, id: &Value) {
        for w in self.workers.values() {
            let mut calls = w.state.calls.lock().unwrap();
            calls.waiting.retain(|i| i != id);
            // Still under the lock, so that it cannot hit the agent's next call.
            if calls.running.take_if(|i| i == id).is_some() {
                w.state.shared.cancel();
            }
        }
    }
}

/// Whether a request speaks the [`MODERN`] protocol. Answers it if it does not say so properly.
fn era(id: &Value, params: &Value) -> Result<bool, ()> {
    let meta = &params["_meta"];
    match &meta["io.modelcontextprotocol/protocolVersion"] {
        Value::Null => Ok(false),
        Value::String(v) if v == MODERN => {
            if !meta["io.modelcontextprotocol/clientCapabilities"].is_object() {
                fail(id, INVALID_PARAMS, "'io.modelcontextprotocol/clientCapabilities' is missing in '_meta'");
                return Err(());
            }
            Ok(true)
        }
        Value::String(v) if LEGACY.contains(&v.as_str()) => Ok(false),
        other => {
            let supported: Vec<&str> = std::iter::once(MODERN).chain(LEGACY).collect();
            let error = json!({"code": UNSUPPORTED_VERSION, "message": "Unsupported protocol version", "data": {"supported": supported, "requested": other}});
            send(&json!({"jsonrpc": "2.0", "id": id, "error": error}));
            Err(())
        }
    }
}

fn start_worker(name: &str, config: Config) -> Worker {
    let (jobs, queue) = mpsc::channel::<Job>();
    let mut agent = Agent::new(name, config);
    let state = Arc::new(State { shared: agent.shared.clone(), calls: Mutex::default() });
    let mine = state.clone();
    std::thread::spawn(move || {
        for Job { request, tool, args } in queue {
            {
                let mut calls = mine.calls.lock().unwrap();
                let Some(i) = calls.waiting.iter().position(|i| *i == request.id) else { continue };
                calls.running = Some(calls.waiting.remove(i));
                mine.shared.update(|s| s.cancelled = false);
            }
            // A bug in one call must not leave the agent without an answer.
            let output = std::panic::catch_unwind(AssertUnwindSafe(|| tools::run(&mut agent, &tool, &args)))
                .unwrap_or_else(|_| Output::error("internal error in hyprmate, details are on stderr"));
            let wanted = mine.calls.lock().unwrap().running.take().is_some();
            if wanted {
                finish(&request, output);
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

fn server_info() -> Value {
    json!({"name": "hyprmate", "title": "Hyprmate", "version": env!("CARGO_PKG_VERSION")})
}

fn about() -> Value {
    json!({"capabilities": {"tools": {}}, "instructions": tools::INSTRUCTIONS})
}

/// Nothing here changes while the server runs.
fn cacheable(mut result: Value) -> Value {
    result["ttlMs"] = 3_600_000.into();
    result["cacheScope"] = "public".into();
    result
}

fn send(message: &Value) {
    let mut line = serde_json::to_vec(message).expect("serialisable");
    write_line(&mut line);
}

fn write_line(line: &mut Vec<u8>) {
    line.push(b'\n');
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(line).and_then(|_| out.flush());
}

fn answer(to: &Request, mut result: Value) {
    if to.modern {
        result["resultType"] = "complete".into();
        result["_meta"] = json!({"io.modelcontextprotocol/serverInfo": server_info()});
    }
    send(&json!({"jsonrpc": "2.0", "id": to.id, "result": result}));
}

fn fail(id: &Value, code: i32, message: &str) {
    send(&json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}));
}

/// Answers a tool call. Pictures are large, so the line is put together without copies of them.
fn finish(to: &Request, output: Output) {
    let mut line = format!("{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{{\"content\":[", to.id).into_bytes();
    if let Some(p) = &output.image {
        line.reserve(p.data.len() / 3 * 4 + output.text.len() + 512);
        line.extend_from_slice(b"{\"type\":\"image\",\"data\":\"");
        base64(&p.data, &mut line);
        let _ = write!(line, "\",\"mimeType\":\"{}\"}},", p.mime);
    }
    let _ = write!(line, "{}],\"isError\":{}", json!({"type": "text", "text": output.text}), output.error);
    if to.modern {
        let _ = write!(line, ",\"resultType\":\"complete\",\"_meta\":{}", json!({"io.modelcontextprotocol/serverInfo": server_info()}));
    }
    line.extend_from_slice(b"}}");
    write_line(&mut line);
}
