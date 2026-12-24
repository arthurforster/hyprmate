//! The little bit of D-Bus that the symbol in the bar needs: one connection to the session bus,
//! messages in and out, no waiting for answers. A complete library would double the program.
//!
//! Format: <https://dbus.freedesktop.org/doc/dbus-specification.html>

use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::path::PathBuf;
use std::time::Duration;

/// Far more than anybody sends to a symbol.
const MAX_MESSAGE: usize = 1024 * 1024;
/// The specification allows 32 arrays in 32 structs.
const MAX_DEPTH: usize = 64;
/// All computers that Hyprland runs on.
const LITTLE_ENDIAN: u8 = b'l';

pub const CALL: u8 = 1;
pub const RETURN: u8 = 2;
pub const ERROR: u8 = 3;
pub const SIGNAL: u8 = 4;

const NO_REPLY: u8 = 1;
const NO_AUTO_START: u8 = 2;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Byte(u8),
    Bool(bool),
    Int(i32),
    Uint(u32),
    Text(String),
    Path(String),
    Signature(String),
    Variant(Box<Value>),
    /// Signature of the elements, and the elements.
    Array(String, Vec<Value>),
    /// An array of bytes.
    Bytes(Vec<u8>),
    Struct(Vec<Value>),
    /// An element of a dictionary.
    Entry(Box<(Value, Value)>),
    /// 16 and 64 bit numbers, only read and never used.
    Other,
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Text(s.into())
    }
}

impl Value {
    pub fn variant(self) -> Self {
        Value::Variant(Box::new(self))
    }

    /// `a{sv}`
    pub fn dictionary(entries: Vec<(&str, Value)>) -> Self {
        Value::Array("{sv}".into(), entries.into_iter().map(|(k, v)| Value::Entry(Box::new((k.into(), v.variant())))).collect())
    }

    pub fn text(&self) -> &str {
        match self {
            Value::Text(s) | Value::Path(s) => s,
            _ => "",
        }
    }

    pub fn int(&self) -> Option<i32> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn items(&self) -> &[Value] {
        match self {
            Value::Array(_, v) | Value::Struct(v) => v,
            _ => &[],
        }
    }

    pub fn signature(&self) -> String {
        match self {
            Value::Byte(_) => "y".into(),
            Value::Bool(_) => "b".into(),
            Value::Int(_) => "i".into(),
            Value::Uint(_) => "u".into(),
            Value::Text(_) => "s".into(),
            Value::Path(_) => "o".into(),
            Value::Signature(_) => "g".into(),
            Value::Variant(_) => "v".into(),
            Value::Array(of, _) => format!("a{of}"),
            Value::Bytes(_) => "ay".into(),
            Value::Struct(v) => format!("({})", signature(v)),
            Value::Entry(e) => format!("{{{}{}}}", e.0.signature(), e.1.signature()),
            Value::Other => unreachable!("only read, never sent"),
        }
    }
}

fn signature(values: &[Value]) -> String {
    values.iter().map(Value::signature).collect()
}

/// Every value starts at a multiple of this, counted from the start of the message.
fn alignment(signature: &str) -> usize {
    match signature.as_bytes().first() {
        Some(b'y' | b'g' | b'v') => 1,
        Some(b'n' | b'q') => 2,
        Some(b'x' | b't' | b'd' | b'(' | b'{') => 8,
        _ => 4,
    }
}

// ---------------------------------------------------------------- writing

fn pad(out: &mut Vec<u8>, to: usize) {
    out.resize(out.len().next_multiple_of(to), 0);
}

fn put_u32(out: &mut Vec<u8>, n: u32) {
    pad(out, 4);
    out.extend(n.to_le_bytes());
}

