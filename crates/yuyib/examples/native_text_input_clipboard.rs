//! Два поля обмениваются текстом в памяти. Окно и системный буфер не нужны.
//! `cargo run -p yuyib --no-default-features --features ui --example native_text_input_clipboard -- <font> [--gpu] [--bench]`

#[cfg(not(feature = "ui"))]
fn main() -> Result<(), &'static str> {
    Err("Для примера включите --features ui")
}

#[cfg(feature = "ui")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    demo::run()
}

#[cfg(feature = "ui")]
mod demo {
    use std::{error::Error, hint::black_box, sync::Arc, time::Instant};

    use yuyib::{
        app::{NativeTextInput, NativeUiTextConfig, TextInputResponse},
        platform::winit::{
            event::{ElementState, WindowEvent},
            keyboard::{KeyCode, ModifiersState},
        },
        render::{ClearColor, OffscreenRenderer},
        ui::{Point, Rect, Size},
        ui_text::{
            FontSource, TextAffinity, TextEditLimits, TextEditor, TextSelection,
            clipboard::{ClipboardAction, ClipboardError, MemoryClipboard, TextClipboard},
        },
    };

    const SIZE: Size = Size::new(480, 160);
    const USAGE: &str = "native_text_input_clipboard <font> [--gpu] [--bench]";

    fn bounds(top: i32) -> Rect {
        Rect {
            origin: Point::new(8, top),
            size: Size::new(SIZE.width - 16, SIZE.height / 2 - 8),
        }
    }

    fn key(field: &mut NativeTextInput, mods: ModifiersState, code: KeyCode) -> TextInputResponse {
        field.handle_window_event(&WindowEvent::ModifiersChanged(mods.into()));
        let response = field.handle_key(code.into(), ElementState::Pressed, None);
        field.handle_key(code.into(), ElementState::Released, None);
        field.handle_window_event(&WindowEvent::ModifiersChanged(
            ModifiersState::empty().into(),
        ));
        response
    }

    fn capture(
        gpu: &mut Option<OffscreenRenderer>,
        first: &mut NativeTextInput,
        second: &mut NativeTextInput,
    ) -> Result<Option<Vec<u8>>, Box<dyn Error>> {
        let Some(gpu) = gpu else { return Ok(None) };
        let mut result = Ok(());
        let frame = gpu.render_and_capture_rgba8(ClearColor::default(), |frame| {
            result = first.draw(frame).and_then(|()| second.draw(frame));
        })?;
        result?;
        Ok(Some(frame.into_pixels()))
    }

    fn check_change(before: Option<&[u8]>, after: Option<&[u8]>, top: bool) {
        assert_eq!(before.is_some(), after.is_some());
        if let (Some(a), Some(b)) = (before, after) {
            let mid = a.len() / 2;
            assert_eq!(a[..mid] != b[..mid], top);
            assert_eq!(a[mid..] != b[mid..], !top);
        }
    }

    fn benchmark(config: &NativeUiTextConfig) -> Result<(), Box<dyn Error>> {
        let limits = TextEditLimits {
            max_lines: 1,
            ..TextEditLimits::default()
        };
        for (bytes, rounds) in [(32, 1_000), (limits.max_bytes, 50)] {
            let label = "Я".repeat(bytes / 2);
            let mut editor = TextEditor::new(&label, limits)?;
            editor.set_focused(true);
            editor.select_all()?;
            let mut field = NativeTextInput::new(editor, config.clone(), bounds(4))?;
            field.set_clipboard(Some(Arc::new(MemoryClipboard::new(bytes))));
            let start = Instant::now();
            for _ in 0..rounds {
                for action in [ClipboardAction::Cut, ClipboardAction::Paste] {
                    assert!(matches!(
                        field.clipboard_action(action),
                        TextInputResponse::Updated
                    ));
                }
                key(&mut field, ModifiersState::CONTROL, KeyCode::KeyA);
                assert_eq!(black_box(field.editor().text()), label);
            }
            let elapsed = start.elapsed();
            println!(
                "{bytes} Б, {rounds} циклов вырезания, вставки и выделения за {elapsed:?}, в среднем {:?}",
                elapsed / rounds
            );
        }
        Ok(())
    }

