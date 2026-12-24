//! `hyprmate setup`: loads the plugin at every login and registers the MCP server in Claude Code.
//!
//! The user's configuration gets one line, which loads a file of our own next to it. Nothing is
//! changed twice, and `--undo` takes everything back.

use crate::instance::Instance;
use crate::plugin::Client;
use crate::proto::tidy;
use std::fs;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const REQUIRE: &str = "require(\"hyprmate\") -- added by `hyprmate setup`";
const MARK: &str = "-- Written by `hyprmate setup`; `hyprmate setup --undo` removes it.";
const PLUGIN: &str = "hyprmate.so";

#[derive(Default)]
pub struct Options {
    pub undo: bool,
    pub dry_run: bool,
    pub config: Option<PathBuf>,
    pub plugin: Option<PathBuf>,
}

pub fn run(o: &Options) -> Result<bool, String> {
    let main = match &o.config {
        Some(file) => file.clone(),
        None => config_file()?,
    };
    if !main.is_file() {
        return Err(format!("{} does not exist. Start Hyprland once, or name the file: hyprmate setup --config FILE", main.display()));
    }
    let changed = if o.undo { unload(&main, o.dry_run)? } else { load(&main, o)? };
    if changed && !o.dry_run {
        reload(!o.undo);
    }
    claude_code(o);
    if o.undo || o.dry_run {
        return Ok(true);
    }
    println!();
    let good = crate::doctor::run();
    if good {
        println!("\nDone. Start a new Claude Code session and ask it to use hyprmate.");
    }
    Ok(good)
}

// ---------------------------------------------------------------- Hyprland

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn home() -> Result<PathBuf, String> {
    env_path("HOME").ok_or_else(|| "HOME is not set".to_string())
}

fn config_home() -> Result<PathBuf, String> {
    env_path("XDG_CONFIG_HOME").map_or_else(|| Ok(home()?.join(".config")), Ok)
}

fn config_file() -> Result<PathBuf, String> {
    env_path("HYPRLAND_CONFIG").map_or_else(|| Ok(config_home()?.join("hypr/hyprland.lua")), Ok)
}

/// The Lua line that loads the plugin, depending on how it was installed.
fn load_line(wanted: Option<&Path>) -> Result<String, String> {
    if let Some(file) = wanted {
        let file = file.canonicalize().map_err(|e| format!("{}: {e}", file.display()))?;
        return Ok(load_file(&file));
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let packaged = exe.parent().and_then(Path::parent).map(|p| p.join("lib/hyprmate").join(PLUGIN));
    if let Some(file) = packaged.filter(|f| f.is_file()) {
        return Ok(load_file(&file));
    }
    let hyprpm = Path::new("/var/cache/hyprpm").join(std::env::var_os("USER").unwrap_or_default());
    if !find(&hyprpm, 2, &|f| f.file_name().is_some_and(|n| n == PLUGIN)).is_empty() {
        return Ok("hl.on(\"hyprland.start\", function() hl.exec_cmd(\"hyprpm reload\") end)".into());
    }
    Err(format!("{PLUGIN} is not installed. Install the package or use hyprpm as the README says, or name the file: hyprmate setup --plugin FILE"))
}

fn load_file(file: &Path) -> String {
    let text = file.display().to_string().replace('\\', "\\\\").replace('"', "\\\"");
    format!("hl.plugin.load(\"{text}\")")
}

/// Files below a directory, sorted. Follows links to files, but not to directories.
fn find(dir: &Path, depth: usize, wanted: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            if depth > 0 {
                out.extend(find(&path, depth - 1, wanted));
            }
        } else if wanted(&path) && path.is_file() {
            out.push(path);
        }
    }
    out.sort();
    out
}

/// Lines of the configuration, comments left out, for which `wanted` is true: "file:line".
fn lines_with(main: &Path, wanted: impl Fn(&str) -> bool) -> Vec<String> {
    let mut files = find(main.parent().unwrap_or(Path::new(".")), 4, &|f| f.extension().is_some_and(|e| e == "lua"));
    if !files.iter().any(|f| f == main) {
        files.push(main.to_path_buf());
    }
    let mut out = Vec::new();
    for file in files {
        let text = fs::read(&file).unwrap_or_default();
        for (i, line) in String::from_utf8_lossy(&text).lines().enumerate() {
            if wanted(line.split("--").next().unwrap_or("")) {
                out.push(format!("{}:{}", file.display(), i + 1));
            }
        }
    }
    out
}

