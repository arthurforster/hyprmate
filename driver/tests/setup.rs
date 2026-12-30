//! `hyprmate setup` in a home directory of its own, with a Claude Code that only takes notes.

mod common;

use common::{Options, Setup};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

struct Home {
    s: Setup,
    main: PathBuf,
    own: PathBuf,
    plugin: PathBuf,
}

const CONFIG: &str = "hl.monitor({ output = \"\" })\nreturn 1";

fn program(file: &Path, script: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

impl Home {
    fn new(name: &str) -> Self {
        let s = Setup::new(name, Options::default()).with_hyprland();
        let hypr = s.runtime.join(".config/hypr");
        fs::create_dir_all(&hypr).unwrap();
        let (main, own, plugin) = (hypr.join("hyprland.lua"), hypr.join("hyprmate.lua"), s.runtime.join("hyprmate.so"));
        fs::write(&main, CONFIG).unwrap();
        fs::write(&plugin, "").unwrap();
        Home { s, main, own, plugin }
    }

    fn setup(&self, args: &[&str]) -> String {
        let mut c = self.s.command(&["setup", "--plugin", self.plugin.to_str().unwrap()]);
        c.args(args).env("HOME", &self.s.runtime).env("PATH", "/usr/bin:/bin");
        for name in ["XDG_CONFIG_HOME", "HYPRLAND_CONFIG"] {
            c.env_remove(name);
        }
        let o = c.output().unwrap();
        String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).into_owned()
    }

    fn main(&self) -> String {
        fs::read_to_string(&self.main).unwrap()
    }

    /// What the fake Claude Code was called with.
    fn calls(&self) -> String {
        fs::read_to_string(self.s.runtime.join("calls")).unwrap_or_default()
    }

    fn claude(&self, place: &str, answer: &str) {
        program(&self.s.runtime.join(place), &format!("echo \"$0 $*\" >> \"$HOME/calls\"\n{answer}"));
    }
}

#[test]
fn there_and_back() {
    let h = Home::new("setup");
    let app = ".config/Claude/claude-code";
    h.claude(&format!("{app}/2.1.9/claude"), "");
    h.claude(&format!("{app}/2.1.10/linux/claude"), "");

    let dry = h.setup(&["--dry-run"]);
    assert!(dry.contains("+ hl.plugin.load(") && dry.contains("mcp add") && h.main() == CONFIG && !h.own.exists() && h.calls().is_empty(), "{dry}");

    let first = h.setup(&[]);
    assert!(h.main().starts_with("require(\"hyprmate\")") && h.main().ends_with(CONFIG), "{first}");
    assert!(fs::read_to_string(&h.own).unwrap().contains(&format!("hl.plugin.load(\"{}\")", h.plugin.display())));
    assert_eq!(fs::read_to_string(h.main.with_file_name("hyprland.lua.backup-1")).unwrap(), CONFIG);
    assert!(first.contains("registered for all") && first.contains("[ok]   stop key"), "{first}");
    assert!(h.calls().contains("2.1.10/linux/claude mcp add --scope user hyprmate -- /") && h.calls().ends_with("/hyprmate mcp\n"), "{}", h.calls());

    // Again: nothing twice, no second backup.
    let before = h.main();
    assert!(h.setup(&[]).contains("already loads the plugin") && h.main() == before && !h.main.with_file_name("hyprland.lua.backup-2").exists());

    let undo = h.setup(&["--undo"]);
    assert!(h.main() == CONFIG && !h.own.exists() && h.calls().ends_with("mcp remove --scope user hyprmate\n"), "{undo}");
    assert!(h.setup(&["--undo"]).contains("nothing to change"));
}

#[test]
fn respects_what_is_there() {
    // A line of the user's own, in another file; a commented one does not count.
    let h = Home::new("setup-own");
    let other = h.main.with_file_name("config").join("hyprmate.lua");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, "-- hl.plugin.load(\"/x/hyprmate.so\")\n").unwrap();
    assert!(h.setup(&["--dry-run"]).contains("+ hl.plugin.load("));
    let bind = "hl.bind(\"SUPER + SHIFT + Escape\", function() hl.plugin.hyprmate.toggle() end)";
    fs::write(&other, format!("hl.plugin.load(\"/x/hyprmate.so\")\n{bind}\n")).unwrap();
    let out = h.setup(&[]);
    assert!(out.contains("config/hyprmate.lua:1), nothing to change") && out.contains("config/hyprmate.lua:2: you can remove"), "{out}");
    assert!(out.contains("Claude Code was not found") && h.main() == CONFIG && !h.own.exists(), "{out}");

    // A file of the same name that is not ours.
    fs::remove_file(&other).unwrap();
    fs::write(&h.own, "print(1)\n").unwrap();
    assert!(h.setup(&[]).contains("is not from hyprmate") && h.main() == CONFIG);
    fs::remove_file(&h.own).unwrap();

    // Links, as dotfile managers make them, and the options of the user survive.
    let real = h.s.runtime.join("dotfiles.lua");
    fs::rename(&h.main, &real).unwrap();
    symlink(&real, &h.main).unwrap();
    h.claude(".local/bin/claude", "echo 'MCP server hyprmate already exists in user config' >&2; exit 1");
    assert!(h.setup(&[]).contains("was registered already"));
    assert!(h.main.is_symlink() && fs::read_to_string(&real).unwrap().starts_with("require"));
    let options = fs::read_to_string(&h.own).unwrap() + "hl.config({})\n";
    fs::write(&h.own, &options).unwrap();
    assert!(h.setup(&["--undo"]).contains("changes of yours") && fs::read_to_string(&real).unwrap() == CONFIG);
    h.setup(&[]);
    assert!(fs::read_to_string(&h.own).unwrap() == options && h.main().starts_with("require"));
}

#[test]
fn says_what_is_missing() {
    let h = Home::new("setup-missing");
    assert!(h.setup(&["--config", "/nowhere/hyprland.lua"]).contains("does not exist"));
    assert!(h.setup(&["now"]).contains("does not know 'now'"));
    assert!(h.setup(&["--plugin", "/nowhere/hyprmate.so"]).contains("/nowhere/hyprmate.so"));
    assert_eq!(h.main(), CONFIG);
}
