//! The line format of the plugin socket (docs/protocol.md): percent-encoded `key=value` pairs.

use std::fmt::Write;

/// Percent-encodes everything except `A-Z a-z 0-9 - _ . ~ / : ,`.
pub fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 8);
    for &b in value.as_bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~/:,".contains(&b) {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

pub fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The `key=value` part of a message.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fields(pub Vec<(String, String)>);

impl Fields {
    pub fn parse(words: &str) -> Self {
        Fields(words.split_ascii_whitespace().filter_map(|w| w.split_once('=')).map(|(k, v)| (k.to_string(), decode(v))).collect())
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    pub fn str(&self, key: &str) -> &str {
        self.get(key).unwrap_or("")
    }

    pub fn num(&self, key: &str) -> Option<f64> {
        self.get(key)?.parse().ok().filter(|v: &f64| v.is_finite())
    }

    pub fn flag(&self, key: &str) -> bool {
        matches!(self.get(key), Some("1" | "true"))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Row(u64, Fields),
    Ok(u64, Fields),
    Err(u64, String, String),
    Event(String, Fields),
}

impl Message {
    pub fn parse(line: &str) -> Option<Self> {
        let line = line.trim_end_matches(['\r', '\n']);
        let (id, rest) = line.split_once(' ').unwrap_or((line, ""));
        let (word, tail) = rest.split_once(' ').unwrap_or((rest, ""));
        if id == "*" {
            return (!word.is_empty()).then(|| Message::Event(word.to_string(), Fields::parse(tail)));
        }
        let id = id.parse().ok()?;
        match word {
            "+" => Some(Message::Row(id, Fields::parse(tail))),
            "ok" => Some(Message::Ok(id, Fields::parse(tail))),
            "err" => {
                let f = Fields::parse(tail);
                Some(Message::Err(id, f.get("code").unwrap_or("failed").to_string(), f.str("msg").to_string()))
            }
            _ => None,
        }
    }
}

/// One request line, including the line end.
pub fn request(id: u64, command: &str, args: &[(&str, String)]) -> String {
    let mut line = format!("{id} {command}");
    for (k, v) in args {
        line.push(' ');
        line.push_str(k);
        line.push('=');
        line.push_str(&encode(v));
    }
    line.push('\n');
    line
}

/// Short decimal form of a coordinate.
pub fn coord(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// For texts that applications or the user chose: no line breaks or control characters, limited length.
pub fn tidy(s: &str, max: usize) -> String {
    let mut out: String = s.chars().map(|c| if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') { ' ' } else { c }).take(max).collect();
    if s.chars().count() > max {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foreign_texts_are_tidied() {
        assert_eq!(tidy("a\nb\u{1b}[0m", 90), "a b [0m");
        assert_eq!(tidy("äöüß", 2), "äö…");
    }

    #[test]
    fn percent_round_trip() {
        for s in ["", "plain-_.~/:,", "a b=c%d\n\t", "Grüße 🚀 \"x\"", "%", "%2", "%zz"] {
            let e = encode(s);
            assert!(e.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~/:,%".contains(&b)), "{e}");
            assert_eq!(decode(&e), s);
        }
        assert_eq!(encode("a b\n"), "a%20b%0A");
        assert_eq!(decode("100%"), "100%");
    }

    #[test]
    fn messages() {
        assert_eq!(Message::parse("3 ok\n"), Some(Message::Ok(3, Fields::default())));
        let Some(Message::Row(4, f)) = Message::parse("4 + addr=0x1 title=a%20b x=-3.5 focused=1") else { panic!() };
        assert_eq!((f.str("title"), f.num("x"), f.flag("focused"), f.num("nix")), ("a b", Some(-3.5), true, None));
        assert_eq!(Message::parse("5 err code=busy msg=human%20drags"), Some(Message::Err(5, "busy".into(), "human drags".into())));
        assert!(matches!(Message::parse("* dirty"), Some(Message::Event(e, _)) if e == "dirty"));
        assert_eq!(Message::parse(""), None);
        assert_eq!(Message::parse("x ok"), None);
        assert_eq!(request(7, "type", &[("text", "a b".into())]), "7 type text=a%20b\n");
        assert_eq!((coord(3.0), coord(2.50), coord(-0.126)), ("3".into(), "2.5".into(), "-0.13".into()));
    }

    #[test]
    fn any_text_survives_and_garbage_does_not_panic() {
        let mut random = crate::random(1);
        for _ in 0..20_000 {
            let bytes: Vec<u8> = (0..random(40)).map(|_| if random(3) == 0 { b"%=+* \t\r\n0a"[random(10) as usize] } else { random(256) as u8 }).collect();
            let text = String::from_utf8_lossy(&bytes);
            assert_eq!(decode(&encode(&text)), text);
            decode(&text);
            for start in ["", "* ", "7 ok ", "7 + ", "7 err "] {
                Message::parse(&format!("{start}{text}"));
            }
            let line = request(3, "ok", &[("a", text.to_string()), ("b", "x".into())]);
            assert_eq!(line.matches('\n').count(), 1);
            let Some(Message::Ok(3, f)) = Message::parse(&line) else { panic!("{line}") };
            assert_eq!((f.str("a"), f.str("b")), (&*text, "x"));
        }
    }
}