/// Whether the line loads our plugin, whatever the exact name of the file.
fn loads_plugin(line: &str) -> bool {
    line.contains("plugin.load") && line.rsplit('/').next().is_some_and(|file| file.contains("hyprmate"))
}

fn is_require(line: &str) -> bool {
    line.trim() == REQUIRE
}

/// The configuration with our line at the top, where nothing before it can keep it from running.
fn with_require(text: &str) -> String {
    // Lua skips a first line that starts with #
    let at = if text.starts_with('#') { text.find('\n').map_or(text.len(), |i| i + 1) } else { 0 };
    let (first, rest) = text.split_at(at);
    let end = if first.is_empty() || first.ends_with('\n') { "" } else { "\n" };
    format!("{first}{end}{REQUIRE}\n{rest}")
}

fn load(main: &Path, o: &Options) -> Result<bool, String> {
    for place in lines_with(main, |l| l.contains("hl.bind") && l.contains("hyprmate.toggle")) {
        println!("{place}: you can remove this line, the plugin now has a stop key of its own");
    }
    let own = main.with_file_name("hyprmate.lua");
    let old = fs::read_to_string(main).map_err(|e| format!("{}: {e}", main.display()))?;
    let loaded = lines_with(main, |l| loads_plugin(l) || l.contains("hyprpm reload"));
    let ours = format!("{}:", own.display());
    if let Some(place) = loaded.iter().find(|p| !p.starts_with(&ours) || old.lines().any(is_require)) {
        println!("Hyprland already loads the plugin ({place}), nothing to change there.");
        return Ok(false);
    }

    // Our file stays after `--undo` if the user has added options to it.
    let kept = fs::read_to_string(&own).ok();
    if kept.as_ref().is_some_and(|t| !t.starts_with(MARK)) {
        return Err(format!("{} exists and is not from hyprmate; move it away first", own.display()));
    }
    let text = kept.filter(|_| !loaded.is_empty()).map_or_else(|| Ok(format!("{MARK}\n{}\n", load_line(o.plugin.as_deref())?)), Ok::<_, String>)?;
    show(&own, "", &text);
    show(main, &old, &format!("{REQUIRE}\n"));
    if !o.dry_run {
        write(&own, &text)?;
        println!("Backup of your configuration: {}", backup(main)?.display());
        write(main, &with_require(&old))?;
    }
    Ok(true)
}

fn unload(main: &Path, dry_run: bool) -> Result<bool, String> {
    let own = main.with_file_name("hyprmate.lua");
    let old = fs::read_to_string(main).map_err(|e| format!("{}: {e}", main.display()))?;
    let new: String = old.split_inclusive('\n').filter(|l| !is_require(l)).collect();
    if new == old {
        println!("{} has no line of `hyprmate setup`, nothing to change there.", main.display());
        return Ok(false);
    }
    println!("\n{}\n  - {REQUIRE}", main.display());
    // Options that the user has added to our file are theirs.
    let untouched = fs::read_to_string(&own).is_ok_and(|t| t.starts_with(MARK) && t.lines().count() == 2);
    println!("{}: {}", own.display(), if untouched { "removed" } else { "left alone, it has changes of yours" });
    if !dry_run {
        println!("Backup of your configuration: {}", backup(main)?.display());
        write(main, &new)?;
        if untouched {
            fs::remove_file(&own).map_err(|e| format!("{}: {e}", own.display()))?;
        }
    }
    Ok(true)
}

fn show(file: &Path, old: &str, added: &str) {
    println!("\n{}{}", file.display(), if old.is_empty() { " (new)" } else { " (at the top)" });
    for line in added.lines() {
        println!("  + {line}");
    }
}

/// A copy next to the file, under a name that is still free.
fn backup(file: &Path) -> Result<PathBuf, String> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let copy = (1..).map(|n| file.with_file_name(format!("{name}.backup-{n}"))).find(|p| !p.exists()).expect("numbers do not end");
    fs::copy(file, &copy).map_err(|e| format!("{}: {e}", copy.display()))?;
    Ok(copy)
}

/// Replaces the file in one step, so that Hyprland never reads half of it. Links stay links.
fn write(file: &Path, text: &str) -> Result<(), String> {
    let target = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    let new = target.with_extension("hyprmate-new");
    let run = || -> std::io::Result<()> {
        let mut f = fs::File::create(&new)?;
        f.write_all(text.as_bytes())?;
        if let Ok(old) = fs::metadata(&target) {
            f.set_permissions(old.permissions())?;
        }
        f.sync_all()?;
        fs::rename(&new, &target)
    };
    run().map_err(|e| {
        let _ = fs::remove_file(&new);
        format!("{}: {e}", target.display())
    })
}

