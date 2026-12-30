//! The same isolated client exercises the low-level and Application hosts.

use std::{
    error::Error,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, Command},
    time::{Duration, Instant},
};

use super::winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

pub const SAMPLE: &str = "A🚀е\u{301}漢\nאב";
pub const FINAL: &str = "新しい値";

pub struct Client {
    child: Child,
    deadline: Instant,
}

impl Client {
    pub fn start(
        window: &Window,
        [width, height]: [u32; 2],
        resized_width: Option<u32>,
        preview: bool,
    ) -> Result<Self, Box<dyn Error>> {
        if window.is_visible() != Some(false) || window.has_focus() {
            return Err("expected an inactive hidden window".into());
        }
        let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
            return Err("expected Win32".into());
        };
        let system = PathBuf::from(std::env::var_os("SystemRoot").ok_or("SystemRoot")?);
        let child = Command::new(system.join("System32/WindowsPowerShell/v1.0/powershell.exe"))
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
            ])
            .arg(include_str!("probe.ps1"))
            .env("YUYIB_TEXT_PROBE_HANDLE", handle.hwnd.get().to_string())
            .env("YUYIB_TEXT_PROBE_PID", std::process::id().to_string())
            .env("YUYIB_TEXT_PROBE_WIDTH", width.to_string())
            .env("YUYIB_TEXT_PROBE_HEIGHT", height.to_string())
            .env("YUYIB_TEXT_PROBE_IME", if preview { "1" } else { "0" })
            .env(
                "YUYIB_TEXT_PROBE_RESIZED",
                resized_width.unwrap_or(0).to_string(),
            )
            .spawn()?;
        Ok(Self {
            child,
            deadline: Instant::now() + Duration::from_secs(20),
        })
    }

    pub fn done(&mut self) -> Result<bool, Box<dyn Error>> {
        if let Some(status) = self.child.try_wait()? {
            if !status.success() {
                return Err(format!("UI Automation client failed with {status}").into());
            }
            return Ok(true);
        }
        if Instant::now() >= self.deadline {
            return Err("UI Automation client timed out after 20 seconds".into());
        }
        Ok(false)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
