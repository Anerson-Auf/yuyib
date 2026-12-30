//! Панель файлов с тремя иконками. Проверяет пиксели и повторную публикацию
//! в WGPU без окна, системных шрифтов и чтения файлов.

use std::error::Error;

use yuyib_render::{CapturedFrameRgba8, ClearColor, OffscreenRenderer};
use yuyib_ui::{
    Color, ColorToken, Dimension, LayoutConstraints, LayoutKind, Point, Size, UiBuilder, UiImageId,
    UiInputState, UiTokens, Widget, WidgetId, WidgetStyle, layout_with_input_state,
};
use yuyib_ui_render::{UiImages, UiInputRenderOptions, UiPaintList, UiRenderer, UiScale};

const FOLDER: UiImageId = UiImageId::new(1);
const GRID: UiImageId = UiImageId::new(2);
const SYNC: UiImageId = UiImageId::new(3);
const CHECK: [u8; 8] = [0, 0, 0x03, 0x06, 0x8c, 0xd8, 0x70, 0x20];
const INK: [u8; 4] = [38, 51, 65, 255];
const ACCENT: [u8; 4] = [13, 96, 188, 255];

fn icon(rows: [u8; 8], color: [u8; 4]) -> Vec<u8> {
    rows.into_iter()
        .flat_map(|row| {
            (0..8).flat_map(move |x| {
                if row & (0x80 >> x) != 0 {
                    color
                } else {
                    [0; 4]
                }
            })
        })
        .collect()
}

fn at(x: i32, y: i32, w: u32, h: u32) -> LayoutConstraints {
    LayoutConstraints::auto()
        .with_absolute_position(Point::new(x, y))
        .with_width(Dimension::Points(w))
        .with_height(Dimension::Points(h))
}

fn toolbar(width: u32) -> Result<UiPaintList, Box<dyn Error>> {
    let image = |name, key, x| {
        Widget::image(WidgetId::from_key(name), key).with_constraints(at(x, 8, 16, 16))
    };
    let tree = UiBuilder::new(WidgetId::from_key("files"), LayoutKind::Absolute)
        .child(image("folder", FOLDER, 8))
        .child(image("grid", GRID, 40))
        .child(
            Widget::spacer(WidgetId::from_key("selected"))
                .with_constraints(at(36, 30, 24, 2))
                .with_style(
                    WidgetStyle::default()
                        .with_background(ColorToken::Custom(Color::rgb(13, 96, 188))),
                ),
        )
        .child(image("sync", SYNC, i32::try_from(width)? - 24))
        .build()?;
    let input = UiInputState::default();
    let layout = layout_with_input_state(&tree, Size::new(width, 32), &input)?;
    Ok(UiPaintList::extract(
        tree.root(),
        &layout,
        UiTokens::default(),
        UiInputRenderOptions::new(&input),
        None,
    )?)
}

fn pixel(frame: &CapturedFrameRgba8, x: u32, y: u32) -> &[u8] {
    let i = ((y * frame.width() + x) * 4) as usize;
    &frame.pixels()[i..i + 4]
}

fn main() -> Result<(), Box<dyn Error>> {
    let images = UiImages::default();
    let tile = Size::new(8, 8);
    let folder = [0, 0x70, 0xff, 0x81, 0x81, 0x81, 0xff, 0];
    let grid = [0xe7, 0xe7, 0xe7, 0, 0, 0xe7, 0xe7, 0xe7];
    images.insert_rgba8(FOLDER, tile, &icon(folder, INK))?;
    images.insert_rgba8(GRID, tile, &icon(grid, ACCENT))?;

    for (width, dpi) in [(96, 1_u32), (176, 2)] {
        images.insert_rgba8(SYNC, tile, &icon(CHECK, [38, 51, 65, 100]))?;
        let list = toolbar(width)?;
        let scale = UiScale::new(f64::from(dpi))?;
        let mut gpu = OffscreenRenderer::new(width * dpi, 32 * dpi)?;
        let backend = gpu.with_raw_gpu(|device, _| device.adapter_info().backend);
        let mut renderer = None;
        let mut draw = |uploads| -> Result<CapturedFrameRgba8, Box<dyn Error>> {
            let mut result = None;
            let capture =
                gpu.render_and_capture_rgba8(ClearColor::linear(1.0, 1.0, 1.0, 1.0), |frame| {
                    let ui = renderer.get_or_insert_with(|| UiRenderer::new_for_frame(frame));
                    result = Some(ui.draw_paint_list(frame, &list, &images, scale));
                })?;
            let stats = result.ok_or("нет кадра WGPU")??;
            assert_eq!((stats.images, stats.uploads), (3, uploads));
            Ok(capture)
        };
        let initial = draw(3)?;
        assert_eq!(pixel(&initial, 8 * dpi, 8 * dpi), [255; 4]);
        assert_eq!(pixel(&initial, 8 * dpi, 12 * dpi), INK);
        assert_eq!(pixel(&initial, 40 * dpi, 8 * dpi), ACCENT);
        assert_eq!(pixel(&initial, 40 * dpi, 31 * dpi), ACCENT);
        assert!(initial == draw(0)?);
        let ready = [15, 128, 76, 255];
        images.insert_rgba8(SYNC, tile, &icon(CHECK, ready))?;
        let updated = draw(1)?;
        assert_eq!(pixel(&updated, (width - 12) * dpi, 12 * dpi), ready);
        println!(
            "{backend:?} {}x{}, загрузок по кадрам 3, 0, 1",
            updated.width(),
            updated.height()
        );
    }
    Ok(())
}
