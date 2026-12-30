//! An isolated UI Automation client for one hidden Application window.
//! Pass `--ime` to verify that a synthetic IME preview stays read-only.

#[cfg(windows)]
use yuyib_platform::winit;

#[cfg(windows)]
#[path = "../../yuyib-ui-text/examples/windows_text_access/client.rs"]
mod client;

#[cfg(not(windows))]
fn main() -> Result<(), &'static str> {
    Err("Windows UI Automation requires Windows")
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::{
        cell::Cell,
        ops::ControlFlow,
        path::PathBuf,
        rc::Rc,
        time::{Duration, Instant},
    };

    use winit::{dpi::PhysicalSize, event::WindowEvent};
    use yuyib_app::{
        Application, NativeTextInput, NativeUiTextConfig, TextInputResponse, WindowsTextAccess,
        WindowsTextError,
    };
    use yuyib_platform::WindowConfig;
    use yuyib_ui::{Point, Rect, Size, UiTokens};
    use yuyib_ui_text::{FontSource, TextEditLimits, TextEditor, accessibility::AccessError};

    #[derive(Default)]
    struct Evidence {
        responses: Cell<usize>,
        rejected: Cell<Option<WindowsTextError>>,
        failure: Cell<Option<&'static str>>,
        result: Cell<Option<Result<bool, Box<dyn std::error::Error>>>>,
        requested: Cell<Option<PhysicalSize<u32>>>,
        resized: Cell<bool>,
        frames: Cell<u32>,
        rendered: Cell<usize>,
    }

    let preview = match std::env::args_os().nth(1) {
        None => false,
        Some(arg) if arg == "--ime" => true,
        _ => return Err("expected --ime or no arguments".into()),
    };

    let started = Instant::now();
    let bounds = |size: Size| Rect {
        origin: Point::new(12, 10),
        size: Size::new(
            size.width.saturating_sub(24),
            size.height.saturating_sub(20),
        ),
    };
    let path = PathBuf::from(std::env::var_os("WINDIR").ok_or("WINDIR")?).join("Fonts/segoeui.ttf");
    let config = NativeUiTextConfig::new(FontSource::file(path)).with_metrics(20.0, 28.0);
    let mut editor = TextEditor::new(
        client::SAMPLE,
        TextEditLimits {
            max_bytes: 64,
            ..Default::default()
        },
    )?;
    // Start the document's editing session. The HWND stays inactive.
    editor.set_focused(true);
    if preview {
        editor.set_preedit("東京", Some((0, 6)))?;
    }
    let input = NativeTextInput::new(editor, config, bounds(Size::new(400, 160)))?;
    let expected = [
        (client::SAMPLE, 1..1),
        (client::SAMPLE, 1..9),
        (client::SAMPLE, 13..17),
        ("", 0..0),
        (client::FINAL, client::FINAL.len()..client::FINAL.len()),
    ];
    let proof = Rc::new(Evidence::default());
    let poll = Rc::clone(&proof);
    let refused = Rc::clone(&proof);
    let mut child = None;
    let access = WindowsTextAccess::new("Note")
        .on_rejected(move |error| {
            if refused.rejected.replace(Some(error)).is_some() {
                refused.failure.set(Some("unexpected second rejection"));
            }
        })
        .with_hidden_window(move |window| {
            let size = window.inner_size();
            if child.is_none() {
                let field = bounds(Size::new(size.width, size.height)).size;
                let padding = UiTokens::default().spacing.medium * 2;
                let initial = [
                    field.width.saturating_sub(padding),
                    field.height.saturating_sub(padding),
                ];
                match client::Client::start(window, initial, Some(initial[0] + 64), preview) {
                    Ok(client) => child = Some(client),
                    Err(error) => {
                        poll.result.set(Some(Err(error)));
                        return ControlFlow::Break(());
                    }
                }
            }
            if poll.requested.get().is_none()
                && (poll.responses.get() == 1 || preview && poll.rejected.get().is_some())
            {
                let next = PhysicalSize::new(size.width + 64, size.height);
                poll.requested.set(Some(next));
                let _ = window.request_inner_size(next);
            }
            match child.as_mut().unwrap().done() {
                Ok(false) => ControlFlow::Continue(Duration::from_millis(20)),
                outcome => {
                    poll.result.set(Some(outcome));
                    ControlFlow::Break(())
                }
            }
        });

    let seen = Rc::clone(&proof);
    let draw = Rc::clone(&proof);
    Application::new()
        .window(WindowConfig {
            title: "Native text accessibility test".into(),
            width: 400,
            height: 160,
            ..Default::default()
        })
        .on_window_event(move |event, _| {
            if let WindowEvent::Resized(size) = event
                && seen.requested.get() == Some(*size)
            {
                seen.resized.set(true);
            }
        })
        .on_render(move |_| {
            draw.frames.set(draw.frames.get() + 1);
            draw.rendered.set(draw.responses.get());
        })
        .run_with_accessible_text_input(input, access, bounds, |editor, response| {
            let i = proof.responses.get();
            if !preview
                && matches!(response, TextInputResponse::Updated)
                && let Some((text, range)) = expected.get(i)
                && editor.text() == *text
                && editor.selection().range() == *range
            {
                proof.responses.set(i + 1);
            } else {
                proof
                    .failure
                    .set(Some("unexpected text value, selection or response"));
            }
        })?;
    proof
        .result
        .take()
        .ok_or("exit before UI Automation completed")??;
    if let Some(error) = proof.failure.get() {
        return Err(error.into());
    }
    let (steps, refusal) = if preview {
        (0, WindowsTextError::Action(AccessError::Composing))
    } else {
        (expected.len(), WindowsTextError::Dropped(1))
    };
    if !proof.resized.get() {
        return Err("missing Application resize".into());
    }
    if proof.frames.get() == 0 || proof.rendered.get() != steps {
        return Err(format!(
            "missing final GPU frame after {steps} edits ({} frames, {} rendered edits)",
            proof.frames.get(),
            proof.rendered.get()
        )
        .into());
    }
    if proof.responses.get() != steps || proof.rejected.get() != Some(refusal) {
        return Err("unexpected text actions or queue refusals".into());
    }
    println!(
        "Application verified {steps} edits, {refusal:?}, resize and {} GPU frames in {:?}",
        proof.frames.get(),
        started.elapsed()
    );
    Ok(())
}