fn put(out: &mut Vec<u8>, value: &Value) {
    match value {
        Value::Byte(b) => out.push(*b),
        Value::Bool(b) => put_u32(out, u32::from(*b)),
        Value::Int(i) => put_u32(out, i.cast_unsigned()),
        Value::Uint(u) => put_u32(out, *u),
        Value::Text(s) | Value::Path(s) => {
            put_u32(out, s.len() as u32);
            out.extend(s.as_bytes());
            out.push(0);
        }
        Value::Signature(s) => {
            out.push(s.len() as u8);
            out.extend(s.as_bytes());
            out.push(0);
        }
        Value::Variant(v) => {
            put(out, &Value::Signature(v.signature()));
            put(out, v);
        }
        Value::Bytes(b) => {
            put_u32(out, b.len() as u32);
            out.extend(b);
        }
        Value::Array(of, list) => {
            put_u32(out, 0);
            let length = out.len() - 4;
            pad(out, alignment(of));
            let start = out.len();
            list.iter().for_each(|v| put(out, v));
            let size = (out.len() - start) as u32;
            out[length..length + 4].copy_from_slice(&size.to_le_bytes());
        }
        Value::Struct(list) => {
            pad(out, 8);
            list.iter().for_each(|v| put(out, v));
        }
        Value::Entry(e) => {
            pad(out, 8);
            put(out, &e.0);
            put(out, &e.1);
        }
        Value::Other => unreachable!("only read, never sent"),
    }
}

// ---------------------------------------------------------------- reading

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let part = self.data.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(part)
    }

    fn align(&mut self, to: usize) -> Option<()> {
        self.take(self.at.next_multiple_of(to) - self.at).map(|_| ())
    }

    fn u32(&mut self) -> Option<u32> {
        self.align(4)?;
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn string(&mut self, length: usize) -> Option<String> {
        let text = String::from_utf8(self.take(length)?.to_vec()).ok()?;
        self.take(1)?;
        Some(text)
    }

    /// Reads one value and removes its type from the front of `signature`.
    fn value(&mut self, signature: &mut &str, depth: usize) -> Option<Value> {
        if depth > MAX_DEPTH {
            return None;
        }
        let this = *signature;
        let kind = *this.as_bytes().first()?;
        *signature = this.get(1..)?;
        self.align(alignment(this))?;
        Some(match kind {
            b'y' => Value::Byte(self.take(1)?[0]),
            b'b' => Value::Bool(self.u32()? != 0),
            b'i' => Value::Int(self.u32()?.cast_signed()),
            b'u' | b'h' => Value::Uint(self.u32()?),
            b'n' | b'q' => self.take(2).map(|_| Value::Other)?,
            b'x' | b't' | b'd' => self.take(8).map(|_| Value::Other)?,
            b's' | b'o' => {
                let length = self.u32()? as usize;
                let text = self.string(length)?;
                if kind == b's' { Value::Text(text) } else { Value::Path(text) }
            }
            b'g' => {
                let length = self.take(1)?[0] as usize;
                Value::Signature(self.string(length)?)
            }
            b'v' => {
                let length = self.take(1)?[0] as usize;
                let inner = self.string(length)?;
                let mut rest = inner.as_str();
                let value = self.value(&mut rest, depth + 1)?;
                rest.is_empty().then(|| value.variant())?
            }
            b'a' => {
                let length = self.u32()? as usize;
                let of = &this[1..1 + type_length(&this[1..], depth)?];
                *signature = &this[1 + of.len()..];
                self.align(alignment(of))?;
                let end = self.at.checked_add(length).filter(|end| *end <= self.data.len())?;
                if of == "y" {
                    return self.take(length).map(|b| Value::Bytes(b.to_vec()));
                }
                let mut list = Vec::new();
                while self.at < end {
                    list.push(self.value(&mut { of }, depth + 1)?);
                }
                (self.at == end).then(|| Value::Array(of.to_string(), list))?
            }
            b'(' => {
                let mut list = Vec::new();
                while !signature.starts_with(')') {
                    list.push(self.value(signature, depth + 1)?);
                }
                *signature = &signature[1..];
                // Without a size, an array of them would never end.
                (!list.is_empty()).then_some(Value::Struct(list))?
            }
            b'{' => {
                let entry = (self.value(signature, depth + 1)?, self.value(signature, depth + 1)?);
                *signature = signature.strip_prefix('}')?;
                Value::Entry(Box::new(entry))
            }
            _ => return None,
        })
    }
}

