//! hyprpointer driver: everything outside the compositor plugin.
//!
//! * [`plugin`]  client of the plugin's control socket (docs/protocol.md)
//! * [`capture`] pictures of a workspace, also of one that is not shown
//! * [`picture`] crop, scale, encode
//! * [`mcp`]     the MCP server that agents talk to
//! * [`view`], [`record`] live window and video file for the human

pub mod agent;
pub mod capture;
pub mod cli;
pub mod doctor;
pub mod instance;
pub mod mcp;
pub mod picture;
pub mod plugin;
pub mod proto;
pub mod pump;
pub mod record;
pub mod shm;
pub mod sprite;
pub mod tools;
pub mod view;