    pub(super) fn run() -> Result<(), Box<dyn Error>> {
        use KeyCode::{Delete, Insert, KeyA, KeyC, KeyX, KeyY, KeyZ};
        use ModifiersState as Mods;
        use TextInputResponse::{ClipboardRejected, Copied, Updated};

        let mut args = std::env::args_os().skip(1);
        let font = args.next().ok_or(USAGE)?;
        let mut bench = false;
        let mut draw = false;
        for flag in args {
            match flag.to_str() {
                Some("--bench") => bench = true,
                Some("--gpu") => draw = true,
                _ => return Err(USAGE.into()),
            }
        }
        let config = NativeUiTextConfig::new(FontSource::file(font));
        let mut gpu = draw
            .then(|| OffscreenRenderer::new(SIZE.width, SIZE.height))
            .transpose()?;
        if let Some(renderer) = &gpu {
            let info = renderer.with_raw_gpu(|device, _| device.adapter_info());
            println!("{:?} {}x{}", info.backend, SIZE.width, SIZE.height);
        }
        let limits = TextEditLimits::default();
        let board = Arc::new(MemoryClipboard::new(limits.max_bytes));
        let label = "Слой е\u{301} 👩‍💻\nא\u{5b7}ב";
        let original = format!("[{label}]");
        let selection = TextSelection {
            anchor: original.len() - 1,
            head: 1,
            affinity: TextAffinity::After,
        };
        let mut editor = TextEditor::new(&original, limits)?;
        editor.set_focused(true);
        editor.select(selection)?;
        let mut first = NativeTextInput::new(editor, config.clone(), bounds(4))?;
        let mut second =
            NativeTextInput::new(TextEditor::new("Этаж", limits)?, config.clone(), bounds(84))?;
        first.set_clipboard(Some(board.clone()));
        second.set_clipboard(Some(board.clone()));
        second.set_clipboard_export_allowed(false);

        let initial = capture(&mut gpu, &mut first, &mut second)?;
        assert!(matches!(key(&mut first, Mods::CONTROL, KeyC), Copied));
        assert_eq!(board.read(limits.max_bytes)?, label.as_bytes());
        assert!(matches!(key(&mut first, Mods::SHIFT, Delete), Updated));
        assert_eq!(first.editor().text(), "[]");
        let cut = capture(&mut gpu, &mut first, &mut second)?;
        check_change(initial.as_deref(), cut.as_deref(), true);
        key(&mut first, Mods::CONTROL, KeyZ);
        assert_eq!(first.editor().selection(), selection);
        assert_eq!(first.editor().text(), original);
        if initial != capture(&mut gpu, &mut first, &mut second)? {
            return Err("Отмена вырезания не восстановила кадр".into());
        }
        key(&mut first, Mods::CONTROL, KeyY);
        first.set_focused(false);
        second.set_focused(true);
        key(&mut second, Mods::CONTROL, KeyA);
        let before = capture(&mut gpu, &mut first, &mut second)?;
        assert!(matches!(key(&mut second, Mods::SHIFT, Insert), Updated));
        assert_eq!(second.editor().text(), label);
        assert_eq!(first.editor().text(), "[]");
        let pasted = capture(&mut gpu, &mut first, &mut second)?;
        check_change(before.as_deref(), pasted.as_deref(), false);
        key(&mut second, Mods::CONTROL, KeyZ);
        assert_eq!(second.editor().text(), "Этаж");
        if before != capture(&mut gpu, &mut first, &mut second)? {
            return Err("Отмена вставки не восстановила кадр".into());
        }
        key(&mut second, Mods::CONTROL, KeyY);
        assert_eq!(second.editor().text(), label);
        if pasted != capture(&mut gpu, &mut first, &mut second)? {
            return Err("Повтор вставки изменил кадр".into());
        }
        key(&mut second, Mods::CONTROL, KeyA);
        board.write("Этаж")?;
        assert!(matches!(
            key(&mut second, Mods::CONTROL, KeyX),
            ClipboardRejected(ClipboardError::ExportDisabled)
        ));
        assert_eq!(board.read(limits.max_bytes)?, "Этаж".as_bytes());
        assert_eq!(second.editor().text(), label);
        println!(
            "Между полями перенесено {} Б. Проверены отмена, повтор и запрет экспорта.",
            label.len()
        );
        if bench {
            benchmark(&config)?;
        }
        Ok(())
    }
}
