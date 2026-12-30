use std::{
    error::Error,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, Command},
    time::{Duration, Instant},
};

use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{Window, WindowId},
};
use yuyib_ui_text::{
    FontSource, TextEditLimits, TextEditor, TextEngine, TextLayoutOptions, TextLimits,
    accessibility::{TextSnapshot, accesskit::Rect, windows::WindowsTextAdapter},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

struct Probe {
    engine: TextEngine,
    field: TextEditor,
    proxy: EventLoopProxy<()>,
    bridge: Option<WindowsTextAdapter>,
    client: Option<Child>,
    deadline: Instant,
    result: Option<Result<()>>,
}

impl Probe {
    fn snapshot(&mut self, scale: f64) -> Result<TextSnapshot> {
        let options = TextLayoutOptions {
            max_width: Some(360.0),
            ..Default::default()
        };
        let shaped = self.engine.shape(self.field.display_text(), options)?;
        let layout = self
            .field
            .layout_at(&shaped, 16.0, 12.0)
            .ok_or("invalid origin")?;
        Ok(self.field.access_snapshot(
            "Note",
            layout,
            Rect::new(16.0, 12.0, 380.0, 140.0),
            scale,
        )?)
    }

    fn start(&mut self, events: &ActiveEventLoop) -> Result<()> {
        let window = events.create_window(
            Window::default_attributes()
                .with_title("Text accessibility test")
                .with_inner_size(LogicalSize::new(400, 160))
                .with_visible(false)
                .with_active(false),
        )?;
        let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
            return Err("expected Win32".into());
        };
        let scale = window.scale_factor();
        let initial = self.snapshot(scale)?;
        let proxy = self.proxy.clone();
        let bridge = WindowsTextAdapter::attach(window, initial, move || {
            let _ = proxy.send_event(());
        })?;
        let system = PathBuf::from(std::env::var_os("SystemRoot").ok_or("SystemRoot")?);
        let client = Command::new(system.join("System32/WindowsPowerShell/v1.0/powershell.exe"))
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
            .env("YUYIB_TEXT_PROBE_SCALE", scale.to_string())
            .spawn()?;
        self.bridge = Some(bridge);
        self.client = Some(client);
        Ok(())
    }

    fn dispatch(&mut self) -> Result<()> {
        let Some(bridge) = self.bridge.as_ref() else {
            return Ok(());
        };
        let Some((view, request)) = bridge.next_request() else {
            return Ok(());
        };
        view.apply(&mut self.field, &request)?;
        let snapshot = self.snapshot(bridge.window().scale_factor())?;
        self.bridge.as_mut().unwrap().publish(snapshot);
        Ok(())
    }

    fn poll(&mut self) -> Result<bool> {
        let Some(client) = &mut self.client else {
            return Ok(false);
        };
        if let Some(status) = client.try_wait()? {
            if !status.success() || self.field.text() != "新しい値" {
                return Err("UI Automation client did not commit the expected value".into());
            }
            let bridge = self.bridge.as_ref().unwrap();
            if bridge.take_dropped() != 0 || bridge.window().is_visible() != Some(false) {
                return Err("unexpected queue overflow or visible window".into());
            }
            return Ok(true);
        }
        if Instant::now() >= self.deadline {
            return Err("UI Automation client timed out".into());
        }
        Ok(false)
    }

    fn finish(&mut self, events: &ActiveEventLoop, result: Result<()>) {
        if let Some(mut client) = self.client.take() {
            if result.is_err() {
                let _ = client.kill();
            }
            let _ = client.wait();
        }
        self.result = Some(result);
        events.exit();
    }
}

impl ApplicationHandler for Probe {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.bridge.is_none()
            && let Err(error) = self.start(events)
        {
            self.finish(events, Err(error));
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, (): ()) {
        if let Err(error) = self.dispatch() {
            self.finish(events, Err(error));
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested) {
            self.finish(events, Err("closed before UI Automation completed".into()));
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if self.result.is_some() {
            return;
        }
        match self.poll() {
            Ok(false) => {
                events.set_control_flow(ControlFlow::wait_duration(Duration::from_millis(50)))
            }
            Ok(true) => self.finish(events, Ok(())),
            Err(error) => self.finish(events, Err(error)),
        }
    }
}

pub fn run() -> Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("WINDIR").unwrap_or_default()).join("Fonts/segoeui.ttf")
        });
    let engine = TextEngine::from_source(FontSource::file(path), TextLimits::default())?;
    let mut field = TextEditor::new("A🚀е\u{301}漢\nאב", TextEditLimits::default())?;
    field.set_focused(true);
    let events = EventLoop::new()?;
    let mut probe = Probe {
        engine,
        field,
        proxy: events.create_proxy(),
        bridge: None,
        client: None,
        deadline: Instant::now() + Duration::from_secs(20),
        result: None,
    };
    events.run_app(&mut probe)?;
    probe
        .result
        .ok_or("event loop exited before UI Automation completed")??;
    println!("Windows UI Automation verified text, selection, caret and replacement");
    Ok(())
}
