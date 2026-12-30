//! Галерея Native UI с изображениями RGBA8 и инерцией колеса.
//!
//! ```text
//! cargo run -p yuyib --no-default-features --features ui --example native_ui_gallery
//! ```
//!
//! Слева доступна прокрутка колесом, ползунком и щелчком по дорожке.
//! Мышь и клавиши Tab, Enter и Space выводят события в терминал.

use std::error::Error;

use yuyib::{
    app::{
        Application, ApplicationUi, DialogueOverlayContent, NativeUiTextConfig, RenderLoop,
        UiDpiPolicy, UiImageError, UiImages, UiScrollInertia, UiVisualStyle, WinitUiAdapter,
        dialogue_overlay_tree,
    },
    platform::WindowConfig,
    render::ClearColor,
    ui::{
        Color, ColorToken, Dimension, Insets, LayoutConstraints, LayoutKind, Size, UiBuilder,
        UiImageId, Widget, WidgetId, WidgetStyle,
    },
    ui_text::FontSource,
};

struct Icon {
    name: &'static str,
    id: UiImageId,
    color: [u8; 4],
    mask: [u16; 16],
}

const ICONS: [Icon; 3] = [
    Icon {
        name: "icon-play",
        id: UiImageId::new(1),
        color: [106, 175, 255, 255],
        mask: [
            0, 0x1000, 0x1800, 0x1e00, 0x1f00, 0x1fc0, 0x1ff0, 0x1ff8, 0x1ff8, 0x1ff0, 0x1fc0,
            0x1f00, 0x1e00, 0x1800, 0x1000, 0,
        ],
    },
    Icon {
        name: "icon-save",
        id: UiImageId::new(2),
        color: [102, 213, 173, 255],
        mask: [
            0, 0x7ff8, 0x700c, 0x7246, 0x7246, 0x7006, 0x7ffe, 0x7ffe, 0x6006, 0x6006, 0x67e6,
            0x6006, 0x67e6, 0x6006, 0x7ffe, 0,
        ],
    },
    Icon {
        name: "icon-warn",
        id: UiImageId::new(3),
        color: [252, 183, 76, 255],
        mask: [
            0, 0x0180, 0x03c0, 0x03c0, 0x07e0, 0x0660, 0x0e70, 0x0e70, 0x1e78, 0x1ff8, 0x3ffc,
            0x3e7c, 0x7e7e, 0x7ffe, 0, 0,
        ],
    },
];

fn gallery_icons() -> Result<UiImages, UiImageError> {
    let images = UiImages::default();
    for icon in &ICONS {
        let rgba: Vec<u8> = icon
            .mask
            .iter()
            .flat_map(|row| {
                (0..16).flat_map(move |x| {
                    if row & (0x8000 >> x) == 0 {
                        [0; 4]
                    } else {
                        icon.color
                    }
                })
            })
            .collect();
        images.insert_rgba8(icon.id, Size::new(16, 16), &rgba)?;
    }
    Ok(images)
}

fn gallery_ui() -> Result<ApplicationUi, Box<dyn Error>> {
    let font = std::path::PathBuf::from(
        std::env::var_os("WINDIR").ok_or("Нужен системный шрифт Segoe UI")?,
    )
    .join("Fonts")
    .join("segoeui.ttf");
    let input = WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels)?;
    let visuals = UiVisualStyle::default().with_scroll_thumb(Some(Color::rgba(210, 220, 240, 200)));
    Ok(ApplicationUi::new(gallery_tree()?)
        .with_images(gallery_icons()?)
        .with_scroll_inertia(UiScrollInertia::default())
        .with_visual_style(visuals)
        .with_text(NativeUiTextConfig::new(FontSource::file(font)))?
        .with_winit_input(input, |response| {
            for action in response.actions() {
                println!("{action:?}");
            }
        }))
}

fn main() -> Result<(), Box<dyn Error>> {
    Application::new()
        .window(WindowConfig {
            title: "Yuyib. Галерея Native UI".to_owned(),
            width: 1280,
            height: 760,
            ..Default::default()
        })
        .clear_color(ClearColor::linear(0.025, 0.035, 0.07, 1.0))
        .render_loop(RenderLoop::OnDemand)
        .ui(gallery_ui()?)
        .run()?;
    Ok(())
}

