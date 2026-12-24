//! The commands for humans, against the fake plugin and synthetic pictures.

mod common;

use common::{Options, Setup};
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::time::Duration;

#[test]
fn shot() {
    let s = Setup::new("shot", Options::default()).with_hyprland();
    let run = |args: &[&str]| s.command(args).env("HYPRMATE_SYNTHETIC", "333x77").output().unwrap();
    let png = run(&["shot", "2", "-o", "-"]).stdout;
    assert!(png.starts_with(b"\x89PNG\r\n") && png[16..24] == [0, 0, 1, 77, 0, 0, 0, 77], "{:?}", &png[..24]);
    let file = s.runtime.join("a.png");
    assert!(run(&["shot", "name:web", &format!("--output={}", file.display())]).status.success());
    assert_eq!(std::fs::read(&file).unwrap().len(), png.len());
    for (args, want) in [
        (&["shot", "9"][..], "existing: 2, web, special:ai"),
        (&["shot"], "which workspace"),
        (&["shot", "2", "web"], "only one"),
        (&["shot", "2", "--x"], "unknown option"),
        (&["dance"], "unknown command"),
    ] {
        let o = run(args);
        assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains(want), "{args:?}: {o:?}");
    }
}

#[test]
fn agents_from_outside() {
    let s = Setup::new("outside", Options::default()).with_hyprland();
    assert_eq!(s.output(&["status"]), "no agents\n");
    assert!(s.output(&["view"]).contains("no agent has a workspace"));
    assert!(s.output(&["view", "--agent", "bob"]).contains("no agent 'bob' (connected: none)"));
    for args in [&["view", "2", "--fps", "nan"][..], &["view", "2", "--fps=inf"], &["record", "2", "-o", "x", "--seconds", "nan"]] {
        assert!(s.output(args).contains("is not a valid number"), "{args:?}");
    }
    let doctor = s.output(&["doctor"]);
    let [version, plugin, wayland] = ["[FAIL] Hyprland version 0.1.0", "[ok]   plugin answers, 0 agent(s)", "[FAIL] cannot connect to Wayland"].map(|t| doctor.contains(t));
    assert!(version && plugin && wayland && doctor.contains("[ok]   stop key: SUPER + F1 stops"), "{doctor}");
    std::fs::remove_file(&s.socket).unwrap();
    assert!(s.output(&["status"]).contains("hyprmate doctor"));
}

/// `ffmpeg` that copies its input to the output file, which is the last argument.
fn recorder(s: &Setup, args: &[&str]) -> Command {
    let bin = s.runtime.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let ffmpeg = bin.join("ffmpeg");
    std::fs::write(&ffmpeg, "#!/bin/sh\n[ \"$1\" = -version ] && exit\nfor out; do :; done\nexec cat > \"$out\"\n").unwrap();
    std::fs::set_permissions(&ffmpeg, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut c = s.command(args);
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap();
    c.args(["-o", "v.raw"]).current_dir(&s.runtime).env("PATH", path).env("HYPRMATE_SYNTHETIC", "321x201").stderr(Stdio::piped());
    c
}

/// Whether a video frame has pure red in it, the colour of the pointer.
fn red(frame: &[u8]) -> bool {
    let (u, v) = frame[frame.len() / 3 * 2..].split_at(frame.len() / 6);
    u.iter().zip(v).any(|(u, v)| *u < 106 && *v > 230)
}

#[test]
fn record() {
    let s = Setup::new("record", Options { width: 321.0, height: 201.0, ..Options::default() }).with_hyprland();
    const FRAME: usize = 320 * 200 * 3 / 2; // Y, U, V
    // An unchanged workspace is captured once, the video still has all its frames.
    let o = recorder(&s, &["record", "2", "--fps", "20", "--seconds", "0.5"]).output().unwrap();
    let text = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success() && text.contains("10 frames, 1 of them new"), "{text}");
    let video = std::fs::read(s.runtime.join("v.raw")).unwrap();
    assert!(video.len() == 10 * FRAME && video[..FRAME] == video[9 * FRAME..]);

    // Until Ctrl+C, with three changes and a pointer.
    let child = recorder(&s, &["record", "2", "--fps", "20"]).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    for _ in 0..3 {
        s.fake.event("2", "dirty");
        std::thread::sleep(Duration::from_millis(200));
    }
    s.fake.event("2", "cursor x=100 y=100 pressed=0 name=a color=ff0000");
    std::thread::sleep(Duration::from_millis(300));
    Command::new("kill").args(["-INT", &child.id().to_string()]).status().unwrap();
    let o = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success() && text.contains(", 4 of them new"), "{text}");
    let video = std::fs::read(s.runtime.join("v.raw")).unwrap();
    let (first, last) = (&video[..FRAME], &video[video.len() - FRAME..]);
    assert!(video.len().is_multiple_of(FRAME) && first[..320] != last[..320] && red(last), "{text}");

    // Without the plugin it looks by itself.
    std::fs::remove_file(&s.socket).unwrap();
    let o = recorder(&s, &["record", "2", "--fps", "20", "--seconds", "1"]).output().unwrap();
    let text = String::from_utf8_lossy(&o.stderr);
    let new: u32 = text.split("frames, ").nth(1).and_then(|t| t.split(' ').next()?.parse().ok()).unwrap_or(0);
    assert!((3..=6).contains(&new), "{text}");

    // A monitor with another scale, a workspace by its short name, a capture that fails for a while,
    // and one that never comes back.
    let s = Setup::new("record2", Options { width: 321.0, height: 201.0, ..Options::default() }).with_hyprland();
    let child = recorder(&s, &["record", "ai", "--fps", "20"]).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    s.fake.event("special:ai", "geometry ws=special:ai label=special:ai monitor=FAKE-1 w=160.5 h=100.5 px_w=321 px_h=201 scale=2 transform=0 visible=1");
    s.fake.event("special:ai", "cursor x=50 y=50 pressed=0 name=a color=ff0000");
    std::thread::sleep(Duration::from_millis(300));
    s.break_capture("no luck");
    s.fake.event("special:ai", "dirty");
    std::thread::sleep(Duration::from_millis(1300));
    s.break_capture("gone");
    let o = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success() && text.matches("no luck").count() == 1 && text.contains("2 of them new") && text.contains("ended early: gone"), "{text}");
    let video = std::fs::read(s.runtime.join("v.raw")).unwrap();
    // Blocks of 2x2 pixels with the colour of the pointer, whose tip is at 100,100.
    let v = &video[video.len() - FRAME / 6..];
    let red: Vec<usize> = (0..v.len()).filter(|i| v[*i] > 230).collect();
    assert!(!red.is_empty() && red.iter().all(|i| i % 160 >= 49 && i / 160 >= 49), "{red:?}");

    let o = recorder(&s, &["record", "9"]).output().unwrap();
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains("no workspace '9'"), "{o:?}");
    let o = s.command(&["record", "2", "-o", "x"]).env("PATH", "/nowhere").output().unwrap();
    assert!(String::from_utf8_lossy(&o.stderr).contains("ffmpeg is not installed"));
}