/// Length of the first complete type in a signature.
fn type_length(signature: &str, depth: usize) -> Option<usize> {
    if depth > MAX_DEPTH {
        return None;
    }
    let close = match signature.as_bytes().first()? {
        b'a' => return Some(1 + type_length(signature.get(1..)?, depth + 1)?),
        b'(' => b')',
        b'{' => b'}',
        c if c.is_ascii_lowercase() => return Some(1),
        _ => return None,
    };
    let mut at = 1;
    while *signature.as_bytes().get(at)? != close {
        at += type_length(signature.get(at..)?, depth + 1)?;
    }
    Some(at + 1)
}

// ---------------------------------------------------------------- messages

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub kind: u8,
    pub flags: u8,
    pub serial: u32,
    /// The serial that this answers.
    pub reply_to: u32,
    pub path: String,
    pub interface: String,
    pub member: String,
    pub error: String,
    pub destination: String,
    pub sender: String,
    pub body: Vec<Value>,
}

impl Message {
    pub fn call(destination: &str, path: &str, interface: &str, member: &str, body: Vec<Value>) -> Self {
        let text = str::to_string;
        Message { kind: CALL, destination: text(destination), path: text(path), interface: text(interface), member: text(member), body, ..Self::default() }
    }

    pub fn signal(path: &str, interface: &str, member: &str, body: Vec<Value>) -> Self {
        Message { kind: SIGNAL, ..Self::call("", path, interface, member, body) }
    }

    pub fn wants_answer(&self) -> bool {
        self.kind == CALL && self.flags & NO_REPLY == 0
    }

    pub fn answer(&self, body: Vec<Value>) -> Self {
        Message { kind: RETURN, flags: NO_REPLY, reply_to: self.serial, destination: self.sender.clone(), body, ..Self::default() }
    }

    pub fn refuse(&self, error: &str, text: &str) -> Self {
        Message { kind: ERROR, error: error.into(), ..self.answer(vec![text.into()]) }
    }

    /// Argument `n`; something harmless if it is missing.
    pub fn arg(&self, n: usize) -> &Value {
        self.body.get(n).unwrap_or(&Value::Other)
    }

    fn encode(&self) -> Vec<u8> {
        let mut body = Vec::new();
        self.body.iter().for_each(|v| put(&mut body, v));
        let path = Value::Path(self.path.clone());
        let mut fields = vec![(1, path)];
        fields.extend([(2, &self.interface), (3, &self.member), (4, &self.error), (6, &self.destination)].map(|(n, s)| (n, s.as_str().into())));
        fields.push((8, Value::Signature(signature(&self.body))));
        fields.retain(|(_, v)| !matches!(v, Value::Text(s) | Value::Path(s) | Value::Signature(s) if s.is_empty()));
        if self.reply_to != 0 {
            fields.push((5, Value::Uint(self.reply_to)));
        }
        let mut out = vec![LITTLE_ENDIAN, self.kind, self.flags, 1];
        put_u32(&mut out, body.len() as u32);
        put_u32(&mut out, self.serial);
        put(&mut out, &Value::Array("(yv)".into(), fields.into_iter().map(|(n, v)| Value::Struct(vec![Value::Byte(n), v.variant()])).collect()));
        pad(&mut out, 8);
        out.extend(body);
        out
    }

