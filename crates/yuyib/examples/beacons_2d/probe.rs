//! Validate the running island using its own hidden HWND and a dedicated
//! Windows UI Automation client. This mode never opens a checkpoint file.

use super::{Application, Result};
use std::{cell::Cell, ops::ControlFlow, rc::Rc, time::Duration};
use yuyib::{app::WindowsTextAccess, platform::winit};

#[path = "../../../yuyib-ui-text/examples/windows_text_access/transport.rs"]
mod transport;

pub fn run(app: Application) -> Result<()> {
    let result = Rc::new(Cell::new(None));
    let failure = Rc::new(Cell::new(None));
    let outcome = result.clone();
    let rejected = failure.clone();
    let mut client = None;
    let access = WindowsTextAccess::new("Дальний свет")
        .on_rejected(move |error| rejected.set(Some(error.to_string())))
        .with_hidden_window(move |window| {
            let poll = (|| {
                if client.is_none() {
                    let size = window.inner_size();
                    client = Some(transport::Client::launch(
                        include_str!("probe.ps1"),
                        window,
                        [size.width, size.height],
                        None,
                        false,
                    )?);
                }
                client.as_mut().expect("client launched").done()
            })();
            if matches!(poll, Ok(false)) {
                ControlFlow::Continue(Duration::from_millis(20))
            } else {
                outcome.set(Some(poll.map_err(|error| error.to_string())));
                ControlFlow::Break(())
            }
        });
    app.run_with_accessible_ui(access)?;
    if let Some(message) = failure.take() {
        return Err(message.into());
    }
    result
        .take()
        .ok_or("UI Automation client did not finish")??;
    Ok(())
}
