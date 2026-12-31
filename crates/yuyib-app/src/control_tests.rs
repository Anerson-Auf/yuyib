use super::{
    ApplicationUi, FontSource, LayoutKind, NativeUiTextConfig, UiBuilder, Widget, WidgetId,
};
use crate::{UiDpiPolicy, UiRenderLimits, UiVisualStyle, WinitUiAdapter};
use yuyib_platform::winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, WindowEvent},
};
use yuyib_render::{ClearColor, OffscreenRenderer};
use yuyib_ui::{Color, Size};

#[test]
#[ignore = "requires a GPU and Windows fonts"]
fn control_tints_with_text_spend_one_fill_and_no_translucent_foreground() {
    let id = WidgetId::new(1);
    let tree = UiBuilder::new(WidgetId::new(0), LayoutKind::Column)
        .child(Widget::button(id, "Тест"))
        .build()
        .unwrap();
    let adapter = WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels).unwrap();
    let hover = Color::rgb(10, 70, 90);
    let mut ui = ApplicationUi::new(tree)
        .with_winit_input(adapter, |_| {})
        .render_limits(UiRenderLimits {
            max_rectangles: 1,
            ..Default::default()
        })
        .with_visual_style(UiVisualStyle::none().with_control_tints(hover, Color::rgb(5, 6, 7)))
        .with_text(NativeUiTextConfig::new(FontSource::file(
            std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("Fonts/segoeui.ttf"),
        )))
        .unwrap();
    assert!(ui.handle_window_event(&WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(3., 3.),
    }));
    let size = Size::new(240, 150);
    ui.update_input(size, std::time::Duration::ZERO).unwrap();
    assert_eq!(ui.input_state().unwrap().hovered(), Some(id));
    assert_eq!(
        ui.extract_draw_list(size).unwrap().rectangles()[0].color,
        hover
    );
    let mut gpu = OffscreenRenderer::new(size.width, size.height).unwrap();
    gpu.render_and_capture_rgba8(ClearColor::linear(0., 0., 0., 1.), |frame| {
        assert_eq!(ui.render_to_frame(frame).unwrap().geometry.rectangles, 1);
    })
    .unwrap();
}
