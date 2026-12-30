use std::{mem, ptr};

use windows_sys::{
    Win32::{
        Foundation::{ERROR_SUCCESS, GetLastError, GlobalFree, HGLOBAL, HWND, SetLastError},
        System::{
            Memory::{
                GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
            },
            Ole::CF_UNICODETEXT,
        },
        UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE},
    },
    core::w,
};

use super::{ClipboardError, decode};
use ClipboardError::{InvalidText, NoText, ReadFailed, Unavailable, WriteFailed};

// Unit tests keep the real Win32 windows and HGLOBAL lifetime, but never
// import any of the six functions that access the station's clipboard.
#[cfg(not(test))]
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard as close_clipboard, EmptyClipboard as empty_clipboard,
    GetClipboardData as get_clipboard_data, IsClipboardFormatAvailable as has_format,
    OpenClipboard as open_clipboard, SetClipboardData as set_clipboard_data,
};
#[cfg(test)]
mod isolated;
#[cfg(test)]
use isolated::{
    close_clipboard, empty_clipboard, get_clipboard_data, has_format, open_clipboard,
    set_clipboard_data,
};

const FORMAT: u32 = CF_UNICODETEXT as u32;

struct Session {
    owner: HWND,
    open: bool,
}

impl Session {
    fn open() -> Result<Self, ClipboardError> {
        // OpenClipboard(NULL) cannot give EmptyClipboard a valid new owner.
        // SAFETY: STATIC is a system class. HWND_MESSAGE has no visible surface
        // or activation. The owner lives on this thread until after CloseClipboard.
        let owner = unsafe {
            CreateWindowExW(
                0,
                w!("STATIC"),
                ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        if owner.is_null() {
            return Err(Unavailable);
        }
        let mut session = Self { owner, open: false };
        // SAFETY: owner is the live, local message-only window above.
        if unsafe { open_clipboard(owner) } == 0 {
            return Err(Unavailable);
        }
        session.open = true;
        Ok(session)
    }

    fn close(mut self, failure: ClipboardError) -> Result<(), ClipboardError> {
        // SAFETY: only open sessions are returned by Self::open.
        if unsafe { close_clipboard() } == 0 {
            return Err(failure);
        }
        self.open = false;
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: this thread owns the window. Early exits must also close
        // the clipboard, but a failed OpenClipboard owns no clipboard lock.
        unsafe {
            if self.open {
                close_clipboard();
            }
            DestroyWindow(self.owner);
        }
    }
}

struct Allocation(HGLOBAL);

impl Drop for Allocation {
    fn drop(&mut self) {
        // SAFETY: only unpublished GlobalAlloc blocks reach this drop.
        unsafe { GlobalFree(self.0) };
    }
}

struct Lock(HGLOBAL);

impl Lock {
    fn release(self) -> bool {
        // SAFETY: this balances a successful GlobalLock. A zero return also
        // means success when the last lock was released and last error is zero.
        let ok = unsafe {
            SetLastError(ERROR_SUCCESS);
            GlobalUnlock(self.0) != 0 || GetLastError() == ERROR_SUCCESS
        };
        mem::forget(self);
        ok
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: on unwind the block is still alive and locked by this scope.
        unsafe { GlobalUnlock(self.0) };
    }
}

pub(super) fn read(limit: usize) -> Result<String, ClipboardError> {
    let session = Session::open()?;
    // SAFETY: the session stays open while copying the Windows-owned format.
    if unsafe { has_format(FORMAT) } == 0 {
        return Err(NoText);
    }
    let handle = unsafe { get_clipboard_data(FORMAT) };
    if handle.is_null() {
        return Err(ReadFailed);
    }
    // SAFETY: CF_UNICODETEXT is a global memory object, not a GDI handle.
    let bytes = unsafe { GlobalSize(handle) };
    if bytes < size_of::<u16>() {
        return Err(InvalidText);
    }
    let count = (bytes / size_of::<u16>()).min(limit + 1);
    // SAFETY: the handle is valid until the clipboard is closed or replaced.
    let data = unsafe { GlobalLock(handle) }.cast::<u16>();
    if data.is_null() {
        return Err(ReadFailed);
    }
    let lock = Lock(handle);
    // SAFETY: GlobalLock provides aligned storage. Read only whole UTF-16
    // units within GlobalSize while locked. Stop at NUL without forming a
    // slice over the allocator's potentially uninitialized trailing padding.
    let units = (0..count).map(|index| unsafe { data.add(index).read() });
    let result = decode(units, limit);
    if !lock.release() {
        return Err(ReadFailed);
    }
    session.close(ReadFailed)?;
    result
}

pub(super) fn write(units: &[u16]) -> Result<(), ClipboardError> {
    // Prepare everything before emptying the clipboard, including the NUL.
    // SAFETY: encode bounds the byte count. Zero any allocator slack as well.
    let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, size_of_val(units)) };
    if handle.is_null() {
        return Err(WriteFailed);
    }
    let block = Allocation(handle);
    // SAFETY: block owns the new allocation until SetClipboardData succeeds.
    let data = unsafe { GlobalLock(handle) }.cast::<u16>();
    if data.is_null() {
        return Err(WriteFailed);
    }
    let lock = Lock(handle);
    // SAFETY: the fresh allocation has room for the entire disjoint slice.
    unsafe { ptr::copy_nonoverlapping(units.as_ptr(), data, units.len()) };
    if !lock.release() {
        return Err(WriteFailed);
    }

    let session = Session::open()?;
    // SAFETY: the open clipboard has a real owner. The movable, unlocked
    // block is published immediately, without a delayed rendering callback.
    if unsafe { empty_clipboard() == 0 || set_clipboard_data(FORMAT, handle).is_null() } {
        return Err(WriteFailed);
    }
    mem::forget(block); // Windows now owns the allocation, even if close fails.
    session.close(WriteFailed)
}