    /// Length of the whole message from its first 16 bytes.
    fn length(head: &[u8; 16]) -> Option<usize> {
        let number = |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]) as usize;
        let length = (16 + number(12)).next_multiple_of(8) + number(4);
        (head[0] == LITTLE_ENDIAN && head[3] == 1 && length <= MAX_MESSAGE).then_some(length)
    }

    fn decode(data: &[u8]) -> Option<Self> {
        let mut r = Reader { data, at: 4 };
        let mut m = Message { kind: data[1], flags: data[2], ..Self::default() };
        let size = r.u32()? as usize;
        m.serial = r.u32()?;
        let mut types = String::new();
        for field in r.value(&mut "a(yv)", 0)?.items() {
            let [Value::Byte(code), Value::Variant(value)] = field.items() else { return None };
            match (code, &**value) {
                (1, Value::Path(s)) => m.path = s.clone(),
                (2, Value::Text(s)) => m.interface = s.clone(),
                (3, Value::Text(s)) => m.member = s.clone(),
                (4, Value::Text(s)) => m.error = s.clone(),
                (5, Value::Uint(n)) => m.reply_to = *n,
                (6, Value::Text(s)) => m.destination = s.clone(),
                (7, Value::Text(s)) => m.sender = s.clone(),
                (8, Value::Signature(s)) => types = s.clone(),
                _ => {}
            }
        }
        r.align(8)?;
        let mut body = Reader { data: r.take(size)?, at: 0 };
        let mut types = types.as_str();
        while !types.is_empty() {
            m.body.push(body.value(&mut types, 0)?);
        }
        Some(m)
    }
}

// ---------------------------------------------------------------- connection

/// Where the session bus listens. Programs started without the session's environment find it too.
/// The variable may also be from a session that has ended.
fn addresses(from_env: &str) -> Vec<SocketAddr> {
    let address = |one: &str| {
        let (key, value) = one.strip_prefix("unix:")?.split(',').find_map(|part| part.split_once('=').filter(|(k, _)| ["path", "abstract"].contains(k)))?;
        let value = crate::proto::decode(value);
        if key == "path" { SocketAddr::from_pathname(PathBuf::from(value)).ok() } else { SocketAddr::from_abstract_name(value).ok() }
    };
    let default = SocketAddr::from_pathname(crate::instance::runtime_dir().join("bus")).ok();
    from_env.split(';').filter_map(address).chain(default).collect()
}

pub struct Bus {
    stream: UnixStream,
    serial: u32,
}

impl AsRawFd for Bus {
    fn as_raw_fd(&self) -> RawFd {
        self.stream.as_raw_fd()
    }
}

impl Bus {
    pub fn session() -> Result<Self> {
        let from_env = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default();
        let stream = addresses(&from_env).iter().find_map(|a| UnixStream::connect_addr(a).ok());
        Self::start(stream.ok_or_else(|| Error::new(ErrorKind::NotFound, "no session bus"))?)
    }

    fn start(mut stream: UnixStream) -> Result<Self> {
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        let uid: String = unsafe { libc::getuid() }.to_string().bytes().map(|b| format!("{b:02x}")).collect();
        stream.write_all(format!("\0AUTH EXTERNAL {uid}\r\n").as_bytes())?;
        // One by one: what follows the line is not ours to read yet.
        let mut line = Vec::new();
        while !line.ends_with(b"\r\n") && line.len() < 1000 {
            let mut byte = [0];
            stream.read_exact(&mut byte)?;
            line.push(byte[0]);
        }
        if !line.starts_with(b"OK ") {
            return Err(Error::new(ErrorKind::PermissionDenied, "the session bus refused us"));
        }
        stream.write_all(b"BEGIN\r\n")?;
        let mut bus = Bus { stream, serial: 0 };
        bus.ask_bus("Hello", vec![])?;
        Ok(bus)
    }

    /// Returns the serial, by which an answer can be recognised.
    pub fn send(&mut self, mut m: Message) -> Result<u32> {
        self.serial += 1;
        m.serial = self.serial;
        self.stream.write_all(&m.encode())?;
        Ok(self.serial)
    }

