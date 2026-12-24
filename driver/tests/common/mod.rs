//! A home for the binary under test: runtime directory, fake plugin, fake Hyprland.
#![allow(dead_code)]

#[path = "fake.rs"]
pub mod fake;

pub use fake::{Fake, Options};
use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

pub struct Setup {
    pub runtime: PathBuf,
    pub socket: PathBuf,
    pub fake: Arc<Fake>,
}

impl Setup {
    pub fn new(name: &str, options: Options) -> Self {
        let runtime = std::env::temp_dir().join(format!("hp-{name}-{}", std::process::id()));
        let dir = runtime.join("hypr/sig");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("hyprland.lock"), format!("{}\nwayland-9\n", std::process::id())).unwrap();
        let socket = dir.join(".hyprmate.sock");
        let fake = Fake::start(&socket, options);
        Setup { runtime, socket, fake }
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hyprmate"));
        c.args(args).env("XDG_RUNTIME_DIR", &self.runtime).env_remove("HYPRLAND_INSTANCE_SIGNATURE").env("HYPRMATE_SYNTHETIC", "2560x1440");
        c.env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}", self.runtime.join("bus").display())); // never the real one
        c.env("HYPRMATE_SYNTHETIC_ERROR", self.runtime.join("error"));
        c
    }

    /// From now on every capture fails with this text; "gone": the workspace is gone.
    pub fn break_capture(&self, error: &str) {
        std::fs::write(self.runtime.join("new"), error).unwrap();
        std::fs::rename(self.runtime.join("new"), self.runtime.join("error")).unwrap();
    }

    pub fn repair_capture(&self) {
        std::fs::remove_file(self.runtime.join("error")).unwrap();
    }

    /// Hyprland's own control socket, with the workspaces 2, "web" and "special:ai".
    pub fn with_hyprland(self) -> Self {
        let listener = UnixListener::bind(self.socket.with_file_name(".socket.sock")).unwrap();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut request = [0; 100];
                let n = stream.read(&mut request).unwrap_or(0);
                let answer = match &request[..n] {
                    b"j/workspaces" => {
                        r#"[{"id":2,"name":"2","address":"2","monitor":"FAKE-1"},{"id":-1337,"name":"web","address":"name:web","monitor":"FAKE-1"},{"id":-99,"name":"special:ai","address":"special:ai","monitor":"FAKE-1"}]"#
                    }
                    b"j/monitors" => r#"[{"name":"FAKE-1","scale":1.0}]"#,
                    b"j/version" => r#"{"version":"0.1.0"}"#,
                    _ => "what?",
                };
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        self
    }

    pub fn output(&self, args: &[&str]) -> String {
        let o = self.command(args).output().unwrap();
        String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).into_owned()
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.runtime);
    }
}
