//! The same isolated client exercises the low-level and Application hosts.

use super::winit;
use winit::window::Window;

#[path = "transport.rs"]
mod transport;
pub use transport::Client;

pub const SAMPLE: &str = "A🚀е\u{301}漢\nאב";
pub const FINAL: &str = "新しい値";

impl Client {
    pub fn start(
        window: &Window,
        size: [u32; 2],
        resized_width: Option<u32>,
        preview: bool,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::launch(
            include_str!("probe.ps1"),
            window,
            size,
            resized_width,
            preview,
        )
    }
}
