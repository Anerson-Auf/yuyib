//! Exercise only the editor's hidden HWND with the bundled dialogue.

use super::{Application, Result};
use std::{cell::OnceCell, ops::ControlFlow, rc::Rc, time::Duration};
use yuyib::{app::WindowsTextAccess, platform::winit};

#[path = "../../../yuyib-ui-text/examples/windows_text_access/transport.rs"]
mod transport;

pub(super) fn run(app: Application, overlay: Rc<std::cell::RefCell<super::Session>>) -> Result<()> {
    let result = Rc::new(OnceCell::new());
    let rejected = Rc::clone(&result);
    let finished = Rc::clone(&result);
    let mut client = None::<transport::Client>;
    let access = WindowsTextAccess::new("Диалоги")
        .on_rejected(move |error| {
            let _ = rejected.set(Err(error.to_string()));
        })
        .with_hidden_window(move |window| {
            if finished.get().is_some() {
                return ControlFlow::Break(());
            }
            // The shared transport pins the HWND/PID and owns the 20 s
            // deadline and child cleanup, including on an early rejection.
            let poll = if let Some(running) = &mut client {
                running.done()
            } else {
                let size = window.inner_size();
                transport::Client::launch(
                    include_str!("probe.ps1"),
                    window,
                    [size.width, size.height],
                    None,
                    false,
                )
                .and_then(|started| client.insert(started).done())
            };
            let outcome = match poll {
                Ok(false) => return ControlFlow::Continue(Duration::from_millis(20)),
                Ok(true) => Ok(()),
                Err(error) => Err(error.to_string()),
            };
            let _ = finished.set(outcome);
            ControlFlow::Break(())
        });
    app.run_with_accessible_text_overlay(overlay, access)?;
    result
        .get()
        .cloned()
        .ok_or("Dialogue UI Automation client did not finish")??;
    Ok(())
}
