//! Pictures of a workspace. [`FrameSource`] is the seam: today shared memory through
//! `ext-image-copy-capture`, later perhaps dmabuf.
//!
//! Every capture costs the compositor a full redraw of the monitor, and with shared memory a
//! synchronous read-back. So nothing in here runs by itself: a frame is taken when somebody calls
//! [`FrameSource::grab`], and callers do that only after the plugin reported a change.

mod synthetic;
mod wayland;

use crate::instance::Instance;
use crate::picture::FrameRef;
use std::fmt;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    /// Only the windows of the workspace with their popups, nothing where the desktop would be.
    #[default]
    Windows,
    /// Also wallpaper, bars, notifications and pinned windows of the monitor.
    Everything,
}

/// Which workspace to capture.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// Display name, the name in `ext-workspace-v1`.
    pub name: String,
    /// Workspace number, if it has one: decides between workspaces of the same name.
    pub number: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// The compositor lacks a protocol.
    Unsupported(String),
    /// No such workspace (any more).
    Gone(String),
    /// No frame in time, usually because the monitor is off.
    Timeout,
    Failed(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::Unsupported(p) => write!(f, "Hyprland does not offer {p}, version 0.57 or newer is needed"),
            Error::Gone(w) => write!(f, "workspace '{w}' does not exist"),
            Error::Timeout => write!(
                f,
                "Hyprland delivered no picture in time. Either it is overloaded, or the monitor is switched off (DPMS); then nothing can be captured until the user switches it on"
            ),
            Error::Failed(e) => f.write_str(e),
        }
    }
}

pub trait FrameSource: Send {
    /// Takes a fresh frame. The previous one stays available if this fails.
    fn grab(&mut self, timeout: Duration) -> Result<(), Error>;
    /// The most recent frame.
    fn frame(&self) -> Option<FrameRef<'_>>;
}

/// Opens a capture of a workspace. Nothing is captured before the first `grab`.
pub fn open(instance: &Instance, target: Target, mode: Mode) -> Result<Box<dyn FrameSource>, Error> {
    if let Some(s) = synthetic::from_env(&target) {
        return Ok(s);
    }
    Ok(Box::new(wayland::Capture::open(instance.wayland_socket(), target, mode)?))
}

/// Names of the capture protocols the compositor lacks.
pub fn missing_protocols(instance: &Instance) -> Result<Vec<&'static str>, Error> {
    wayland::missing_protocols(&instance.wayland_socket())
}
