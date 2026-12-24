//! `hyprmate doctor`: what is missing, and how to fix it.

use crate::capture;
use crate::instance::Instance;
use crate::plugin::Client;
use crate::proto::tidy;
use std::time::Duration;

const PLUGIN_BUILT_FOR: &str = "0.57.2";

pub fn run() -> bool {
    let mut good = true;
    let mut report = |ok: bool, what: &str, fix: &str| {
        println!("{} {what}", if ok { "[ok]  " } else { "[FAIL]" });
        if !ok {
            println!("       fix: {fix}");
            good = false;
        }
    };
    let instance = match Instance::find() {
        Ok(i) => i,
        Err(e) => {
            report(false, &e, "start Hyprland and run this inside the session, as the same user (XDG_RUNTIME_DIR must be that user's /run/user/<uid>)");
            return false;
        }
    };
    report(true, &format!("Hyprland is running (instance {}, {})", instance.signature, instance.wayland_display()), "");
    let version = instance.ask_json("version").map(|v| v["version"].as_str().or(v["tag"].as_str()).unwrap_or("unknown").trim_start_matches('v').to_string());
    match &version {
        Ok(v) => report(
            v == PLUGIN_BUILT_FOR,
            &format!("Hyprland version {v} (hyprmate is made for {PLUGIN_BUILT_FOR})"),
            "after a Hyprland update, update and rebuild the hyprmate plugin; plugins only work with the exact version they were built for",
        ),
        Err(e) => report(false, e, "restart Hyprland if it hangs"),
    }

    let socket = instance.plugin_socket();
    let listed = instance.ask("plugin list").unwrap_or_default().contains("hyprmate");
    let answer = Client::connect(&socket, Box::new(|_, _| {})).and_then(|c| c.call("status", &[], Duration::from_secs(5)));
    match answer {
        Ok(r) => {
            report(true, &format!("plugin answers, {} agent(s) connected", r.rows.len()), "");
            if r.fields.flag("stopped") {
                report(false, "agents are stopped", "`hyprmate resume` lets them work again");
            }
            let key = tidy(r.fields.str("stop_key"), 60);
            match r.fields.str("stop_key_state") {
                "active" => report(true, &format!("stop key: {key} stops all agents, or lets them continue"), ""),
                "off" => println!("[note] there is no stop key, you have switched it off; `hyprmate stop` does the same"),
                "taken" => println!(
                    "[note] {key} is used in your Hyprland configuration, so the plugin did not make it its stop key\n       if that line is not for hyprmate, choose another key with plugin:hyprmate:stop_key"
                ),
                "invalid" => report(false, &format!("the stop key '{key}' is not valid"), "write plugin:hyprmate:stop_key like \"SUPER + SHIFT + Escape\""),
                _ => report(false, "the running plugin is older than this program", "log out and in again"),
            }
        }
        Err(e) if listed => {
            report(false, &format!("the plugin is loaded but does not answer: {e}"), "unload and load the plugin again, and look for 'hyprmate' in `hyprctl rollinglog`")
        }
        Err(_) => report(false, "the hyprmate plugin is not loaded", "`hyprmate setup`"),
    }

    match capture::missing_protocols(&instance) {
        Ok(missing) if missing.is_empty() => report(true, "workspace capture is available", ""),
        Ok(missing) => report(false, &format!("Hyprland lacks {}", missing.join(", ")), "update Hyprland to 0.57 or newer"),
        Err(e) => report(false, &e.to_string(), "check that the Wayland socket exists and belongs to you"),
    }
    let ffmpeg = std::process::Command::new("ffmpeg").arg("-version").output().is_ok_and(|o| o.status.success());
    println!("{} ffmpeg {}", if ffmpeg { "[ok]  " } else { "[note]" }, if ffmpeg { "found" } else { "not found, only needed for `record`: sudo pacman -S ffmpeg" });
    good
}