fn reload(wait: bool) {
    let Ok(instance) = Instance::find() else { return };
    let _ = instance.ask("reload");
    let end = Instant::now() + Duration::from_secs(5);
    while wait && Client::connect(&instance.plugin_socket(), Box::new(|_, _| {})).is_err() {
        if Instant::now() > end {
            let errors = instance.ask("configerrors").unwrap_or_default();
            println!("\nThe plugin did not start. Hyprland says: {}", tidy(errors.trim(), 600));
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

// ---------------------------------------------------------------- Claude Code

fn is_program(file: &Path) -> bool {
    fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn in_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(name)).find(|f| is_program(f))
}

/// "2.1.10" is newer than "2.1.9".
fn version_key(name: &str) -> Vec<u64> {
    name.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect()
}

/// Claude Code from the PATH, from its installer, or the one inside the desktop app.
fn find_claude() -> Option<PathBuf> {
    let home = home().ok()?;
    let usual = [".local/bin/claude", ".claude/local/claude"].map(|p| home.join(p));
    if let Some(found) = in_path("claude").or_else(|| usual.into_iter().find(|f| is_program(f))) {
        return Some(found);
    }
    let versions = config_home().ok()?.join("Claude/claude-code");
    let mut dirs: Vec<_> = fs::read_dir(versions).ok()?.flatten().map(|e| e.path()).collect();
    dirs.sort_by_key(|d| version_key(&d.file_name().unwrap_or_default().to_string_lossy()));
    dirs.iter().rev().find_map(|d| find(d, 4, &|f| f.file_name().is_some_and(|n| n == "claude") && is_program(f)).into_iter().next())
}

/// How Claude Code should start us. The desktop app does not see what the shell adds to the PATH.
fn own_command() -> String {
    let exe = std::env::current_exe().unwrap_or_else(|_| "hyprmate".into());
    if exe.parent() == Some(Path::new("/usr/bin")) { "hyprmate".into() } else { exe.display().to_string() }
}

fn claude_code(o: &Options) {
    let command = own_command();
    println!();
    let Some(claude) = find_claude() else {
        println!("Claude Code was not found. Another MCP client can start `{command} mcp` as a stdio server.");
        return;
    };
    let args: Vec<&str> = match o.undo {
        true => vec!["mcp", "remove", "--scope", "user", "hyprmate"],
        false => vec!["mcp", "add", "--scope", "user", "hyprmate", "--", &command, "mcp"],
    };
    println!("Claude Code: {} {}", claude.display(), args.join(" "));
    if o.dry_run {
        return;
    }
    match Command::new(&claude).args(&args).stdin(Stdio::null()).output() {
        Ok(r) => {
            let text = String::from_utf8_lossy(&[r.stdout, r.stderr].concat()).into_owned();
            let result = match (r.status.success(), o.undo) {
                (true, false) => "registered for all your projects".to_string(),
                (true, true) => "removed".to_string(),
                _ if text.contains("already exists") => "was registered already".to_string(),
                _ if o.undo && text.to_lowercase().contains("no ") => "was not registered".to_string(),
                _ => format!("that failed: {}", tidy(text.trim(), 400)),
            };
            println!("  {result}");
        }
        Err(e) if e.kind() == ErrorKind::NotFound => println!("  it cannot run on this system"),
        Err(e) => println!("  that failed: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_goes_to_the_top() {
        assert_eq!(with_require("a()\nreturn 1"), format!("{REQUIRE}\na()\nreturn 1"));
        assert_eq!(with_require("#!lua\na()\n"), format!("#!lua\n{REQUIRE}\na()\n"));
        assert_eq!(with_require("#!lua"), format!("#!lua\n{REQUIRE}\n"));
    }

    #[test]
    fn newest_version() {
        assert!(version_key("2.1.10") > version_key("2.1.9") && version_key("2.10.0-x") > version_key("2.9.9"));
    }

    #[test]
    fn paths_in_lua() {
        assert!(loads_plugin(r#"hl.plugin.load("/tmp/hyprmate-2.so")"#) && !loads_plugin(r#"hl.plugin.load("/src/hyprmate/other.so")"#));
        assert_eq!(load_file(Path::new("/a \"b\"\\c")), r#"hl.plugin.load("/a \"b\"\\c")"#);
    }
}
