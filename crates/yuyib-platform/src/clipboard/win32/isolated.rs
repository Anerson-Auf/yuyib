//! The only clipboard for the platform unit tests. Each thread owns its
//! synthetic contents. No part of this fixture queries the system clipboard.

use std::{cell::RefCell, ptr};

use windows_sys::Win32::{
    Foundation::{BOOL, HGLOBAL, HWND},
    System::Memory::{GlobalFlags, GlobalLock, GlobalSize, GlobalUnlock},
    UI::WindowsAndMessaging::{IsWindow, IsWindowVisible},
};

use super::{Allocation, FORMAT};
use crate::clipboard::{ClipboardError, MAX_TEXT_BYTES, read_text, write_text};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Failure {
    Open,
    Get,
    Empty,
    Publish,
    Close,
}

#[derive(Default)]
struct Exchange {
    owner: HWND,
    open: bool,
    data: Option<Allocation>,
    fail: Option<Failure>,
    opens: usize,
}

thread_local! {
    static BOARD: RefCell<Exchange> = RefCell::default();
}

pub(super) unsafe fn open_clipboard(hwnd: HWND) -> BOOL {
    // SAFETY: hwnd was created on this thread by the session under test.
    unsafe {
        assert_ne!(IsWindow(hwnd), 0);
        assert_eq!(IsWindowVisible(hwnd), 0);
    }
    BOARD.with_borrow_mut(|board| {
        assert!(!board.open);
        board.owner = hwnd;
        board.opens += 1;
        board.open = board.fail != Some(Failure::Open);
        board.open.into()
    })
}

pub(super) unsafe fn close_clipboard() -> BOOL {
    BOARD.with_borrow_mut(|board| {
        assert!(board.open);
        if board.fail == Some(Failure::Close) {
            board.fail = None;
            return 0;
        }
        board.open = false;
        1
    })
}

pub(super) unsafe fn has_format(format: u32) -> BOOL {
    assert_eq!(format, FORMAT);
    BOARD.with_borrow(|board| {
        assert!(board.open);
        board.data.is_some().into()
    })
}

pub(super) unsafe fn get_clipboard_data(format: u32) -> HGLOBAL {
    assert_eq!(format, FORMAT);
    BOARD.with_borrow(|board| {
        assert!(board.open);
        if board.fail == Some(Failure::Get) {
            return ptr::null_mut();
        }
        board.data.as_ref().unwrap().0
    })
}

pub(super) unsafe fn empty_clipboard() -> BOOL {
    BOARD.with_borrow_mut(|board| {
        assert!(board.open);
        if board.fail == Some(Failure::Empty) {
            return 0;
        }
        board.data = None;
        1
    })
}

pub(super) unsafe fn set_clipboard_data(format: u32, data: HGLOBAL) -> HGLOBAL {
    assert_eq!(format, FORMAT);
    BOARD.with_borrow_mut(|board| {
        assert!(board.open && board.data.is_none());
        assert!(!data.is_null());
        // SAFETY: the freshly allocated block is live and must be unlocked.
        assert_eq!(unsafe { GlobalFlags(data) } & 0xff, 0);
        if board.fail == Some(Failure::Publish) {
            return ptr::null_mut();
        }
        board.data = Some(Allocation(data));
        data
    })
}

fn check_closed() {
    BOARD.with_borrow(|board| {
        assert!(!board.open);
        // SAFETY: IsWindow checks if the test's own HWND still exists.
        assert_eq!(unsafe { IsWindow(board.owner) }, 0);
        if let Some(data) = &board.data {
            // SAFETY: ownership of a published block remains with the fixture.
            assert_eq!(unsafe { GlobalFlags(data.0) } & 0xff, 0);
        }
    });
}

fn fail_at(stage: Option<Failure>) {
    check_closed();
    BOARD.with_borrow_mut(|board| board.fail = stage);
}

#[test]
fn native_blocks_own_crlf_utf16_and_survive_session_teardown() {
    BOARD.replace(Exchange::default());
    assert_eq!(read_text(16), Err(ClipboardError::NoText));
    check_closed();
    let input = "Слой е\u{301} 👩‍💻\nא\u{5b7}ב";
    let expected = input.replace('\n', "\r\n");
    write_text(input, expected.len()).unwrap();
    check_closed();
    BOARD.with_borrow(|board| {
        let handle = board.data.as_ref().unwrap().0;
        let units: Vec<_> = expected.encode_utf16().chain([0]).collect();
        // SAFETY: inspect only our own locked allocation, within GlobalSize.
        unsafe {
            assert!(GlobalSize(handle) >= size_of_val(units.as_slice()));
            let data = GlobalLock(handle).cast::<u16>();
            assert!(!data.is_null());
            assert_eq!(std::slice::from_raw_parts(data, units.len()), units);
            GlobalUnlock(handle);
        }
    });
    assert_eq!(read_text(expected.len()).unwrap(), expected);
    check_closed();
    super::write(&[0xd800, 0]).unwrap();
    assert_eq!(read_text(16), Err(ClipboardError::InvalidText));
    check_closed();
    super::write(&[0x4e2d, 0xd83d, 0xde80, 0, 0xd800]).unwrap();
    assert_eq!(read_text(7).unwrap(), "中🚀");
    assert_eq!(read_text(6), Err(ClipboardError::TooManyBytes { limit: 6 }));
    check_closed();
}

#[test]
fn failures_close_the_session_and_allow_the_next_request() {
    use ClipboardError::{ReadFailed, Unavailable, WriteFailed};
    BOARD.replace(Exchange::default());
    write_text("old", 3).unwrap();
    assert_eq!(write_text("a\0b", 3), Err(ClipboardError::InvalidText));
    assert_eq!(
        write_text("a\n", 2),
        Err(ClipboardError::TooManyBytes { limit: 2 })
    );
    assert_eq!(BOARD.with_borrow(|board| board.opens), 1);

    fail_at(Some(Failure::Open));
    assert_eq!(read_text(3), Err(Unavailable));
    assert_eq!(write_text("new", 3), Err(Unavailable));
    fail_at(Some(Failure::Get));
    assert_eq!(read_text(3), Err(ReadFailed));
    fail_at(Some(Failure::Empty));
    assert_eq!(write_text("new", 3), Err(WriteFailed));
    fail_at(None);
    assert_eq!(read_text(3).unwrap(), "old");

    fail_at(Some(Failure::Publish));
    assert_eq!(write_text("new", 3), Err(WriteFailed));
    fail_at(None);
    assert_eq!(read_text(3), Err(ClipboardError::NoText));
    fail_at(Some(Failure::Close));
    assert_eq!(write_text("new", 3), Err(WriteFailed));
    fail_at(Some(Failure::Close));
    assert_eq!(read_text(3), Err(ReadFailed));
    fail_at(None);
    assert_eq!(read_text(3).unwrap(), "new");
    check_closed();
}

#[test]
fn platform_cap_applies_even_with_an_unbounded_caller() {
    BOARD.replace(Exchange::default());
    let text = "🚀".repeat(MAX_TEXT_BYTES / 4);
    write_text(&text, usize::MAX).unwrap();
    assert_eq!(
        write_text(&(text.clone() + "a"), usize::MAX),
        Err(ClipboardError::TooManyBytes {
            limit: MAX_TEXT_BYTES
        })
    );
    assert_eq!(BOARD.with_borrow(|board| board.opens), 1);
    assert_eq!(read_text(usize::MAX).unwrap(), text);
    check_closed();
    write_text("", 0).unwrap();
    assert_eq!(read_text(0).unwrap(), "");
    check_closed();
}
