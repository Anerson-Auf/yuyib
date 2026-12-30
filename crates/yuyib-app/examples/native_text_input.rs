//! Multiline native field. Pass `--headless` to replay input and check the GPU
//! output without opening a window. An optional argument selects a font file.
//! `--windows-clipboard` enables system text transfer only in the interactive demo.

use std::{error::Error, path::PathBuf};

use yuyib_app::{Application, NativeTextInput, NativeUiTextConfig, TextInputResponse};
use yuyib_platform::{
    WindowConfig,
    winit::{
        event::{ElementState, Ime, WindowEvent},
        keyboard::{KeyCode, ModifiersState},
    },
};
use yuyib_render::{CapturedFrameRgba8, ClearColor, OffscreenRenderer};
use yuyib_ui::{Point, Rect, Size};
use yuyib_ui_text::{FontSource, TextAffinity, TextEditLimits, TextEditor};

const SIZE: Size = Size::new(560, 200);

fn bounds(size: Size) -> Rect {
    Rect {
        origin: Point::new(20, 20),
        size: Size::new(
            size.width.saturating_sub(40),
            size.height.saturating_sub(40),
        ),
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut headless = false;
    let mut system_clipboard = false;
    let mut font = None;
    for arg in std::env::args_os().skip(1) {
        if arg == "--headless" {
            headless = true;
        } else if arg == "--windows-clipboard" {
            system_clipboard = true;
        } else {
            font = Some(PathBuf::from(arg));
        }
    }
    if system_clipboard && headless {
        return Err("Для --headless системный буфер отключён".into());
    }
    if system_clipboard && !cfg!(all(windows, feature = "windows-clipboard")) {
        return Err("Для системного буфера нужны Windows и --features windows-clipboard".into());
    }
    let path = font
        .or_else(|| {
            std::env::var_os("WINDIR")
                .map(|dir| PathBuf::from(dir).join("Fonts").join("segoeui.ttf"))
        })
        .ok_or("Передайте путь к шрифту")?;
    let config = NativeUiTextConfig::new(FontSource::file(path)).with_metrics(20.0, 28.0);
    let mut editor = TextEditor::new("Записать новую идею", TextEditLimits::default())?;
    editor.set_focused(true);
    editor.select_all()?;
    let input = NativeTextInput::new(editor, config, bounds(SIZE))?;
    if headless {
        return replay(input);
    }

    #[cfg(all(windows, feature = "windows-clipboard"))]
    let input = {
        let mut input = input;
        if system_clipboard {
            input.use_windows_clipboard();
        }
        input
    };

    Application::new()
        .window(WindowConfig {
            title: "Заметка. Ctrl+Enter подтверждает ввод, Esc отменяет".into(),
            width: SIZE.width,
            height: SIZE.height,
            ..Default::default()
        })
        .clear_color(ClearColor::linear(0.01, 0.012, 0.017, 1.0))
        .run_with_text_input(input, bounds, move |editor, response| match response {
            TextInputResponse::Submitted if system_clipboard => println!("Заметка принята"),
            TextInputResponse::Submitted => println!("{}", editor.text()),
            TextInputResponse::ClipboardRejected(error) => eprintln!("{error}"),
            TextInputResponse::Rejected(error) => eprintln!("{error}"),
            TextInputResponse::LayoutRejected(error) => eprintln!("{error}"),
            _ => {}
        })?;
    Ok(())
}

fn capture(
    gpu: &mut OffscreenRenderer,
    input: &mut NativeTextInput,
) -> Result<CapturedFrameRgba8, Box<dyn Error>> {
    let mut draw = Ok(());
    let image = gpu.render_and_capture_rgba8(ClearColor::default(), |frame| {
        draw = input.draw(frame);
    })?;
    draw?;
    Ok(image)
}

fn pixel(image: &CapturedFrameRgba8, x: u32, y: u32) -> &[u8] {
    let i = ((y * image.width() + x) * 4) as usize;
    &image.pixels()[i..i + 4]
}

fn replay(mut input: NativeTextInput) -> Result<(), Box<dyn Error>> {
    let mut gpu = OffscreenRenderer::new(SIZE.width, SIZE.height)?;
    let clip = Rect {
        origin: Point::new(0, 0),
        size: SIZE,
    };
    let selected = capture(&mut gpu, &mut input)?;
    let caret = input.ime_area().ok_or("Нет каретки")?;
    let x = u32::try_from(caret.origin.x)?;
    let y = u32::try_from(caret.origin.y)?;
    input.handle_key(KeyCode::ArrowRight.into(), ElementState::Pressed, None);
    let plain = capture(&mut gpu, &mut input)?;
    assert_ne!(pixel(&selected, x - 5, y + 1), pixel(&plain, x - 5, y + 1));
    assert!(pixel(&plain, x, y + 1)[0] > 180);
    assert!(
        plain
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 180)
            .count()
            > 100
    );

    input.handle_window_event(&WindowEvent::ModifiersChanged(
        ModifiersState::CONTROL.into(),
    ));
    input.handle_key(KeyCode::KeyA.into(), ElementState::Pressed, Some("ф"));
    input.handle_window_event(&WindowEvent::ModifiersChanged(
        ModifiersState::empty().into(),
    ));
    input.handle_key(KeyCode::KeyF.into(), ElementState::Pressed, Some("ёж"));
    input.handle_key(KeyCode::Enter.into(), ElementState::Pressed, Some("\r"));
    for ime in [Ime::Enabled, Ime::Preedit("е\u{301}".into(), Some((4, 4)))] {
        input.handle_window_event(&WindowEvent::Ime(ime));
    }
    assert_eq!(input.editor().text(), "ёж\n");
    assert_eq!(input.editor().display_text(), "ёж\nе\u{301}");
    let composing = capture(&mut gpu, &mut input)?;
    let preview = input.access_snapshot("Заметка", clip)?;
    assert_eq!(preview.composition_utf16(), Some(3..5));
    assert_eq!(preview.selection_utf16(), Some((5, 5)));
    let marked = input.ime_area().ok_or("Нет области ввода IME")?;
    for ime in [
        Ime::Preedit(String::new(), None),
        Ime::Commit("е\u{301}".into()),
        Ime::Disabled,
    ] {
        input.handle_window_event(&WindowEvent::Ime(ime));
    }
    assert_eq!(input.editor().text(), "ёж\nе\u{301}");
    let committed = capture(&mut gpu, &mut input)?;
    let baseline = u32::try_from(marked.origin.y)? + marked.size.height - 1;
    let end = u32::try_from(marked.origin.x)?;
    assert!((0..end).any(|x| pixel(&composing, x, baseline) != pixel(&committed, x, baseline)));
    let view = input.access_snapshot("Заметка", clip)?;
    assert_eq!(view.composition_utf16(), None);
    let select = view.select_utf16(3, 5, TextAffinity::Before)?;
    assert!(matches!(
        input.handle_access_action(&view, &select)?,
        TextInputResponse::Updated
    ));
    let highlight = input.access_snapshot("Заметка", clip)?;
    let span = highlight.selection_rects().first().ok_or("Нет выделения")?;
    let accessible = capture(&mut gpu, &mut input)?;
    let x = span.x0.ceil() as u32;
    let y = span.y0.ceil() as u32 + 1;
    assert_ne!(pixel(&accessible, x, y), pixel(&committed, x, y));
    input.handle_key(KeyCode::Backspace.into(), ElementState::Pressed, None);
    assert_eq!(input.editor().text(), "ёж\n");
    input.handle_window_event(&WindowEvent::Focused(false));
    assert!(input.caret().is_none());
    assert!(input.access_snapshot("Заметка", clip)?.caret().is_none());
    println!("Проверены ввод, IME, глифы, каретка и выделение через AccessKit");
    Ok(())
}
