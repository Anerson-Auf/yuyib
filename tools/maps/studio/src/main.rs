#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod app;
mod features;
mod shared;
mod widgets;
use eframe::egui;
use std::path::PathBuf;

fn main() -> eframe::Result {
    let mut args = std::env::args_os().skip(1);
    let mut source = args.next().map(PathBuf::from);
    let world = source.as_deref() == Some(std::path::Path::new("--world"));
    if world {
        source = args.next().map(PathBuf::from);
    }
    let native = eframe::NativeOptions {
        // Route Ctrl+C/V to the internal tile buffer even with an empty system clipboard.
        clipboard_shortcuts: false,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1360., 864.])
            .with_min_inner_size([1000., 650.])
            .with_icon(icon()),
        ..Default::default()
    };
    eframe::run_native(
        "Yuyib Maps",
        native,
        Box::new(move |cc| {
            let studio = if world {
                app::Studio::desktop_world(&cc.egui_ctx, source)
            } else {
                app::Studio::desktop(&cc.egui_ctx, source)
            };
            Ok(Box::new(studio))
        }),
    )
}

fn icon() -> egui::IconData {
    let mut rgba = Vec::new();
    for y in 0..64i32 {
        for x in 0..64i32 {
            let d = (x - 32).abs();
            let shade = (y - 32).abs();
            let dx = (d - 19).max(0);
            let dy = (shade - 19).max(0);
            let mut px = if dx * dx + dy * dy > 13 * 13 {
                [0, 0, 0, 0]
            } else {
                [255, 195, 86, 255]
            };
            for center in [42, 32, 22] {
                let metric = d + 2 * (y - center).abs();
                if metric <= 24 {
                    px = if metric <= 20 {
                        [18, 22, 28, 255]
                    } else {
                        [255, 195, 86, 255]
                    }
                }
            }
            rgba.extend(px);
        }
    }
    egui::IconData {
        rgba,
        width: 64,
        height: 64,
    }
}
