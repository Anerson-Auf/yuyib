//! Search and star layers in one native Windows window. Tab enters the
//! named list once, arrows move by row, Page Up/Down by viewport, Home/End
//! by dataset and Enter or Space toggles a favorite. Use --probe to run
//! the UI Automation client on a hidden, non-activating test window.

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
    let probe = match std::env::args_os().nth(1) {
        None => false,
        Some(arg) if arg == "--probe" => true,
        _ => return Err("Ожидался --probe или запуск без параметров".into()),
    };
    window::run(probe)
}

#[cfg(not(windows))]
fn main() -> Result<(), &'static str> {
    Err("native_layers requires Windows")
}