#[allow(
    clippy::too_many_lines,
    reason = "The gallery keeps all visibly related widgets together for easy inspection"
)]
fn gallery_tree() -> Result<yuyib::ui::UiTree, yuyib::ui::UiError> {
    let root_panel = WidgetStyle::default()
        .with_background(ColorToken::Custom(Color::rgb(12, 18, 34)))
        .with_padding(Insets::all(20))
        .with_gap(14);
    let panel = WidgetStyle::default()
        .with_background(ColorToken::Surface)
        .with_padding(Insets::all(16))
        .with_gap(10);
    let muted_panel = WidgetStyle::default()
        .with_background(ColorToken::SurfaceMuted)
        .with_padding(Insets::all(12))
        .with_gap(8);
    let title = WidgetStyle::default()
        .with_background(ColorToken::Custom(Color::rgb(27, 44, 79)))
        .with_foreground(ColorToken::Text)
        .with_padding(Insets::all(12));
    let note = WidgetStyle::default()
        .with_background(ColorToken::Custom(Color::rgb(24, 39, 65)))
        .with_foreground(ColorToken::Text)
        .with_padding(Insets::all(8));
    let warm = WidgetStyle::default()
        .with_background(ColorToken::Custom(Color::rgb(176, 96, 40)))
        .with_foreground(ColorToken::Text)
        .with_padding(Insets::all(8));
    let green = WidgetStyle::default()
        .with_background(ColorToken::Custom(Color::rgb(39, 132, 93)))
        .with_foreground(ColorToken::Text)
        .with_padding(Insets::all(8));

    const ROW_HEIGHT: u32 = 36;
    let rows = diagnostic_list(note, green);
    let count = u32::try_from(rows.len()).map_err(|_| yuyib::ui::UiError::CoordinateOverflow)?;
    let height = panel.padding.top
        + panel.padding.bottom
        + count * ROW_HEIGHT
        + count.saturating_sub(1) * panel.gap;
    let buttons = Widget::scroll_view(WidgetId::from_key("gallery-buttons"))
        .with_constraints(fill_both())
        .with_children(vec![
            Widget::container(
                WidgetId::from_key("gallery-buttons-content"),
                LayoutKind::Column,
            )
            .with_constraints(
                LayoutConstraints::auto()
                    .with_width(Dimension::Fill)
                    .with_height(Dimension::Points(height)),
            )
            .with_style(panel)
            .with_children(
                rows.into_iter()
                    .map(|row| {
                        row.with_constraints(
                            fill_width().with_height(Dimension::Points(ROW_HEIGHT)),
                        )
                    })
                    .collect(),
            ),
        ]);

    let layout_demo = Widget::container(WidgetId::from_key("gallery-layouts"), LayoutKind::Column)
        .with_constraints(fill_both())
        .with_style(panel)
        .with_children(vec![
            Widget::label(WidgetId::from_key("layouts-title"), "Раскладка и размеры")
                .with_constraints(fill_width())
                .with_style(caption_style(note)),
            Widget::label(
                WidgetId::from_key("layouts-auto"),
                "Auto подбирает размер по тексту.",
            )
            .with_style(caption_style(muted_panel)),
            Widget::container(WidgetId::from_key("layouts-row"), LayoutKind::Row)
                .with_constraints(
                    LayoutConstraints::auto()
                        .with_width(Dimension::Fill)
                        .with_height(Dimension::Points(36)),
                )
                .with_style(WidgetStyle::default().with_gap(8))
                .with_children(vec![
                    Widget::label(WidgetId::from_key("layouts-fixed"), "72 px")
                        .with_constraints(
                            LayoutConstraints::auto()
                                .with_width(Dimension::Points(72))
                                .with_height(Dimension::Fill),
                        )
                        .with_style(caption_style(warm)),
                    Widget::label(WidgetId::from_key("layouts-fill"), "Fill")
                        .with_constraints(fill_both())
                        .with_style(caption_style(green)),
                ]),
            Widget::label(WidgetId::from_key("icons-title"), "Иконки RGBA8")
                .with_style(WidgetStyle::default().with_foreground(ColorToken::Text)),
            Widget::container(WidgetId::from_key("icons-row"), LayoutKind::Row)
                .with_constraints(
                    LayoutConstraints::auto()
                        .with_width(Dimension::Fill)
                        .with_height(Dimension::Points(40)),
                )
                .with_style(WidgetStyle::default().with_gap(10))
                .with_children(
                    ICONS
                        .iter()
                        .map(|icon| {
                            Widget::image(WidgetId::from_key(icon.name), icon.id).with_constraints(
                                LayoutConstraints::auto()
                                    .with_width(Dimension::Points(32))
                                    .with_height(Dimension::Points(32)),
                            )
                        })
                        .collect(),
                ),
            Widget::label(
                WidgetId::from_key("layouts-caption"),
                "Запуск, сохранение, предупреждение",
            )
            .with_style(WidgetStyle::default().with_foreground(ColorToken::Text)),
        ]);

    // Validates the fullscreen overlay helper compiles/builds; gallery shows an
    // inline twin so Absolute demos remain readable in a column.
    let overlay_content = DialogueOverlayContent::line("Halt. State your business.")
        .with_speaker("Gate Guard")
        .with_choices(vec![
            (
                "dlg-choice:bribe".to_owned(),
                "Maybe this coin will help?".to_owned(),
            ),
            (
                "dlg-choice:leave".to_owned(),
                "I'll come back later.".to_owned(),
            ),
        ]);
    let _overlay = dialogue_overlay_tree(&overlay_content)?;

    let dialogue_demo =
        Widget::container(WidgetId::from_key("gallery-dialogue"), LayoutKind::Column)
            .with_constraints(fill_both())
            .with_style(panel)
            .with_children(vec![
                Widget::label(WidgetId::from_key("dialogue-title"), "Варианты ответа")
                    .with_constraints(fill_width())
                    .with_style(caption_style(note)),
                Widget::label(
                    WidgetId::from_key("dialogue-help"),
                    "Выберите один из ответов.",
                )
                .with_style(WidgetStyle::default().with_foreground(ColorToken::Text)),
                Widget::label(WidgetId::from_key("dlg-speaker"), "Gate Guard").with_style(
                    WidgetStyle::default()
                        .with_foreground(ColorToken::Custom(Color::rgb(250, 204, 21)))
                        .with_padding(Insets::all(4)),
                ),
                Widget::label(WidgetId::from_key("dlg-body"), "Halt. State your business.")
                    .with_style(
                        WidgetStyle::default()
                            .with_foreground(ColorToken::Text)
                            .with_padding(Insets::all(4)),
                    ),
                Widget::button(
                    WidgetId::from_key("dlg-choice:bribe"),
                    "Maybe this coin will help?",
                )
                .with_constraints(fill_width()),
                Widget::button(
                    WidgetId::from_key("dlg-choice:leave"),
                    "I'll come back later.",
                )
                .with_constraints(fill_width()),
                Widget::label(
                    WidgetId::from_key("dialogue-caption"),
                    "Событие содержит ключ ответа.",
                )
                .with_style(WidgetStyle::default().with_foreground(ColorToken::Text)),
            ]);

    let controls_demo =
        Widget::container(WidgetId::from_key("gallery-controls"), LayoutKind::Column)
            .with_constraints(fill_both())
            .with_style(panel)
            .with_children(vec![
                Widget::label(WidgetId::from_key("controls-title"), "Элементы ввода")
                    .with_constraints(fill_width())
                    .with_style(caption_style(note)),
                Widget::label(
                    WidgetId::from_key("controls-help"),
                    "Флажок и переключатель передают новое значение.",
                )
                .with_style(caption_style(WidgetStyle::default())),
                Widget::checkbox(WidgetId::from_key("ui-check-sfx"), "Включить звуки", true)
                    .with_style(
                        WidgetStyle::default()
                            .with_foreground(ColorToken::Text)
                            .with_background(ColorToken::Surface)
                            .with_padding(Insets::all(8)),
                    )
                    .with_constraints(fill_width()),
                Widget::toggle(WidgetId::from_key("ui-toggle-vsync"), "VSync", false)
                    .with_style(
                        WidgetStyle::default()
                            .with_foreground(ColorToken::Text)
                            .with_background(ColorToken::Surface)
                            .with_padding(Insets::all(8)),
                    )
                    .with_constraints(fill_width()),
                Widget::separator(WidgetId::from_key("ui-sep")),
                Widget::spacer(WidgetId::from_key("ui-spacer")).with_style(
                    WidgetStyle::default()
                        .with_background(ColorToken::Surface)
                        .with_min_size(Size::new(0, 12)),
                ),
                Widget::label(
                    WidgetId::from_key("controls-caption"),
                    "Separator и отступ 12 px",
                )
                .with_style(caption_style(WidgetStyle::default())),
            ]);

    UiBuilder::new(WidgetId::from_key("gallery-root"), LayoutKind::Column)
        .child(
            Widget::container(WidgetId::from_key("gallery-background"), LayoutKind::Column)
                .with_constraints(fill_both())
                .with_style(root_panel)
                .with_children(vec![
                    Widget::label(WidgetId::from_key("gallery-title"), "Галерея Native UI")
                        .with_constraints(LayoutConstraints::auto().with_width(Dimension::Fill))
                        .with_style(caption_style(title)),
                    Widget::label(
                        WidgetId::from_key("gallery-status"),
                        "Выберите элемент мышью или клавишей Tab. Enter и пробел активируют выбор.",
                    )
                    .with_constraints(LayoutConstraints::auto().with_width(Dimension::Fill))
                    .with_style(caption_style(note)),
                    Widget::container(WidgetId::from_key("gallery-content"), LayoutKind::Row)
                        .with_constraints(fill_both())
                        .with_style(WidgetStyle::default().with_gap(14))
                        .with_children(vec![buttons, layout_demo, dialogue_demo, controls_demo]),
                    Widget::label(
                        WidgetId::from_key("gallery-footer"),
                        "Действия и изменения прокрутки выводятся в терминал.",
                    )
                    .with_style(caption_style(note)),
                ]),
        )
        .build()
}

