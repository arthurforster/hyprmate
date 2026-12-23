//! Fake plugin inside a real Hyprland session, to try the driver without the plugin:
//! claims work on real workspaces and pictures are real, but input goes nowhere.
//! Usage: fake_plugin [DIRTY_EVERY_MS]; programs start through `hyprctl`.

#[path = "../tests/common/fake.rs"]
mod fake;

use hyprpointer::instance::Instance;
use std::sync::Arc;
use std::time::Duration;

fn main() {
    let instance = Instance::find().unwrap();
    let every = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(0u64);
    let monitors = instance.ask_json("monitors").unwrap();
    let m = &monitors[0];
    let scale = m["scale"].as_f64().unwrap();
    let asker = instance.clone();
    let spawn = move |ws: &str, cmd: &str| {
        let lua = format!("dispatch hl.dsp.exec_cmd({}, {{ workspace = \"{ws} silent\" }})", serde_json::Value::from(cmd));
        println!("spawn: {:?}", asker.ask(&lua));
    };
    let options = fake::Options {
        monitor: m["name"].as_str().unwrap().into(),
        width: m["width"].as_f64().unwrap() / scale,
        height: m["height"].as_f64().unwrap() / scale,
        scale,
        spawn: Some(Arc::new(spawn)),
    };
    let fake = fake::Fake::start(&instance.plugin_socket(), options);
    println!("listening on {}", instance.plugin_socket().display());
    let mut t = 0.0f64;
    loop {
        std::thread::sleep(Duration::from_millis(if every > 0 { every } else { 1000 }));
        if every > 0 {
            t += every as f64 / 1000.0;
            let (x, y) = (640.0 + 300.0 * t.cos(), 360.0 + 200.0 * t.sin());
            for ws in ["2", "3", "5"] {
                fake.event(ws, &format!("cursor x={x:.1} y={y:.1} pressed={} name=claude color=ff7a1a", (t as u64 % 2)));
                fake.event(ws, "dirty");
            }
        }
    }
}