    /// A call to the bus itself.
    pub fn ask_bus(&mut self, member: &str, body: Vec<Value>) -> Result<u32> {
        self.send(Message::call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", member, body))
    }

    /// A call whose answer nobody needs, and that must not start a program.
    pub fn tell(&mut self, m: Message) -> Result<u32> {
        self.send(Message { flags: NO_REPLY | NO_AUTO_START, ..m })
    }

    /// The next message; waits for it, at most as long as the timeout of the socket.
    pub fn receive(&mut self) -> Result<Message> {
        let broken = || Error::new(ErrorKind::InvalidData, "not a D-Bus message");
        let mut head = [0; 16];
        self.stream.read_exact(&mut head)?;
        let mut data = head.to_vec();
        data.resize(Message::length(&head).ok_or_else(broken)?, 0);
        self.stream.read_exact(&mut data[16..])?;
        Message::decode(&data).ok_or_else(broken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Message {
        let nested = Value::Struct(vec![
            Value::Int(-3),
            Value::dictionary(vec![("label", "ä".into()), ("enabled", Value::Bool(true))]),
            Value::Array("v".into(), vec![Value::Struct(vec![Value::Byte(1), Value::Uint(7)]).variant()]),
        ]);
        let empty = Value::Array("(iiay)".into(), vec![]);
        let picture = Value::Array("(iiay)".into(), vec![Value::Struct(vec![Value::Int(1), Value::Int(1), Value::Bytes(vec![1, 2, 3, 4])])]);
        let mut m = Message::call("org.x", "/a", "org.x.Y", "Do", vec![nested, "text".into(), empty, picture, Value::Signature("ii".into())]);
        m.serial = 9;
        m
    }

    #[test]
    fn messages_survive_the_way() {
        for m in [example(), example().refuse("org.x.Bad", "no"), example().answer(vec![]), Message::signal("/a", "org.x.Y", "New", vec![Value::Path("/b".into())])] {
            let data = m.encode();
            assert_eq!(Message::length(data[..16].try_into().unwrap()), Some(data.len()));
            assert_eq!(Message::decode(&data).unwrap(), m);
        }
    }

    /// Written down from the specification, not with our own code.
    #[test]
    fn known_bytes() {
        let mut m = Message::signal("/a", "b.c", "D", vec!["hi".into(), Value::Byte(5)]);
        m.serial = 1;
        let mut wanted = b"l\x04\x00\x01\x08\0\0\0\x01\0\0\0\x38\0\0\0".to_vec();
        wanted.extend(b"\x01\x01o\0\x02\0\0\0/a\0\0\0\0\0\0");
        wanted.extend(b"\x02\x01s\0\x03\0\0\0b.c\0\0\0\0\0");
        wanted.extend(b"\x03\x01s\0\x01\0\0\0D\0\0\0\0\0\0\0");
        wanted.extend(b"\x08\x01g\0\x02sy\0");
        wanted.extend(b"\x02\0\0\0hi\0\x05");
        assert_eq!(m.encode(), wanted);
    }

    #[test]
    fn broken_messages_are_refused() {
        let good = example().encode();
        let mut random = crate::random(7);
        for n in 16..good.len() {
            assert_eq!(Message::decode(&good[..n]), None);
        }
        for _ in 0..20_000 {
            let mut data = good.clone();
            for _ in 0..=random(4) {
                let at = random(data.len() as u64) as usize;
                data[at] = random(256) as u8;
            }
            let _ = Message::decode(&data); // must not panic
        }
        let deep = "a".repeat(200) + "y";
        assert_eq!(Reader { data: &[0; 4096], at: 0 }.value(&mut deep.as_str(), 0), None);
        assert_eq!(Reader { data: &[0; 4096], at: 0 }.value(&mut "a()", 0), Some(Value::Array("()".into(), vec![])));
        let mut endless = vec![8, 0, 0, 0, 0, 0, 0, 0];
        endless.extend([0; 8]);
        assert_eq!(Reader { data: &endless, at: 0 }.value(&mut "a()", 0), None);
    }

    #[test]
    fn where_the_bus_is() {
        let paths = |s: &str| addresses(s).iter().map(|a| a.as_pathname().unwrap().display().to_string()).collect::<Vec<_>>();
        let default = crate::instance::runtime_dir().join("bus").display().to_string();
        assert_eq!(paths(""), std::slice::from_ref(&default));
        assert_eq!(paths("unix:path=/run/user/1/bus,guid=ab"), ["/run/user/1/bus".into(), default.clone()]);
        assert_eq!(paths("tcp:host=x;unix:guid=1,path=/a%20b"), ["/a b".into(), default]);
        assert_eq!(addresses("unix:abstract=/tmp/x")[0].as_abstract_name(), Some(&b"/tmp/x"[..]));
    }
}