const fn fill_both() -> LayoutConstraints {
    LayoutConstraints::auto()
        .with_width(Dimension::Fill)
        .with_height(Dimension::Fill)
}

const fn fill_width() -> LayoutConstraints {
    LayoutConstraints::auto().with_width(Dimension::Fill)
}

/// `with_style` replaces the whole style (including label min_size). Keep a
/// readable text floor so Auto-height captions do not collapse to content-only
/// when padding is applied later by the host theme.
fn caption_style(style: WidgetStyle) -> WidgetStyle {
    let min_height = style.min_size.height.max(22);
    style
        .with_foreground(ColorToken::Text)
        .with_min_size(Size::new(style.min_size.width, min_height))
}

fn diagnostic_list(note: WidgetStyle, green: WidgetStyle) -> Vec<Widget> {
    let mut rows = vec![
        Widget::label(WidgetId::from_key("buttons-title"), "Кнопки и ScrollView")
            .with_style(caption_style(note)),
        Widget::label(WidgetId::from_key("buttons-help"), "Колесо или ползунок")
            .with_style(caption_style(WidgetStyle::default())),
        Widget::button(WidgetId::from_key("button-play"), "Запустить")
            .with_constraints(fill_width()),
        Widget::button(WidgetId::from_key("button-save"), "Сохранить")
            .with_constraints(fill_width())
            .with_style(
                green
                    .with_foreground(ColorToken::Text)
                    .with_min_size(Size::new(80, 32)),
            ),
    ];
    for index in 0..20 {
        rows.push(
            Widget::label(
                WidgetId::from_key(&format!("diagnostic-row-{index}")),
                format!("Диагностика {index:02}"),
            )
            .with_constraints(LayoutConstraints::auto().with_width(Dimension::Fill))
            .with_style(
                WidgetStyle::default()
                    .with_background(ColorToken::SurfaceMuted)
                    .with_foreground(ColorToken::Text)
                    .with_padding(Insets::all(6))
                    .with_min_size(Size::new(0, 28)),
            ),
        );
    }
    rows
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::*;
    use std::time::Duration;
    use yuyib::platform::winit::{
        dpi::PhysicalPosition,
        event::{DeviceId, MouseScrollDelta, TouchPhase, WindowEvent},
    };
    use yuyib::render::OffscreenRenderer;

    #[test]
    #[ignore = "requires a Vulkan or DX12 adapter and Segoe UI"]
    fn gallery_paints_each_icon_and_scrolls_without_reloading() -> Result<(), Box<dyn Error>> {
        for width in [960, 1280] {
            let size = Size::new(width, 760);
            let mut ui = gallery_ui()?;
            let mut gpu = OffscreenRenderer::new(size.width, size.height)?;
            let capture = gpu.render_and_capture_rgba8(ClearColor::default(), |frame| {
                let stats = ui.render_to_frame(frame).unwrap();
                assert_eq!((stats.images, stats.uploads), (3, 3));
            })?;
            let layout = ui.cached_layout().unwrap();
            let scroll = layout
                .bounds(WidgetId::from_key("gallery-buttons"))
                .unwrap();
            let mut previous_right = 0;
            for icon in &ICONS {
                let bounds = layout.bounds(WidgetId::from_key(icon.name)).unwrap();
                assert_eq!(bounds.size, Size::new(32, 32));
                assert!(bounds.origin.x >= previous_right);
                previous_right = bounds.origin.x + 32;
                for y in 0..32 {
                    for x in 0..32 {
                        let dest_x = u32::try_from(bounds.origin.x)? + x;
                        let dest_y = u32::try_from(bounds.origin.y)? + y;
                        assert!(dest_x < width && dest_y < size.height);
                        let offset = ((dest_y * width + dest_x) * 4) as usize;
                        let pixel = &capture.pixels()[offset..offset + 4];
                        let ink = icon.mask[(y / 2) as usize] & (0x8000 >> (x / 2)) != 0;
                        assert_eq!(pixel == icon.color, ink);
                        assert_eq!(pixel[3], 255);
                    }
                }
            }
            let device_id = DeviceId::dummy();
            assert!(ui.handle_window_event(&WindowEvent::CursorMoved {
                device_id,
                position: PhysicalPosition::new(
                    f64::from(scroll.origin.x + 10),
                    f64::from(scroll.origin.y + 10)
                ),
            }));
            assert!(ui.handle_window_event(&WindowEvent::MouseWheel {
                device_id,
                delta: MouseScrollDelta::LineDelta(0.0, -1.0),
                phase: TouchPhase::Moved,
            }));
            let offset = |ui: &ApplicationUi| {
                ui.input_state()
                    .unwrap()
                    .scroll_offset(WidgetId::from_key("gallery-buttons"))
            };
            assert!(ui.update_input(size, Duration::ZERO)?);
            assert_eq!(offset(&ui), 24);
            assert!(!ui.update_input(size, Duration::from_secs(1))?);
            assert_eq!(offset(&ui), 48);
            gpu.render_frame(ClearColor::default(), |frame| {
                let stats = ui.render_to_frame(frame).unwrap();
                assert_eq!((stats.images, stats.uploads), (3, 0));
            });
            assert!(ui.handle_window_event(&WindowEvent::MouseWheel {
                device_id,
                delta: MouseScrollDelta::LineDelta(0.0, -100.0),
                phase: TouchPhase::Moved,
            }));
            assert!(!ui.update_input(size, Duration::ZERO)?);
            let last = ui
                .cached_layout()
                .unwrap()
                .bounds(WidgetId::from_key("diagnostic-row-19"))
                .unwrap();
            assert_eq!(
                last.origin.y + i32::try_from(last.size.height)?,
                scroll.origin.y + i32::try_from(scroll.size.height)? - 16
            );
        }
        Ok(())
    }
}
