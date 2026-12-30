//! Two independently addressable layer properties in one hidden Application.
//! Run with `--features windows-accessibility`. Add `-- --ime` for a preview.

#[cfg(all(windows, feature = "windows-accessibility"))]
use yuyib_platform::winit;

#[cfg(all(windows, feature = "windows-accessibility"))]
#[path = "../../yuyib-ui-text/examples/windows_text_access/transport.rs"]
mod transport;

#[cfg(not(all(windows, feature = "windows-accessibility")))]
fn main() -> Result<(), &'static str> {
    Err("native_text_group requires Windows and --features windows-accessibility")
}

#[cfg(all(windows, feature = "windows-accessibility"))]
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
        Application, NativeTextGroup, NativeTextInput, NativeUiTextConfig, TextFieldState,
        TextInputResponse, WindowsTextAccess, WindowsTextError,
    };
    use yuyib_platform::WindowConfig;
    use yuyib_ui::{Point, Rect, Size, UiTokens};
    use yuyib_ui_text::{FontSource, TextEditError, TextEditor, accessibility::AccessError};

    const NAME: &str = "layer.name";
    const NOTE: &str = "layer.note";
    const LOCKED: &str = "layer.locked";
    const HIDDEN: &str = "layer.hidden";
    const INITIAL: &str = "е\u{301}🚀";

    #[derive(Default)]
    struct Evidence {
        steps: Cell<usize>,
        rejected: Cell<Option<WindowsTextError>>,
        failure: Cell<Option<Box<dyn std::error::Error>>>,
        result: Cell<Option<Result<bool, Box<dyn std::error::Error>>>>,
        requested: Cell<Option<PhysicalSize<u32>>>,
        resized: Cell<bool>,
        frames: Cell<u32>,
        rendered: Cell<usize>,
    }

    fn check_edit(
        fields: &mut NativeTextGroup,
        key: &str,
        step: usize,
        retired: &mut Option<NativeTextInput>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let editor = fields.get(key).ok_or("missing editor")?.editor();
        let range = editor.selection().range();
        match (step, key, editor.text()) {
            (0, NAME, INITIAL) | (2, NOTE, "אב") if range == (0..4) => {}
            (1, NAME, "Туман") => {
                if fields.get(NOTE).ok_or("missing note")?.editor().text() != "אב" {
                    return Err("name edit changed the note".into());
                }
                // Only the host switches the logical editing session.
                // The client has no permission to activate the HWND.
                *retired = Some(fields.remove(LOCKED)?);
                fields.focus(NOTE)?;
            }
            (3, NOTE, "東京🚀") => {
                if fields.get(NAME).ok_or("missing name")?.editor().text() != "Туман" {
                    return Err("note edit changed the name".into());
                }
                fields.set_state(NAME, TextFieldState::Hidden)?;
                fields.insert(
                    LOCKED,
                    "Слой",
                    retired.take().ok_or("missing retired field")?,
                )?;
                fields.set_state(LOCKED, TextFieldState::Disabled)?;
                if fields.focused() != Some(NOTE) {
                    return Err("registration changed the active editor".into());
                }
            }
            _ => return Err("incorrect editor, selection or value".into()),
        }
        Ok(())
    }

    let started = Instant::now();
    let preview = match std::env::args_os().nth(1) {
        None => false,
        Some(arg) if arg == "--ime" => true,
        _ => return Err("expected --ime or no arguments".into()),
    };
    let bounds = |key: &str, size: Size, scale: f64| {
        let row = match key {
            NAME => 0,
            NOTE => 1,
            LOCKED => 2,
            _ => 3,
        };
        let margin = (12.0 * scale).round() as u32;
        let height = (64.0 * scale).round() as u32;
        Rect {
            origin: Point::new(margin as i32, (margin + row * (height + margin)) as i32),
            size: Size::new(size.width.saturating_sub(2 * margin), height),
        }
    };
    let path = PathBuf::from(std::env::var_os("WINDIR").ok_or("WINDIR")?).join("Fonts/segoeui.ttf");
    let config = NativeUiTextConfig::new(FontSource::file(path)).with_metrics(20.0, 28.0);
    let mut group = NativeTextGroup::new();
    for (key, value) in [(NAME, INITIAL), (NOTE, "אב"), (LOCKED, "3"), (HIDDEN, "4")] {
        let mut editor = TextEditor::new(value, Default::default())?;
        if key == NAME {
            editor.set_focused(true);
            if preview {
                editor.set_preedit("東京", Some((0, 6)))?;
            }
        }
        let input = NativeTextInput::new(
            editor,
            config.clone(),
            bounds(key, Size::new(480, 340), 1.0),
        )?;
        group.insert(key, "Слой", input)?;
    }
    group.set_state(LOCKED, TextFieldState::Disabled)?;
    group.set_state(HIDDEN, TextFieldState::Hidden)?;

    let proof = Rc::new(Evidence::default());
    let poll = Rc::clone(&proof);
    let refused = Rc::clone(&proof);
    let mut child = None;
    let access = WindowsTextAccess::new("Слои")
        .on_rejected(move |error| {
            if refused.rejected.replace(Some(error)).is_some() {
                refused
                    .failure
                    .set(Some("unexpected second rejection".into()));
            }
        })
        .with_hidden_window(move |window| {
            if let Some(error) = poll.failure.take() {
                poll.result.set(Some(Err(error)));
                return ControlFlow::Break(());
            }
            let size = window.inner_size();
            if child.is_none() {
                let area = bounds(
                    NAME,
                    Size::new(size.width, size.height),
                    window.scale_factor(),
                )
                .size;
                let padding = UiTokens::default().spacing.medium * 2;
                let initial = [
                    area.width.saturating_sub(padding),
                    area.height.saturating_sub(padding),
                ];
                match transport::Client::launch(
                    include_str!("native_text_group/probe.ps1"),
                    window,
                    initial,
                    Some(initial[0] + 64),
                    preview,
                ) {
                    Ok(client) => child = Some(client),
                    Err(error) => {
                        poll.result.set(Some(Err(error)));
                        return ControlFlow::Break(());
                    }
                }
            }
            if poll.requested.get().is_none() && poll.rejected.get().is_some() {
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
    let mut retired = None;
    Application::new()
        .window(WindowConfig {
            title: "Layer properties test".into(),
            width: 480,
            height: 340,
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
            draw.rendered.set(draw.steps.get());
        })
        .run_with_accessible_text_group(group, access, bounds, |fields, key, response| {
            let step = proof.steps.get();
            if preview
                || !matches!(response, TextInputResponse::Updated)
                || fields.focused() != Some(key)
            {
                proof.failure.set(Some("unexpected editor response".into()));
            } else if let Err(error) = check_edit(fields, key, step, &mut retired) {
                proof.failure.set(Some(error));
            } else {
                proof.steps.set(step + 1);
            }
        })?;
    proof
        .result
        .take()
        .ok_or("exit before UI Automation completed")??;
    let (steps, refusal) = if preview {
        (0, AccessError::Composing)
    } else {
        (4, AccessError::Edit(TextEditError::Unfocused))
    };
    if proof.steps.get() != steps || proof.rejected.get() != Some(WindowsTextError::Action(refusal))
    {
        return Err("unexpected group actions or refusal".into());
    }
    if !proof.resized.get() || proof.frames.get() < 2 || proof.rendered.get() != steps {
        return Err("missing resize or final group frame".into());
    }
    println!(
        "Group verified {steps} actions, {refusal:?}, resize and {} GPU frames in {:?}",
        proof.frames.get(),
        started.elapsed()
    );
    Ok(())
}
