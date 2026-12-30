//! Client of the plugin socket. One connection is one agent (docs/protocol.md).

use crate::proto::{self, Fields, Message};
use std::collections::HashMap;
use std::fmt;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// Socket missing or nobody listening.
    Unreachable(String),
    /// The connection ended; it is unknown whether the command took effect.
    Closed,
    Timeout(String),
    /// Failed before anything was sent; the text says it all.
    NotSent(String),
    /// The plugin refused: protocol code and message.
    Refused {
        code: String,
        msg: String,
    },
}

impl Error {
    pub fn code(&self) -> &str {
        match self {
            Error::Refused { code, .. } => code,
            _ => "",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Unreachable(e) => write!(f, "the hyprmate plugin is not reachable ({e}). Run `hyprmate doctor` in a terminal, it says what to fix."),
            Error::Closed => write!(f, "the plugin closed the connection (reloaded or Hyprland stopped)"),
            Error::Timeout(c) => write!(f, "the plugin did not answer '{c}' in time"),
            Error::NotSent(e) => f.write_str(e),
            Error::Refused { code, msg } if msg.is_empty() => write!(f, "{code}"),
            Error::Refused { code, msg } => write!(f, "{code}: {msg}"),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub rows: Vec<Fields>,
    pub fields: Fields,
}

struct Slot {
    rows: Vec<Fields>,
    tx: mpsc::SyncSender<Result<Reply, Error>>,
}

/// `None` once the connection is gone.
type Pending = Mutex<Option<HashMap<u64, Slot>>>;

/// Called on the reader thread for every event, and once with [`CLOSED`].
pub type EventHandler = Box<dyn Fn(&str, &Fields) + Send>;

/// Synthetic event: the connection ended.
pub const CLOSED: &str = "closed";

pub struct Client {
    writer: Mutex<UnixStream>,
    pending: Arc<Pending>,
    next: AtomicU64,
}

/// A command that was sent; the answer is still to come.
pub struct Ticket {
    rx: mpsc::Receiver<Result<Reply, Error>>,
    command: String,
}

impl Ticket {
    pub fn wait(self, timeout: Duration) -> Result<Reply, Error> {
        match self.rx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(Error::Timeout(self.command)),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(Error::Closed),
        }
    }
}

impl Client {
    pub fn connect(path: &Path, on_event: EventHandler) -> Result<Self, Error> {
        let stream = UnixStream::connect(path).map_err(|e| Error::Unreachable(format!("{}: {e}", path.display())))?;
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let reader = stream.try_clone().map_err(|e| Error::Unreachable(e.to_string()))?;
        let pending = Arc::new(Mutex::new(Some(HashMap::new())));
        let shared = pending.clone();
        std::thread::Builder::new()
            .name("plugin-reader".into())
            .spawn(move || {
                read_messages(reader, &shared, &on_event);
                *shared.lock().unwrap() = None; // drops the senders, waiting callers get Closed
                on_event(CLOSED, &Fields::default());
            })
            .map_err(|e| Error::Unreachable(e.to_string()))?;
        Ok(Client { writer: Mutex::new(stream), pending, next: AtomicU64::new(1) })
    }

    pub fn is_open(&self) -> bool {
        self.pending.lock().unwrap().is_some()
    }

    pub fn send(&self, command: &str, args: &[(&str, String)]) -> Result<Ticket, Error> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::sync_channel(1);
        self.pending.lock().unwrap().as_mut().ok_or(Error::Closed)?.insert(id, Slot { rows: Vec::new(), tx });
        let line = proto::request(id, command, args);
        let mut writer = self.writer.lock().unwrap();
        if writer.write_all(line.as_bytes()).is_err() {
            // The reader thread may not have noticed yet, and half a line may be on its way.
            let _ = writer.shutdown(std::net::Shutdown::Both);
            *self.pending.lock().unwrap() = None;
            return Err(Error::Closed);
        }
        Ok(Ticket { rx, command: command.to_string() })
    }

    pub fn call(&self, command: &str, args: &[(&str, String)], timeout: Duration) -> Result<Reply, Error> {
        self.send(command, args)?.wait(timeout)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // The reader thread holds a clone of the socket, so closing alone would not end it.
        let _ = self.writer.lock().unwrap().shutdown(std::net::Shutdown::Both);
    }
}

fn read_messages(stream: UnixStream, pending: &Pending, on_event: &EventHandler) {
    let mut reader = BufReader::with_capacity(64 * 1024, stream);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(n) if n > 0 => {}
            _ => return,
        }
        let message = Message::parse(&String::from_utf8_lossy(&line));
        let finish = |id: u64, result: Result<Reply, Error>| {
            let slot = pending.lock().unwrap().as_mut().and_then(|p| p.remove(&id));
            if let Some(slot) = slot {
                let _ = slot.tx.send(result.map(|r| Reply { rows: slot.rows, ..r }));
            }
        };
        match message {
            Some(Message::Event(name, fields)) => on_event(&name, &fields),
            Some(Message::Row(id, fields)) => {
                if let Some(slot) = pending.lock().unwrap().as_mut().and_then(|p| p.get_mut(&id)) {
                    slot.rows.push(fields);
                }
            }
            Some(Message::Ok(id, fields)) => finish(id, Ok(Reply { rows: Vec::new(), fields })),
            Some(Message::Err(id, code, msg)) => finish(id, Err(Error::Refused { code, msg })),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    #[test]
    fn a_failed_write_closes_the_connection() {
        let path = std::env::temp_dir().join(format!("hyprmate-plugin-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        for _ in 0..200 {
            let client = Client::connect(&path, Box::new(|_, _| {})).unwrap();
            drop(listener.accept().unwrap());
            assert_eq!(client.call("windows", &[], Duration::from_secs(5)).unwrap_err(), Error::Closed);
            assert!(!client.is_open());
        }
        std::fs::remove_file(&path).unwrap();
    }
}
