//! Application tests never call the platform clipboard, even if a focus or
//! export check regresses. Only the expected operations are accepted here.

use std::{cell::RefCell, collections::VecDeque};

use super::{ClipboardError, NativeError, transfer_error};
use crate::{
    TextInputResponse::{ClipboardRejected, Copied, Ignored, Updated},
    text_input::tests::input,
};
use yuyib_platform::winit::{
    event::{ElementState, Ime, WindowEvent},
    keyboard::{KeyCode, ModifiersState},
};
use yuyib_ui_text::{
    TextEditLimits, TextLimits,
    clipboard::ClipboardAction::{Copy, Cut, Paste},
};

enum Expected {
    Read(Result<&'static str, NativeError>),
    Write(&'static str, Result<(), NativeError>),
}

thread_local! {
    static EXPECTED: RefCell<VecDeque<Expected>> = const { RefCell::new(VecDeque::new()) };
}

fn expect(call: Expected) {
    EXPECTED.with_borrow_mut(|calls| calls.push_back(call));
}

pub(super) fn read_text(limit: usize) -> Result<String, NativeError> {
    assert_eq!(limit, 32);
    let Some(Expected::Read(result)) = EXPECTED.with_borrow_mut(VecDeque::pop_front) else {
        panic!("unexpected Windows clipboard read")
    };
    result.map(str::to_owned)
}

pub(super) fn write_text(text: &str, limit: usize) -> Result<(), NativeError> {
    assert_eq!(limit, 32);
    let Some(Expected::Write(expected, result)) = EXPECTED.with_borrow_mut(VecDeque::pop_front)
    else {
        panic!("unexpected Windows clipboard write")
    };
    assert_eq!(text, expected);
    result
}

#[test]
fn explicit_windows_clipboard_respects_focus_export_ime_and_detach() {
    let limits = TextEditLimits {
        max_bytes: 32,
        ..TextEditLimits::default()
    };
    let mut source = input("א\u{5b7}ב\n👩‍💻", limits, TextLimits::default());
    let mut target = input("слой", limits, TextLimits::default());
    assert!(matches!(
        source.clipboard_action(Paste),
        ClipboardRejected(ClipboardError::Unavailable)
    ));
    source.use_windows_clipboard();
    source.handle_window_event(&WindowEvent::ModifiersChanged(
        ModifiersState::CONTROL.into(),
    ));
    source.handle_key(KeyCode::KeyA.into(), ElementState::Pressed, None);
    let selected = source.editor().selection();
    expect(Expected::Write("א\u{5b7}ב\n👩‍💻", Ok(())));
    assert!(matches!(
        source.handle_key(KeyCode::KeyC.into(), ElementState::Pressed, Some("с")),
        Copied
    ));
    expect(Expected::Write(
        "א\u{5b7}ב\n👩‍💻",
        Err(NativeError::WriteFailed),
    ));
    assert!(matches!(
        source.clipboard_action(Cut),
        ClipboardRejected(ClipboardError::WriteFailed)
    ));
    assert_eq!(source.editor().selection(), selected);
    assert_eq!(source.editor().text(), "א\u{5b7}ב\n👩‍💻");
    assert!(!source.editor().clone().undo());
    source.set_focused(false);
    assert!(matches!(source.clipboard_action(Paste), Ignored));

    assert!(matches!(
        target.clipboard_action(Paste),
        ClipboardRejected(ClipboardError::Unavailable)
    ));
    target.set_clipboard_export_allowed(false);
    target.use_windows_clipboard();
    target.handle_window_event(&WindowEvent::ModifiersChanged(
        ModifiersState::CONTROL.into(),
    ));
    target.handle_key(KeyCode::KeyA.into(), ElementState::Pressed, None);
    assert!(matches!(
        target.clipboard_action(Copy),
        ClipboardRejected(ClipboardError::ExportDisabled)
    ));
    let old = target.editor().selection();
    expect(Expected::Read(Err(NativeError::InvalidText)));
    assert!(matches!(
        target.clipboard_action(Paste),
        ClipboardRejected(ClipboardError::ReadFailed)
    ));
    assert_eq!(target.editor().selection(), old);
    expect(Expected::Read(Ok("א\u{5b7}ב\r\n👩‍💻")));
    assert!(matches!(
        target.handle_key(KeyCode::KeyV.into(), ElementState::Pressed, Some("м")),
        Updated
    ));
    assert_eq!(target.editor().text(), "א\u{5b7}ב\n👩‍💻");
    target.handle_key(KeyCode::KeyZ.into(), ElementState::Pressed, None);
    assert_eq!(target.editor().text(), "слой");
    assert_eq!(target.editor().selection(), old);
    target.handle_window_event(&WindowEvent::Ime(Ime::Enabled));
    target.handle_window_event(&WindowEvent::Ime(Ime::Preedit("仮".into(), None)));
    assert!(matches!(target.clipboard_action(Paste), Ignored));
    target.handle_window_event(&WindowEvent::Ime(Ime::Disabled));
    target.set_clipboard(None);
    assert!(matches!(
        target.clipboard_action(Paste),
        ClipboardRejected(ClipboardError::Unavailable)
    ));
    assert!(EXPECTED.with_borrow(VecDeque::is_empty));
}

#[test]
fn windows_clipboard_errors_retain_the_effective_budget() {
    assert_eq!(
        transfer_error(
            NativeError::TooManyBytes { limit: 32 },
            ClipboardError::WriteFailed
        ),
        ClipboardError::TooManyBytes { limit: 32 }
    );
    for error in [NativeError::Unavailable, NativeError::NoText] {
        assert_eq!(
            transfer_error(error, ClipboardError::ReadFailed),
            ClipboardError::Unavailable
        );
    }
}
