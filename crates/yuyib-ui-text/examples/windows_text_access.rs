//! Windows UI Automation smoke test. The Winit window is never shown.
//! A separate Windows PowerShell process reads, selects and replaces text
//! using the system TextPattern and ValuePattern providers.

#[cfg(windows)]
#[path = "windows_text_access/host.rs"]
mod host;

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    host::run()
}

#[cfg(not(windows))]
fn main() -> Result<(), &'static str> {
    Err("Windows UI Automation requires Windows")
}
