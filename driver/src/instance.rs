//! Finds the running Hyprland instance and asks it simple read-only questions.

use crate::capture::Target;
use crate::proto::tidy;
use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Clone, Debug)]
pub struct Instance {
    pub signature: String,
    pub dir: PathBuf,
    runtime: PathBuf,
    wayland: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    pub id: Option<i64>,
    /// Name shown to the user, which is also the name in `ext-workspace-v1`.
    pub name: String,
    /// The selector that means this workspace and no other.
    pub address: String,
    pub monitor: String,
}

impl Workspace {
    pub fn target(&self) -> Target {
        Target { name: self.name.clone(), number: self.id.and_then(|i| u32::try_from(i).ok()) }
    }
}

pub fn runtime_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(d) if !d.is_empty() => d.into(),
        _ => PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() })),
    }
}

impl Instance {
    /// `$HYPRLAND_INSTANCE_SIGNATURE` if that instance is alive, else the newest live one.
    /// MCP servers are often started without the session's environment.
    pub fn find() -> Result<Self, String> {
        let runtime = runtime_dir();
        let env = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok().filter(|s| !s.is_empty() && !s.contains('/'));
        Self::find_in(&runtime, env.as_deref())
    }

    pub fn find_in(runtime: &Path, wanted: Option<&str>) -> Result<Self, String> {
        let base = runtime.join("hypr");
        if let Some(found) = wanted.and_then(|sig| Self::live(runtime, sig)) {
            return Ok(found.1);
        }
        let entries = std::fs::read_dir(&base).map_err(|_| format!("Hyprland is not running: {} does not exist", base.display()))?;
        entries
            .flatten()
            .filter_map(|e| Self::live(runtime, e.file_name().to_str()?))
            .max_by_key(|(started, _)| *started)
            .map(|(_, i)| i)
            .ok_or_else(|| format!("Hyprland is not running: no live instance in {}", base.display()))
    }

    fn live(runtime: &Path, signature: &str) -> Option<(SystemTime, Self)> {
        let dir = runtime.join("hypr").join(signature);
        let lock = dir.join("hyprland.lock");
        let text = std::fs::read_to_string(&lock).ok()?;
        let mut lines = text.lines();
        let pid: u32 = lines.next()?.trim().parse().ok()?;
        let wayland = lines.next()?.trim().to_string();
        if !Path::new(&format!("/proc/{pid}")).exists() {
            return None;
        }
        let started = std::fs::metadata(&lock).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
        Some((started, Instance { signature: signature.to_string(), dir, runtime: runtime.to_path_buf(), wayland }))
    }

    pub fn plugin_socket(&self) -> PathBuf {
        self.dir.join(".hyprmate.sock")
    }

    pub fn wayland_socket(&self) -> PathBuf {
        self.runtime.join(&self.wayland)
    }

    pub fn wayland_display(&self) -> &str {
        &self.wayland
    }

    /// One request on Hyprland's own socket, as `hyprctl` does it.
    pub fn ask(&self, request: &str) -> Result<String, String> {
        let run = || -> std::io::Result<String> {
            let mut s = UnixStream::connect(self.dir.join(".socket.sock"))?;
            s.set_read_timeout(Some(Duration::from_secs(5)))?;
            s.write_all(request.as_bytes())?;
            let mut out = Vec::new();
            s.read_to_end(&mut out)?;
            Ok(String::from_utf8_lossy(&out).into_owned())
        };
        run().map_err(|e| format!("Hyprland does not answer on its control socket: {e}"))
    }

    pub fn ask_json(&self, what: &str) -> Result<Value, String> {
        serde_json::from_str(&self.ask(&format!("j/{what}"))?).map_err(|e| format!("Hyprland's answer to '{what}' is not JSON: {e}"))
    }

    pub fn workspaces(&self) -> Result<Vec<Workspace>, String> {
        let list = self.ask_json("workspaces")?;
        Ok(list.as_array().map(|a| a.iter().map(parse_workspace).collect()).unwrap_or_default())
    }

    /// Finds an existing workspace by the selectors a person would type.
    pub fn workspace(&self, selector: &str) -> Result<Workspace, String> {
        let all = self.workspaces()?;
        match pick_workspace(&all, selector) {
            Some(w) => Ok(w.clone()),
            None => {
                let names: Vec<String> = all.iter().map(|w| tidy(&w.name, 40)).collect();
                Err(format!("there is no workspace '{selector}' (existing: {})", names.join(", ")))
            }
        }
    }
}

fn parse_workspace(w: &Value) -> Workspace {
    let text = |k: &str| w[k].as_str().unwrap_or("").to_string();
    Workspace { id: w["id"].as_i64(), name: text("name"), address: text("address"), monitor: text("monitor") }
}

fn pick_workspace<'a>(all: &'a [Workspace], selector: &str) -> Option<&'a Workspace> {
    let bare = selector.strip_prefix("name:").unwrap_or(selector);
    all.iter()
        .find(|w| w.address == selector)
        .or_else(|| all.iter().find(|w| selector.parse().is_ok_and(|n: i64| w.id == Some(n))))
        .or_else(|| all.iter().find(|w| w.name == bare))
        .or_else(|| all.iter().find(|w| w.name.strip_prefix("special:") == Some(bare)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_live_instance_wins_and_dead_ones_are_skipped() {
        let tmp = std::env::temp_dir().join(format!("hp-inst-{}", std::process::id()));
        let add = |sig: &str, pid: u32, age: u64| {
            let d = tmp.join("hypr").join(sig);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("hyprland.lock"), format!("{pid}\nwayland-{sig}\n")).unwrap();
            let f = std::fs::File::options().write(true).open(d.join("hyprland.lock")).unwrap();
            f.set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
        };
        let me = std::process::id();
        add("old", me, 100);
        add("new", me, 50);
        add("dead", u32::MAX - 1, 1);
        std::fs::create_dir_all(tmp.join("hypr/empty")).unwrap();
        let pick = |w| Instance::find_in(&tmp, w).unwrap();
        assert_eq!(pick(None).signature, "new");
        assert_eq!(pick(Some("old")).signature, "old");
        assert_eq!(pick(Some("dead")).signature, "new");
        assert_eq!(pick(None).wayland_socket(), tmp.join("wayland-new"));
        assert!(Instance::find_in(&tmp.join("nix"), None).is_err());
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn workspace_selectors() {
        let ws = |id, name: &str, address: &str| Workspace { id, name: name.into(), address: address.into(), monitor: String::new() };
        let all = [ws(Some(1), "1", "1"), ws(Some(2), "mail", "2"), ws(None, "web", "name:web"), ws(None, "special:ai", "special:ai")];
        let name = |s| pick_workspace(&all, s).map(|w| w.name.as_str());
        assert_eq!(name("2"), Some("mail"));
        assert_eq!(name("mail"), Some("mail"));
        assert_eq!(name("name:web"), Some("web"));
        assert_eq!(name("web"), Some("web"));
        assert_eq!(name("ai"), Some("special:ai"));
        assert_eq!(name("9"), None);
    }
}
