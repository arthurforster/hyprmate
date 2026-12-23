//! A stand-in without a compositor, for the integration tests. Not part of normal release builds.

use super::{FrameSource, Target};

#[cfg(not(any(debug_assertions, feature = "synthetic")))]
pub fn from_env(_: &Target) -> Option<Box<dyn FrameSource>> {
    None
}

#[cfg(any(debug_assertions, feature = "synthetic"))]
pub use on::from_env;

#[cfg(any(debug_assertions, feature = "synthetic"))]
mod on {
    use super::*;
    use crate::capture::Error;
    use crate::picture::FrameRef;
    use std::time::Duration;

    struct Synthetic {
        width: u32,
        height: u32,
        count: u32,
        data: Vec<u8>,
    }

    /// `HYPRMATE_SYNTHETIC=WIDTHxHEIGHT`. Captures fail while the file `$HYPRMATE_SYNTHETIC_ERROR` exists,
    /// with its text; "gone" means that the workspace is gone.
    pub fn from_env(_: &Target) -> Option<Box<dyn FrameSource>> {
        let size = std::env::var("HYPRMATE_SYNTHETIC").ok()?;
        let (w, h) = size.split_once('x')?;
        Some(Box::new(Synthetic { width: w.parse().ok()?, height: h.parse().ok()?, count: 0, data: Vec::new() }))
    }

    impl FrameSource for Synthetic {
        fn grab(&mut self, _: Duration) -> Result<(), Error> {
            if let Some(text) = std::env::var_os("HYPRMATE_SYNTHETIC_ERROR").and_then(|f| std::fs::read_to_string(f).ok()) {
                return Err(if text == "gone" { Error::Gone(text) } else { Error::Failed(text) });
            }
            self.count += 1;
            let w = self.width;
            if self.data.is_empty() {
                self.data = (0..w * self.height).flat_map(|i| [(i % w) as u8, (i / w) as u8, 90, 255]).collect();
            }
            self.data[..w as usize * 40].fill(self.count as u8 | 1);
            Ok(())
        }

        fn frame(&self) -> Option<FrameRef<'_>> {
            (self.count > 0).then_some(FrameRef { data: &self.data, width: self.width, height: self.height, opaque: false })
        }
    }
}
