//! Search and star layers in one native Windows window. Tab enters the
//! named list once, arrows move by row, Page Up/Down by viewport, Home/End
//! by dataset and Enter or Space toggles a favorite. Use --probe to run
//! the UI Automation client on a hidden, non-activating test window.
//! Pass --fallback-font PATH to cover additional scripts in the search field.

#[cfg(any(windows, test))]
#[path = "native_layers/model.rs"]
mod model;
#[cfg(any(windows, test))]
#[path = "native_layers/panel.rs"]
mod panel;
#[cfg(test)]
#[path = "native_layers/tests.rs"]
mod tests;
#[cfg(windows)]
#[path = "native_layers/window.rs"]
mod window;

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let mut probe = false;
    let mut fallback = None;
    while let Some(arg) = args.next() {
        if arg == "--probe" && !probe {
            probe = true;
        } else if arg == "--fallback-font" && fallback.is_none() {
            let path = args.next().ok_or("Укажите файл после --fallback-font")?;
            fallback = Some(std::path::PathBuf::from(path));
        } else {
            return Err("native_layers [--probe] [--fallback-font файл]".into());
        }
    }
    window::run(probe, fallback.as_deref())
}

#[cfg(not(windows))]
fn main() -> Result<(), &'static str> {
    Err("native_layers requires Windows")
}
