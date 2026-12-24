//! hyprmate driver: everything outside the compositor plugin.
//!
//! * [`plugin`]  client of the plugin's control socket (docs/protocol.md)
//! * [`capture`] pictures of a workspace, also of one that is not shown
//! * [`picture`] crop, scale, encode
//! * [`mcp`]     the MCP server that agents talk to
//! * [`view`], [`record`] live window and video file for the human
//! * [`tray`], [`status`] symbol in the bar, and the same as text

pub mod agent;
pub mod capture;
pub mod cli;
pub mod dbus;
pub mod doctor;
pub mod instance;
mod jpeg;
pub mod mcp;
pub mod picture;
mod planar;
pub mod plugin;
pub mod proto;
pub mod pump;
pub mod record;
mod scale;
pub mod setup;
pub mod shm;
pub mod sprite;
pub mod status;
pub mod tools;
pub mod tray;
pub mod view;

/// Numbers for randomised tests, the same ones in every run.
#[cfg(test)]
fn random(mut seed: u64) -> impl FnMut(u64) -> u64 {
    move |below| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % below
    }
}
