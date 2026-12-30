pub mod canvas;
pub mod inspector;
pub mod interface;
pub mod levels;
pub mod palette;
pub mod timeline;

use crate::features::projects::{Gesture, Project};
use eframe::egui::{Context, Id};
use std::sync::atomic::{AtomicU64, Ordering};

// TextEdit stores its own undo history under the widget ID, even across files.
fn new_field_scope() -> Id {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    Id::unique(("design.fields", NEXT.fetch_add(1, Ordering::Relaxed)))
}

fn record_edit<T: Clone + PartialEq>(ctx: &Context, doc: &mut Project<T>, old: T) -> bool {
    let (pressed, down, released) = ctx.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.primary_released(),
        )
    });
    if pressed {
        doc.end_gesture();
    }
    let gesture = if down || released {
        Some(Gesture::Drag)
    } else if ctx.text_edit_focused() {
        ctx.memory(|m| m.focused().map(|id| Gesture::Field(id.value())))
    } else {
        None
    };
    let changed = doc.record(old, gesture);
    // The last pointer position can arrive together with the button release.
    if released {
        doc.end_gesture();
    }
    changed
}
